package com.blainemiller.snapeye

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isEnabled
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import androidx.compose.ui.test.performTextInput
import com.blainemiller.snapeye.remote.Door
import com.blainemiller.snapeye.remote.KeystorePairingStore
import com.blainemiller.snapeye.remote.Paired
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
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
    // The v1 rule (androidx.compose.ui.test.junit4) runs the composition and every LaunchedEffect on an
    // UnconfinedTestDispatcher: after the Remote tab's network call a coroutine resumed on an IO thread,
    // and recomposition/applyChanges ran there, leaving the slot table half applied; the activity's destroy
    // then crashed in SlotWriter.moveSlotGapTo (negative index) about every second run on API 35. The v2 rule
    // composes on a StandardTestDispatcher driven from the main thread.
    @get:Rule val compose = createEmptyComposeRule()
    private val args = InstrumentationRegistry.getArguments()
    private val control = args.getString("studioControl")?.toInt()
    private val computer by lazy { TestComputer(control!!) }
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val store by lazy { KeystorePairingStore(context) }

    @Before fun onlyWithAHost() {
        assumeTrue(control != null)
        store.clear()
    }

    @After fun forget() = store.clear()

    /** Asks the computer directly, with the credential the app was given. */
    private fun ask(paired: Paired, method: String, path: String, body: String?) = runBlocking {
        // One door, so one connection: the computer holds only a few per address, and the phone under test
        // shares this one's.
        val d = door?.takeIf { it.first == paired.pin }?.second ?: Door(paired.hosts, paired.port, paired.pin).also { door = paired.pin to it }
        d.send(method, path, body, "SnapEye ${paired.device}.${paired.secret}")
    }

    private var door: Pair<String, Door>? = null

    private fun engine(): JSONObject =
        JSONObject(ask(store.load()!!, "POST", "/api/studio", """{"op":"state","slim":true}""").body).getJSONObject("state")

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

    /** Taps once the button takes taps. While a press is on its way the app greys its buttons, and the
     * engine can show that press before the app has heard back: a tap in between is silently dropped. */
    private fun tap(tag: String) {
        compose.waitUntil(30_000) { compose.onAllNodes(hasTestTag(tag) and isEnabled()).fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithTag(tag).performScrollTo().performClick()
    }

    private fun eventually(what: String, check: () -> Boolean) {
        val end = System.currentTimeMillis() + 20_000
        while (!check()) {
            check(System.currentTimeMillis() < end) { "the engine never showed: $what" }
            Thread.sleep(200)
        }
    }

    /** Pair as a person would: paste the computer's code; the test computer says Allow. */
    private fun pairByCode() {
        compose.onNodeWithTag("tab-remote").performClick()
        compose.onNodeWithTag("paste-field").performTextInput(computer.code())
        compose.onNodeWithTag("pair-button").performScrollTo().performClick()
        waitFor("control-take")
    }

    private fun waitForText(id: Int) = compose.waitUntil(30_000) {
        compose.onAllNodes(hasText(context.getString(id))).fetchSemanticsNodes().isNotEmpty()
    }

    @Test fun aPhoneRemovedOnTheComputerIsToldAndKeepsNothing() {
        ActivityScenario.launch(MainActivity::class.java).use {
            pairByCode()
            val device = store.load()!!.device
            assertTrue(computer.ask("devices").contains(device))
            computer.ask("revoke $device")
            waitForText(R.string.err_pair_again)
            assertNull(store.load())
        }
    }

    @Test fun aComputerWithAnotherKeyIsRefused() {
        ActivityScenario.launch(MainActivity::class.java).use { pairByCode() }
        // Reset with the app closed. A connection still open from before the reset is answered "you were
        // removed" (the test above), and only a new connection meets the computer's new key.
        computer.ask("reset")
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("tab-remote").performClick()
            waitForText(R.string.err_not_this_computer)
            assertNotNull("a stranger's key removes nothing", store.load())
        }
    }

    @Test fun takeMuteFaderAndTitlesReachTheEngine() {
        ActivityScenario.launch(MainActivity::class.java).use {
            pairByCode()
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

            // Forgetting the computer removes this phone there too: its old credential is worth nothing.
            val old = store.load()!!
            tap("forget")
            // A removed phone's connection is the first put out when the computer needs room, so a try may fail.
            eventually("this phone removed on the computer") { runCatching { ask(old, "GET", "/api/state", null).code == 401 }.getOrDefault(false) }
            assertNull(store.load())
        }
    }
}
