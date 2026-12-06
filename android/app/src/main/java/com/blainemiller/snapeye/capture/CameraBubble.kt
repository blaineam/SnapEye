package com.blainemiller.snapeye.capture

import android.content.Context
import android.graphics.PixelFormat
import android.graphics.Outline
import android.provider.Settings
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewOutlineProvider
import android.view.WindowManager
import android.widget.FrameLayout
import androidx.camera.core.CameraSelector
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleOwner

/**
 * The camera overlay for screen video: a round, draggable window with the front camera, drawn over
 * every app. Because it is on the screen, it is in the recording, with no separate compositing step.
 * Needs the "display over other apps" permission ([canShow]).
 */
class CameraBubble(private val context: Context, private val owner: LifecycleOwner, private val withCamera: Boolean = true) {
    private val wm = context.getSystemService(WindowManager::class.java)
    private var view: FrameLayout? = null
    private var provider: ProcessCameraProvider? = null
    val isShowing get() = view != null

    /** Where the window really is on the display, in pixels; null when it is not showing. */
    fun screenBounds(): android.graphics.Rect? = view?.let {
        val xy = IntArray(2); it.getLocationOnScreen(xy)
        android.graphics.Rect(xy[0], xy[1], xy[0] + it.width, xy[1] + it.height)
    }

    fun show() {
        if (view != null || !canShow(context)) return
        val size = sizePx(context)
        val root = createView(context)
        val lp = WindowManager.LayoutParams(
            size, size, WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS, PixelFormat.TRANSLUCENT,
        ).apply { gravity = Gravity.TOP or Gravity.START; x = START_X; y = START_Y }
        var sx = 0f; var sy = 0f; var ox = 0; var oy = 0
        @Suppress("ClickableViewAccessibility")
        val drag = View.OnTouchListener { v, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> { sx = e.rawX; sy = e.rawY; ox = lp.x; oy = lp.y }
                MotionEvent.ACTION_MOVE -> { lp.x = ox + (e.rawX - sx).toInt(); lp.y = oy + (e.rawY - sy).toInt(); wm.updateViewLayout(v, lp) }
                MotionEvent.ACTION_UP -> v.performClick()
            }
            true
        }
        @Suppress("ClickableViewAccessibility") // createView's FrameLayout overrides performClick
        root.setOnTouchListener(drag)
        wm.addView(root, lp)
        view = root
        if (withCamera) {
            val preview = PreviewView(context).also { root.addView(it, FrameLayout.LayoutParams(-1, -1)) }
            val f = ProcessCameraProvider.getInstance(context)
            f.addListener({
                val p = f.get(); provider = p
                if (view == null) return@addListener
                val use = Preview.Builder().build().also { it.surfaceProvider = preview.surfaceProvider }
                p.unbindAll()
                p.bindToLifecycle(owner, CameraSelector.DEFAULT_FRONT_CAMERA, use)
            }, ContextCompat.getMainExecutor(context))
        }
    }

    fun hide() {
        provider?.unbindAll(); provider = null
        view?.let { runCatching { wm.removeView(it) } }
        view = null
    }

    companion object {
        /** The bubble's window content: a round, dark-backed frame. Also used by tests to render it for real. */
        fun createView(context: Context): FrameLayout {
            val root = object : FrameLayout(context) { override fun performClick() = super.performClick() }
            root.outlineProvider = object : ViewOutlineProvider() {
                override fun getOutline(v: View, o: Outline) = o.setOval(0, 0, v.width, v.height)
            }
            root.clipToOutline = true
            root.setBackgroundColor(BACKGROUND)
            root.contentDescription = context.getString(com.blainemiller.snapeye.R.string.bubble_label)
            return root
        }
        fun canShow(context: Context) = Settings.canDrawOverlays(context)
        /** The window colour behind the camera picture; also what shows while the camera starts. */
        const val BACKGROUND = 0xFF1B2030.toInt()
        const val START_X = 24
        const val START_Y = 240
        fun sizePx(context: Context) = (context.resources.displayMetrics.density * 140).toInt()
    }
}
