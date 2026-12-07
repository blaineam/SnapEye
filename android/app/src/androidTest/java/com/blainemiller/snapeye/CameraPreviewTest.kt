package com.blainemiller.snapeye

import android.graphics.Bitmap
import android.graphics.Color
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.camera.PhoneCameraService
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/** The phone camera's picture really appears on the screen (a red test card stands in for the lens). */
class CameraPreviewTest {
    @get:Rule val compose = createEmptyComposeRule()
    private val inst = InstrumentationRegistry.getInstrumentation()

    @After fun restore() { PhoneCameraService.capturerOverride = null }

    @Test fun theCameraPictureIsShown() {
        val card = Bitmap.createBitmap(640, 360, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.RED) }
        PhoneCameraService.capturerOverride = { StillCamera(card) }
        // A slow emulator's "not responding" dialog dims the screen and would be read as a dark preview.
        for (c in listOf("settings put global hide_error_dialogs 1", "am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS")) {
            android.os.ParcelFileDescriptor.AutoCloseInputStream(inst.uiAutomation.executeShellCommand(c)).use { it.readBytes() }
        }
        listOf(android.Manifest.permission.CAMERA, android.Manifest.permission.RECORD_AUDIO, android.Manifest.permission.POST_NOTIFICATIONS)
            .forEach { runCatching { inst.uiAutomation.grantRuntimePermission(inst.targetContext.packageName, it) } }
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("start-camera").performClick()
            compose.waitUntil(20_000) { compose.onAllNodes(hasTestTag("camera-preview")).fetchSemanticsNodes().isNotEmpty() }
            var seen = 0
            val end = System.currentTimeMillis() + 20_000
            while (System.currentTimeMillis() < end) {
                val centre = compose.onNodeWithTag("camera-preview").fetchSemanticsNode().boundsInWindow.center
                val screen = inst.uiAutomation.takeScreenshot()
                seen = screen.getPixel(centre.x.toInt(), centre.y.toInt())
                if (Color.red(seen) > 150 && Color.green(seen) < 90) break
                Thread.sleep(500)
            }
            compose.onNodeWithTag("stop-camera").performClick()
            assertTrue("the preview's middle is #" + Integer.toHexString(seen), Color.red(seen) > 150 && Color.green(seen) < 90)
        }
    }
}
