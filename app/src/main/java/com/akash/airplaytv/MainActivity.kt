package com.akash.airplaytv

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.text.InputType
import android.view.KeyEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowManager
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.TextView
import android.widget.Toast
import java.io.File
import java.net.Inet4Address
import kotlin.random.Random

class MainActivity : Activity(), AirPlayBridge.Listener {

    private lateinit var surfaceView: SurfaceView
    private lateinit var idleScreen: View
    private lateinit var nameText: TextView
    private lateinit var hintText: TextView
    private lateinit var statusText: TextView

    private val ui = Handler(Looper.getMainLooper())
    private val worker = HandlerThread("AirPlayControl").apply { start() }
    private val control = Handler(worker.looper)

    private var publisher: BonjourPublisher? = null
    private var video: VideoDecoder? = null
    private val audio = AudioPlayer()

    @Volatile private var serverRunning = false
    @Volatile private var surfaceReady = false
    @Volatile private var streaming = false
    @Volatile private var connections = 0
    @Volatile private var lastFeedback = 0L
    private val bonjourStatus = java.util.concurrent.ConcurrentHashMap<String, String>()
    @Volatile private var serverPort = 0
    private var videoWidth = 16
    private var videoHeight = 9

    // ---------------------------------------------------------------- lifecycle

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        setContentView(R.layout.activity_main)

        surfaceView = findViewById(R.id.video_surface)
        idleScreen = findViewById(R.id.idle_screen)
        nameText = findViewById(R.id.device_name)
        hintText = findViewById(R.id.hint)
        statusText = findViewById(R.id.status)
        findViewById<Button>(R.id.rename_button).setOnClickListener { showRenameDialog() }

        surfaceView.holder.addCallback(object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) {
                video = VideoDecoder(holder.surface) { w, h -> ui.post { fitVideo(w, h) } }
                surfaceReady = true
            }
            override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {}
            override fun surfaceDestroyed(holder: SurfaceHolder) {
                surfaceReady = false
                video?.release()
                video = null
            }
        })
        hideSystemBars()
    }

    override fun onStart() {
        super.onStart()
        AirPlayBridge.listener = this
        startServer()
        ui.post(watchdog)
    }

    override fun onStop() {
        ui.removeCallbacks(watchdog)
        stopServer()
        AirPlayBridge.listener = null
        super.onStop()
    }

    override fun onDestroy() {
        worker.quitSafely()
        super.onDestroy()
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        // BACK while mirroring returns to the idle screen instead of closing the app
        if (keyCode == KeyEvent.KEYCODE_BACK && streaming) {
            control.post { AirPlayBridge.nativeResetConnections() }
            endStream()
            return true
        }
        return super.onKeyDown(keyCode, event)
    }

    // ---------------------------------------------------------------- server

    private fun startServer() {
        val name = deviceName()
        nameText.text = name
        hintText.text = getString(R.string.hint, name)
        statusText.text = getString(R.string.status_starting)
        control.post {
            bonjourStatus.clear()
            val pub = publisher ?: BonjourPublisher(this) { type, ok, detail ->
                bonjourStatus[type] = if (ok) "OK" else "FAILED ($detail)"
                ui.post { updateStatus() }
            }.also { publisher = it }
            AirPlayBridge.publisher = pub
            val (mac, hw) = hardwareAddress()
            val (w, h) = displaySize()
            val port = AirPlayBridge.nativeStart(
                name, mac, hw, w, h, 60, File(filesDir, "airplay.key").absolutePath
            )
            serverRunning = port > 0
            serverPort = port
            ui.post { updateStatus() }
        }
    }

    private fun stopServer() {
        endStream()
        control.post {
            if (serverRunning) AirPlayBridge.nativeStop()
            serverRunning = false
            audio.stop()
        }
    }

    private fun restartServer() {
        stopServer()
        startServer()
    }

    /** If the phone vanishes without saying goodbye (Wi-Fi drop), free the receiver. */
    private val watchdog = object : Runnable {
        override fun run() {
            if (streaming && lastFeedback > 0 &&
                SystemClock.elapsedRealtime() - lastFeedback > FEEDBACK_TIMEOUT_MS
            ) {
                control.post { AirPlayBridge.nativeResetConnections() }
                endStream()
            }
            ui.postDelayed(this, 2000)
        }
    }

    // ---------------------------------------------------------------- AirPlay callbacks (network threads)

    override fun onClient(name: String, model: String) {
        ui.post { Toast.makeText(this, getString(R.string.connected, name), Toast.LENGTH_SHORT).show() }
    }

    override fun onConnections(count: Int) {
        connections = count
        if (count == 0) {
            audio.stop()
            endStream()
        }
    }

    override fun onConnReset(reason: Int) {
        control.post { AirPlayBridge.nativeResetConnections() }
        audio.stop()
        endStream()
    }

    override fun onVideoReset(type: Int) {
        endStream()
    }

    override fun onVideoSize(width: Int, height: Int) {}

    override fun onVideoData(data: ByteArray, isH265: Boolean) {
        if (!surfaceReady) return
        if (!streaming) {
            streaming = true
            lastFeedback = SystemClock.elapsedRealtime()
            ui.post { showVideo(true) }
        }
        video?.feed(data, isH265)
    }

    override fun onVideoFlush() { video?.flush() }
    override fun onAudioFormat(ct: Int) = audio.start(ct)
    override fun onAudioData(data: ByteArray, ct: Int) = audio.feedCompressed(data, ct)
    override fun onAudioPcm(data: ByteArray, sampleRate: Int) = audio.feedPcm(data)
    override fun onAudioFlush() = audio.flush()
    override fun onVolume(gain: Float) = audio.setVolume(gain)
    override fun onFeedback() { lastFeedback = SystemClock.elapsedRealtime() }

    // ---------------------------------------------------------------- UI

    private fun endStream() {
        val wasStreaming = streaming
        streaming = false
        lastFeedback = 0
        video?.release()
        if (wasStreaming) ui.post { showVideo(false) }
    }

    private fun showVideo(show: Boolean) {
        idleScreen.visibility = if (show) View.GONE else View.VISIBLE
        if (show) fitVideo(videoWidth, videoHeight) else {
            surfaceView.layoutParams = surfaceView.layoutParams.apply { width = 1; height = 1 }
            findViewById<Button>(R.id.rename_button).requestFocus()
        }
    }

    /** Letterbox the picture: portrait phone screens get black bars left and right. */
    private fun fitVideo(w: Int, h: Int) {
        if (w <= 0 || h <= 0) return
        videoWidth = w
        videoHeight = h
        if (!streaming) return
        val root = findViewById<View>(R.id.root)
        val sw = root.width.takeIf { it > 0 } ?: resources.displayMetrics.widthPixels
        val sh = root.height.takeIf { it > 0 } ?: resources.displayMetrics.heightPixels
        val scale = minOf(sw.toFloat() / w, sh.toFloat() / h)
        surfaceView.layoutParams = (surfaceView.layoutParams as FrameLayout.LayoutParams).apply {
            width = (w * scale).toInt()
            height = (h * scale).toInt()
        }
    }

    private fun showRenameDialog() {
        val input = EditText(this).apply {
            setText(deviceName())
            setSelection(text.length)
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_WORDS
        }
        AlertDialog.Builder(this)
            .setTitle(R.string.rename_title)
            .setView(input)
            .setPositiveButton(android.R.string.ok) { _, _ ->
                val newName = input.text.toString().trim().replace(Regex("[@.]"), " ").take(40)
                if (newName.isNotEmpty()) {
                    prefs().edit().putString(KEY_NAME, newName).apply()
                    restartServer()
                }
            }
            .setNegativeButton(android.R.string.cancel, null)
            .show()
    }

    @Suppress("DEPRECATION")
    private fun hideSystemBars() {
        window.decorView.systemUiVisibility = (View.SYSTEM_UI_FLAG_FULLSCREEN
                or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                or View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY)
    }

    /** Diagnostic status line: server port, network address and Bonjour advertising results. */
    private fun updateStatus() {
        val port = serverPort
        if (port < 0) {
            statusText.text = getString(R.string.status_failed, port)
            return
        }
        if (port == 0) return
        val ip = localIp() ?: "NO NETWORK"
        val airplay = bonjourStatus["_airplay._tcp"] ?: "waiting…"
        val raop = bonjourStatus["_raop._tcp"] ?: "waiting…"
        statusText.text = "Receiver on $ip:$port  ·  AirPlay announce: $airplay  ·  Audio announce: $raop\n" +
            "Android ${Build.VERSION.RELEASE} · ${Build.MANUFACTURER} ${Build.MODEL} · iPhone must be on the same Wi-Fi"
    }

    // ---------------------------------------------------------------- helpers

    private fun prefs() = getSharedPreferences("airplay", Context.MODE_PRIVATE)

    private fun deviceName(): String {
        prefs().getString(KEY_NAME, null)?.let { return it }
        val system = try {
            Settings.Global.getString(contentResolver, "device_name")
        } catch (_: Exception) { null }
        return (system ?: Build.MODEL ?: "Android TV").replace(Regex("[@.]"), " ").trim()
    }

    /** A stable, random, locally-administered MAC used as the AirPlay device ID. */
    private fun hardwareAddress(): Pair<String, ByteArray> {
        val p = prefs()
        var mac = p.getString(KEY_MAC, null)
        if (mac == null) {
            val b = Random.nextBytes(6)
            b[0] = ((b[0].toInt() and 0xFC) or 0x02).toByte()
            mac = b.joinToString(":") { "%02x".format(it) }
            p.edit().putString(KEY_MAC, mac).apply()
        }
        val bytes = mac.split(":").map { it.toInt(16).toByte() }.toByteArray()
        return mac to bytes
    }

    /** Ask the phone for a stream matching the TV (landscape, max 1920x1080). */
    private fun displaySize(): Pair<Int, Int> {
        val m = resources.displayMetrics
        var w = maxOf(m.widthPixels, m.heightPixels)
        var h = minOf(m.widthPixels, m.heightPixels)
        if (w > 1920 || h > 1080 || w < 1280) { w = 1920; h = 1080 }
        return w to h
    }

    private fun localIp(): String? {
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        val lp: LinkProperties = cm.getLinkProperties(cm.activeNetwork) ?: return null
        return lp.linkAddresses.map { it.address }.firstOrNull { it is Inet4Address }?.hostAddress
    }

    companion object {
        private const val KEY_NAME = "name"
        private const val KEY_MAC = "mac"
        private const val FEEDBACK_TIMEOUT_MS = 10_000L
    }
}
