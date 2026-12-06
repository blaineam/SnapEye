package com.blainemiller.snapeye

import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.remote.PairingLink
import com.blainemiller.snapeye.remote.PrefsPairingStore
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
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

    @Test fun pairingScreen() {
        PrefsPairingStore(context).clear()
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("tab-remote").performClick()
            compose.onNodeWithTag("paste-field").performTextInput("http://192.168.1.20:7878/?t=demo-pairing-token")
            compose.waitForIdle()
            save("pairing")
        }
    }

    @Test fun remoteControl() {
        val args = InstrumentationRegistry.getArguments()
        val realBase = args.getString("remoteBase")
        // With a real host (the store-shots job starts one with the demo studio), pair with it; otherwise a fake.
        val server = if (realBase != null) null else MockWebServer().apply {
            dispatcher = object : Dispatcher() {
                override fun dispatch(request: RecordedRequest) = MockResponse().addHeader("Content-Type", "application/json").setBody(
                    """{"title":"SnapEye on Studio PC","status":"Ready","live":false,"controls":[
                        {"id":"take","label":"Take a screenshot","primary":true},
                        {"id":"region","label":"Capture an area"},
                        {"id":"record","label":"Start recording","active":false}]}""")
            }
            start()
        }
        try {
            val link = if (realBase != null) PairingLink(realBase, args.getString("remoteToken")!!) else PairingLink("http://127.0.0.1:${server!!.port}", "demo")
            PrefsPairingStore(context).save(link)
            ActivityScenario.launch(MainActivity::class.java).use {
                compose.onNodeWithTag("tab-remote").performClick()
                compose.waitUntil(20_000) { compose.onAllNodesWithTagCount("control-take") > 0 }
                save("remote")
            }
        } finally {
            PrefsPairingStore(context).clear()
            server?.shutdown()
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
            compose.onNodeWithTag("offer-field").performTextInput("snapeye-link-from-your-computer")
            compose.waitForIdle()
            save("camera")
            compose.onNodeWithTag("stop-camera").performClick()
        }
        com.blainemiller.snapeye.camera.PhoneCameraService.capturerOverride = null
    }

    @Test fun aboutAndSupport() {
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("tab-about").performClick()
            compose.onNodeWithTag("love-apps").performScrollTo()
            compose.waitForIdle()
            save("about-support")
        }
    }

    @Test fun screenCapture() {
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("tab-capture").performClick()
            compose.waitUntil(5_000) { compose.onAllNodesWithTagCount("allow-capture") > 0 }
            save("capture")
        }
    }

    private fun androidx.compose.ui.test.junit4.ComposeTestRule.onAllNodesWithTagCount(tag: String) =
        onAllNodes(androidx.compose.ui.test.hasTestTag(tag)).fetchSemanticsNodes().size
}
