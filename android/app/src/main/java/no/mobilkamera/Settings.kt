package no.mobilkamera

import android.content.Context
import android.content.SharedPreferences
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.media.MediaCodec
import android.media.MediaCodecList
import android.media.MediaFormat
import android.util.Size

/** Lagrede innstillinger. Leses når kameraet starter, så endringer virker neste gang (eller straks, se MainActivity). */
data class StreamSettings(
    val cameraId: String,
    val width: Int,
    val height: Int,
    val fps: Int,
    val bitrateMbps: Int,
    val autoUpdate: Boolean,
    val dimScreen: Boolean,
) {
    val size: Size get() = Size(width, height)
    val bitrate: Int get() = bitrateMbps * 1_000_000

    /** Krever endringen at kamera og koder startes på nytt? (Bitrate kan endres i farten.) */
    fun needsRestart(other: StreamSettings) =
        cameraId != other.cameraId || width != other.width || height != other.height || fps != other.fps
}

enum class Profile(val key: String, val label: String, val height: Int, val fps: Int, val mbps: Int) {
    GAME("spill", "Spill (1080p · 30 fps · 8 Mbit/s)", 1080, 30, 8),
    HIGH("hoy", "Høy kvalitet (1080p · 60 fps · 16 Mbit/s)", 1080, 60, 16),
    MAX("maks", "Maks (høyeste oppløsning · 30 fps · 30 Mbit/s)", 2160, 30, 30),
    WEAK("svakt", "Svakt nett (720p · 30 fps · 3 Mbit/s)", 720, 30, 3),
    CUSTOM("egen", "Egendefinert", 0, 0, 0),
}

class SettingsStore(context: Context) {
    private val prefs: SharedPreferences = context.getSharedPreferences("innstillinger", Context.MODE_PRIVATE)
    val capabilities = Capabilities(context)

    fun load(): StreamSettings {
        val cam = prefs.getString("camera", null)?.takeIf { it in capabilities.cameraIds() }
            ?: capabilities.defaultCamera()
        val sizes = capabilities.sizes(cam)
        val w = prefs.getInt("width", 1920)
        val h = prefs.getInt("height", 1080)
        val size = sizes.firstOrNull { it.width == w && it.height == h }
            ?: sizes.firstOrNull { it.height == 1080 } ?: sizes.firstOrNull() ?: Size(1280, 720)
        val fpsList = capabilities.fps(cam, size)
        val fps = prefs.getInt("fps", 30).takeIf { it in fpsList } ?: fpsList.lastOrNull { it <= 30 } ?: 30
        return StreamSettings(
            cameraId = cam,
            width = size.width,
            height = size.height,
            fps = fps,
            bitrateMbps = prefs.getInt("bitrate", 8).coerceIn(1, 50),
            autoUpdate = prefs.getBoolean("autoUpdate", true),
            dimScreen = prefs.getBoolean("dimScreen", false),
        )
    }

    var profile: Profile
        get() = Profile.entries.firstOrNull { it.key == prefs.getString("profile", Profile.GAME.key) } ?: Profile.GAME
        set(value) = prefs.edit().putString("profile", value.key).apply()

    fun save(s: StreamSettings) {
        prefs.edit()
            .putString("camera", s.cameraId)
            .putInt("width", s.width)
            .putInt("height", s.height)
            .putInt("fps", s.fps)
            .putInt("bitrate", s.bitrateMbps)
            .putBoolean("autoUpdate", s.autoUpdate)
            .putBoolean("dimScreen", s.dimScreen)
            .apply()
    }

    /** Bruker en profil, tilpasset det kameraet faktisk klarer. */
    fun applyProfile(p: Profile, current: StreamSettings): StreamSettings {
        profile = p
        if (p == Profile.CUSTOM) return current
        val sizes = capabilities.sizes(current.cameraId)
        val size = sizes.lastOrNull { it.height <= p.height } ?: sizes.firstOrNull() ?: current.size
        val fpsList = capabilities.fps(current.cameraId, size)
        val fps = fpsList.lastOrNull { it <= p.fps } ?: 30
        return current.copy(width = size.width, height = size.height, fps = fps, bitrateMbps = p.mbps).also { save(it) }
    }
}

/** Hva denne mobilen sitt kamera og maskinvarekoder klarer. */
class Capabilities(context: Context) {
    private val manager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager

    data class CameraInfo(val id: String, val label: String)

    private val standardSizes = listOf(Size(1280, 720), Size(1920, 1080), Size(2560, 1440), Size(3840, 2160))

    private val avcEncoder = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
        .firstOrNull { it.isEncoder && it.supportedTypes.any { t -> t.equals(MediaFormat.MIMETYPE_VIDEO_AVC, true) } }
        ?.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC)?.videoCapabilities

    fun cameraIds(): List<String> = manager.cameraIdList.toList()

    fun defaultCamera(): String = cameraIds().firstOrNull {
        manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_BACK
    } ?: cameraIds().first()

    fun cameras(): List<CameraInfo> {
        var back = 0
        var front = 0
        return cameraIds().map { id ->
            val c = manager.getCameraCharacteristics(id)
            val focal = c.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.firstOrNull()
            val mm = focal?.let { " · %.1f mm".format(it) } ?: ""
            val label = when (c.get(CameraCharacteristics.LENS_FACING)) {
                CameraCharacteristics.LENS_FACING_BACK -> "Bakkamera ${++back}$mm"
                CameraCharacteristics.LENS_FACING_FRONT -> "Frontkamera ${++front}$mm"
                else -> "Eksternt kamera$mm"
            }
            CameraInfo(id, label)
        }
    }

    /** 16:9-oppløsninger som både kameraet og koderen klarer, fra minst til størst. */
    fun sizes(cameraId: String): List<Size> {
        val map = manager.getCameraCharacteristics(cameraId).get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
            ?: return emptyList()
        val camSizes = (map.getOutputSizes(MediaCodec::class.java) ?: emptyArray()).toSet()
        return standardSizes.filter { it in camSizes && (avcEncoder?.isSizeSupported(it.width, it.height) ?: true) }
    }

    /** Bildefrekvenser (24/30/60) kameraet kan låse seg til ved denne oppløsningen. */
    fun fps(cameraId: String, size: Size): List<Int> {
        val ranges = manager.getCameraCharacteristics(cameraId)
            .get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES) ?: return listOf(30)
        return listOf(24, 30, 60).filter { f ->
            ranges.any { it.upper == f } &&
                (avcEncoder?.areSizeAndRateSupported(size.width, size.height, f.toDouble()) ?: true)
        }.ifEmpty { listOf(30) }
    }
}
