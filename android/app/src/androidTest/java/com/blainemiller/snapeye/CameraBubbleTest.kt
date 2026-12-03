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
     * The picture itself: with the permission, the bubble is really drawn on screen (a screenshot of the display
     * shows its colour in the middle, and the screen behind it at a corner of its square, because it is round).
     * The screen recording captures that same display, so what shows here shows in the video.
     */
    @Test fun theBubbleIsRoundAndReallyOnScreen() {
        shell("appops set ${context.packageName} SYSTEM_ALERT_WINDOW allow")
        shell("input keyevent KEYCODE_WAKEUP"); shell("wm dismiss-keyguard")
        // Newer Android hides overlay windows of an app that has nothing visible, so, like in real use, the app is on screen.
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        val b = CameraBubble(context, owner, withCamera = false)
        inst.runOnMainSync { b.show() }
        try {
            val size = CameraBubble.sizePx(context)
            val cx = CameraBubble.START_X + size / 2; val cy = CameraBubble.START_Y + size / 2
            var shot = inst.uiAutomation.takeScreenshot()
            var tries = 0
            while (tries++ < 20 && !near(shot.getPixel(cx, cy), CameraBubble.BACKGROUND)) { Thread.sleep(250); shot = inst.uiAutomation.takeScreenshot() }
            val centre = shot.getPixel(cx, cy)
            val corner = shot.getPixel(CameraBubble.START_X + 3, CameraBubble.START_Y + 3)
            val onCircle = shot.getPixel(cx, CameraBubble.START_Y + size / 10)   // inside the round edge, near the top
            assertTrue("centre is the bubble colour: ${Integer.toHexString(centre)}", near(centre, CameraBubble.BACKGROUND))
            assertTrue("near the top edge, still inside the circle: ${Integer.toHexString(onCircle)}", near(onCircle, CameraBubble.BACKGROUND))
            assertFalse("corner of the square is outside the circle: ${Integer.toHexString(corner)}", near(corner, CameraBubble.BACKGROUND))
        } finally {
            inst.runOnMainSync { b.hide() }
            scenario.close()
            shell("appops set ${context.packageName} SYSTEM_ALERT_WINDOW default")
        }
    }

    private fun near(a: Int, b: Int) = listOf(Color.red(a) - Color.red(b), Color.green(a) - Color.green(b), Color.blue(a) - Color.blue(b)).all { Math.abs(it) <= 10 }
}
