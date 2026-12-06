package com.blainemiller.snapeye.camera

import android.app.Service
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
        val n = Notify.build(this, getString(R.string.notif_camera_title), getString(R.string.notif_camera_text), STOP, PhoneCameraService::class.java)
        startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        if (_link.value == null) {
            wake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "snapeye:phone-camera").apply { acquire(6 * 60 * 60 * 1000L) }
            val l = PhoneLink(this, scope, capturerFor = capturerOverride ?: { front -> PhoneLink.defaultCapturer(this, front) })
            l.start(frontFacing = intent?.getBooleanExtra(FRONT, false) == true)
            _link.value = l
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        _link.value?.close()
        _link.value = null
        wake?.let { if (it.isHeld) it.release() }
        scope.cancel()
    }

    companion object {
        const val STOP = "com.blainemiller.snapeye.STOP_CAMERA"
        private const val FRONT = "front"
        private val _link = MutableStateFlow<PhoneLink?>(null)
        /** The running session, for the screen to show a preview and the code. */
        val link: StateFlow<PhoneLink?> = _link

        /** A picture source to use instead of the camera. Only instrumented tests set it (for store pictures that
         *  show a staged angle); the app itself never does. */
        @Volatile var capturerOverride: ((front: Boolean) -> org.webrtc.VideoCapturer?)? = null

        fun start(context: Context, front: Boolean) =
            context.startForegroundService(Intent(context, PhoneCameraService::class.java).putExtra(FRONT, front))

        fun stop(context: Context) { context.stopService(Intent(context, PhoneCameraService::class.java)) }
    }
}
