@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

package com.blainemiller.snapeye

import android.content.Context
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.ui.Onboarding
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test

/** The first run explains the app in plain words once; About keeps the same words for later. */
class OnboardingTest {
    @get:Rule val compose = createEmptyComposeRule()
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private fun prefs() = context.getSharedPreferences("onboarding", Context.MODE_PRIVATE)

    @Before fun firstRun() { prefs().edit().putBoolean("seen", false).commit() }
    @After fun welcomed() { prefs().edit().putBoolean("seen", true).commit() }

    private fun shown() = compose.onAllNodes(hasTestTag("welcome-text")).fetchSemanticsNodes().isNotEmpty()

    @Test fun theWelcomeShowsOnceAndAboutKeepsTheWords() {
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.waitUntil(20_000) { shown() }
            compose.onNodeWithTag("welcome-ok").performClick()
            compose.waitUntil(10_000) { !shown() }
            assertTrue(Onboarding.seen(context))
        }
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("tab-about").performClick()
            compose.waitUntil(20_000) { compose.onAllNodes(hasTestTag("how-it-works")).fetchSemanticsNodes().isNotEmpty() }
            assertFalse("the welcome is not shown again", shown())
        }
    }
}
