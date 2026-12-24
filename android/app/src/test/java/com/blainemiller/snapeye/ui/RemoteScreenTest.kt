@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

package com.blainemiller.snapeye.ui

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import com.blainemiller.snapeye.remote.MemoryPairingStore
import com.blainemiller.snapeye.remote.RemoteModel
import java.util.concurrent.CopyOnWriteArrayList
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import com.blainemiller.snapeye.remote.FakeHost
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The remote screen against a fake computer that follows remote wire v2: pair over pinned HTTPS,
 * the buttons come from /api/state, every request carries the phone's credential.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class RemoteScreenTest {
    @get:Rule val compose = createComposeRule()

    private val presses = CopyOnWriteArrayList<String>()
    @Volatile private var recording = false
    @Volatile private var allow = true
    private val host = FakeHost()
    private val server = host.server.apply {
        dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path.orEmpty()
                if (path == "/pair") return MockResponse().setBody("""{"ticket":"abcdef0123","number":"4821"}""")
                if (path.startsWith("/pair/")) return MockResponse().setBody(
                    if (allow) """{"status":"allowed","device":"aa11bb22","secret":"cc33dd44","computer":"Studio PC"}"""
                    else """{"status":"pending"}""",
                )
                if (request.getHeader("Authorization") != "SnapEye aa11bb22.cc33dd44") return MockResponse().setResponseCode(401)
                return when {
                    path == "/api/studio" -> MockResponse().setResponseCode(404)   // a computer with no Studio open
                    path == "/api/state" -> MockResponse().setBody(
                        """{"title":"SnapEye","status":"${if (recording) "Recording 0:03" else "Ready"}","live":$recording,"controls":[
                          {"id":"screen","label":"Take a screenshot","primary":true},
                          {"id":"record","label":"${if (recording) "Stop recording" else "Start recording"}","active":$recording}]}""")
                    path == "/api/press" -> {
                        presses += request.body.readUtf8()
                        if ("record" in presses.last()) recording = !recording
                        MockResponse().setBody("""{"ok":true}""")
                    }
                    path == "/api/device" -> MockResponse().setResponseCode(204)
                    else -> MockResponse().setResponseCode(403)
                }
            }
        }
        start()
    }
    @After fun stop() = server.shutdown()

    @Test fun `paste the link, see the buttons, press record`() {
        val model = RemoteModel(MemoryPairingStore(), pollMs = 200)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }

        compose.onNodeWithTag("pair-button").assertIsDisplayed()
        compose.onNodeWithTag("paste-field").performTextInput(host.link())
        compose.onNodeWithTag("pair-button").performClick()

        compose.waitUntil(10_000) { compose.onAllNodesWithTagCount("control-record") > 0 }
        compose.onNodeWithText("Take a screenshot").assertIsDisplayed()
        compose.onNodeWithText("Start recording").assertIsDisplayed()

        compose.onNodeWithTag("control-record").performClick()
        compose.waitUntil(10_000) { compose.onAllNodesWithTagCount("control-record") > 0 && presses.isNotEmpty() }
        compose.waitUntil(10_000) { runCatching { compose.onNodeWithText("Stop recording").assertIsDisplayed() }.isSuccess }
        assertEquals(listOf("""{"id":"record"}"""), presses.toList())
        compose.onNodeWithText("Recording 0:03").assertIsDisplayed()
    }

    @Test fun `the number is shown while the computer decides, and cancel goes back`() {
        allow = false
        val model = RemoteModel(MemoryPairingStore(), pollMs = 200, askMs = 100)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.onNodeWithTag("paste-field").performTextInput(host.link())
        compose.onNodeWithTag("pair-button").performClick()
        compose.waitUntil(10_000) { compose.onAllNodesWithTagCount("pair-number") > 0 }
        compose.onNodeWithText("On the computer, choose Allow. It shows 4821.").assertIsDisplayed()
        compose.onNodeWithTag("pair-cancel").performClick()
        compose.onNodeWithTag("scan").assertIsDisplayed()
        assertTrue(presses.isEmpty())
    }

    @Test fun `forgetting the computer goes back to pairing`() {
        val model = RemoteModel(MemoryPairingStore(), pollMs = 200)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.onNodeWithTag("paste-field").performTextInput(host.link())
        compose.onNodeWithTag("pair-button").performClick()
        // "Forget" is there while connecting too, higher up; wait for the buttons so it has stopped moving.
        compose.waitUntil(10_000) { compose.onAllNodesWithTagCount("control-record") > 0 }
        compose.onNodeWithTag("forget").performScrollTo().performClick()
        compose.onNodeWithTag("scan").performScrollTo().assertIsDisplayed()
    }

    @Test fun `a mixer button is not repeated among the plain buttons`() {
        val api = object : com.blainemiller.snapeye.remote.RemoteApi {
            override suspend fun press(id: String) {}
            override suspend fun state() = com.blainemiller.snapeye.remote.RemoteState(
                "Show", "", false,
                listOf("mute:mic", "solo:mic", "record").map { com.blainemiller.snapeye.remote.Control(it, it, false, false) },
                listOf(com.blainemiller.snapeye.remote.Item("channel", "mic", "Mic", peakDb = -10.0)),
            )
        }
        val model = RemoteModel(MemoryPairingStore(com.blainemiller.snapeye.remote.Paired("aa", "bb", "pin", listOf("127.0.0.1"), 1, "")), { api }, pollMs = 100_000, meterMs = 100_000)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.waitUntil(10_000) { compose.onAllNodesWithTagCount("mixer") > 0 }
        assertEquals(1, compose.onAllNodesWithTagCount("control-record"))
        assertEquals(0, compose.onAllNodesWithTagCount("control-mute:mic"))
        assertEquals(0, compose.onAllNodesWithTagCount("control-solo:mic"))
    }

    @Test fun `a rundown that has not begun says so`() {
        val api = object : com.blainemiller.snapeye.remote.RemoteApi {
            override suspend fun press(id: String) {}
            override suspend fun state() = com.blainemiller.snapeye.remote.RemoteState(
                "Show", "", false, listOf(com.blainemiller.snapeye.remote.Control("go", "Next step", false, false)),
                listOf(com.blainemiller.snapeye.remote.Item("scene", "w", "Wide"), com.blainemiller.snapeye.remote.Item("cue", "c", "Open", next = true)),
            )
        }
        val model = RemoteModel(MemoryPairingStore(com.blainemiller.snapeye.remote.Paired("aa", "bb", "pin", listOf("127.0.0.1"), 1, "")), { api }, pollMs = 100_000, meterMs = 100_000, pictureMs = 100_000)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.waitUntil(10_000) { compose.onAllNodesWithTagCount("rundown") > 0 }
        compose.onNodeWithText("Not started").assertExists()
        compose.onNodeWithText("Next: Open").assertExists()
    }

    private fun androidx.compose.ui.test.junit4.ComposeContentTestRule.onAllNodesWithTagCount(tag: String) =
        onAllNodes(androidx.compose.ui.test.hasTestTag(tag)).fetchSemanticsNodes().size
}
