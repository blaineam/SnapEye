@file:Suppress("DEPRECATION") // the v1 compose rule; only RealStudioTest needs the v2 rule (see CHANGELOG)

package com.blainemiller.snapeye

import android.graphics.BitmapFactory
import android.graphics.Color
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.provider.MediaStore
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.capture.Edits
import com.blainemiller.snapeye.capture.Library
import com.blainemiller.snapeye.capture.Mp4Recorder
import com.blainemiller.snapeye.ui.PlayerScreen
import com.blainemiller.snapeye.ui.SnapEyeTheme
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/** A real recording made by the app's own recorder: it is listed, cut into a copy, and gives full-size stills. */
class RecordingEditsTest {
    @get:Rule val compose = createComposeRule()
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val library = Library(context.contentResolver)
    private val made = mutableListOf<Uri>()

    @After fun tidy() = made.forEach { runCatching { library.discard(it) } }

    private fun recording(seconds: Int): Uri {
        val p = library.newVideo()
        made += p.uri
        val rec = Mp4Recorder(640, 360, 30, 2_000_000, SineSource(), p.fd.fileDescriptor)
        val surface = rec.start()
        val end = System.currentTimeMillis() + seconds * 1000L
        var i = 0
        while (System.currentTimeMillis() < end) {
            val c = surface.lockHardwareCanvas()
            c.drawColor(Color.HSVToColor(floatArrayOf((i * 9 % 360).toFloat(), 1f, 1f)))
            surface.unlockCanvasAndPost(c)
            i++
            Thread.sleep(33)
        }
        rec.stop()
        surface.release()
        p.fd.close()
        library.finish(p.uri)
        return p.uri
    }

    private fun duration(uri: Uri): Long = MediaMetadataRetriever().run {
        try { setDataSource(context, uri); extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)!!.toLong() } finally { release() }
    }

    private fun pictures(): Int = context.contentResolver.query(
        MediaStore.Images.Media.EXTERNAL_CONTENT_URI, arrayOf(MediaStore.MediaColumns._ID), null, null, null,
    )!!.use { it.count }

    @Test fun aTrimIsAShorterCopyAndTheOriginalStays() {
        val original = recording(5)
        assertTrue(library.videos().any { it.uri == original && it.durationMs > 3000 })
        val length = duration(original)
        val head = Edits.trim(context, original, 0, 2000).also { made += it }
        val tail = Edits.trim(context, original, 3000, length).also { made += it }
        assertTrue("head ${duration(head)}", duration(head) in 1200..2600)
        assertTrue("tail ${duration(tail)} of $length", duration(tail) in 500 until length - 800)
        assertEquals(length, duration(original))
    }

    @Test fun markedMomentsBecomeFullSizePictures() {
        val original = recording(3)
        val stills = Edits.stills(context, original, listOf(200L, 1400L, 2500L)).also { made += it }
        assertEquals(3, stills.size)
        val colours = stills.map { uri ->
            val b = context.contentResolver.openInputStream(uri)!!.use { BitmapFactory.decodeStream(it) }
            assertEquals(640, b.width)
            assertEquals(360, b.height)
            b.getPixel(320, 180)
        }
        assertTrue("different moments: $colours", colours.toSet().size > 1)
    }

    @Test fun aRecordingIsListedWithItsPicture() {
        recording(2)
        compose.setContent { SnapEyeTheme { com.blainemiller.snapeye.ui.CaptureScreen() } }
        compose.waitUntil(30_000) {
            compose.onAllNodes(androidx.compose.ui.test.hasTestTag("thumbnail"), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
        }
    }

    /**
     * The question belongs to the recording it was asked about, not to a place in the list: a newer recording
     * that arrives while the question is up is not the one that goes.
     */
    @Test fun aRecordingCanBeDeletedFromTheList() {
        val uri = recording(2)
        compose.setContent { SnapEyeTheme { com.blainemiller.snapeye.ui.CaptureScreen() } }
        compose.waitUntil(30_000) { compose.onAllNodes(androidx.compose.ui.test.hasTestTag("delete-recording-0")).fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithTag("delete-recording-0").performClick()
        compose.waitUntil(30_000) { compose.onAllNodes(androidx.compose.ui.test.hasTestTag("confirm-delete-row")).fetchSemanticsNodes().isNotEmpty() }
        val newer = recording(1)
        compose.onNodeWithTag("confirm-delete-row").performClick()
        compose.waitUntil(30_000) { library.videos().none { it.uri == uri } }
        assertTrue("the newer recording stays", library.videos().any { it.uri == newer })
    }

    @Test fun thePlayerMarksTwoMomentsAndSavesThemTogether() {
        val original = recording(3)
        val row = library.videos().first { it.uri == original }
        val before = pictures()
        compose.setContent { SnapEyeTheme { PlayerScreen(row) {} } }
        compose.waitUntil(30_000) { compose.onAllNodes(androidx.compose.ui.test.hasTestTag("scrub")).fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithTag("scrub").performSemanticsAction(SemanticsActions.SetProgress) { it(500f) }
        compose.onNodeWithTag("mark").performClick()
        compose.onNodeWithTag("scrub").performSemanticsAction(SemanticsActions.SetProgress) { it(2000f) }
        compose.waitForIdle()
        Thread.sleep(800)
        compose.onNodeWithTag("mark").performClick()
        compose.onNodeWithTag("save-stills").performClick()
        compose.waitUntil(20_000) { pictures() >= before + 2 }
        context.contentResolver.query(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, arrayOf(MediaStore.MediaColumns._ID), null, null, "${MediaStore.MediaColumns._ID} DESC")!!
            .use { c -> var n = 0; while (c.moveToNext() && n < 2) { made += android.content.ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, c.getLong(0)); n++ } }
    }
}
