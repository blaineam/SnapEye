package com.blainemiller.snapeye

import android.os.ParcelFileDescriptor
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.capture.CameraBubble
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
}
