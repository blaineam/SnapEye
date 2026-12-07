package com.blainemiller.snapeye

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.remote.PairingLink
import com.blainemiller.snapeye.remote.PrefsPairingStore
import java.net.HttpURLConnection
import java.net.URL
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertNotNull
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test

/**
 * The Remote tab against a real computer: the Studio engine with the demo studio behind the real remote
 * server (CI starts it, android/tools/start-studio-host.sh). Every tap is checked by asking the engine
 * itself, not the app.
 */
class RealStudioTest {
    @get:Rule val compose = createEmptyComposeRule()
    private val args = InstrumentationRegistry.getArguments()
    private val base = args.getString("studioBase")
    private val token = args.getString("studioToken")
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    @Before fun onlyWithAHost() {
        assumeTrue(base != null && token != null)
        PrefsPairingStore(context).save(PairingLink(base!!, token!!))
    }

    @After fun forget() = PrefsPairingStore(context).clear()

    private fun engine(): JSONObject {
        val c = URL("$base/api/studio").openConnection() as HttpURLConnection
        c.requestMethod = "POST"
        c.doOutput = true
        c.setRequestProperty("Cookie", "snapeye_remote=$token")
        c.setRequestProperty("X-SnapEye", "1")
        c.outputStream.use { it.write("""{"op":"state","slim":true}""".toByteArray()) }
        return try { JSONObject(c.inputStream.bufferedReader().readText()).getJSONObject("state") } finally { c.disconnect() }
    }

    private fun items(kind: String): List<JSONObject> {
        val a = engine().getJSONArray("items")
        return (0 until a.length()).map { a.getJSONObject(it) }.filter { it.optString("kind") == kind }
    }

    private fun program() = engine().getJSONObject("preview").optString("program")
    private fun muted(id: String) = items("channel").first { it.getString("id") == id }.getBoolean("mute")

    private fun gain(id: String): Double {
        val a = engine().getJSONArray("options")
        return (0 until a.length()).map { a.getJSONObject(it) }.first { it.getString("id") == "gain:$id" }.getDouble("value")
    }

    private fun titleOn(id: String): Boolean {
        val g = items("titles").first().getJSONArray("gallery")
        return (0 until g.length()).map { g.getJSONObject(it) }.first { it.getString("id") == id }.getBoolean("on")
    }

    private fun waitFor(tag: String) = compose.waitUntil(30_000) { compose.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().isNotEmpty() }

    /** How many of a grid of points in a picture are not near black. */
    private fun bright(tag: String): Int {
        val b = compose.onNodeWithTag(tag, useUnmergedTree = true).fetchSemanticsNode().boundsInWindow
        val screen = InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot()
        return listOf(0.3f, 0.5f, 0.7f).sumOf { row ->
            (1..9).count { i ->
                val p = screen.getPixel((b.left + b.width * i / 10).toInt(), (b.top + b.height * row).toInt())
                android.graphics.Color.red(p) + android.graphics.Color.green(p) + android.graphics.Color.blue(p) > 60
            }
        }
    }

    private fun tap(tag: String) {
        waitFor(tag)
        compose.onNodeWithTag(tag).performScrollTo().performClick()
    }

    private fun eventually(what: String, check: () -> Boolean) {
        val end = System.currentTimeMillis() + 20_000
        while (!check()) {
            check(System.currentTimeMillis() < end) { "the engine never showed: $what" }
            Thread.sleep(200)
        }
    }

    @Test fun takeMuteFaderAndTitlesReachTheEngine() {
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("tab-remote").performClick()
            waitFor("control-take")
            assertNotNull("the demo studio is what the app shows", items("scene").firstOrNull { it.getString("id") == "demo-pip" })

            // The computer's own pictures: program, preview and a thumbnail for a scene.
            for (tag in listOf("program-picture", "preview-picture", "thumb-demo-two-up")) {
                compose.waitUntil(60_000) { compose.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }
            }

            // And they are pictures, not black frames.
            for (tag in listOf("program-picture", "preview-picture")) eventually("$tag has something in it") { bright(tag) >= 3 }

            tap("scene-demo-pip")
            eventually("picture in picture in preview") { engine().getJSONObject("preview").optString("preview") == "demo-pip" }
            tap("control-take")
            eventually("picture in picture on air") { program() == "demo-pip" }

            tap("mute-demo-mic-host")
            eventually("the host microphone muted") { muted("demo-mic-host") }
            tap("mute-demo-mic-host")
            eventually("the host microphone back") { !muted("demo-mic-host") }

            waitFor("fader-demo-music")
            compose.onNodeWithTag("fader-demo-music").performScrollTo().performSemanticsAction(SemanticsActions.SetProgress) { set -> set(-12f) }
            eventually("music at -12 dB") { kotlin.math.abs(gain("demo-music") + 12.0) < 0.5 }

            val id = "demo-lower-third"
            if (titleOn(id)) tap("title-hide-$id")
            eventually("the lower third off") { !titleOn(id) }
            tap("title-$id")
            eventually("the lower third on screen") { titleOn(id) }
            tap("title-hide-$id")
            eventually("the lower third off again") { !titleOn(id) }
        }
    }
}
