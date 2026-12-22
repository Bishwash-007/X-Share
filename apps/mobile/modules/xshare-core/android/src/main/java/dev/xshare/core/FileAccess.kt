package dev.xshare.core

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.os.Build
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.documentfile.provider.DocumentFile
import java.io.File
import java.util.UUID
import uniffi.xshare_ffi.OpenedFileDescriptor

/** A file the user picked or shared, as the app shows it before sending. */
data class PickedFile(val uri: String, val name: String, val size: Long?)

/** A received file after it was moved where the user can find it. */
data class SavedFile(val name: String, val uri: String, val original: String = name)

/** Where received files went. [fellBack]: the chosen folder could not be used, so Downloads/XShare was. */
/**
 * What was saved. [failed] counts files that could not be saved; they stay in
 * the private folder and are tried again at the next start. [error] is the
 * first failure, if any.
 */
data class ExportResult(
  val files: List<SavedFile>,
  val fellBack: Boolean,
  val failed: Int = 0,
  val error: Throwable? = null,
)

/** Files saved from one leftover transfer folder (named by its transfer ID). */
data class SweptTransfer(val transferId: String, val result: ExportResult)

/**
 * Android file plumbing for the core: opening `content://` files for sending
 * without loading them into memory, and moving received files out of the
 * app's private folder into Downloads/XShare.
 */
class FileAccess(private val context: Context) {
  private val resolver = context.contentResolver

  /** Name and size as the platform reports them (never trusted for sending). */
  fun describe(uri: Uri): PickedFile {
    var name: String? = null
    var size: Long? = null
    resolver
      .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)
      ?.use { c ->
        if (c.moveToFirst()) {
          val n = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
          val s = c.getColumnIndex(OpenableColumns.SIZE)
          if (n >= 0 && !c.isNull(n)) name = c.getString(n)
          if (s >= 0 && !c.isNull(s)) size = c.getLong(s)
        }
      }
    if (name == null && uri.scheme == "file") name = uri.lastPathSegment
    return PickedFile(uri.toString(), name ?: "file", size)
  }

  /**
   * Opens each file for the core and detaches its descriptor (the core owns
   * and closes it). A provider that streams through a pipe has no size, so
   * that file is first copied to app cache, then unlinked while still open.
   * If any file fails, the descriptors already detached are closed.
   */
  /**
   * Opens each file for the core. [names] (same order) are the names to send
   * them under, such as "Trip/day 1/a.jpg" for a file inside a folder; when
   * absent, each file's own name is used.
   */
  fun openForSending(uris: List<Uri>, names: List<String>? = null): List<OpenedFileDescriptor> {
    val opened = mutableListOf<OpenedFileDescriptor>()
    try {
      for ((i, uri) in uris.withIndex()) {
        val name = names?.getOrNull(i) ?: describe(uri).name
        val pfd =
          resolver.openFileDescriptor(uri, "r")
            ?: throw IllegalStateException("cannot open $name")
        val seekable =
          if (pfd.statSize >= 0) {
            pfd
          } else {
            pfd.use { copyToCache(it) }
          }
        opened += OpenedFileDescriptor(seekable.detachFd(), name)
      }
      return opened
    } catch (e: Exception) {
      opened.forEach { runCatching { ParcelFileDescriptor.adoptFd(it.fd).close() } }
      throw e
    }
  }

  private fun copyToCache(source: ParcelFileDescriptor): ParcelFileDescriptor {
    val dir = File(context.cacheDir, "outgoing").apply { mkdirs() }
    val tmp = File(dir, UUID.randomUUID().toString())
    ParcelFileDescriptor.AutoCloseInputStream(source.dup()).use { input ->
      tmp.outputStream().use { input.copyTo(it) }
    }
    val pfd = ParcelFileDescriptor.open(tmp, ParcelFileDescriptor.MODE_READ_ONLY)
    // Unlinked now; the data lives until the core closes the descriptor.
    tmp.delete()
    return pfd
  }

  /**
   * Moves every finished file in [dir] to Downloads/XShare and deletes [dir].
   * Android 10+ uses MediaStore (no storage permission). Older versions keep
   * the files in the app's external Downloads folder.
   */
  fun exportReceived(dir: File, folder: SaveFolder): ExportResult {
    val saved = mutableListOf<SavedFile>()
    val tree = if (folder.isAvailable()) folder.tree() else null
    val fellBack = tree == null && folder.current() != null
    var failed = 0
    var error: Throwable? = null
    try {
      // Files may sit in subfolders when a folder was sent ("Trip/day 1/a.jpg").
      // One file failing doesn't stop the rest, and what was saved is reported.
      for ((file, path) in receivedFiles(dir)) {
        val sub = path.substringBeforeLast('/', "")
        runCatching {
            when {
              tree != null -> toTree(file, tree, sub, path)
              Build.VERSION.SDK_INT >= 29 -> toMediaStore(file, sub, path)
              else -> toAppDownloads(file, sub, path)
            }
          }
          .onSuccess { saved += it }
          .onFailure {
            failed++
            if (error == null) error = it
          }
      }
    } finally {
      // Each saved file was deleted after copying. Remove the folder only if
      // nothing unsaved is left, so a failure never loses a received file.
      if (receivedFiles(dir).isEmpty()) dir.deleteRecursively()
    }
    return ExportResult(saved, fellBack, failed, error)
  }

  /**
   * Every file inside a folder picked with Android's folder picker, named
   * "<folder>/<path inside>". Empty folders are left out. At most [limit]
   * files; more is an error rather than a partial folder.
   */
  fun listTree(tree: Uri, limit: Int): List<PickedFile> {
    val rootId = DocumentsContract.getTreeDocumentId(tree)
    val rootName =
      resolver
        .query(
          DocumentsContract.buildDocumentUriUsingTree(tree, rootId),
          arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME),
          null,
          null,
          null,
        )
        ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "Folder"
    val out = mutableListOf<PickedFile>()
    val stack = ArrayDeque(listOf(rootId to rootName))
    val cols =
      arrayOf(
        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
        DocumentsContract.Document.COLUMN_MIME_TYPE,
        DocumentsContract.Document.COLUMN_SIZE,
      )
    while (stack.isNotEmpty()) {
      val (id, prefix) = stack.removeLast()
      val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
      resolver.query(children, cols, null, null, null)?.use { c ->
        while (c.moveToNext()) {
          val childId = c.getString(0)
          val name = c.getString(1) ?: continue
          val path = "$prefix/$name"
          if (c.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR) {
            stack.addLast(childId to path)
          } else {
            if (out.size >= limit) throw IllegalStateException("too many files")
            val size = if (c.isNull(3)) null else c.getLong(3)
            out += PickedFile(DocumentsContract.buildDocumentUriUsingTree(tree, childId).toString(), path, size)
          }
        }
      }
    }
    return out.sortedBy { it.name }
  }

  /** Finished files under [dir] with their paths inside it, in name order. */
  private fun receivedFiles(dir: File): List<Pair<File, String>> =
    dir.walkTopDown()
      .filter { it.isFile && !it.name.endsWith(".xshare-partial") }
      .map { it to it.relativeTo(dir).invariantSeparatorsPath }
      .sortedBy { it.second }
      .toList()

  /** At start: saves files left from a completed transfer, drops empty folders. */
  fun sweepIncoming(root: File, folder: SaveFolder): List<SweptTransfer> =
    root.listFiles()?.filter { it.isDirectory }?.mapNotNull { dir ->
      runCatching { SweptTransfer(dir.name, exportReceived(dir, folder)) }.getOrNull()
    }.orEmpty()

  /** Whether a saved file is still there (it may have been moved or deleted). */
  fun exists(uri: Uri): Boolean =
    runCatching {
        if (uri.scheme == "file") File(uri.path!!).exists()
        else
          resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            it.moveToFirst()
          } == true
      }
      .getOrDefault(false)

  /**
   * The folder holding a saved file, as a document URI a file manager can open,
   * plus a readable path such as "Download/XShare". Null for files the system
   * file manager can't show.
   */
  fun folderOf(uri: Uri): Pair<Uri, String>? {
    val ext = "com.android.externalstorage.documents"
    return when {
      uri.authority == MediaStore.AUTHORITY ->
        DocumentsContract.buildDocumentUri(ext, "primary:Download/XShare") to "Download/XShare"
      DocumentsContract.isDocumentUri(context, uri) -> {
        val id = DocumentsContract.getDocumentId(uri)
        if (!id.contains('/')) return null
        val parent = id.substringBeforeLast('/')
        DocumentsContract.buildDocumentUri(uri.authority, parent) to parent.substringAfter(':')
      }
      else -> null
    }
  }

  /** [sub] ("Trip/day 1") inside [tree], creating the folders that are missing. */
  private fun subTree(tree: DocumentFile, sub: String): DocumentFile {
    var at = tree
    for (segment in sub.split('/').filter { it.isNotEmpty() }) {
      val found = at.findFile(segment)
      at =
        if (found != null && found.isDirectory) found
        else
          at.createDirectory(SaveFolder.freeName(at, segment))
            ?: throw IllegalStateException("Could not create a folder in the chosen folder")
    }
    return at
  }

  /** Into the folder the user chose, under a name no file there has yet. */
  private fun toTree(file: File, root: DocumentFile, sub: String, path: String): SavedFile {
    val tree = subTree(root, sub)
    val name = SaveFolder.freeName(tree, file.name)
    val doc =
      tree.createFile(mimeOf(file.name), name)
        ?: throw IllegalStateException("Could not create a file in the chosen folder")
    try {
      resolver.openOutputStream(doc.uri)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
    } catch (e: Exception) {
      doc.delete()
      throw e
    }
    file.delete()
    return SavedFile(joined(sub, doc.name ?: name), doc.uri.toString(), path)
  }

  private fun joined(sub: String, name: String) = if (sub.isEmpty()) name else "$sub/$name"

  @android.annotation.TargetApi(29)
  private fun toMediaStore(file: File, sub: String, path: String): SavedFile {
    val values =
      ContentValues().apply {
        put(MediaStore.Downloads.DISPLAY_NAME, file.name)
        put(MediaStore.Downloads.MIME_TYPE, mimeOf(file.name))
        put(
          MediaStore.Downloads.RELATIVE_PATH,
          "${Environment.DIRECTORY_DOWNLOADS}/XShare" + if (sub.isEmpty()) "" else "/$sub",
        )
        put(MediaStore.Downloads.IS_PENDING, 1)
      }
    val collection = MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    val uri =
      resolver.insert(collection, values) ?: throw IllegalStateException("Downloads is unavailable")
    try {
      resolver.openOutputStream(uri)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
      resolver.update(uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
    } catch (e: Exception) {
      resolver.delete(uri, null, null)
      throw e
    }
    // MediaStore may have renamed it ("name (1).ext") if the name was taken.
    val finalName =
      resolver.query(uri, arrayOf(MediaStore.Downloads.DISPLAY_NAME), null, null, null)?.use {
        if (it.moveToFirst()) it.getString(0) else null
      } ?: file.name
    file.delete()
    return SavedFile(joined(sub, finalName), uri.toString(), path)
  }

  private fun toAppDownloads(file: File, sub: String, path: String): SavedFile {
    val base = File(context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS), "XShare")
    val dir = (if (sub.isEmpty()) base else File(base, sub)).apply { mkdirs() }
    var target = File(dir, file.name)
    var n = 1
    while (target.exists()) {
      target = File(dir, "${file.nameWithoutExtension} ($n)${file.extension.let { if (it.isEmpty()) "" else ".$it" }}")
      n++
    }
    file.copyTo(target)
    file.delete()
    return SavedFile(joined(sub, target.name), Uri.fromFile(target).toString(), path)
  }

  private fun mimeOf(name: String): String =
    MimeTypeMap.getSingleton()
      .getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
      ?: "application/octet-stream"
}
