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
import okhttp3.mockwebserver.MockWebServer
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
 * The remote screen against a fake SnapEye host that follows crates/snapeye-remote: the token link
 * sets a cookie, the buttons come from /api/state, a press needs the X-SnapEye header.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class RemoteScreenTest {
    @get:Rule val compose = createComposeRule()

    private val presses = CopyOnWriteArrayList<String>()
    @Volatile private var recording = false
    private val token = "tok123"

    private val server = MockWebServer().apply {
        dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path.orEmpty()
                if (path == "/?t=$token") return MockResponse().setResponseCode(303).addHeader("Location", "/")
                    .addHeader("Set-Cookie", "snapeye_remote=$token; Path=/; HttpOnly")
                if (request.getHeader("Cookie") != "snapeye_remote=$token") return MockResponse().setResponseCode(401).setBody("no")
                return when {
                    path == "/api/studio" -> MockResponse().setResponseCode(404)   // a computer with no Studio open
                    path == "/api/state" -> MockResponse().setBody(
                        """{"title":"SnapEye","status":"${if (recording) "Recording 0:03" else "Ready"}","live":$recording,"controls":[
                          {"id":"screen","label":"Take a screenshot","primary":true},
                          {"id":"record","label":"${if (recording) "Stop recording" else "Start recording"}","active":$recording}]}""")
                    path == "/api/press" && request.getHeader("X-SnapEye") == "1" -> {
                        presses += request.body.readUtf8()
                        if ("record" in presses.last()) recording = !recording
                        MockResponse().setBody("""{"ok":true}""")
                    }
                    else -> MockResponse().setResponseCode(403)
                }
            }
        }
        start()
    }
    @After fun stop() = server.shutdown()

    private fun link(t: String) = "http://${server.hostName}:${server.port}/?t=$t"

    @Test fun `paste the link, see the buttons, press record`() {
        val model = RemoteModel(MemoryPairingStore(), pollMs = 200)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }

        compose.onNodeWithTag("pair-button").assertIsDisplayed()
        compose.onNodeWithTag("paste-field").performTextInput(link(token))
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

    @Test fun `a wrong token stays on the pairing screen and says why`() {
        val model = RemoteModel(MemoryPairingStore(), pollMs = 200)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.onNodeWithTag("paste-field").performTextInput(link("nope"))
        compose.onNodeWithTag("pair-button").performClick()
        compose.waitUntil(10_000) { compose.onAllNodesWithTagCount("error") > 0 }
        assertTrue(presses.isEmpty())
        compose.onNodeWithTag("scan").assertIsDisplayed()
    }

    @Test fun `forgetting the computer goes back to pairing`() {
        val model = RemoteModel(MemoryPairingStore(), pollMs = 200)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.onNodeWithTag("paste-field").performTextInput(link(token))
        compose.onNodeWithTag("pair-button").performClick()
        // "Forget" is there while connecting too, higher up; wait for the buttons so it has stopped moving.
        compose.waitUntil(10_000) { compose.onAllNodesWithTagCount("control-record") > 0 }
        compose.onNodeWithTag("forget").performScrollTo().performClick()
        compose.onNodeWithTag("scan").performScrollTo().assertIsDisplayed()
    }

    @Test fun `a mixer button is not repeated among the plain buttons`() {
        val api = object : com.blainemiller.snapeye.remote.RemoteApi {
            override suspend fun pair() {}
            override suspend fun press(id: String) {}
            override suspend fun offer(id: String) = ""
            override suspend fun sendAnswer(id: String, code: String) {}
            override suspend fun state() = com.blainemiller.snapeye.remote.RemoteState(
                "Show", "", false,
                listOf("mute:mic", "solo:mic", "record").map { com.blainemiller.snapeye.remote.Control(it, it, false, false) },
                listOf(com.blainemiller.snapeye.remote.Item("channel", "mic", "Mic", peakDb = -10.0)),
            )
        }
        val model = RemoteModel(MemoryPairingStore(com.blainemiller.snapeye.remote.PairingLink("http://127.0.0.1", "t")), { api }, pollMs = 100_000, meterMs = 100_000)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.waitUntil(10_000) { compose.onAllNodesWithTagCount("mixer") > 0 }
        assertEquals(1, compose.onAllNodesWithTagCount("control-record"))
        assertEquals(0, compose.onAllNodesWithTagCount("control-mute:mic"))
        assertEquals(0, compose.onAllNodesWithTagCount("control-solo:mic"))
    }

    @Test fun `a rundown that has not begun says so`() {
        val api = object : com.blainemiller.snapeye.remote.RemoteApi {
            override suspend fun pair() {}
            override suspend fun press(id: String) {}
            override suspend fun offer(id: String) = ""
            override suspend fun sendAnswer(id: String, code: String) {}
            override suspend fun state() = com.blainemiller.snapeye.remote.RemoteState(
                "Show", "", false, listOf(com.blainemiller.snapeye.remote.Control("go", "Next cue", false, false)),
                listOf(com.blainemiller.snapeye.remote.Item("scene", "w", "Wide"), com.blainemiller.snapeye.remote.Item("cue", "c", "Open", next = true)),
            )
        }
        val model = RemoteModel(MemoryPairingStore(com.blainemiller.snapeye.remote.PairingLink("http://127.0.0.1", "t")), { api }, pollMs = 100_000, meterMs = 100_000, pictureMs = 100_000)
        compose.setContent { SnapEyeTheme { RemoteScreen(model) } }
        compose.waitUntil(10_000) { compose.onAllNodesWithTagCount("rundown") > 0 }
        compose.onNodeWithText("Not started").assertExists()
        compose.onNodeWithText("Next: Open").assertExists()
    }

    private fun androidx.compose.ui.test.junit4.ComposeContentTestRule.onAllNodesWithTagCount(tag: String) =
        onAllNodes(androidx.compose.ui.test.hasTestTag(tag)).fetchSemanticsNodes().size
}
