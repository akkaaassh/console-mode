package com.akash.airplaytv

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Build
import android.util.Log
import android.view.Surface
import java.nio.ByteBuffer

/**
 * Hardware-decodes the mirrored H.264/H.265 stream straight onto a Surface.
 * Frames are shown as soon as they are decoded (no buffering), which keeps
 * mirroring latency as low as the TV's decoder allows.
 */
class VideoDecoder(
    private val surface: Surface,
    private val onVideoSize: (width: Int, height: Int) -> Unit
) {
    private val lock = Object()
    private var codec: MediaCodec? = null
    private var currentMime = ""
    private var currentConfig: ByteArray? = null
    private var outputThread: Thread? = null
    @Volatile private var running = false
    private var frameCount = 0L

    /** Feed one access unit (Annex-B, may contain SPS/PPS before the picture). */
    fun feed(data: ByteArray, isH265: Boolean) {
        synchronized(lock) {
            val mime = if (isH265) MediaFormat.MIMETYPE_VIDEO_HEVC else MediaFormat.MIMETYPE_VIDEO_AVC
            val params = extractParameterSets(data, isH265)
            if (params != null &&
                (codec == null || mime != currentMime || !params.all.contentEquals(currentConfig))
            ) {
                // first frame, or the phone rotated / changed resolution: (re)start the decoder
                startCodec(mime, params)
            }
            val c = codec ?: return   // wait for a keyframe with parameter sets
            try {
                val index = c.dequeueInputBuffer(30_000)
                if (index < 0) return            // decoder busy: drop this frame
                val buffer = c.getInputBuffer(index) ?: return
                buffer.clear()
                if (data.size > buffer.capacity()) {
                    c.queueInputBuffer(index, 0, 0, 0, 0)
                    return
                }
                buffer.put(data)
                c.queueInputBuffer(index, 0, data.size, frameCount++ * 16_666L, 0)
            } catch (e: Exception) {
                Log.w(TAG, "decoder input error, restarting on next keyframe", e)
                releaseCodec()
            }
        }
    }

    /** Called when the stream is flushed (e.g. phone paused); next keyframe restarts cleanly. */
    fun flush() {
        synchronized(lock) { releaseCodec() }
    }

    fun release() {
        synchronized(lock) { releaseCodec() }
    }

    private fun startCodec(mime: String, params: ParameterSets) {
        releaseCodec()
        val format = MediaFormat.createVideoFormat(mime, 1920, 1080).apply {
            if (mime == MediaFormat.MIMETYPE_VIDEO_AVC) {
                setByteBuffer("csd-0", ByteBuffer.wrap(params.sps))
                setByteBuffer("csd-1", ByteBuffer.wrap(params.pps))
            } else {
                setByteBuffer("csd-0", ByteBuffer.wrap(params.all))
            }
            setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 4 * 1024 * 1024)
            setInteger(MediaFormat.KEY_PRIORITY, 0)   // real-time
        }
        val c = try {
            MediaCodec.createDecoderByType(mime)
        } catch (e: Exception) {
            Log.e(TAG, "no decoder for $mime", e)
            return
        }
        var configured = false
        if (Build.VERSION.SDK_INT >= 30) {
            try {
                format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                c.configure(format, surface, null, 0)
                configured = true
            } catch (e: Exception) {
                Log.i(TAG, "low-latency mode not supported by ${c.name}")
                format.removeKey(MediaFormat.KEY_LOW_LATENCY)
                c.reset()
            }
        }
        try {
            if (!configured) c.configure(format, surface, null, 0)
            c.start()
        } catch (e: Exception) {
            Log.e(TAG, "decoder start failed", e)
            c.release()
            return
        }
        Log.i(TAG, "Video decoder ${c.name} started ($mime)")
        codec = c
        currentMime = mime
        currentConfig = params.all
        running = true
        outputThread = Thread({ drainOutput(c) }, "VideoOutput").apply { start() }
    }

    private fun drainOutput(c: MediaCodec) {
        val info = MediaCodec.BufferInfo()
        while (running) {
            try {
                val index = c.dequeueOutputBuffer(info, 10_000)
                when {
                    index >= 0 -> c.releaseOutputBuffer(index, true)
                    index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> reportSize(c.outputFormat)
                }
            } catch (e: Exception) {
                if (running) Log.w(TAG, "decoder output error", e)
                return
            }
        }
    }

    private fun reportSize(f: MediaFormat) {
        var w = f.getInteger(MediaFormat.KEY_WIDTH)
        var h = f.getInteger(MediaFormat.KEY_HEIGHT)
        if (f.containsKey("crop-left") && f.containsKey("crop-right")) {
            w = f.getInteger("crop-right") - f.getInteger("crop-left") + 1
        }
        if (f.containsKey("crop-top") && f.containsKey("crop-bottom")) {
            h = f.getInteger("crop-bottom") - f.getInteger("crop-top") + 1
        }
        Log.i(TAG, "Video size ${w}x$h")
        onVideoSize(w, h)
    }

    private fun releaseCodec() {
        running = false
        outputThread?.let { t ->
            try { t.join(500) } catch (_: InterruptedException) {}
        }
        outputThread = null
        codec?.let { c ->
            try { c.stop() } catch (_: Exception) {}
            try { c.release() } catch (_: Exception) {}
        }
        codec = null
        currentConfig = null
    }

    private class ParameterSets(val sps: ByteArray, val pps: ByteArray, val all: ByteArray)

    /** Pulls VPS/SPS/PPS NAL units (with start codes) out of an Annex-B access unit. */
    private fun extractParameterSets(data: ByteArray, isH265: Boolean): ParameterSets? {
        var sps: ByteArray? = null
        var pps: ByteArray? = null
        val all = java.io.ByteArrayOutputStream()
        val starts = ArrayList<Int>()
        var i = 0
        while (i + 3 < data.size) {
            if (data[i].toInt() == 0 && data[i + 1].toInt() == 0 &&
                (data[i + 2].toInt() == 1 || (data[i + 2].toInt() == 0 && data[i + 3].toInt() == 1))
            ) {
                starts.add(i)
                i += if (data[i + 2].toInt() == 1) 3 else 4
            } else {
                i++
            }
        }
        for ((n, start) in starts.withIndex()) {
            val end = if (n + 1 < starts.size) starts[n + 1] else data.size
            val header = start + if (data[start + 2].toInt() == 1) 3 else 4
            if (header >= end) continue
            val b = data[header].toInt() and 0xFF
            val type = if (isH265) (b shr 1) and 0x3F else b and 0x1F
            val isSps = if (isH265) type == 33 else type == 7
            val isPps = if (isH265) type == 34 else type == 8
            val isVps = isH265 && type == 32
            if (isSps || isPps || isVps) {
                val nal = data.copyOfRange(start, end)
                all.write(nal)
                if (isSps) sps = nal
                if (isPps) pps = nal
            }
        }
        if (sps == null || pps == null) return null
        return ParameterSets(sps, pps, all.toByteArray())
    }

    companion object {
        private const val TAG = "AirPlayTV"
    }
}
