package dev.xshare.core

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import android.provider.Settings
import android.util.Log
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.Promise
import expo.modules.kotlin.functions.Coroutine
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.xshare_ffi.BridgeConfig
import uniffi.xshare_ffi.BridgeException
import uniffi.xshare_ffi.EventListener
import uniffi.xshare_ffi.FileLocationRecord
import uniffi.xshare_ffi.XShareBridge

/** A core error for JS: `code` is the core's error code, e.g. `CONNECTION_FAILED`. */
private class XShareException(code: String, message: String) : CodedException(code, message, null)

private const val PICK_FOLDER = 0x5853
private const val PICK_SEND_FOLDER = 0x5854
private const val PICK_MEDIA = 0x5855
/** The protocol's limit on files in one transfer. */
private const val MAX_FILES = 10_000

/** Mirrors THEME_CHOICES in @xshare/design-system. */
private val THEME_CHOICES = setOf("system", "light", "dark", "latte", "frappe", "macchiato", "mocha")

private fun BridgeException.toCoded(): XShareException {
  val json = (this as? BridgeException.Core)?.json ?: return XShareException("INTERNAL", toString())
  return runCatching { JSONObject(json) }
    .map { XShareException(it.optString("code", "INTERNAL"), it.optString("message")) }
    .getOrElse { XShareException("INTERNAL", json) }
}

private inline fun <T> bridged(block: () -> T): T =
  try {
    block()
  } catch (e: BridgeException) {
    throw e.toCoded()
  }

private const val TAG = "XShareCore"
private const val DEFAULT_LISTEN = "0.0.0.0:47800"
private const val ANY_PORT = "0.0.0.0:0"

/**
 * Expo module over the Rust core: a platform adapter only (no protocol or
 * transfer logic). It supplies what the core cannot do on Android itself:
 * Keystore-protected key storage, NSD discovery, content-URI files, the
 * Downloads folder and Share-in. Results and events are the core's JSON.
 */
class XShareCoreModule : Module() {
  private val mutex = Mutex()
  /** Background work that outlives a call (recording file locations). */
  private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
  private var bridge: XShareBridge? = null
  private var nsd: NsdDiscovery? = null
  private val pendingShares = mutableListOf<PickedFile>()

  private val context: Context
    get() = appContext.reactContext ?: throw XShareException("INTERNAL", "no app context")

  private val files by lazy { FileAccess(context) }
  private val prefs by lazy { context.getSharedPreferences("dev.xshare.settings", Context.MODE_PRIVATE) }
  private val incomingRoot: File
    get() = File(File(context.filesDir, "received"), "incoming")

  private fun current(): XShareBridge =
    bridge ?: throw XShareException("INVALID_INPUT", "XShare is not started")

  private fun displayName(): String = prefs.getString("displayName", null) ?: systemName()

  /**
   * The phone's own name for itself. Some vendors (e.g. Xiaomi/MIUI) set the
   * device-name setting to the bare model code ("M2006C3MG"), so that is
   * skipped in favour of the Bluetooth name ("Redmi 9C"), then
   * "Manufacturer model". Newer Android versions may hide the Bluetooth name
   * from apps; that is not an error.
   */
  private fun systemName(): String {
    fun usable(name: String?): String? =
      name?.trim()?.takeIf { it.isNotEmpty() && !it.equals(Build.MODEL, ignoreCase = true) }
    val resolver = context.contentResolver
    val deviceName =
      if (Build.VERSION.SDK_INT >= 25) {
        runCatching { Settings.Global.getString(resolver, Settings.Global.DEVICE_NAME) }.getOrNull()
      } else {
        null
      }
    val bluetoothName = runCatching { Settings.Secure.getString(resolver, "bluetooth_name") }.getOrNull()
    val maker = Build.MANUFACTURER.replaceFirstChar { it.titlecase() }
    return usable(deviceName)
      ?: usable(bluetoothName)
      ?: if (Build.MODEL.startsWith(maker, ignoreCase = true)) Build.MODEL else "$maker ${Build.MODEL}"
  }

  private fun visible(): Boolean = prefs.getBoolean("visible", true)

  private fun theme(): String = prefs.getString("theme", null) ?: "system"

  private val saveFolder by lazy { SaveFolder(context, prefs) }

  /** The folder pick in progress; the picker answers in OnActivityResult. */
  private var pendingPick: Promise? = null

  /** A folder-to-send or gallery pick in progress. */
  private var pendingSendPick: Promise? = null

  private fun startPick(promise: Promise, intent: Intent, code: Int, what: String) {
    val activity = appContext.currentActivity ?: throw XShareException("INTERNAL", "no activity")
    // A picker covers the screen, so one still pending here lost its result
    // (e.g. the activity was recreated): end it as cancelled, don't block.
    pendingSendPick?.resolve(emptyList<Map<String, Any?>>())
    pendingSendPick = promise
    try {
      activity.startActivityForResult(intent, code)
    } catch (e: Exception) {
      pendingSendPick = null
      throw XShareException("UNSUPPORTED_PLATFORM_FEATURE", "This phone has no $what")
    }
  }


  private fun settingsMap() =
    mapOf(
      "displayName" to displayName(),
      "visible" to visible(),
      "theme" to theme(),
      "saveFolder" to
        mapOf(
          "label" to saveFolder.label(),
          "custom" to (saveFolder.current() != null),
          "available" to saveFolder.isAvailable(),
        ),
    )

  private fun savedMap(
    transferId: String?,
    saved: List<SavedFile>,
    error: String? = null,
    fellBack: Boolean = false,
  ) =
    mapOf(
      "transferId" to transferId,
      "files" to saved.map { mapOf("name" to it.name, "uri" to it.uri) },
      "error" to error,
      "fellBack" to fellBack,
    )

  private fun pickedMap(p: PickedFile) = mapOf("uri" to p.uri, "name" to p.name, "size" to p.size)

  /** Creates the core if needed; must hold [mutex]. */
  private suspend fun startLocked(): XShareBridge {
    bridge?.let { return it }
    val ctx = context
    val leftovers =
      withContext(Dispatchers.IO) { runCatching { files.sweepIncoming(incomingRoot, saveFolder) } }
    leftovers.onFailure { Log.w(TAG, "could not save files left from an earlier session", it) }
    val swept = leftovers.getOrNull().orEmpty()
    val listener =
      object : EventListener {
        override fun onEvent(eventJson: String) {
          sendEvent("onCoreEvent", mapOf("json" to eventJson))
        }

        override fun onFilesReceived(transferId: String, directory: String) {
          // Save, record where the files went, then tell the UI, so the
          // refresh it does on this event already sees the locations.
          scope.launch {
            val result = runCatching { files.exportReceived(File(directory), saveFolder) }
            val done = result.getOrNull()
            done?.let { recordLocations(transferId, it.files) }
            val problem =
              result.exceptionOrNull()?.let { "Saving the received files failed: ${it.javaClass.simpleName}" }
                ?: done?.takeIf { it.failed > 0 }?.let {
                  Log.w(TAG, "some received files could not be saved", it.error)
                  "${it.failed} file(s) couldn't be saved; XShare will try again next time it starts."
                }
            sendEvent(
              "onFilesSaved",
              savedMap(transferId, done?.files.orEmpty(), problem, done?.fellBack == true),
            )
          }
        }
      }
    val config =
      BridgeConfig(
        displayName = displayName(),
        appVersion = "0.0.0",
        dataDir = File(ctx.filesDir, "xshare").apply { mkdirs() }.path,
        storageDir = File(ctx.filesDir, "received").apply { mkdirs() }.path,
      )
    val secrets = KeystoreSecretStorage(File(ctx.noBackupFilesDir, "xshare-secrets"))
    val started = withContext(Dispatchers.IO) { bridged { XShareBridge(config, secrets, listener) } }
    bridge = started
    nsd = NsdDiscovery(ctx, started).also { it.startBrowsing() }
    if (visible()) startReceivingLocked(started)
    swept.forEach { recordLocations(it.transferId, it.result.files) }
    val sweptFiles = swept.flatMap { it.result.files }
    if (sweptFiles.isNotEmpty()) {
      sendEvent("onFilesSaved", savedMap(null, sweptFiles, fellBack = swept.any { it.result.fellBack }))
    }
    return started
  }

  /** Tells history where received files ended up, so they can be opened later. */
  private suspend fun recordLocations(transferId: String, saved: List<SavedFile>) {
    val b = bridge ?: return
    if (saved.isEmpty()) return
    val locations = saved.map { FileLocationRecord(it.original, it.uri) }
    runCatching { b.recordFileLocations(transferId, locations) }
      .onFailure { Log.w(TAG, "could not record where files were saved", it) }
  }

  private suspend fun startReceivingLocked(b: XShareBridge) {
    val info =
      try {
        b.startReceiving(DEFAULT_LISTEN)
      } catch (e: BridgeException) {
        // Port taken (e.g. another XShare instance): any free port works.
        bridged { b.startReceiving(ANY_PORT) }
      }
    nsd?.announce(JSONObject(info).getInt("port"))
  }

  private suspend fun stopLocked() {
    val stopping = bridge ?: return
    bridge = null
    nsd?.close()
    nsd = null
    runCatching { stopping.shutdown() }
    stopping.destroy()
  }

  private fun takeShare(intent: Intent?) {
    if (intent == null) return
    val uris: List<Uri> =
      when (intent.action) {
        Intent.ACTION_SEND ->
          listOfNotNull(
            if (Build.VERSION.SDK_INT >= 33) {
              intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
            } else {
              @Suppress("DEPRECATION") intent.getParcelableExtra(Intent.EXTRA_STREAM)
            }
          )
        Intent.ACTION_SEND_MULTIPLE ->
          (if (Build.VERSION.SDK_INT >= 33) {
              intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
            } else {
              @Suppress("DEPRECATION") intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)
            })
            .orEmpty()
        else -> return
      }
    // Consume it so a reload does not offer the same files again.
    intent.action = null
    if (uris.isEmpty()) return
    val described = uris.map { runCatching { files.describe(it) }.getOrElse { _ -> PickedFile(it.toString(), "file", null) } }
    synchronized(pendingShares) { pendingShares += described }
    sendEvent("onShareReceived", mapOf("files" to described.map(::pickedMap)))
  }

  override fun definition() = ModuleDefinition {
    Name("XShareCore")
    Events("onCoreEvent", "onFilesSaved", "onShareReceived")

    OnCreate { takeShare(appContext.currentActivity?.intent) }
    OnNewIntent { intent -> takeShare(intent) }

    /** Starts the core (idempotent) and returns the snapshot JSON. */
    AsyncFunction("start") Coroutine { ->
      takeShare(appContext.currentActivity?.intent)
      mutex.withLock { bridged { startLocked().snapshot() } }
    }

    AsyncFunction("snapshot") Coroutine { -> bridged { current().snapshot() } }

    Function("getSettings") { settingsMap() }

    /** Opens Android's folder picker; resolves true once a folder is chosen, false if the user backs out. */
    AsyncFunction("pickSaveFolder") { promise: Promise ->
      val activity =
        appContext.currentActivity ?: throw XShareException("INTERNAL", "no activity")
      // As in startPick: a pick still pending lost its result; end it as cancelled.
      pendingPick?.resolve(false)
      pendingPick = null
      val intent =
        Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).addFlags(
          Intent.FLAG_GRANT_READ_URI_PERMISSION or
            Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
            Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
        )
      pendingPick = promise
      try {
        activity.startActivityForResult(intent, PICK_FOLDER)
      } catch (e: Exception) {
        pendingPick = null
        throw XShareException("STORAGE_UNAVAILABLE", "This phone has no folder picker")
      }
    }

    /** Photos and videos from the gallery (Android's photo picker where it has one). */
    AsyncFunction("pickMedia") { promise: Promise ->
      val intent =
        if (Build.VERSION.SDK_INT >= 33) {
          Intent(android.provider.MediaStore.ACTION_PICK_IMAGES).putExtra(
            android.provider.MediaStore.EXTRA_PICK_IMAGES_MAX,
            android.provider.MediaStore.getPickImagesMaxLimit(),
          )
        } else {
          Intent(Intent.ACTION_OPEN_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("*/*")
            .putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("image/*", "video/*"))
            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        }
      startPick(promise, intent, PICK_MEDIA, "gallery picker")
    }

    /** A folder to send: resolves every file inside it, named "<folder>/<path>". */
    AsyncFunction("pickFolderToSend") { promise: Promise ->
      val intent =
        Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      startPick(promise, intent, PICK_SEND_FOLDER, "folder picker")
    }

    OnActivityResult { _, payload ->
      if (payload.requestCode == PICK_MEDIA || payload.requestCode == PICK_SEND_FOLDER) {
        val promise = pendingSendPick ?: return@OnActivityResult
        pendingSendPick = null
        val data = payload.data
        if (payload.resultCode != Activity.RESULT_OK || data == null) {
          promise.resolve(emptyList<Map<String, Any?>>())
          return@OnActivityResult
        }
        scope.launch {
          try {
            val picked =
              if (payload.requestCode == PICK_SEND_FOLDER) {
                val tree = data.data ?: throw IllegalStateException("no folder")
                files.listTree(tree, MAX_FILES)
              } else {
                val uris =
                  data.clipData?.let { clip -> (0 until clip.itemCount).map { clip.getItemAt(it).uri } }
                    ?: listOfNotNull(data.data)
                uris.map { files.describe(it) }
              }
            promise.resolve(picked.map(::pickedMap))
          } catch (e: IllegalStateException) {
            if (e.message == "too many files") {
              promise.reject("INVALID_INPUT", "That folder has more than $MAX_FILES files", e)
            } else {
              promise.reject("STORAGE_UNAVAILABLE", "Could not read that folder", e)
            }
          } catch (e: Exception) {
            promise.reject("STORAGE_UNAVAILABLE", "Could not read what you picked", e)
          }
        }
        return@OnActivityResult
      }
      if (payload.requestCode != PICK_FOLDER) return@OnActivityResult
      val promise = pendingPick ?: return@OnActivityResult
      pendingPick = null
      val uri = payload.data?.data
      if (payload.resultCode != Activity.RESULT_OK || uri == null) {
        promise.resolve(false)
        return@OnActivityResult
      }
      try {
        saveFolder.set(uri)
        promise.resolve(true)
      } catch (e: Exception) {
        promise.reject("STORAGE_UNAVAILABLE", "XShare could not keep access to that folder", e)
      }
    }

    /** Back to Downloads/XShare. */
    AsyncFunction("resetSaveFolder") { saveFolder.reset() }

    /** The colour theme. Only a known id is stored; the screens apply it. */
    AsyncFunction("setTheme") { choice: String ->
      if (choice !in THEME_CHOICES) throw XShareException("INVALID_INPUT", "Unknown theme")
      prefs.edit().putString("theme", choice).apply()
    }

    /** Saves the name and restarts the core so peers see it. */
    AsyncFunction("setDisplayName") Coroutine { name: String ->
      val trimmed = name.trim()
      if (trimmed.isEmpty() || trimmed.length > 64) {
        throw XShareException("INVALID_INPUT", "Use 1 to 64 characters")
      }
      mutex.withLock {
        prefs.edit().putString("displayName", trimmed).apply()
        stopLocked()
        bridged { startLocked().snapshot() }
      }
    }

    /** Visible = listening for pairing and transfers, announced on the LAN. */
    AsyncFunction("setVisible") Coroutine { on: Boolean ->
      mutex.withLock {
        prefs.edit().putBoolean("visible", on).apply()
        val b = current()
        if (on) {
          startReceivingLocked(b)
        } else {
          nsd?.withdraw()
          bridged { b.stopReceiving() }
        }
        bridged { b.snapshot() }
      }
    }

    AsyncFunction("connectManual") Coroutine { address: String ->
      bridged { current().connectManual(address) }
    }

    AsyncFunction("beginPairing") Coroutine { deviceId: String ->
      bridged { current().beginPairing(deviceId) }
    }

    AsyncFunction("confirmPairing") Coroutine { deviceId: String, codesMatch: Boolean ->
      bridged { current().confirmPairing(deviceId, codesMatch) }
    }

    AsyncFunction("forgetDevice") Coroutine { deviceId: String ->
      bridged { current().forgetDevice(deviceId) }
    }

    /** Adds the device in a scanned QR code; refuses one whose key differs. */
    AsyncFunction("connectFromCode") Coroutine { code: String ->
      bridged { current().connectFromCode(code) }
    }

    /** This device's add code for its QR code (visible must be on). */
    AsyncFunction("myAddCode") Coroutine { -> bridged { current().myAddCode() } }

    AsyncFunction("localAddresses") Coroutine { -> bridged { current().localAddresses() } }

    AsyncFunction("clearHistory") Coroutine { -> bridged { current().clearHistory() } }

    AsyncFunction("forgetHistory") Coroutine { deviceId: String ->
      bridged { current().forgetHistory(deviceId) }
    }

    /** Restarts the network search, so devices that came back show up again. */
    AsyncFunction("refreshDiscovery") {
      nsd?.let {
        it.stopBrowsing()
        it.startBrowsing()
      }
      Unit
    }

    /** Whether a saved file is still where it was saved. */
    AsyncFunction("fileExists") { uri: String -> files.exists(Uri.parse(uri)) }

    /** Offers a saved file to other apps (Android share sheet). */
    Function("shareFile") { uri: String ->
      val parsed = Uri.parse(uri)
      val intent =
        Intent(Intent.ACTION_SEND).apply {
          type = context.contentResolver.getType(parsed) ?: "*/*"
          putExtra(Intent.EXTRA_STREAM, parsed)
          addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
      context.startActivity(Intent.createChooser(intent, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    /**
     * Opens the folder holding a saved file in the Files app, where the phone
     * allows it. Returns whether it opened and the folder's readable path, for
     * the "look in" fallback. Never throws.
     */
    Function("showFolder") { uri: String ->
      val folder = runCatching { files.folderOf(Uri.parse(uri)) }.getOrNull()
      val opened =
        folder != null &&
          runCatching {
              val intent =
                Intent(Intent.ACTION_VIEW).apply {
                  setDataAndType(folder.first, DocumentsContract.Document.MIME_TYPE_DIR)
                  addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
              context.startActivity(intent)
            }
            .isSuccess
      mapOf("opened" to opened, "folder" to (folder?.second ?: saveFolder.label()))
    }

    /** Name and size of picked or shared files, for the send preview. */
    AsyncFunction("describeFiles") { uris: List<String> ->
      uris.map { pickedMap(files.describe(Uri.parse(it))) }
    }

    AsyncFunction("sendFiles") Coroutine { receiverId: String, uris: List<String>, allowUnpaired: Boolean, names: List<String>? ->
      val b = current()
      val opened =
        withContext(Dispatchers.IO) {
          try {
            files.openForSending(uris.map(Uri::parse), names)
          } catch (e: Exception) {
            throw XShareException("STORAGE_UNAVAILABLE", "Could not open a selected file")
          }
        }
      bridged { b.sendFiles(receiverId, opened, allowUnpaired) }
    }

    AsyncFunction("acceptTransfer") Coroutine { transferId: String ->
      bridged { current().acceptTransfer(transferId) }
    }

    AsyncFunction("rejectTransfer") Coroutine { transferId: String ->
      bridged { current().rejectTransfer(transferId) }
    }

    AsyncFunction("cancelTransfer") Coroutine { transferId: String ->
      bridged { current().cancelTransfer(transferId) }
    }

    /** Files shared into the app that the UI has not handled yet (then cleared). */
    Function("takeSharedFiles") {
      synchronized(pendingShares) { pendingShares.map(::pickedMap).also { pendingShares.clear() } }
    }

    /** Opens a received file in the app the user picks. */
    Function("openFile") { uri: String ->
      val intent =
        Intent(Intent.ACTION_VIEW).apply {
          setDataAndType(Uri.parse(uri), context.contentResolver.getType(Uri.parse(uri)) ?: "*/*")
          addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
      context.startActivity(Intent.createChooser(intent, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    /** Stops the core; `start` may be called again. */
    AsyncFunction("shutdown") Coroutine { -> mutex.withLock { stopLocked() } }

    OnDestroy { runBlocking { mutex.withLock { stopLocked() } } }
  }
}
