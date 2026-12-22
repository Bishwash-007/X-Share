package dev.xshare.core

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.util.Log
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import org.json.JSONObject
import uniffi.xshare_ffi.TxtEntry
import uniffi.xshare_ffi.XShareBridge

/**
 * Android's DNS-SD service (NSD) as XShare's discovery radio (ADR-005). It only
 * browses and publishes: every record goes to the core, which validates it
 * exactly like desktop mDNS. Discovery is a hint, never identity.
 */
class NsdDiscovery(context: Context, private val bridge: XShareBridge) {
  private companion object {
    const val TAG = "XShareNsd"
    const val SERVICE_TYPE = "_xshare._tcp"
  }

  private val nsd = context.getSystemService(Context.NSD_SERVICE) as NsdManager
  /**
   * Runs Android 14+ service-info callbacks. NSD still posts a final
   * "unregistered" callback after [close]; a closed executor must drop it, not
   * throw (an uncaught RejectedExecutionException would crash the app).
   */
  private val executor =
    ThreadPoolExecutor(1, 1, 0L, TimeUnit.MILLISECONDS, LinkedBlockingQueue(), ThreadPoolExecutor.DiscardPolicy())
  /** Set by [close]: late NSD callbacks must not reach a stopped core. */
  @Volatile private var closed = false
  private val lock = Any()
  private var browsing: NsdManager.DiscoveryListener? = null
  private var registration: NsdManager.RegistrationListener? = null
  /** Instance name -> device ID the core reported, for "lost" events. */
  private val found = HashMap<String, String>()
  private val watchers = HashMap<String, NsdManager.ServiceInfoCallback>()
  /** Pre-Android 14 NSD resolves one service at a time. */
  private val resolveQueue = ArrayDeque<NsdServiceInfo>()
  private var resolving = false

  fun startBrowsing() {
    synchronized(lock) {
      if (closed || browsing != null) return
      val listener =
        object : NsdManager.DiscoveryListener {
          override fun onDiscoveryStarted(serviceType: String) {}

          override fun onDiscoveryStopped(serviceType: String) {}

          override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
            Log.w(TAG, "browse failed: $errorCode")
            synchronized(lock) { browsing = null }
          }

          override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}

          override fun onServiceFound(info: NsdServiceInfo) = resolve(info)

          override fun onServiceLost(info: NsdServiceInfo) = lost(info.serviceName)
        }
      browsing = listener
      nsd.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
    }
  }

  fun stopBrowsing() {
    synchronized(lock) {
      browsing?.let { runCatching { nsd.stopServiceDiscovery(it) } }
      browsing = null
      if (Build.VERSION.SDK_INT >= 34) {
        watchers.values.forEach { runCatching { nsd.unregisterServiceInfoCallback(it) } }
      }
      watchers.clear()
      resolveQueue.clear()
    }
  }

  /** Publishes this device while it is receiving on [port]. */
  fun announce(port: Int) {
    val ann = JSONObject(bridge.announcement(port.toUShort()))
    val info =
      NsdServiceInfo().apply {
        serviceName = ann.getString("instanceName")
        serviceType = ann.getString("serviceType")
        setPort(port)
        val txt = ann.getJSONArray("txt")
        for (i in 0 until txt.length()) {
          val kv = txt.getJSONArray(i)
          setAttribute(kv.getString(0), kv.getString(1))
        }
      }
    synchronized(lock) {
      if (closed) return
      withdraw()
      val listener =
        object : NsdManager.RegistrationListener {
          override fun onServiceRegistered(info: NsdServiceInfo) {}

          override fun onRegistrationFailed(info: NsdServiceInfo, errorCode: Int) {
            Log.w(TAG, "announce failed: $errorCode")
          }

          override fun onServiceUnregistered(info: NsdServiceInfo) {}

          override fun onUnregistrationFailed(info: NsdServiceInfo, errorCode: Int) {}
        }
      registration = listener
      nsd.registerService(info, NsdManager.PROTOCOL_DNS_SD, listener)
    }
  }

  /** Withdraws the announcement (idempotent). */
  fun withdraw() {
    synchronized(lock) {
      registration?.let { runCatching { nsd.unregisterService(it) } }
      registration = null
    }
  }

  fun close() {
    closed = true
    withdraw()
    stopBrowsing()
    executor.shutdown()
  }

  private fun resolve(info: NsdServiceInfo) {
    if (closed) return
    if (Build.VERSION.SDK_INT >= 34) {
      watch(info)
      return
    }
    synchronized(lock) {
      resolveQueue.addLast(info)
      if (!resolving) resolveNext()
    }
  }

  /** Android 14+: follow the service, including address changes. */
  @android.annotation.TargetApi(34)
  private fun watch(info: NsdServiceInfo) {
    synchronized(lock) {
      if (closed || watchers.containsKey(info.serviceName)) return
      val callback =
        object : NsdManager.ServiceInfoCallback {
          override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {
            synchronized(lock) { watchers.remove(info.serviceName) }
          }

          override fun onServiceUpdated(updated: NsdServiceInfo) =
            report(updated, updated.hostAddresses.mapNotNull { it.hostAddress })

          override fun onServiceLost() = lost(info.serviceName)

          override fun onServiceInfoCallbackUnregistered() {}
        }
      watchers[info.serviceName] = callback
      runCatching { nsd.registerServiceInfoCallback(info, executor, callback) }
        .onFailure { watchers.remove(info.serviceName) }
    }
  }

  @Suppress("DEPRECATION")
  private fun resolveNext() {
    val next = synchronized(lock) { if (closed) null else resolveQueue.removeFirstOrNull() }
    if (next == null) {
      synchronized(lock) { resolving = false }
      return
    }
    synchronized(lock) { resolving = true }
    nsd.resolveService(
      next,
      object : NsdManager.ResolveListener {
        override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) = resolveNext()

        override fun onServiceResolved(info: NsdServiceInfo) {
          report(info, listOfNotNull(info.host?.hostAddress))
          resolveNext()
        }
      },
    )
  }

  private fun report(info: NsdServiceInfo, addresses: List<String>) {
    if (closed || addresses.isEmpty()) return
    val txt = info.attributes.map { (k, v) -> TxtEntry(k, v) }
    val id =
      runCatching {
          bridge.reportDiscovered(info.serviceName, info.port.toUShort(), addresses, txt)
        }
        .getOrElse {
          // Malformed or foreign announcements are ignored by design.
          null
        } ?: return
    synchronized(lock) { found[info.serviceName] = id }
  }

  private fun lost(instanceName: String) {
    if (closed) return
    val id = synchronized(lock) {
      if (Build.VERSION.SDK_INT >= 34) {
        watchers.remove(instanceName)?.let { runCatching { nsd.unregisterServiceInfoCallback(it) } }
      }
      found.remove(instanceName)
    } ?: return
    runCatching { bridge.reportLost(id) }
  }
}
