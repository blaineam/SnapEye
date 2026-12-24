@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

package com.blainemiller.snapeye.ui

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import com.blainemiller.snapeye.remote.MemoryPairingStore
import com.blainemiller.snapeye.remote.RemoteModel
import com.blainemiller.snapeye.remote.RemoteUi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The control surface, driven through the sample studio: scenes, program and preview, mixer, titles. */
@RunWith(RobolectricTestRunner::class)
// A tall screen: a scene chip sits in a sideways strip, which "scroll to" does not also scroll down to.
@Config(sdk = [35], qualifiers = "w411dp-h2400dp")
class RemoteSurfaceTest {
    @get:Rule val compose = createComposeRule()
    private val store = MemoryPairingStore()
    private val model = RemoteModel(store, pollMs = 100_000, meterMs = 100_000)

    private fun state() = (model.ui.value as RemoteUi.Connected).state

    private fun open() {
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.onNodeWithTag("try-sample").performScrollTo().performClick()
        compose.waitUntil(10_000) { (model.ui.value as? RemoteUi.Connected)?.state != null }
        compose.waitForIdle()
    }

    private fun tap(tag: String) {
        compose.onNodeWithTag(tag).performScrollTo().performClick()
        compose.waitForIdle()
    }

    private fun described(text: String) = SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, text)

    @Test fun `the sample is marked and never saved`() {
        open()
        compose.onNodeWithTag("sample-banner").assertExists()
        assertNull(store.load())
        tap("forget")
        compose.onNodeWithTag("try-sample").assertExists()
    }

    @Test fun `a scene goes to preview and Take puts it on air`() {
        open()
        compose.onNodeWithTag("scene-two-up").assert(described("On air"))
        tap("scene-wide")
        compose.waitUntil(10_000) { state()?.previewScene == "wide" }
        compose.onNodeWithTag("scene-wide").assert(described("Preview"))
        tap("control-take")
        compose.waitUntil(10_000) { state()?.program == "wide" }
        compose.onNodeWithTag("scene-wide").assert(described("On air"))
    }

    @Test fun `the mixer mutes and its fader sends a level`() {
        open()
        tap("mute-music")
        compose.waitUntil(10_000) { state()?.channels?.first { it.id == "music" }?.mute == true }
        compose.onNodeWithTag("mute-music").assert(described("Muted"))
        compose.onNodeWithTag("fader-host-mic").performScrollTo().performSemanticsAction(SemanticsActions.SetProgress) { it(-12f) }
        compose.waitUntil(10_000) { state()?.options?.first { it.id == "gain:host-mic" }?.value == -12.0 }
        assertEquals(-12.0, state()!!.options.first { it.id == "gain:host-mic" }.value!!, 0.01)
        compose.onNodeWithTag("db-host-mic").assertTextContains("-12 dB")
    }

    @Test fun `the live buttons are grouped and the rest waits behind More`() {
        open()
        compose.onNodeWithTag("control-record").assertExists()
        compose.onNodeWithTag("record-state").assertTextContains("Recording")
        compose.onNodeWithTag("control-standby").assertDoesNotExist()
    }

    @Test fun `a title is shown and taken off again`() {
        open()
        tap("title-name-guest")
        compose.waitUntil(10_000) { state()?.titleEntries?.first { it.id == "name-guest" }?.on == true }
        tap("title-hide-name-guest")
        compose.waitUntil(10_000) { state()?.titleEntries?.none { it.on } == true }
    }
}
