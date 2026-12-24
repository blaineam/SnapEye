@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

package com.blainemiller.snapeye.ui

import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.core.app.ApplicationProvider
import android.content.Context
import com.blainemiller.snapeye.R
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.Locale

/** The feedback, rating, share, support and other-apps rows (the MillerKit sections), and their nine languages. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w411dp-h1800dp")
class SupportTest {
    @get:Rule val compose = createComposeRule()

    private val opened = mutableListOf<String>()
    private var shared = 0
    private fun show(funding: Boolean = true) =
        compose.setContent { Page("About") { SupportSections(SupportActions({ opened += it }, { shared++ }, funding)) } }

    @Test fun `every row is there and goes to the right place`() {
        show()
        val expected = mapOf(
            "support-issue" to SupportLinks.ISSUES, "support-feature" to SupportLinks.ISSUES, "support-question" to SupportLinks.FAQ,
            "love-rate" to SupportLinks.PLAY, "support-funding" to SupportLinks.FUNDING, "love-apps" to SupportLinks.APPS,
        )
        for ((tag, url) in expected) {
            compose.onNodeWithTag(tag).performScrollTo().assertIsDisplayed().performClick()
            assertEquals(tag, url, opened.last())
        }
        compose.onNodeWithTag("love-share").performScrollTo().performClick()
        assertEquals(1, shared)
    }

    @Test fun `the funding row is left out when asked to`() {
        show(funding = false)
        compose.onNodeWithTag("love-rate").assertIsDisplayed()
        compose.onNodeWithTag("love-apps").assertIsDisplayed()
        compose.onAllNodesWithTag("support-funding").assertCountEquals(0)
    }

    @Test fun `links go where the owner said`() {
        assertEquals("https://wemiller.com/support/", SupportLinks.FUNDING)
        assertEquals("https://wemiller.com/tools/snapeye/faq/", SupportLinks.FAQ)
        assertEquals("https://github.com/blaineam/SnapEye/issues/new", SupportLinks.ISSUES)
        assertEquals("https://wemiller.com/apps/", SupportLinks.APPS)
        assertTrue(SupportLinks.PLAY.endsWith("id=com.blainemiller.snapeye"))
    }

    @Test fun `Google Play installs do not get the funding link, everything else does`() {
        assertFalse(Distribution.allowsFundingLink("com.android.vending"))
        assertTrue(Distribution.allowsFundingLink(null))
        assertTrue(Distribution.allowsFundingLink("com.github.android"))
        assertTrue(Distribution.allowsFundingLink("org.fdroid.fdroid"))
    }

    @Test fun `nine languages, none left in English`() {
        val base = ApplicationProvider.getApplicationContext<Context>()
        fun text(tag: String, id: Int): String {
            org.robolectric.RuntimeEnvironment.setQualifiers("+" + if (tag == "en") "en" else tag.replace("pt-BR", "pt-rBR").replace("zh-Hans", "b+zh+Hans"))
            return org.robolectric.RuntimeEnvironment.getApplication().getString(id, "SnapEye")
        }
        val ids = listOf(R.string.support_header, R.string.support_issue, R.string.support_feature, R.string.support_question, R.string.support_footer,
            R.string.love_header, R.string.love_rate, R.string.love_rate_sub, R.string.love_share, R.string.funding_title, R.string.funding_sub,
            R.string.apps_title, R.string.apps_sub, R.string.love_footer)
        for (tag in listOf("de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans")) for (id in ids) {
            val t = text(tag, id)
            // German really does write "Feedback & Support".
            if (tag == "de" && id == R.string.support_header) continue
            assertNotEquals("$tag ${base.resources.getResourceEntryName(id)} is still English", text("en", id), t)
            assertTrue("placeholder filled: $t", !t.contains("%"))
        }
    }
}
