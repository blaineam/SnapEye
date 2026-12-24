@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

package com.blainemiller.snapeye.ui

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import com.blainemiller.snapeye.remote.MemoryPairingStore
import com.blainemiller.snapeye.remote.RemoteModel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The camera screen is built like a camera: the whole window, one fixed control edge, no scrolling (design/CAMERA-SCREEN.md 9.1). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class CameraScreenTest {
    @get:Rule val compose = createComposeRule()

    private fun show() {
        Onboarding.markSeen(ApplicationProvider.getApplicationContext())
        compose.setContent { SnapEyeApp(RemoteModel(MemoryPairingStore())) }
        compose.waitForIdle()
    }

    private fun box(tag: String): Rect = compose.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot

    private fun nothingScrolls() =
        compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.ScrollBy)).assertCountEquals(0)

    private fun commonChecks() {
        nothingScrolls()
        val root = box("camera-root")
        assertEquals("the picture is the whole window", root, box("camera-preview"))
        // The navigation bar is not drawn here: each screen word exists once, in the strip.
        for (t in listOf("camera", "remote", "capture", "about")) compose.onAllNodesWithTag("tab-$t").assertCountEquals(1)
        compose.onNodeWithTag("tab-camera").assertIsSelected()
        compose.onNodeWithTag("start-camera").assertIsDisplayed()
        compose.onNodeWithTag("try-camera").assertIsDisplayed()
        assertFalse("the panel never covers a control", box("camera-panel").overlaps(box("camera-controls")))
        assertFalse("the round control is not in the strip", box("start-camera").overlaps(box("mode-strip")))
        assertTrue(root.contains(box("start-camera").center))
    }

    @Test @Config(qualifiers = "w360dp-h740dp")
    fun `held upright, the controls are along the bottom`() {
        show()
        commonChecks()
        val root = box("camera-root")
        val start = box("start-camera")
        assertTrue("round control in the bottom quarter", start.center.y > root.height * 0.75f)
        assertTrue("the strip is under it", box("mode-strip").top >= start.bottom)
    }

    @Test @Config(qualifiers = "w740dp-h360dp")
    fun `on its side, the controls are at the end`() {
        show()
        commonChecks()
        val root = box("camera-root")
        assertTrue("round control near the end side", box("start-camera").center.x > root.width * 0.7f)
        assertTrue("the panel is beside the controls", box("camera-panel").right <= box("camera-controls").left)
    }

    @Test @Config(qualifiers = "w1280dp-h800dp")
    fun `a tablet on its side`() {
        show()
        commonChecks()
        assertTrue(box("start-camera").center.x > box("camera-root").width * 0.8f)
    }

    @Test fun `the strip leads to the other screens and their bar leads back`() {
        show()
        compose.onNodeWithTag("tab-remote").performClick()
        compose.onNodeWithTag("scan").assertIsDisplayed()
        compose.onNodeWithTag("tab-camera").performClick()
        compose.onNodeWithTag("start-camera").assertIsDisplayed()
        compose.onNodeWithTag("tab-about").performClick()
        compose.onNodeWithTag("how-it-works").assertIsDisplayed()
    }

    @Test fun `a short drag along the strip moves one word`() {
        show()
        compose.onNodeWithTag("mode-strip").performTouchInput { swipeLeft(startX = centerX, endX = centerX - 60.dp.toPx()) }
        compose.waitForIdle()
        compose.onNodeWithTag("scan").assertIsDisplayed()
    }

    @Test fun `try is one tap from the first screen and says nothing is sent`() {
        show()
        compose.onNodeWithTag("try-camera").performClick()
        // Permissions are not granted in this test: the explanation comes first, as for the real camera.
        compose.onNodeWithText("Camera and microphone").assertIsDisplayed()
        compose.onNodeWithText("Not now").performClick()
        compose.onNodeWithTag("try-camera").assertIsDisplayed()
    }
}
