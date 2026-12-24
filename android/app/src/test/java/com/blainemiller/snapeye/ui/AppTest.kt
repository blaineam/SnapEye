@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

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
@Config(sdk = [35])
class AppTest {
    @get:Rule val compose = createComposeRule()

    private val context get() = androidx.test.core.app.ApplicationProvider.getApplicationContext<android.content.Context>()

    /** A person who has already been welcomed; the welcome has its own test. */
    private fun show(welcomed: Boolean = true) {
        if (welcomed) Onboarding.markSeen(context)
        compose.setContent { SnapEyeApp(RemoteModel(MemoryPairingStore())) }
    }

    @Test fun `the first run explains the app once, and About keeps the words`() {
        show(welcomed = false)
        compose.onNodeWithTag("welcome-text").assertIsDisplayed()
        compose.onNodeWithTag("welcome-ok").performClick()
        compose.onNodeWithTag("start-camera").assertIsDisplayed()
        assertTrue(Onboarding.seen(context))
        compose.onNodeWithTag("tab-about").performClick()
        compose.onNodeWithTag("how-it-works").assertIsDisplayed()
    }

    @Test fun `every tab opens`() {
        show()
        compose.onNodeWithTag("start-camera").assertIsDisplayed()
        compose.onNodeWithTag("tab-remote").performClick()
        compose.onNodeWithTag("scan").assertIsDisplayed()
        compose.onNodeWithTag("tab-capture").performClick()
        compose.onNodeWithTag("record").assertIsDisplayed()
        compose.onNodeWithTag("tab-about").performClick()
        // About scrolls: the privacy text sits below "How SnapEye works" on a small screen.
        compose.onNodeWithText("Privacy").assertExists()
    }

    @Test fun `the camera explains before Android asks`() {
        show()
        compose.onNodeWithTag("start-camera").performClick()
        compose.onNodeWithText("Camera and microphone").assertIsDisplayed()
        compose.onNodeWithText("Nothing goes to us", substring = true).assertIsDisplayed()
        compose.onNodeWithText("Not now").performClick()
        compose.onNodeWithTag("start-camera").assertIsDisplayed()
    }

    @Test fun `screen capture explains the consent dialog first`() {
        show()
        compose.onNodeWithTag("tab-capture").performClick()
        compose.onNodeWithTag("record").performClick()
        compose.onNodeWithText("Capture the screen").assertIsDisplayed()
        compose.onNodeWithText("not sent anywhere unless you share them", substring = true).assertIsDisplayed()
    }

    @Test fun `the privacy text says nothing goes to us and promises nothing it cannot keep`() {
        val privacy = androidx.test.core.app.ApplicationProvider.getApplicationContext<android.content.Context>().getString(com.blainemiller.snapeye.R.string.privacy)
        assertTrue(privacy.startsWith("Nothing goes to us:"))
        assertFalse(Regex("analytics (are|is) (on|used)|we collect|third part", RegexOption.IGNORE_CASE).containsMatchIn(privacy))
    }
}
