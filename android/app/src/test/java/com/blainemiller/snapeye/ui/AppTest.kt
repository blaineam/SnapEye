package com.blainemiller.snapeye.ui

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.blainemiller.snapeye.remote.MemoryPairingStore
import com.blainemiller.snapeye.remote.RemoteModel
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The tabs, the rationale screens that come before each system permission, and the privacy text. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AppTest {
    @get:Rule val compose = createComposeRule()

    private fun show() = compose.setContent { SnapEyeApp(RemoteModel(MemoryPairingStore())) }

    @Test fun `every tab opens`() {
        show()
        compose.onNodeWithTag("start-camera").assertIsDisplayed()
        compose.onNodeWithTag("tab-remote").performClick()
        compose.onNodeWithTag("scan").assertIsDisplayed()
        compose.onNodeWithTag("tab-capture").performClick()
        compose.onNodeWithTag("allow-capture").assertIsDisplayed()
        compose.onNodeWithTag("tab-about").performClick()
        compose.onNodeWithText("Privacy").assertIsDisplayed()
    }

    @Test fun `the camera explains before Android asks`() {
        show()
        compose.onNodeWithTag("start-camera").performClick()
        compose.onNodeWithText("Camera and microphone").assertIsDisplayed()
        compose.onNodeWithText("Nothing is uploaded", substring = true).assertIsDisplayed()
        compose.onNodeWithText("Not now").performClick()
        compose.onNodeWithTag("start-camera").assertIsDisplayed()
    }

    @Test fun `screen capture explains the consent dialog first`() {
        show()
        compose.onNodeWithTag("tab-capture").performClick()
        compose.onNodeWithTag("allow-capture").performClick()
        compose.onNodeWithText("Capture the screen").assertIsDisplayed()
        compose.onNodeWithText("go nowhere else", substring = true).assertIsDisplayed()
    }

    @Test fun `the privacy text says nothing is uploaded and promises nothing it cannot keep`() {
        assertTrue(PRIVACY.startsWith("SnapEye does not upload anything."))
        assertFalse(Regex("analytics (are|is) (on|used)|we collect|third part", RegexOption.IGNORE_CASE).containsMatchIn(PRIVACY))
    }
}
