package com.blainemiller.snapeye.camera

import android.app.NotificationManager
import android.app.Service
import androidx.annotation.StringRes
import com.blainemiller.snapeye.R
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.os.PowerManager
import com.blainemiller.snapeye.Notify
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * Keeps the phone camera streaming with the screen off. It runs as a foreground service of type
 * camera and microphone (Android 14 requires the types and their permissions), started while the
 * app is on screen, and holds a partial wake lock so the network stays up while the screen sleeps.
 */
class PhoneCameraService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var wake: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == STOP) { stopSelf(); return START_NOT_STICKY }
        val tryHere = intent?.getBooleanExtra(TRY, false) == true
        startForeground(1, notice(if (tryHere) R.string.camera_sample_note else R.string.notif_camera_waiting),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        if (_link.value == null) {
            wake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "snapeye:phone-camera").apply { acquire(6 * 60 * 60 * 1000L) }
            val l = PhoneLink(this, scope, capturerFor = capturerOverride ?: { front -> PhoneLink.defaultCapturer(this, front) })
            l.start(frontFacing = intent?.getBooleanExtra(FRONT, false) == true, previewOnly = tryHere)
            _link.value = l
            // The notification says what is really happening: a preview that goes nowhere, a camera waiting for a
            // computer, or a picture going to one.
            scope.launch {
                combine(l.phase, l.previewOnly) { phase, preview -> noticeText(phase, preview) }.distinctUntilChanged().collect { text ->
                    getSystemService(NotificationManager::class.java).notify(1, notice(text))
                }
            }
        }
        return START_NOT_STICKY
    }

    private fun notice(@StringRes text: Int) =
        Notify.build(this, getString(R.string.notif_camera_title), getString(text), STOP, PhoneCameraService::class.java)

    override fun onDestroy() {
        _link.value?.close()
        _link.value = null
        wake?.let { if (it.isHeld) it.release() }
        scope.cancel()
    }

    companion object {
        const val STOP = "com.blainemiller.snapeye.STOP_CAMERA"
        private const val FRONT = "front"
        private const val TRY = "try"

        /** The notification's line for a state of the camera. */
        @StringRes
        fun noticeText(phase: LinkPhase, previewOnly: Boolean): Int = when {
            previewOnly -> R.string.camera_sample_note
            phase == LinkPhase.Streaming || phase == LinkPhase.Lost -> R.string.notif_camera_text
            else -> R.string.notif_camera_waiting
        }
        private val _link = MutableStateFlow<PhoneLink?>(null)
        /** The running session, for the screen to show a preview and the code. */
        val link: StateFlow<PhoneLink?> = _link

        /** A picture source to use instead of the camera. Only instrumented tests set it (for store pictures that
         *  show a staged angle); the app itself never does. */
        @Volatile var capturerOverride: ((front: Boolean) -> org.webrtc.VideoCapturer?)? = null

        /** Starts the camera; [tryHere] keeps the picture on the phone ("Try it on this phone"). */
        fun start(context: Context, front: Boolean = false, tryHere: Boolean = false) =
            context.startForegroundService(Intent(context, PhoneCameraService::class.java).putExtra(FRONT, front).putExtra(TRY, tryHere))

        fun stop(context: Context) { context.stopService(Intent(context, PhoneCameraService::class.java)) }
    }
}
