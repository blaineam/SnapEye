package com.blainemiller.snapeye.ui

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import com.blainemiller.snapeye.BuildConfig
import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.remote.Control
import com.blainemiller.snapeye.remote.Item
import com.blainemiller.snapeye.remote.MemoryPairingStore
import com.blainemiller.snapeye.remote.PaidFeatureRequired
import com.blainemiller.snapeye.remote.Paired
import com.blainemiller.snapeye.remote.Plan
import com.blainemiller.snapeye.remote.RemoteApi
import com.blainemiller.snapeye.remote.RemoteModel
import com.blainemiller.snapeye.remote.RemoteState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** The Google Play edition: whatever plan the computer has, this phone names none, and offers nothing to buy or fund. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w411dp-h1800dp")
class PlayEditionTest {
    @get:Rule val compose = createComposeRule()
    private val paired = Paired("aa", "bb", "pin", listOf("192.168.1.20"), 8723, "Studio PC")
    private val reason = "Recording and going live need SnapEye Studio. You can try everything else."
    private val paidWords = Regex("\\bplan\\b|free|trial|licen[cs]e|subscri|\\bbuy|purchase|\\bpa(y|id)|price|needs? SnapEye|fund|expire|\uD83D\uDD12", RegexOption.IGNORE_CASE)

    private inner class Studio(val plan: Plan?) : RemoteApi {
        val pressed = mutableListOf<String>()
        override suspend fun state() = RemoteState(
            "Studio", "Ready", false, listOf(Control("record", "Record", false, false)),
            items = listOf(Item("scene", "a", "A", program = true)), plan = plan,
        )
        override suspend fun press(id: String) {
            pressed += id
            if (plan?.locks("recording") == true) throw PaidFeatureRequired(reason, "recording", plan.plan)
        }
    }

    private fun count(tag: String) = compose.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().size

    /** Everything on screen, in every window, as a person reads it or hears it. */
    private fun words(): List<String> = compose.onAllNodes(SemanticsMatcher("any") { true }).fetchSemanticsNodes().flatMap { n ->
        n.config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } + n.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty()
    }

    private fun assertNothingPaid(where: String) {
        val all = words()
        assertTrue("$where shows something", all.size > 3)
        assertEquals(where, emptyList<String>(), all.filter { paidWords.containsMatchIn(it) })
        for (tag in listOf("plan-mark", "plan-card", "paywall", "support-funding")) assertEquals("$where $tag", 0, count(tag))
    }

    private fun show(api: Studio) {
        val model = RemoteModel(MemoryPairingStore(paired), { api }, pollMs = 100_000)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.waitUntil(5000) { count("control-record") > 0 }
    }

    @Test fun `a press the computer declines gets one plain line, and the computer was asked`() {
        assertTrue(BuildConfig.PLAY_EDITION)
        val api = Studio(Plan("free", false, null, null, listOf("recording", "live"), true))
        show(api)
        assertNothingPaid("before")
        compose.onNodeWithTag("control-record").performScrollTo().assertIsEnabled().assertTextEquals("Record").performClick()
        compose.waitUntil(5000) { count("not-started") > 0 }
        compose.onNodeWithTag("not-started-text").assertIsDisplayed().assertTextEquals("SnapEye on the computer didn't start this. Check SnapEye on the computer.")
        assertNothingPaid("declined")
        assertEquals(listOf("record"), api.pressed)
        compose.onNodeWithTag("not-started-ok").performClick()
        compose.waitUntil(5000) { count("not-started") == 0 }
        compose.onNodeWithTag("control-record").assertIsEnabled()
    }

    @Test fun `a computer with a plan, an ended one or none looks the same`() {
        val plans = listOf(Plan("active", true, "suite", 1767225600, emptyList(), true), Plan("expired", false, null, null, listOf("recording", "live"), true), null)
        val shown = androidx.compose.runtime.mutableIntStateOf(0)
        val models = plans.map { p -> RemoteModel(MemoryPairingStore(paired), { Studio(p) }, pollMs = 100_000) }
        compose.setContent { SnapEyeTheme { androidx.compose.runtime.key(shown.intValue) { RemoteScreen(models[shown.intValue]) } } }
        val seen = plans.indices.map { i ->
            shown.intValue = i
            compose.waitUntil(5000) { count("control-record") > 0 }
            assertNothingPaid("plan $i")
            words()
        }
        assertEquals(1, seen.toSet().size)
    }

    @Test fun `About offers no funding, even to an install that did not come from Google Play`() {
        compose.setContent { SnapEyeTheme { AboutScreen() } }
        compose.onNodeWithTag("love-rate").performScrollTo().assertIsDisplayed()
        assertEquals(0, count("support-funding"))
    }

    @Test fun `the plain line is in nine languages and has nothing of the paid words`() {
        fun text(tag: String): String {
            RuntimeEnvironment.setQualifiers("+$tag")
            return RuntimeEnvironment.getApplication().getString(R.string.remote_not_started)
        }
        val english = text("en")
        for (tag in listOf("de", "es", "fr", "it", "ja", "ko", "pt-rBR", "b+zh+Hans")) {
            assertNotEquals(tag, english, text(tag))
            assertTrue(tag, "SnapEye" in text(tag))
        }
    }

    @Test fun `the paid strings are not in this edition's resources`() {
        val names = R.string::class.java.fields.map { it.name }
        assertTrue(names.size > 150)
        assertEquals(emptyList<String>(), names.filter { it.startsWith("plan_") || it.startsWith("paywall") || it.startsWith("lock_") || it.startsWith("funding_") })
    }
}
