@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

package com.blainemiller.snapeye

import android.app.UiAutomation
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.camera.PhoneCameraService
import com.blainemiller.snapeye.camera.UprightObserver
import com.blainemiller.snapeye.ui.Onboarding
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test

/**
 * The camera screen in both orientations (design/CAMERA-SCREEN.md 9.1 and 10.3): pictures of each state for people to
 * look at, saved to the folder the emulator job pulls (gallery-camera-<state>-<portrait|landscape>-WxH.png), and the
 * checks that make it a camera: the picture is the whole window, nothing scrolls, the round control and the small
 * controls are on screen and clear of the word strip and of any panel, and what the person was doing (try mode, the
 * code to carry back) survives turning the phone. A still picture stands in for the lens: sky over ground with an
 * arrow pointing up, so a sideways picture is plain to see.
 */
class CameraGalleryTest {
    @get:Rule val compose = createEmptyComposeRule()
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val context = inst.targetContext

    private fun shell(cmd: String) {
        android.os.ParcelFileDescriptor.AutoCloseInputStream(inst.uiAutomation.executeShellCommand(cmd)).use { it.readBytes() }
    }

    @Before fun setUp() {
        shell("settings put global hide_error_dialogs 1")
        shell("am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS")
        listOf(android.Manifest.permission.CAMERA, android.Manifest.permission.RECORD_AUDIO, android.Manifest.permission.POST_NOTIFICATIONS)
            .forEach { runCatching { inst.uiAutomation.grantRuntimePermission(context.packageName, it) } }
        Onboarding.markSeen(context)
        val still = upright()
        PhoneCameraService.capturerOverride = { StillCamera(still) }
        inst.uiAutomation.setRotation(UiAutomation.ROTATION_FREEZE_0)
    }

    @After fun tearDown() {
        PhoneCameraService.stop(context)
        PhoneCameraService.capturerOverride = null
        inst.uiAutomation.setRotation(UiAutomation.ROTATION_UNFREEZE)
        UprightObserver.physicalOverride = null
    }

    /** Sky over ground, a horizon, and a white arrow pointing up in the upper third. */
    private fun upright(): Bitmap {
        val b = Bitmap.createBitmap(640, 360, Bitmap.Config.ARGB_8888)
        val c = Canvas(b)
        val p = Paint(Paint.ANTI_ALIAS_FLAG)
        p.color = Color.rgb(70, 130, 200); c.drawRect(0f, 0f, 640f, 200f, p)
        p.color = Color.rgb(40, 90, 60); c.drawRect(0f, 200f, 640f, 360f, p)
        p.color = Color.WHITE; c.drawRect(0f, 198f, 640f, 202f, p)
        c.drawPath(Path().apply { moveTo(320f, 30f); lineTo(360f, 100f); lineTo(280f, 100f); close() }, p)
        c.drawRect(310f, 100f, 330f, 160f, p)
        return b
    }

    private fun exists(tag: String) = compose.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().isNotEmpty()
    private fun box(tag: String): Rect = compose.onNodeWithTag(tag).fetchSemanticsNode().boundsInWindow

    private fun turn(landscape: Boolean) {
        // The emulator turns its screen but not its motion sensor, so the phone would read as held upright while its screen lies
        // on its side. A real phone turns both: say so, so the pictures show what a person holding it sees (upright).
        UprightObserver.physicalOverride = { if (landscape) 90 else 0 }
        inst.uiAutomation.setRotation(if (landscape) UiAutomation.ROTATION_FREEZE_90 else UiAutomation.ROTATION_FREEZE_0)
        // The activity is made anew; wait until the new screen stands the new way.
        compose.waitUntil(20_000) {
            runCatching { box("camera-root").let { (it.width > it.height) == landscape } }.getOrDefault(false)
        }
        compose.waitForIdle()
        Thread.sleep(800)
    }

    private fun save(name: String, landscape: Boolean) {
        shell("am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS")
        Thread.sleep(1200)
        val root = box("camera-root")
        shell("mkdir -p /sdcard/Download/snapeye-store")
        val o = if (landscape) "landscape" else "portrait"
        shell("screencap -p /sdcard/Download/snapeye-store/gallery-camera-$name-$o-${root.width.toInt()}x${root.height.toInt()}.png")
    }

    /** The checks that make the screen a camera, in any state and either orientation. */
    private fun check(state: String, landscape: Boolean, scenario: ActivityScenario<MainActivity>) {
        val where = "$state, ${if (landscape) "landscape" else "portrait"}"
        var window = 0 to 0
        scenario.onActivity { window = it.window.decorView.width to it.window.decorView.height }
        val root = box("camera-root")
        assertEquals("$where: the screen is the whole window (width)", window.first.toFloat(), root.width, 2f)
        assertEquals("$where: the screen is the whole window (height)", window.second.toFloat(), root.height, 2f)
        val preview = box("camera-preview")
        assertEquals("$where: the picture is the whole window", root, preview)
        // Nothing scrolls (a text field's own line scrolling is not a page that scrolls).
        val scrolling = compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.ScrollBy)).fetchSemanticsNodes()
            .filter { it.config.getOrNull(SemanticsActions.SetText) == null && it.config.getOrNull(SemanticsProperties.EditableText) == null }
        assertTrue("$where: scrolling nodes ${scrolling.map { it.config.getOrNull(SemanticsProperties.TestTag) ?: it.boundsInWindow.toString() }}", scrolling.isEmpty())
        val strip = box("mode-strip")
        val round = box(if (exists("stop-camera")) "stop-camera" else "start-camera")
        assertTrue("$where: the round control is on screen", root.contains(round.topLeft) && root.contains(round.bottomRight))
        assertFalse("$where: the round control is clear of the strip", round.overlaps(strip))
        if (landscape) assertTrue("$where: the round control is at the end side", round.center.x > root.width * 0.6f)
        else assertTrue("$where: the round control is at the bottom", round.center.y > root.height * 0.6f)
        for (t in listOf("flip", "camera-fit", "input-picker", "camera-dim")) if (exists(t)) {
            val b = box(t)
            assertTrue("$where: $t is on screen", root.contains(b.topLeft) && root.contains(b.bottomRight))
            assertTrue("$where: $t is a big enough target", b.width >= 40f * density() && b.height >= 40f * density())
            assertFalse("$where: $t is clear of the strip", b.overlaps(strip))
        }
        if (exists("camera-panel")) assertFalse("$where: the panel never covers a control", box("camera-panel").overlaps(box("camera-controls")))
        for (t in listOf("camera", "remote", "capture", "about")) assertTrue("$where: the strip has $t", exists("tab-$t"))
    }

    private fun density() = context.resources.displayMetrics.density

    @Test fun theCameraScreenInBothOrientations() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            compose.waitUntil(20_000) { exists("start-camera") }

            // The first screen: the camera is off.
            for (landscape in listOf(false, true)) { turn(landscape); check("start", landscape, scenario); save("start", landscape) }
            turn(false)

            // Try it on this phone: the picture stays here, and says so the whole time, whichever way up.
            compose.onNodeWithTag("try-camera").performClick()
            compose.waitUntil(30_000) { exists("sample-note") && exists("stop-camera") }
            Thread.sleep(2500)
            check("try", false, scenario); save("try", false)
            turn(true)
            assertTrue("try mode survives a turn", exists("sample-note"))
            check("try", true, scenario); save("try", true)
            compose.onNodeWithTag("stop-camera").performClick()
            compose.waitUntil(20_000) { exists("start-camera") }
            turn(false)

            // Pairing: the code to carry back, and it survives a turn.
            compose.onNodeWithTag("start-camera").performClick()
            compose.waitUntil(30_000) { exists("offer-field") }
            FakeComputer(context).use { computer ->
                compose.onNodeWithTag("offer-field").performTextInput(computer.offerCode())
                compose.onNodeWithTag("make-code").performClick()
                compose.waitUntil(30_000) { exists("answer-code") }
                Thread.sleep(1500)
                val code = PhoneCameraService.link.value?.code?.value
                check("pairing", false, scenario); save("pairing", false)
                turn(true)
                assertTrue("the code survives a turn", exists("answer-code"))
                assertEquals("the same code", code, PhoneCameraService.link.value?.code?.value)
                val shown = compose.onNodeWithTag("answer-code").fetchSemanticsNode().config.getOrNull(SemanticsProperties.Text)?.joinToString("") { it.text }
                assertEquals("the code on screen", code, shown)
                check("pairing", true, scenario); save("pairing", true)

                // Live: the computer has the picture; only the picture and the controls remain.
                computer.accept(checkNotNull(code))
                compose.waitUntil(40_000) { exists("sending") }
                Thread.sleep(2500)
                assertFalse("the code goes once the computer has the picture", exists("answer-code"))
                check("live", true, scenario); save("live", true)
                turn(false)
                assertTrue("still sending after a turn", exists("sending"))
                check("live", false, scenario); save("live", false)
                // Fit (the whole picture, as the computer gets it) and Dim (the whole window dark), each photographed and undone.
                compose.onNodeWithTag("camera-fit").performClick()
                Thread.sleep(800)
                check("live-fit", false, scenario); save("live-fit", false)
                compose.onNodeWithTag("camera-fit").performClick()
                compose.onNodeWithTag("camera-dim").performClick()
                compose.waitUntil(10_000) { exists("dim-overlay") }
                save("dim", false)
                compose.onNodeWithTag("dim-overlay").performClick()
                compose.waitUntil(10_000) { !exists("dim-overlay") }
                compose.onNodeWithTag("stop-camera").performClick()
                compose.waitUntil(20_000) { exists("start-camera") }
            }
        }
    }
}
