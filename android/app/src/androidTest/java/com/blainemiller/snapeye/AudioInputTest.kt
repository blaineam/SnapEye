@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

package com.blainemiller.snapeye

import android.graphics.Bitmap
import android.graphics.Color
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.audio.AudioInputs
import com.blainemiller.snapeye.camera.PhoneCameraService
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test

/** The microphone is a real choice among what the phone has, remembered, with a level on the live camera. */
class AudioInputTest {
    @get:Rule val compose = createEmptyComposeRule()
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val context = inst.targetContext

    @Before fun clean() { AudioInputs.save(context, null) }
    @After fun restore() { PhoneCameraService.capturerOverride = null; AudioInputs.save(context, null) }

    private fun node(tag: String) = compose.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().isNotEmpty()

    @Test fun theListHasAutomaticThenEveryMicrophoneTheSystemReports() {
        val list = AudioInputs.list(context)
        assertNull("Automatic first", list.first().key)
        assertTrue("every other entry is a real device", list.drop(1).all { it.device != null && it.key != null })
        assertEquals("no duplicates", list.size, list.map { it.key }.distinct().size)
    }

    @Test fun aChoiceIsRememberedAndAMissingMicrophoneFallsBackToAutomatic() {
        val real = AudioInputs.list(context).drop(1).firstOrNull() ?: return   // an emulator with no microphone at all
        AudioInputs.save(context, real.key)
        assertEquals(real.device?.type, AudioInputs.chosen(context)?.type)
        AudioInputs.save(context, AudioInputs.keyOf(999, "not connected"))
        assertNull(AudioInputs.chosen(context))
    }

    @Test fun theLiveCameraShowsAPickerAndAMeter() {
        val card = Bitmap.createBitmap(640, 360, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.BLUE) }
        PhoneCameraService.capturerOverride = { StillCamera(card) }
        listOf(android.Manifest.permission.CAMERA, android.Manifest.permission.RECORD_AUDIO, android.Manifest.permission.POST_NOTIFICATIONS)
            .forEach { runCatching { inst.uiAutomation.grantRuntimePermission(context.packageName, it) } }
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.waitUntil(20_000) { node("start-camera") }
            compose.onNodeWithTag("start-camera").performClick()
            compose.waitUntil(30_000) { node("camera-level") }
            // The camera screen has no scrolling: the Microphone control is on its fixed edge.
            compose.onNodeWithTag("input-picker").performClick()
            compose.waitUntil(10_000) { node("input-0") }
            compose.onNodeWithTag("input-0").performClick()
            assertNull("Automatic is remembered as no choice", AudioInputs.saved(context))
            compose.onNodeWithTag("stop-camera").performClick()
        }
    }
}
