package com.blainemiller.snapeye

import android.os.ParcelFileDescriptor
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.capture.CameraBubble
import android.graphics.Color
import androidx.test.core.app.ActivityScenario
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The round camera window over the screen: shown only with the "display over other apps" permission. */
class CameraBubbleTest {
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val context = inst.targetContext

    private fun shell(cmd: String) {
        val fd = inst.uiAutomation.executeShellCommand(cmd)
        ParcelFileDescriptor.AutoCloseInputStream(fd).use { it.readBytes() }
    }

    private val owner = object : LifecycleOwner {
        val reg = LifecycleRegistry.createUnsafe(this).also { it.currentState = Lifecycle.State.STARTED }
        override val lifecycle: Lifecycle get() = reg
    }

    @Test fun withoutPermissionNothingIsShown() {
        shell("appops set ${context.packageName} SYSTEM_ALERT_WINDOW deny")
        val b = CameraBubble(context, owner, withCamera = false)
        inst.runOnMainSync { b.show() }
        assertFalse(b.isShowing)
    }

    @Test fun withPermissionItShowsAndHides() {
        shell("appops set ${context.packageName} SYSTEM_ALERT_WINDOW allow")
        assertTrue(CameraBubble.canShow(context))
        val b = CameraBubble(context, owner, withCamera = false)
        inst.runOnMainSync { b.show() }
        assertTrue(b.isShowing)
        inst.runOnMainSync { b.hide() }
        assertFalse(b.isShowing)
        shell("appops set ${context.packageName} SYSTEM_ALERT_WINDOW default")
    }

    /**
     * The picture itself: the bubble's own view is rendered by the real GPU pipeline inside an app window and read back
     * with PixelCopy: its colour in the middle, and not at the corner of its square, because it is round. (Reading the
     * overlay window back through a display screenshot is not reliable across emulator images, so the overlay is
     * tested separately for being attached at the right place and size.)
     */
    @Test fun theBubbleIsRound() {
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            val size = CameraBubble.sizePx(context)
            val left = 40; val top = 60
            var activity: MainActivity? = null
            scenario.onActivity { a ->
                activity = a
                a.addContentView(CameraBubble.createView(a), android.widget.FrameLayout.LayoutParams(size, size).apply { leftMargin = left; topMargin = top })
            }
            Thread.sleep(800)
            val bmp = android.graphics.Bitmap.createBitmap(size, size, android.graphics.Bitmap.Config.ARGB_8888)
            var result = -1
            var tries = 0
            while (tries++ < 10) {
                val latch = java.util.concurrent.CountDownLatch(1)
                val wait = android.os.HandlerThread("pixelcopy").also { it.start() }
                val loc = IntArray(2)
                inst.runOnMainSync { activity!!.window.decorView.getLocationInWindow(loc) }
                android.view.PixelCopy.request(activity!!.window, android.graphics.Rect(left, top, left + size, top + size), bmp,
                    { r -> result = r; latch.countDown() }, android.os.Handler(wait.looper))
                latch.await(5, java.util.concurrent.TimeUnit.SECONDS)
                wait.quit()
                if (result == android.view.PixelCopy.SUCCESS && near(bmp.getPixel(size / 2, size / 2), CameraBubble.BACKGROUND)) break
                Thread.sleep(300)
            }
            val radius = size / 2; val inner = (radius * 0.6).toInt()
            val inside = listOf(0 to 0, inner to 0, -inner to 0, 0 to inner, 0 to -inner).map { (dx, dy) -> Triple(dx, dy, bmp.getPixel(radius + dx, radius + dy)) }
            val corner = bmp.getPixel(2, 2)
            val report = "copy=$result size=$size inside=" + inside.joinToString { "(${it.first},${it.second})=${Integer.toHexString(it.third)}" } + " corner=${Integer.toHexString(corner)}"
            assertTrue("PixelCopy worked: $report", result == android.view.PixelCopy.SUCCESS)
            inside.forEach { assertTrue("inside the circle is the bubble colour: $report", near(it.third, CameraBubble.BACKGROUND)) }
            assertFalse("corner of the square is outside the circle: $report", near(corner, CameraBubble.BACKGROUND))
        } finally {
            scenario.close()
        }
    }

    /** The overlay window: really attached by the window manager, at the expected size and position. */
    @Test fun theOverlayWindowIsPlacedOnTheDisplay() {
        shell("appops set ${context.packageName} SYSTEM_ALERT_WINDOW allow")
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        val b = CameraBubble(context, owner, withCamera = false)
        inst.runOnMainSync { b.show() }
        try {
            var r: android.graphics.Rect? = null
            var tries = 0
            while (tries++ < 20 && (r == null || r.width() == 0)) { Thread.sleep(250); inst.runOnMainSync { r = b.screenBounds() } }
            val size = CameraBubble.sizePx(context)
            assertTrue("bounds $r", r != null && Math.abs(r!!.width() - size) <= 2 && Math.abs(r!!.height() - size) <= 2)
            assertTrue("left edge ${r!!.left}", r!!.left == CameraBubble.START_X)
        } finally {
            inst.runOnMainSync { b.hide() }
            scenario.close()
            shell("appops set ${context.packageName} SYSTEM_ALERT_WINDOW default")
        }
    }

    private fun near(a: Int, b: Int) = listOf(Color.red(a) - Color.red(b), Color.green(a) - Color.green(b), Color.blue(a) - Color.blue(b)).all { Math.abs(it) <= 10 }
}
