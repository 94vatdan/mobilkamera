package no.mobilkamera

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.util.Size
import android.view.SurfaceView
import android.view.View
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.TextView
import java.net.Inet4Address

/**
 * Mobilen venter på PC-en. Kamera og koder går bare når noen faktisk ser på:
 *  - PC-/Mac-appen (port 27183) har sendt START, eller
 *  - ffplay er koblet til rå-porten (27184) for testing.
 */
class MainActivity : Activity() {

    companion object {
        const val CONTROL_PORT = 27183
        const val RAW_PORT = 27184
        const val SERVICE_TYPE = "_mobilkamera._tcp."
        private const val REQ_CAMERA = 1
    }

    private lateinit var statusView: TextView
    private lateinit var preview: SurfaceView

    private val cameraThread = HandlerThread("mobilkamera-camera").apply { start() }
    private val cameraHandler = Handler(cameraThread.looper)
    private val encoderThread = HandlerThread("mobilkamera-encoder").apply { start() }
    private val encoderHandler = Handler(encoderThread.looper)

    private var camera: CameraSource? = null
    private var encoder: VideoEncoder? = null
    private var rawServer: StreamServer? = null
    private var controlServer: ControlServer? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private var nsdManager: NsdManager? = null
    private var nsdListener: NsdManager.RegistrationListener? = null
    private lateinit var videoSize: Size
    private lateinit var store: SettingsStore
    private lateinit var settings: StreamSettings

    // Hvem ser på nå (endres bare på kameratråden).
    private var rawViewer: String? = null
    private var appViewer: String? = null

    /** Siste SPS/PPS, så en ny mottaker kan starte midt i en strøm. */
    @Volatile private var lastConfig: ByteArray? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        statusView = findViewById(R.id.status)
        preview = findViewById(R.id.preview)
        findViewById<View>(R.id.settings_button).setOnClickListener {
            startActivity(android.content.Intent(this, SettingsActivity::class.java))
        }

        if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            setup()
        } else {
            requestPermissions(arrayOf(Manifest.permission.CAMERA), REQ_CAMERA)
        }
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == REQ_CAMERA && grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED) {
            setup()
        } else {
            statusView.text = "Appen trenger tilgang til kameraet. Gi tilgang i Innstillinger og start appen på nytt."
        }
    }

    private fun setup() {
        val cam = CameraSource(this, cameraHandler)
        camera = cam
        store = SettingsStore(this)
        settings = store.load()
        cam.cameraId = settings.cameraId
        videoSize = settings.size
        preview.holder.setFixedSize(videoSize.width, videoSize.height)
        fitPreview()

        controlServer = ControlServer(
            CONTROL_PORT,
            helloJson = { helloJson() },
            onStart = { addr -> cameraHandler.post { appViewer = addr; updateStreaming(newViewer = true) } },
            onStop = { cameraHandler.post { appViewer = null; updateStreaming() } },
            onKeyFrameRequest = { encoder?.requestKeyFrame() },
        ).also { it.start() }

        rawServer = StreamServer(
            RAW_PORT,
            onConnected = { addr -> cameraHandler.post { rawViewer = addr; updateStreaming(newViewer = true) } },
            onDisconnected = { cameraHandler.post { rawViewer = null; updateStreaming() } },
        ).also { it.start() }

        registerNsd()
        showWaiting()
        startUpdateChecks()
    }

    // ---- Auto-oppdatering ----

    private val updateHandler = Handler(android.os.Looper.getMainLooper())

    /** Sjekker nå og deretter hver 6. time, men installerer aldri mens kameraet er i bruk. */
    private fun startUpdateChecks() {
        val updater = Updater(this) { msg -> ui(msg) }
        if (!updater.enabled) return
        val check = object : Runnable {
            override fun run() {
                if (!store.load().autoUpdate) { // kan slås av i innstillingene
                    updateHandler.postDelayed(this, 6 * 60 * 60 * 1000L)
                    return
                }
                Thread({
                    val update = updater.check()
                    if (update != null) {
                        cameraHandler.post {
                            if (encoder == null) Thread({ updater.install(update) }, "mobilkamera-update").start()
                        }
                    }
                }, "mobilkamera-update-check").start()
                updateHandler.postDelayed(this, 6 * 60 * 60 * 1000L)
            }
        }
        updateHandler.postDelayed(check, 5_000)
    }

    private fun helloJson(): String {
        val name = deviceName().replace("\"", "'")
        return """{"proto":1,"name":"$name","codecs":["h264"],""" +
            """"width":${videoSize.width},"height":${videoSize.height},"fps":${settings.fps},"bitrate":${settings.bitrate}}"""
    }

    private fun deviceName(): String =
        "${Build.MANUFACTURER.replaceFirstChar { it.uppercase() }} ${Build.MODEL}".trim()

    /** Holder forhåndsvisningen i riktig format (16:9) midt på skjermen. */
    private fun fitPreview() {
        val root = findViewById<View>(android.R.id.content)
        root.post {
            val w = root.width
            val h = root.height
            if (w == 0 || h == 0) return@post
            val aspect = videoSize.width.toFloat() / videoSize.height
            val (pw, ph) = if (w / h.toFloat() > aspect) Pair((h * aspect).toInt(), h) else Pair(w, (w / aspect).toInt())
            preview.layoutParams = FrameLayout.LayoutParams(pw, ph, android.view.Gravity.CENTER)
        }
    }

    // ---- Kjøres på kameratråden ----

    private fun updateStreaming(newViewer: Boolean = false) {
        val wanted = rawViewer != null || appViewer != null
        val running = encoder != null
        when {
            wanted && !running -> startStreaming()
            !wanted && running -> stopStreaming()
            wanted && running && newViewer -> {
                // Ny mottaker midt i strømmen: send SPS/PPS og be om nøkkelbilde.
                lastConfig?.let { cfg ->
                    controlServer?.sendVideo(cfg, isConfig = true, isKey = false, ptsUs = 0)
                    rawServer?.send(cfg)
                }
                encoder?.requestKeyFrame()
            }
        }
        if (wanted) showStreaming()
    }

    private fun startStreaming() {
        val cam = camera ?: return
        try {
            val enc = VideoEncoder(
                videoSize.width, videoSize.height, settings.fps, settings.bitrate, encoderHandler,
                onData = { data, isConfig, isKey, pts ->
                    if (isConfig) lastConfig = data
                    controlServer?.sendVideo(data, isConfig, isKey, pts)
                    rawServer?.send(data)
                },
                onError = { e -> ui("Koderfeil: ${e.message}") },
            )
            encoder = enc
            val targets = buildList {
                add(enc.inputSurface)
                if (preview.holder.surface?.isValid == true) add(preview.holder.surface)
            }
            cam.start(targets, settings.fps) { msg -> ui(msg) }
            acquireWifiLock()
            runOnUiThread {
                preview.visibility = View.VISIBLE
                dimScreen(settings.dimScreen)
            }
        } catch (e: Exception) {
            ui("Klarte ikke å starte: ${e.message}")
            stopStreaming()
        }
    }

    private fun stopStreaming() {
        camera?.stop()
        encoder?.release()
        encoder = null
        lastConfig = null
        releaseWifiLock()
        runOnUiThread {
            dimScreen(false)
            showWaiting()
        }
    }

    /** Demper skjermen mens den sender (sparer batteri og varme). */
    private fun dimScreen(on: Boolean) {
        window.attributes = window.attributes.apply {
            screenBrightness = if (on) 0.01f else WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
        }
    }

    /** Når du kommer tilbake fra innstillingene: bruk endringene med en gang. */
    override fun onResume() {
        super.onResume()
        if (!::store.isInitialized) return
        val new = store.load()
        val old = settings
        if (new == old) return
        settings = new
        if (new.needsRestart(old)) {
            videoSize = new.size
            preview.holder.setFixedSize(videoSize.width, videoSize.height)
            fitPreview()
        }
        cameraHandler.post {
            when {
                new.needsRestart(old) -> {
                    camera?.cameraId = new.cameraId
                    if (encoder != null) {
                        // Kort hakk: start kamera og koder på nytt med nye innstillinger.
                        camera?.stop()
                        encoder?.release()
                        encoder = null
                        lastConfig = null
                        cameraHandler.postDelayed({ updateStreaming() }, 300)
                    }
                }
                new.bitrate != old.bitrate -> encoder?.setBitrate(new.bitrate)
            }
            if (rawViewer != null || appViewer != null) {
                runOnUiThread { dimScreen(new.dimScreen) }
                showStreaming()
            } else {
                runOnUiThread { showWaiting() }
            }
        }
    }

    private fun showStreaming() {
        val who = listOfNotNull(appViewer?.let { "PC-appen ($it)" }, rawViewer?.let { "ffplay ($it)" })
        ui(
            "● Sender til ${who.joinToString(" og ")}\n" +
                "${videoSize.width}×${videoSize.height} · ${settings.fps} fps · ${settings.bitrateMbps} Mbit/s · H.264"
        )
    }

    // ---- Hjelpere ----

    private fun showWaiting() {
        val ip = wifiIp()
        statusView.text = if (ip == null) {
            "Ikke koblet til Wi-Fi.\nKoble mobilen til samme nett som PC-en."
        } else {
            "Klar · ${deviceName()} · $ip\n\n" +
                "Windows: start Mobilkamera på PC-en og velg «Mobilkamera» som kamera i Discord.\n\n" +
                "Test med ffplay:\nffplay -fflags nobuffer -flags low_delay -framedrop -f h264 tcp://$ip:$RAW_PORT\n\n" +
                "Kameraet er av til noen ser på."
        }
    }

    private fun ui(text: String) = runOnUiThread { statusView.text = text }

    private fun wifiIp(): String? {
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        val props = cm.getLinkProperties(cm.activeNetwork) ?: return null
        return props.linkAddresses
            .map { it.address }
            .firstOrNull { it is Inet4Address && !it.isLoopbackAddress }
            ?.hostAddress
    }

    /** Annonserer mobilen på nettet, så PC-en finner den uten at du skriver IP. */
    private fun registerNsd() {
        val manager = getSystemService(Context.NSD_SERVICE) as NsdManager
        val info = NsdServiceInfo().apply {
            serviceName = "Mobilkamera ${Build.MODEL}"
            serviceType = SERVICE_TYPE
            port = CONTROL_PORT
            setAttribute("proto", "1")
            setAttribute("name", deviceName())
        }
        val listener = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(info: NsdServiceInfo) = Unit
            override fun onRegistrationFailed(info: NsdServiceInfo, errorCode: Int) = Unit
            override fun onServiceUnregistered(info: NsdServiceInfo) = Unit
            override fun onUnregistrationFailed(info: NsdServiceInfo, errorCode: Int) = Unit
        }
        try {
            manager.registerService(info, NsdManager.PROTOCOL_DNS_SD, listener)
            nsdManager = manager
            nsdListener = listener
        } catch (_: Exception) {
        }
    }

    @Suppress("DEPRECATION")
    private fun acquireWifiLock() {
        if (wifiLock != null) return
        val wm = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        val mode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            WifiManager.WIFI_MODE_FULL_LOW_LATENCY
        } else {
            WifiManager.WIFI_MODE_FULL_HIGH_PERF
        }
        wifiLock = wm.createWifiLock(mode, "mobilkamera").apply {
            setReferenceCounted(false)
            acquire()
        }
    }

    private fun releaseWifiLock() {
        wifiLock?.let { if (it.isHeld) it.release() }
        wifiLock = null
    }

    override fun onDestroy() {
        updateHandler.removeCallbacksAndMessages(null)
        try { nsdListener?.let { nsdManager?.unregisterService(it) } } catch (_: Exception) {}
        controlServer?.stop()
        rawServer?.stop()
        cameraHandler.post { stopStreaming() }
        cameraThread.quitSafely()
        encoderThread.quitSafely()
        super.onDestroy()
    }
}
