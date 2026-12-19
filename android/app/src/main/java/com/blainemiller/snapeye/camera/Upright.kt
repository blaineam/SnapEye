package com.blainemiller.snapeye.camera

import android.content.Context
import android.hardware.display.DisplayManager
import android.view.Display
import android.view.OrientationEventListener
import org.webrtc.CapturerObserver
import org.webrtc.VideoFrame

/**
 * Which way up the phone really is, in quarter turns, from its sensor. The display's rotation is not the
 * same thing: with auto-rotate off, or a screen the app keeps in portrait, it stays at 0 while the phone is
 * held sideways, and the camera's picture would be sent turned.
 */
class PhysicalTurn {
    private var bucket = -1

    /** Feed it OrientationEventListener's degrees (0 is upright, growing clockwise); UNKNOWN (-1) is ignored. */
    fun update(degrees: Int) {
        if (degrees == OrientationEventListener.ORIENTATION_UNKNOWN) return
        val d = ((degrees % 360) + 360) % 360
        val next = ((d + 45) % 360) / 90 * 90
        // Stay put until the phone is clearly past the corner, so a held phone does not flicker.
        if (bucket < 0 || angle(d, bucket) > HOLD) bucket = next
    }

    /** The turn as Android's Surface.ROTATION_* degrees (the sensor's 270 is the display's 90), or null before it is known. */
    val surfaceDegrees: Int? get() = if (bucket < 0) null else (360 - bucket) % 360

    private fun angle(a: Int, b: Int): Int { val x = Math.abs(a - b) % 360; return if (x > 180) 360 - x else x }

    companion object { const val HOLD = 55 }
}

/**
 * The turn to tell the computer. The camera library works it out from the display's rotation; this swaps in the
 * phone's real one: a back camera's turn falls as the phone turns, a front camera's rises.
 */
fun uprightRotation(given: Int, displayDegrees: Int, physicalDegrees: Int?, front: Boolean): Int {
    if (physicalDegrees == null) return given
    val shift = (if (front) 1 else -1) * (physicalDegrees - displayDegrees)
    return ((given + shift) % 360 + 360) % 360
}

/** Sits between the camera and WebRTC and hands on every frame with the turn that stands it upright. */
class UprightObserver(private val inner: CapturerObserver, private val context: Context) : CapturerObserver {
    private val turn = PhysicalTurn()
    @Volatile var front = false
    private val listener = object : OrientationEventListener(context.applicationContext) {
        override fun onOrientationChanged(orientation: Int) = turn.update(orientation)
    }.also { if (it.canDetectOrientation()) it.enable() }

    private fun display(): Int =
        context.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY)?.rotation?.times(90) ?: 0

    override fun onCapturerStarted(success: Boolean) = inner.onCapturerStarted(success)
    override fun onCapturerStopped() = inner.onCapturerStopped()

    override fun onFrameCaptured(frame: VideoFrame) {
        val r = uprightRotation(frame.rotation, display(), physicalOverride?.invoke() ?: turn.surfaceDegrees, front)
        if (r == frame.rotation) { inner.onFrameCaptured(frame); return }
        frame.buffer.retain()
        val turned = VideoFrame(frame.buffer, r, frame.timestampNs)
        inner.onFrameCaptured(turned)
        turned.release()
    }

    fun stop() = listener.disable()

    companion object {
        /** Tests only: the phone's turn in Surface degrees, in place of the sensor's (an emulator's sensor never turns when its screen does). */
        @Volatile var physicalOverride: (() -> Int?)? = null
    }
}
