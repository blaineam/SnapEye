package com.blainemiller.snapeye.capture

import android.app.Activity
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
import android.os.Looper
import androidx.lifecycle.LifecycleService
import com.blainemiller.snapeye.Notify
import com.blainemiller.snapeye.R
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

sealed interface CaptureState {
    data object Idle : CaptureState
    /** Consent given; ready to take a screenshot or start a recording. */
    data class Ready(val message: String? = null, val lastSaved: Uri? = null, val lastIsVideo: Boolean = false) : CaptureState
    data class Recording(val sinceMs: Long, val withMic: Boolean, val withSystemAudio: Boolean = false, val notice: String? = null) : CaptureState
}

/**
 * Screen capture with MediaProjection. Android 14 rules this follows: the foreground service of type
 * mediaProjection (and microphone when recording sound) is started BEFORE the projection is created,
 * from the visible activity, right after the system consent dialog; a projection gets one virtual
 * display; and a callback is registered before it is used. Consent is per session: when the person
 * stops sharing (the system chip or the notification), the service ends.
 */
class CaptureService : LifecycleService() {
    private var bubble: CameraBubble? = null
    private val main = Handler(Looper.getMainLooper())
    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var reader: ImageReader? = null
    private var latest: Image? = null
    private var recorder: Mp4Recorder? = null
    private var pending: Library.Pending? = null
    private var w = 0; private var h = 0; private var dpi = 0

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        super.onStartCommand(intent, flags, startId)
        when (intent?.action) {
            ACTION_BEGIN -> begin(intent)
            ACTION_SHOT -> shot()
            ACTION_RECORD -> startRecording(intent.getBooleanExtra(MIC, false), intent.getBooleanExtra(BUBBLE, false), intent.getBooleanExtra(SYSTEM, false))
            ACTION_STOP_RECORDING -> stopRecording()
            ACTION_END -> stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun begin(intent: Intent) {
        val code = intent.getIntExtra(RESULT_CODE, Activity.RESULT_CANCELED)
        @Suppress("DEPRECATION") val data = intent.getParcelableExtra<Intent>(RESULT_DATA)
        if (code != Activity.RESULT_OK || data == null) { stopSelf(); return }
        startAs(ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION, getString(R.string.notif_capture_ready))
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
        startForeground(2, Notify.build(this, getString(R.string.notif_capture_title), text, ACTION_END, CaptureService::class.java), type)
    }

    private fun shot() {
        val img = latest
        if (img == null || _state.value is CaptureState.Recording) {
            _state.value = (_state.value as? CaptureState.Ready ?: CaptureState.Ready()).copy(message = getString(R.string.capture_nothing_yet))
            return
        }
        val bmp = Shots.bitmapFrom(img)
        val uri = Library(contentResolver).savePng(bmp)
        _state.value = CaptureState.Ready(getString(R.string.capture_saved_picture), uri)
    }

    private fun startRecording(wantMic: Boolean, withBubble: Boolean, wantSystem: Boolean) {
        val d = display ?: return
        if (_state.value is CaptureState.Recording) return
        // Both kinds of sound need the microphone permission; without it the video is still recorded, silently.
        val allowed = checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) == android.content.pm.PackageManager.PERMISSION_GRANTED
        val mic = wantMic && allowed
        val playback = if (wantSystem && allowed) projection?.let { PlaybackSource.create(it) } else null
        val notice = when {
            (wantMic || wantSystem) && !allowed -> getString(R.string.capture_no_sound)
            wantSystem && playback == null -> getString(if (mic) R.string.capture_no_system_mic_only else R.string.capture_no_system)
            else -> null
        }
        var type = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
        if (mic) type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        if (withBubble && CameraBubble.canShow(this)) type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
        startAs(type, getString(R.string.notif_recording))
        if (withBubble && CameraBubble.canShow(this)) { bubble = CameraBubble(this, this).also { it.show() } }
        val lib = Library(contentResolver)
        val p = lib.newVideo()
        pending = p
        val rec = Mp4Recorder(w, h, 30, 8_000_000, audioFor(if (mic) MicSource(com.blainemiller.snapeye.audio.AudioInputs.chosen(this)) { _micLevel.value = it } else null, playback), p.fd.fileDescriptor)
        d.surface = rec.start()
        recorder = rec
        _state.value = CaptureState.Recording(System.currentTimeMillis(), mic, playback != null, notice)
    }

    private fun audioFor(mic: PcmSource?, playback: PcmSource?): PcmSource? = when {
        mic != null && playback != null -> MixedSource(listOf(mic, playback))
        else -> mic ?: playback
    }

    private fun stopRecording() {
        val rec = recorder ?: return
        bubble?.hide(); bubble = null
        display?.surface = reader?.surface
        rec.stop()
        recorder = null
        val p = pending
        pending = null
        if (p != null) { p.fd.close(); Library(contentResolver).finish(p.uri) }
        startAs(ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION, getString(R.string.notif_capture_ready))
        _state.value = CaptureState.Ready(getString(R.string.capture_saved_video), p?.uri, lastIsVideo = p != null)
    }

    override fun onDestroy() {
        super.onDestroy()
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
        private const val SYSTEM = "system"
        private const val BUBBLE = "bubble"
        private val _state = MutableStateFlow<CaptureState>(CaptureState.Idle)
        val state: StateFlow<CaptureState> = _state
        private val _micLevel = MutableStateFlow(0f)
        /** The real level of the microphone while a recording takes it, for the meter. */
        val micLevel: StateFlow<Float> = _micLevel

        fun consentIntent(context: Context): Intent =
            context.getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent()

        fun begin(context: Context, resultCode: Int, data: Intent?) = context.startForegroundService(
            Intent(context, CaptureService::class.java).setAction(ACTION_BEGIN).putExtra(RESULT_CODE, resultCode).putExtra(RESULT_DATA, data))
        fun screenshot(context: Context) = context.startService(Intent(context, CaptureService::class.java).setAction(ACTION_SHOT))
        fun record(context: Context, mic: Boolean, bubble: Boolean = false, systemAudio: Boolean = false) = context.startForegroundService(
            Intent(context, CaptureService::class.java).setAction(ACTION_RECORD).putExtra(MIC, mic).putExtra(BUBBLE, bubble).putExtra(SYSTEM, systemAudio))
        fun stopRecording(context: Context) = context.startService(Intent(context, CaptureService::class.java).setAction(ACTION_STOP_RECORDING))
        fun end(context: Context) { context.stopService(Intent(context, CaptureService::class.java)) }
    }
}
