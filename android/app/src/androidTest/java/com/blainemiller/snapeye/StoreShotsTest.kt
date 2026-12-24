@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

package com.blainemiller.snapeye

import com.blainemiller.snapeye.capture.Mp4Recorder
import com.blainemiller.snapeye.capture.Library
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.remote.KeystorePairingStore
import com.blainemiller.snapeye.remote.RemoteModel
import org.junit.Rule
import org.junit.Test

/**
 * Real pictures of the real app, with demo data only, for the store listing. Run on emulators of a phone and two
 * tablet sizes (the store-shots job); they save into the app's files, which the workflow pulls off as an artifact.
 * They also assert the screens are there, so a broken screen cannot be photographed by accident.
 */
class StoreShotsTest {
    @get:Rule val compose = createEmptyComposeRule()
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val context = inst.targetContext

    @org.junit.Before fun onlyForTheStoreJob() {
        org.junit.Assume.assumeTrue(InstrumentationRegistry.getArguments().getString("storeShots") == "true")
        // A slow emulator makes the launcher "not respond"; that dialog must not end up in a store picture.
        shell("settings put global hide_error_dialogs 1")
        // The brand's dark studio look for the listing (the Camera and Capture tabs follow the system).
        shell("cmd uimode night yes")
        shell("am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS")
    }

    private fun shell(cmd: String) {
        val fd = inst.uiAutomation.executeShellCommand(cmd)
        android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).use { it.readBytes() }
    }

    /** The shell writes the picture, so it outlives the app (the test run uninstalls the app and its own files). */
    private fun save(name: String) {
        shell("am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS")
        Thread.sleep(1200)
        val dm = context.resources.displayMetrics
        shell("mkdir -p /sdcard/Download/snapeye-store")
        shell("screencap -p /sdcard/Download/snapeye-store/$name-${dm.widthPixels}x${dm.heightPixels}.png")
    }

    private fun grant(vararg p: String) = p.forEach { runCatching { inst.uiAutomation.grantRuntimePermission(context.packageName, it) } }

    /** Waits until the camera preview has a picture in it (not black); a slow tablet emulator takes a while. */
    private fun awaitPicture() {
        val end = System.currentTimeMillis() + 60_000
        var seen = 0
        while (System.currentTimeMillis() < end) {
            val b = compose.onNodeWithTag("camera-preview").fetchSemanticsNode().boundsInWindow
            val screen = inst.uiAutomation.takeScreenshot()
            // Points across three rows: much of the staged angle is a dark studio.
            val bright = listOf(0.35f, 0.5f, 0.65f).sumOf { row ->
                (1..9).count { i ->
                    seen = screen.getPixel((b.left + b.width * i / 10).toInt(), (b.top + b.height * row).toInt())
                    android.graphics.Color.red(seen) + android.graphics.Color.green(seen) + android.graphics.Color.blue(seen) > 60
                }
            }
            if (bright >= 3) return
            Thread.sleep(1000)
        }
        throw AssertionError("the camera preview stayed black (#" + Integer.toHexString(seen) + ")")
    }

    @Test fun pairingScreen() {
        KeystorePairingStore(context).clear()
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("tab-remote").performClick()
            compose.waitForIdle()
            save("pairing")
        }
    }

    @Test fun remoteControl() {
        // The store-shots job starts a real host with the demo studio, which gives a pairing code when asked.
        val control = InstrumentationRegistry.getArguments().getString("studioControl")?.toInt()
        org.junit.Assume.assumeTrue(control != null)
        val store = KeystorePairingStore(context)
        store.clear()
        kotlinx.coroutines.runBlocking { RemoteModel(store).pairWith(TestComputer(control!!).code()) }
        org.junit.Assert.assertNotNull("paired with the host", store.load())
        try {
            ActivityScenario.launch(MainActivity::class.java).use {
                compose.onNodeWithTag("tab-remote").performClick()
                compose.waitUntil(20_000) { compose.onAllNodesWithTagCount("control-take") > 0 }
                // the pictures from the computer first
                compose.waitUntil(60_000) { compose.onAllNodes(androidx.compose.ui.test.hasTestTag("thumb-demo-two-up"), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }
                Thread.sleep(6_000)
                save("remote")
                if (compose.onAllNodesWithTagCount("titles") > 0) {
                    compose.onNodeWithTag("titles").performScrollTo()
                    compose.waitForIdle()
                    save("remote-mixer")
                }
            }
        } finally {
            store.clear()
        }
    }

    @Test fun phoneCamera() {
        // A staged angle from the demo studio pack instead of the emulator's flat virtual scene, when the job gives one.
        runCatching { inst.context.assets.open("demo-camera.jpg").use { android.graphics.BitmapFactory.decodeStream(it) } }.getOrNull()?.let { bmp ->
            com.blainemiller.snapeye.camera.PhoneCameraService.capturerOverride = { StillCamera(bmp) }
        }
        grant(android.Manifest.permission.CAMERA, android.Manifest.permission.RECORD_AUDIO, android.Manifest.permission.POST_NOTIFICATIONS)
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("start-camera").performClick()
            compose.waitUntil(15_000) { compose.onAllNodesWithTagCount("stop-camera") > 0 }
            compose.waitForIdle()
            awaitPicture()
            // Really connected, to a stand-in for the computer, so the picture shows the phone at work.
            FakeComputer(context).use { computer ->
                val link = com.blainemiller.snapeye.camera.PhoneCameraService.link.value!!
                computer.accept(kotlinx.coroutines.runBlocking { link.answer(computer.offerCode()) })
                compose.waitUntil(40_000) { compose.onAllNodesWithTagCount("sending") > 0 }
                awaitPicture()
                save("camera")
                compose.onNodeWithTag("stop-camera").performClick()
            }
        }
        com.blainemiller.snapeye.camera.PhoneCameraService.capturerOverride = null
    }

    @Test fun aboutAndSupport() {
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("tab-about").performClick()
            runCatching { compose.onNodeWithTag("love-apps").performScrollTo() }   // a tall tablet shows it all already
            compose.waitForIdle()
            save("about-support")
        }
    }

    @Test fun screenCapture() {
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("tab-capture").performClick()
            compose.waitUntil(5_000) { compose.onAllNodesWithTagCount("record") > 0 }
            save("capture")
        }
    }

    /** The player on a recording made by the app's own recorder from the demo studio's pictures. */
    @Test fun recordingPlayer() {
        val frames = listOf("demo-wide.jpg", "demo-camera.jpg", "demo-guest.jpg").mapNotNull { name ->
            runCatching { inst.context.assets.open(name).use { android.graphics.BitmapFactory.decodeStream(it) } }.getOrNull()
        }
        org.junit.Assume.assumeTrue(frames.size == 3)
        val library = Library(context.contentResolver)
        val pending = library.newVideo()
        val recorder = Mp4Recorder(1280, 720, 30, 6_000_000, null, pending.fd.fileDescriptor)
        val surface = recorder.start()
        val start = System.currentTimeMillis()
        while (System.currentTimeMillis() - start < 12_000) {
            val frame = frames[((System.currentTimeMillis() - start) / 4_000).toInt().coerceAtMost(2)]
            val canvas = surface.lockHardwareCanvas()
            canvas.drawBitmap(frame, null, android.graphics.Rect(0, 0, 1280, 720), null)
            surface.unlockCanvasAndPost(canvas)
            Thread.sleep(33)
        }
        recorder.stop()
        surface.release()
        pending.fd.close()
        library.finish(pending.uri)
        try {
            ActivityScenario.launch(MainActivity::class.java).use {
                compose.onNodeWithTag("tab-capture").performClick()
                compose.waitUntil(15_000) { compose.onAllNodesWithTagCount("recording-0") > 0 }
                compose.onNodeWithTag("recording-0").performScrollTo()
                runCatching { compose.waitUntil(15_000) { compose.onAllNodes(androidx.compose.ui.test.hasTestTag("thumbnail"), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() } }
                save("recordings")
                compose.onNodeWithTag("recording-0").performClick()
                compose.waitUntil(15_000) { compose.onAllNodesWithTagCount("mark") > 0 }
                for (at in listOf(2_000f, 6_000f, 10_000f)) {
                    compose.onNodeWithTag("scrub").performSemanticsAction(SemanticsActions.SetProgress) { it(at) }
                    compose.waitForIdle()
                    Thread.sleep(700)
                    compose.onNodeWithTag("mark").performClick()
                }
                compose.onNodeWithTag("save-stills").assertExists()
                Thread.sleep(1500)
                save("player")
            }
        } finally { library.discard(pending.uri) }
    }

    private fun androidx.compose.ui.test.junit4.ComposeTestRule.onAllNodesWithTagCount(tag: String) =
        onAllNodes(androidx.compose.ui.test.hasTestTag(tag)).fetchSemanticsNodes().size
}
