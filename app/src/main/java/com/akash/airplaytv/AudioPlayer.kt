package com.akash.airplaytv

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.util.Log
import java.nio.ByteBuffer

/**
 * Plays AirPlay audio:
 *  - AAC-ELD (screen mirroring) and AAC-LC are decoded with MediaCodec
 *  - ALAC (music) arrives already decoded to PCM from native code
 * Output goes to an AudioTrack. If too much audio piles up (network burst),
 * packets are dropped so the sound stays in step with the picture.
 */
class AudioPlayer {
    private val lock = Object()
    @Volatile private var track: AudioTrack? = null
    private var codec: MediaCodec? = null
    private var codecType = -1
    private var outputThread: Thread? = null
    @Volatile private var running = false
    @Volatile private var gain = 1.0f
    private var framesWritten = 0L

    /** ct: 2 = ALAC, 4 = AAC-LC, 8 = AAC-ELD, 1 = PCM */
    fun start(ct: Int) {
        synchronized(lock) {
            stopLocked()
            track = createTrack()
            if (ct == 4 || ct == 8) startCodec(ct)
            codecType = ct
        }
    }

    fun feedCompressed(data: ByteArray, ct: Int) {
        synchronized(lock) {
            if (codec == null || codecType != ct) {
                if (track == null) track = createTrack()
                startCodec(ct)
                codecType = ct
            }
            val c = codec ?: return
            try {
                val index = c.dequeueInputBuffer(10_000)
                if (index < 0) return
                val buf = c.getInputBuffer(index) ?: return
                buf.clear()
                buf.put(data, 0, minOf(data.size, buf.capacity()))
                c.queueInputBuffer(index, 0, minOf(data.size, buf.capacity()), 0, 0)
            } catch (e: Exception) {
                Log.w(TAG, "audio decoder input error", e)
                releaseCodec()
            }
        }
    }

    fun feedPcm(data: ByteArray) {
        val t = synchronized(lock) {
            if (track == null) track = createTrack()
            track
        } ?: return
        writePcm(t, data, 0, data.size)
    }

    fun setVolume(value: Float) {
        gain = value
        track?.setVolume(value)
    }

    fun flush() {
        synchronized(lock) {
            try { codec?.flush() } catch (_: Exception) { releaseCodec() }
            track?.let {
                try {
                    it.pause(); it.flush(); it.play()
                } catch (_: Exception) {}
            }
            framesWritten = 0
        }
    }

    fun stop() {
        synchronized(lock) { stopLocked() }
    }

    private fun stopLocked() {
        releaseCodec()
        track?.let {
            try { it.stop() } catch (_: Exception) {}
            it.release()
        }
        track = null
        framesWritten = 0
        codecType = -1
    }

    private fun createTrack(): AudioTrack {
        val min = AudioTrack.getMinBufferSize(
            SAMPLE_RATE, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT
        )
        val t = AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                    .build()
            )
            .setAudioFormat(
                AudioFormat.Builder()
                    .setSampleRate(SAMPLE_RATE)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .build()
            )
            .setBufferSizeInBytes(maxOf(min * 2, SAMPLE_RATE * 4 / 5))   // ~200 ms
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
        t.setVolume(gain)
        t.play()
        framesWritten = 0
        return t
    }

    private fun startCodec(ct: Int) {
        releaseCodec()
        val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, SAMPLE_RATE, 2)
        if (ct == 8) {
            // AudioSpecificConfig for AAC-ELD, 44.1 kHz stereo, 480 samples per frame
            format.setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectELD)
            format.setByteBuffer("csd-0", ByteBuffer.wrap(byteArrayOf(0xF8.toByte(), 0xE8.toByte(), 0x50, 0x00)))
        } else {
            format.setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
            format.setByteBuffer("csd-0", ByteBuffer.wrap(byteArrayOf(0x12, 0x10)))
        }
        val c = try {
            MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_AUDIO_AAC).apply {
                configure(format, null, null, 0)
                start()
            }
        } catch (e: Exception) {
            Log.e(TAG, "AAC decoder failed to start", e)
            return
        }
        Log.i(TAG, "Audio decoder ${c.name} started (${if (ct == 8) "AAC-ELD" else "AAC-LC"})")
        codec = c
        running = true
        outputThread = Thread({ drain(c) }, "AudioOutput").apply { start() }
    }

    private fun drain(c: MediaCodec) {
        val info = MediaCodec.BufferInfo()
        var pcm = ByteArray(8192)
        while (running) {
            try {
                val index = c.dequeueOutputBuffer(info, 10_000)
                if (index >= 0) {
                    if (info.size > 0) {
                        val out = c.getOutputBuffer(index)
                        if (out != null) {
                            if (pcm.size < info.size) pcm = ByteArray(info.size)
                            out.position(info.offset)
                            out.get(pcm, 0, info.size)
                            track?.let { writePcm(it, pcm, 0, info.size) }
                        }
                    }
                    c.releaseOutputBuffer(index, false)
                }
            } catch (e: Exception) {
                if (running) Log.w(TAG, "audio decoder output error", e)
                return
            }
        }
    }

    private fun writePcm(t: AudioTrack, data: ByteArray, offset: Int, size: Int) {
        try {
            // Keep latency bounded: drop audio if more than MAX_QUEUED_MS is already waiting.
            val head = t.playbackHeadPosition.toLong() and 0xFFFFFFFFL
            val queued = (framesWritten - head) and 0xFFFFFFFFL
            if (queued > SAMPLE_RATE * MAX_QUEUED_MS / 1000) return
            val n = t.write(data, offset, size, AudioTrack.WRITE_NON_BLOCKING)
            if (n > 0) framesWritten = (framesWritten + n / 4) and 0xFFFFFFFFL
        } catch (_: Exception) {
        }
    }

    private fun releaseCodec() {
        running = false
        outputThread?.let { try { it.join(300) } catch (_: InterruptedException) {} }
        outputThread = null
        codec?.let {
            try { it.stop() } catch (_: Exception) {}
            try { it.release() } catch (_: Exception) {}
        }
        codec = null
    }

    companion object {
        private const val TAG = "AirPlayTV"
        private const val SAMPLE_RATE = 44100
        private const val MAX_QUEUED_MS = 250
    }
}
