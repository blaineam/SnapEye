package com.blainemiller.snapeye

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import org.junit.Rule
import org.junit.Test

/** The real app on a real (emulated) Android: every tab opens and the permission explanation shows before the system's. */
class AppLaunchTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test fun tabsOpenAndExplainBeforeAsking() {
        compose.onNodeWithTag("start-camera").assertIsDisplayed()
        compose.onNodeWithTag("tab-remote").performClick()
        compose.onNodeWithTag("scan").assertIsDisplayed()
        compose.onNodeWithTag("tab-capture").performClick()
        compose.onNodeWithTag("allow-capture").performClick()
        compose.onNodeWithText("Capture the screen").assertIsDisplayed()
        compose.onNodeWithText("Not now").performClick()
        compose.onNodeWithTag("tab-about").performClick()
        compose.onNodeWithText("Privacy").assertIsDisplayed()
    }
}
