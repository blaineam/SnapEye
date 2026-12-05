package com.blainemiller.snapeye

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import org.junit.Rule
import org.junit.Test

/** The About tab on a real device image: the support, rating, share and other-apps rows are reachable. */
class SupportScreenTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test fun supportRowsAreOnTheAboutTab() {
        compose.onNodeWithTag("tab-about").performClick()
        // Installed by the test runner, not by Google Play, so the funding row shows here too.
        for (tag in listOf("support-issue", "support-feature", "support-question", "love-rate", "love-share", "support-funding", "love-apps")) {
            compose.onNodeWithTag(tag).performScrollTo().assertIsDisplayed()
        }
        // A picture of the screen for design/screens/android: the workflow pulls it off the device as an artifact.
        compose.onNodeWithTag("love-apps").performScrollTo()
        compose.waitForIdle()
        val shot = androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot()
        val dir = java.io.File(androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().targetContext.getExternalFilesDir(null)!!, "screens").apply { mkdirs() }
        java.io.File(dir, "about-support.png").outputStream().use { shot.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
    }
}
