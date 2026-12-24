@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

package com.blainemiller.snapeye.ui

import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.test.core.app.ApplicationProvider
import com.blainemiller.snapeye.capture.CaptureRequests
import com.blainemiller.snapeye.capture.RecordTileService
import com.blainemiller.snapeye.remote.MemoryPairingStore
import com.blainemiller.snapeye.remote.RemoteModel
import com.blainemiller.snapeye.remote.RemoteUi
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class WideAndTileTest {
    @get:Rule val compose = createComposeRule()

    private fun sample(): RemoteModel {
        val model = RemoteModel(MemoryPairingStore(), pollMs = 100_000, meterMs = 100_000)
        model.startSample()
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.waitUntil(10_000) { (model.ui.value as? RemoteUi.Connected)?.state != null }
        compose.waitForIdle()
        return model
    }

    private fun left(tag: String) = compose.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot.left

    @Test @Config(qualifiers = "w900dp-h1200dp")
    fun `a tablet puts the mixer beside the scenes`() {
        sample()
        assertTrue(left("column-sound") > left("column-switching"))
        compose.onNodeWithTag("mixer").assertExists()
    }

    @Test @Config(qualifiers = "w411dp-h2400dp")
    fun `a phone keeps one column`() {
        sample()
        compose.onNodeWithTag("column-sound").assertDoesNotExist()
        compose.onNodeWithTag("mixer").assertExists()
    }

    @Test fun `the tile opens Capture and asks to record`() {
        assertFalse(RecordTileService.stopOrAsk(ApplicationProvider.getApplicationContext()))
        assertTrue(CaptureRequests.record.value)
        Onboarding.markSeen(androidx.test.core.app.ApplicationProvider.getApplicationContext())
        compose.setContent { SnapEyeApp(RemoteModel(MemoryPairingStore())) }
        compose.waitForIdle()
        compose.onNodeWithText("Capture the screen").assertExists()
        assertFalse(CaptureRequests.record.value)
    }
}
