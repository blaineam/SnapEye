@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

package com.blainemiller.snapeye.ui

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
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
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The free-preview mark, the lock on Record, the paywall and the plan card, drawn from the computer's plan. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PlanScreenTest {
    @get:Rule val compose = createComposeRule()
    private val paired = Paired("aa", "bb", "pin", listOf("192.168.1.20"), 8723, "Studio PC")

    private class Studio(val plan: Plan?) : RemoteApi {
        val pressed = mutableListOf<String>()
        override suspend fun state() = RemoteState(
            "Studio", "Ready", false, listOf(Control("record", "Record", false, false)),
            items = listOf(Item("scene", "a", "A", program = true)), plan = plan,
        )
        override suspend fun press(id: String) {
            pressed += id
            if (plan?.locks("recording") == true) throw PaidFeatureRequired("x", "recording", plan.plan)
        }
    }

    private val free = Plan("free", false, null, null, listOf("recording", "live"), true)
    private val lifetime = Plan("active", true, "licence", null, emptyList(), true)

    private fun show(api: Studio) {
        val model = RemoteModel(MemoryPairingStore(paired), { api }, pollMs = 100_000)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.waitUntil(5000) { compose.onAllNodesWithTagCount("control-record") > 0 }
    }

    private fun androidx.compose.ui.test.junit4.ComposeContentTestRule.onAllNodesWithTagCount(tag: String) =
        onAllNodes(androidx.compose.ui.test.hasTestTag(tag)).fetchSemanticsNodes().size

    @Test fun `free preview shows the mark and a locked Record that still opens the paywall`() {
        val api = Studio(free)
        show(api)
        compose.onNodeWithTag("plan-mark").assertIsDisplayed()
        compose.onNodeWithTag("control-record").performScrollTo().assertIsEnabled().performClick()
        compose.waitUntil(5000) { compose.onAllNodesWithTagCount("paywall") > 0 }
        compose.onNodeWithTag("paywall-reason").assertIsDisplayed()
        compose.onNodeWithTag("paywall-support").assertIsDisplayed()
        assertEquals(listOf("record"), api.pressed)
        compose.onNodeWithTag("paywall-keep").performClick()
        compose.waitUntil(5000) { compose.onAllNodesWithTagCount("paywall") == 0 }
    }

    @Test fun `a running plan shows no mark and an unlocked Record`() {
        show(Studio(lifetime))
        assertEquals(0, compose.onAllNodesWithTagCount("plan-mark"))
        compose.onNodeWithTag("plan-card").performScrollTo().assertIsDisplayed()
        compose.onNodeWithTag("plan-ends").assertIsDisplayed()
    }

    @Test fun `a computer with no plan information shows neither mark nor card`() {
        show(Studio(null))
        assertEquals(0, compose.onAllNodesWithTagCount("plan-mark"))
        assertEquals(0, compose.onAllNodesWithTagCount("plan-card"))
    }
}
