package no.mobilkamera

import android.annotation.SuppressLint
import android.content.Context
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.MediaCodec
import android.os.Handler
import android.util.Range
import android.util.Size
import android.view.Surface

/**
 * Åpner bakkameraet og sender bildene rett til koderens Surface
 * (og eventuelt til forhåndsvisningen).
 */
class CameraSource(context: Context, private val handler: Handler) {
    private val manager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
    private var device: CameraDevice? = null
    private var session: CameraCaptureSession? = null

    /** Settes fra innstillingene før start. */
    var cameraId: String = pickBackCamera()

    private fun pickBackCamera(): String {
        val ids = manager.cameraIdList
        return ids.firstOrNull {
            manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) ==
                CameraCharacteristics.LENS_FACING_BACK
        } ?: ids.first()
    }

    /** Velger 1920x1080 hvis kameraet støtter det, ellers nærmeste 16:9 under. */
    fun pickSize(maxWidth: Int = 1920): Size {
        val map = manager.getCameraCharacteristics(cameraId)
            .get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)!!
        val sizes = map.getOutputSizes(MediaCodec::class.java)
            ?: map.getOutputSizes(android.graphics.SurfaceTexture::class.java)
        sizes.firstOrNull { it.width == 1920 && it.height == 1080 && maxWidth >= 1920 }?.let { return it }
        val fits = sizes.filter { it.width <= maxWidth }
        return fits.filter { it.width * 9 == it.height * 16 }.maxByOrNull { it.width * it.height }
            ?: fits.maxByOrNull { it.width * it.height }
            ?: sizes.first()
    }

    private fun pickFpsRange(fps: Int): Range<Int>? {
        val ranges = manager.getCameraCharacteristics(cameraId)
            .get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES) ?: return null
        return ranges.firstOrNull { it.lower == fps && it.upper == fps }
            ?: ranges.filter { it.upper == fps }.maxByOrNull { it.lower }
    }

    @SuppressLint("MissingPermission") // sjekkes i MainActivity før start
    fun start(targets: List<Surface>, fps: Int, onError: (String) -> Unit) {
        manager.openCamera(cameraId, object : CameraDevice.StateCallback() {
            override fun onOpened(camera: CameraDevice) {
                device = camera
                createSession(camera, targets, fps, onError)
            }

            override fun onDisconnected(camera: CameraDevice) {
                camera.close()
                device = null
                onError("Kameraet ble koblet fra (brukt av en annen app?)")
            }

            override fun onError(camera: CameraDevice, error: Int) {
                camera.close()
                device = null
                onError("Kamerafeil $error")
            }
        }, handler)
    }

    @Suppress("DEPRECATION") // createCaptureSession(List) virker fra API 21 og er enklest her
    private fun createSession(camera: CameraDevice, targets: List<Surface>, fps: Int, onError: (String) -> Unit) {
        camera.createCaptureSession(targets, object : CameraCaptureSession.StateCallback() {
            override fun onConfigured(s: CameraCaptureSession) {
                session = s
                val request = camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                    targets.forEach { addTarget(it) }
                    pickFpsRange(fps)?.let { set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, it) }
                    set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO)
                    set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO)
                    // Stabilisering av: gir forsinkelse og beskjæring, og mobilen står stille.
                    set(CaptureRequest.CONTROL_VIDEO_STABILIZATION_MODE, CaptureRequest.CONTROL_VIDEO_STABILIZATION_MODE_OFF)
                }.build()
                try {
                    s.setRepeatingRequest(request, null, handler)
                } catch (e: Exception) {
                    onError("Kunne ikke starte kameraet: ${e.message}")
                }
            }

            override fun onConfigureFailed(s: CameraCaptureSession) {
                onError("Kameraet godtok ikke oppsettet")
            }
        }, handler)
    }

    fun stop() {
        try { session?.close() } catch (_: Exception) {}
        try { device?.close() } catch (_: Exception) {}
        session = null
        device = null
    }
}
