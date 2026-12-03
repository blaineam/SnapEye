package com.blainemiller.snapeye.capture

import android.app.Activity
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.Image
import android.media.ImageReader
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import com.blainemiller.snapeye.Notify
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

sealed interface CaptureState {
    data object Idle : CaptureState
    /** Consent given; ready to take a screenshot or start a recording. */
    data class Ready(val message: String? = null, val lastSaved: Uri? = null) : CaptureState
    data class Recording(val sinceMs: Long, val withMic: Boolean) : CaptureState
}

/**
 * Screen capture with MediaProjection. Android 14 rules this follows: the foreground service of type
 * mediaProjection (and microphone when recording sound) is started BEFORE the projection is created,
 * from the visible activity, right after the system consent dialog; a projection gets one virtual
 * display; and a callback is registered before it is used. Consent is per session: when the person
 * stops sharing (the system chip or the notification), the service ends.
 */
class CaptureService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var reader: ImageReader? = null
    private var latest: Image? = null
    private var recorder: Mp4Recorder? = null
    private var pending: Library.Pending? = null
    private var w = 0; private var h = 0; private var dpi = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_BEGIN -> begin(intent)
            ACTION_SHOT -> shot()
            ACTION_RECORD -> startRecording(intent.getBooleanExtra(MIC, false))
            ACTION_STOP_RECORDING -> stopRecording()
            ACTION_END -> stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun begin(intent: Intent) {
        val code = intent.getIntExtra(RESULT_CODE, Activity.RESULT_CANCELED)
        @Suppress("DEPRECATION") val data = intent.getParcelableExtra<Intent>(RESULT_DATA)
        if (code != Activity.RESULT_OK || data == null) { stopSelf(); return }
        startAs(ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION, "Ready to capture the screen")
        val mpm = getSystemService(MediaProjectionManager::class.java)
        val p = mpm.getMediaProjection(code, data) ?: run { stopSelf(); return }
        p.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() { main.post { stopSelf() } }
        }, main)
        projection = p
        val m = resources.displayMetrics
        w = m.widthPixels and 1.inv(); h = m.heightPixels and 1.inv(); dpi = m.densityDpi
        val r = ImageReader.newInstance(w, h, PixelFormat.RGBA_8888, 3)
        r.setOnImageAvailableListener({ rd -> rd.acquireLatestImage()?.let { latest?.close(); latest = it } }, main)
        reader = r
        display = p.createVirtualDisplay("snapeye", w, h, dpi, DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, r.surface, null, null)
        _state.value = CaptureState.Ready()
    }

    private fun startAs(type: Int, text: String) {
        startForeground(2, Notify.build(this, "SnapEye is capturing", text, ACTION_END, CaptureService::class.java), type)
    }

    private fun shot() {
        val img = latest
        if (img == null || _state.value is CaptureState.Recording) {
            _state.value = CaptureState.Ready("Nothing to capture yet. Try again in a moment.", (_state.value as? CaptureState.Ready)?.lastSaved)
            return
        }
        val plane = img.planes[0]
        val stride = plane.rowStride / plane.pixelStride
        val padded = Bitmap.createBitmap(stride, img.height, Bitmap.Config.ARGB_8888)
        padded.copyPixelsFromBuffer(plane.buffer)
        val bmp = Bitmap.createBitmap(padded, 0, 0, img.width, img.height)
        val uri = Library(contentResolver).savePng(bmp)
        _state.value = CaptureState.Ready("Saved to Pictures/SnapEye", uri)
    }

    private fun startRecording(mic: Boolean) {
        val d = display ?: return
        if (_state.value is CaptureState.Recording) return
        var type = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
        if (mic) type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        startAs(type, "Recording the screen")
        val lib = Library(contentResolver)
        val p = lib.newVideo()
        pending = p
        val rec = Mp4Recorder(w, h, 30, 8_000_000, if (mic) MicSource() else null, p.fd.fileDescriptor)
        d.surface = rec.start()
        recorder = rec
        _state.value = CaptureState.Recording(System.currentTimeMillis(), mic)
    }

    private fun stopRecording() {
        val rec = recorder ?: return
        display?.surface = reader?.surface
        rec.stop()
        recorder = null
        val p = pending
        pending = null
        if (p != null) { p.fd.close(); Library(contentResolver).finish(p.uri) }
        startAs(ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION, "Ready to capture the screen")
        _state.value = CaptureState.Ready("Saved to Movies/SnapEye", p?.uri)
    }

    override fun onDestroy() {
        runCatching { stopRecording() }
        display?.release(); display = null
        latest?.close(); latest = null
        reader?.close(); reader = null
        projection?.stop(); projection = null
        _state.value = CaptureState.Idle
    }

    companion object {
        private const val ACTION_BEGIN = "com.blainemiller.snapeye.CAPTURE_BEGIN"
        private const val ACTION_SHOT = "com.blainemiller.snapeye.CAPTURE_SHOT"
        private const val ACTION_RECORD = "com.blainemiller.snapeye.CAPTURE_RECORD"
        private const val ACTION_STOP_RECORDING = "com.blainemiller.snapeye.CAPTURE_STOP_RECORDING"
        const val ACTION_END = "com.blainemiller.snapeye.CAPTURE_END"
        private const val RESULT_CODE = "code"
        private const val RESULT_DATA = "data"
        private const val MIC = "mic"
        private val _state = MutableStateFlow<CaptureState>(CaptureState.Idle)
        val state: StateFlow<CaptureState> = _state

        fun consentIntent(context: Context): Intent =
            context.getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent()

        fun begin(context: Context, resultCode: Int, data: Intent?) = context.startForegroundService(
            Intent(context, CaptureService::class.java).setAction(ACTION_BEGIN).putExtra(RESULT_CODE, resultCode).putExtra(RESULT_DATA, data))
        fun screenshot(context: Context) = context.startService(Intent(context, CaptureService::class.java).setAction(ACTION_SHOT))
        fun record(context: Context, mic: Boolean) = context.startForegroundService(
            Intent(context, CaptureService::class.java).setAction(ACTION_RECORD).putExtra(MIC, mic))
        fun stopRecording(context: Context) = context.startService(Intent(context, CaptureService::class.java).setAction(ACTION_STOP_RECORDING))
        fun end(context: Context) { context.stopService(Intent(context, CaptureService::class.java)) }
    }
}
