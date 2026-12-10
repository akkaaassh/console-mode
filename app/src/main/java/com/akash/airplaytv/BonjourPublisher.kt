package com.akash.airplaytv

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.util.Log

/**
 * Advertises the _airplay._tcp and _raop._tcp services with Android's NsdManager,
 * so the TV shows up in the iPhone's Screen Mirroring list.
 */
class BonjourPublisher(
    context: Context,
    /** Reports each service's result: ok = advertised, otherwise the NsdManager error code. */
    private val onStatus: (type: String, ok: Boolean, detail: String) -> Unit = { _, _, _ -> }
) : AirPlayBridge.ServicePublisher {

    private val nsd = context.getSystemService(Context.NSD_SERVICE) as NsdManager
    private val listeners = HashMap<String, NsdManager.RegistrationListener>()
    private val multicastLock: WifiManager.MulticastLock? =
        (context.applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager)
            ?.createMulticastLock("AirPlayTV")?.apply { setReferenceCounted(false) }

    override fun register(type: String, name: String, port: Int, txt: Map<String, String>): Boolean {
        unregister(type)
        multicastLock?.acquire()
        val info = NsdServiceInfo().apply {
            serviceName = name
            serviceType = type
            setPort(port)
            for ((k, v) in txt) {
                try {
                    setAttribute(k, v)
                } catch (e: IllegalArgumentException) {
                    Log.w(TAG, "TXT $k skipped: ${e.message}")
                }
            }
        }
        val listener = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(info: NsdServiceInfo) {
                Log.i(TAG, "Advertised ${info.serviceName} ($type) on port $port")
                onStatus(type, true, info.serviceName)
            }
            override fun onRegistrationFailed(info: NsdServiceInfo, errorCode: Int) {
                Log.e(TAG, "Advertising $type failed: $errorCode")
                onStatus(type, false, "error $errorCode")
            }
            override fun onServiceUnregistered(info: NsdServiceInfo) {}
            override fun onUnregistrationFailed(info: NsdServiceInfo, errorCode: Int) {}
        }
        return try {
            nsd.registerService(info, NsdManager.PROTOCOL_DNS_SD, listener)
            synchronized(listeners) { listeners[type] = listener }
            true
        } catch (e: Exception) {
            Log.e(TAG, "registerService($type) threw", e)
            onStatus(type, false, e.javaClass.simpleName + ": " + e.message)
            false
        }
    }

    override fun unregister(type: String) {
        val l = synchronized(listeners) { listeners.remove(type) } ?: return
        try {
            nsd.unregisterService(l)
        } catch (_: Exception) {
        }
        if (synchronized(listeners) { listeners.isEmpty() }) {
            try { multicastLock?.release() } catch (_: Exception) {}
        }
    }

    companion object {
        private const val TAG = "AirPlayTV"
    }
}
