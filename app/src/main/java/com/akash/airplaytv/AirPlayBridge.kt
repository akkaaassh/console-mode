package com.akash.airplaytv

import android.util.Log

/**
 * JNI bridge to the native AirPlay receiver (UxPlay core).
 * Native code calls the @JvmStatic "on…" methods from its own network threads.
 */
object AirPlayBridge {

    interface Listener {
        fun onClient(name: String, model: String) {}
        fun onConnections(count: Int) {}
        fun onConnReset(reason: Int) {}
        fun onVideoReset(type: Int) {}
        fun onVideoSize(width: Int, height: Int) {}
        fun onVideoData(data: ByteArray, isH265: Boolean) {}
        fun onVideoFlush() {}
        fun onAudioFormat(ct: Int) {}
        fun onAudioData(data: ByteArray, ct: Int) {}
        fun onAudioPcm(data: ByteArray, sampleRate: Int) {}
        fun onAudioFlush() {}
        fun onVolume(gain: Float) {}
        fun onFeedback() {}
        fun onLog(level: Int, message: String) {}
    }

    /** Registers the Bonjour services that let the iPhone discover the TV. */
    interface ServicePublisher {
        fun register(type: String, name: String, port: Int, txt: Map<String, String>): Boolean
        fun unregister(type: String)
    }

    @Volatile var listener: Listener? = null
    @Volatile var publisher: ServicePublisher? = null

    init {
        System.loadLibrary("airplaytv")
    }

    /** Starts the receiver. Returns the TCP port, or a negative error code. */
    @JvmStatic external fun nativeStart(
        name: String, mac: String, hwAddr: ByteArray,
        width: Int, height: Int, fps: Int, keyFile: String
    ): Int

    @JvmStatic external fun nativeStop()
    @JvmStatic external fun nativeResetConnections()

    // ---- called from native code ----

    @JvmStatic
    fun onRegisterService(type: String, name: String, port: Int, keys: Array<String>, values: Array<String>): Int {
        val txt = LinkedHashMap<String, String>()
        keys.forEachIndexed { i, k -> txt[k] = values[i] }
        return if (publisher?.register(type, name, port, txt) == true) 0 else -1
    }

    @JvmStatic fun onUnregisterService(type: String) { publisher?.unregister(type) }
    @JvmStatic fun onClient(name: String, model: String) { listener?.onClient(name, model) }
    @JvmStatic fun onConnections(count: Int) { listener?.onConnections(count) }
    @JvmStatic fun onConnReset(reason: Int) { listener?.onConnReset(reason) }
    @JvmStatic fun onVideoReset(type: Int) { listener?.onVideoReset(type) }
    @JvmStatic fun onVideoSize(codec: Int, width: Int, height: Int) { listener?.onVideoSize(width, height) }
    @JvmStatic fun onVideoData(data: ByteArray, isH265: Int) { listener?.onVideoData(data, isH265 != 0) }
    @JvmStatic fun onVideoFlush() { listener?.onVideoFlush() }
    @JvmStatic fun onAudioFormat(ct: Int) { listener?.onAudioFormat(ct) }
    @JvmStatic fun onAudioData(data: ByteArray, ct: Int) { listener?.onAudioData(data, ct) }
    @JvmStatic fun onAudioPcm(data: ByteArray, sampleRate: Int) { listener?.onAudioPcm(data, sampleRate) }
    @JvmStatic fun onAudioFlush() { listener?.onAudioFlush() }
    @JvmStatic fun onVolume(gain: Float) { listener?.onVolume(gain) }
    @JvmStatic fun onFeedback() { listener?.onFeedback() }

    @JvmStatic
    fun onLog(level: Int, message: String) {
        Log.i("AirPlayTV", message.trim())
        listener?.onLog(level, message.trim())
    }
}
