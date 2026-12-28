package com.blainemiller.snapeye.ui

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import com.blainemiller.snapeye.BuildConfig
import com.blainemiller.snapeye.R
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** The direct edition keeps the row to support the work, in nine languages. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w411dp-h1800dp")
class FundingTest {
    @get:Rule val compose = createComposeRule()

    @Test fun `the funding row opens the support page`() {
        assertFalse(BuildConfig.PLAY_EDITION)
        val opened = mutableListOf<String>()
        compose.setContent { Page("About") { SupportSections(SupportActions({ opened += it }, {}, showFunding = true)) } }
        compose.onNodeWithTag("support-funding").performScrollTo().assertIsDisplayed().performClick()
        assertEquals(listOf("https://wemiller.com/support/"), opened)
    }

    @Test fun `the row is in nine languages`() {
        fun text(tag: String, id: Int): String {
            RuntimeEnvironment.setQualifiers("+$tag")
            return RuntimeEnvironment.getApplication().getString(id)
        }
        for (id in listOf(R.string.funding_title, R.string.funding_sub)) for (tag in listOf("de", "es", "fr", "it", "ja", "ko", "pt-rBR", "b+zh+Hans")) {
            assertNotEquals("$tag is still English", text("en", id), text(tag, id))
        }
    }
}
