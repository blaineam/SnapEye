package com.blainemiller.snapeye

import android.graphics.Color
import android.media.MediaMetadataRetriever
import android.net.Uri
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.capture.Edits
import com.blainemiller.snapeye.capture.Library
import com.blainemiller.snapeye.capture.Mp4Recorder
import com.blainemiller.snapeye.capture.Recording
import com.blainemiller.snapeye.capture.Removal
import com.blainemiller.snapeye.capture.Stamp
import com.blainemiller.snapeye.capture.Viewer
import com.blainemiller.snapeye.ui.PlayerScreen
import com.blainemiller.snapeye.ui.SnapEyeTheme
import com.blainemiller.snapeye.ui.ViewerLook
import java.util.concurrent.atomic.AtomicBoolean
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test

/**
 * The recording viewer on real recordings made by the app's own recorder: it fills the window and never
 * scrolls, opens on a picture and not on the dark lead-in, keeps its place through a turn of the device,
 * marks, trims to a numbered copy, and deletes exactly the recording it asked about. Each test leaves a
 * picture of what it saw with the emulator job's artifact (viewer-*.png).
 */
class RecordingViewerTest {
    @get:Rule val compose = createEmptyComposeRule()
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val context = inst.targetContext
    private val library = Library(context.contentResolver)
    private val made = mutableListOf<Uri>()

    @Before fun settle() {
        ViewerLook.noteMs = Long.MAX_VALUE   // the note stays until replaced, so no test races its timer
        shell("settings put global hide_error_dialogs 1")
        shell("settings put system accelerometer_rotation 0")
        shell("settings put system user_rotation 0")
    }

    @After fun tidy() {
        ViewerLook.noteMs = 5_000
        ViewerLook.playsOnOpen = false
        shell("settings put system user_rotation 0")
        shell("settings put system font_scale 1.0")
        shell("wm size reset")
        shell("wm density reset")
        made.forEach { runCatching { library.discard(it) } }
        // Copies and stills the viewer itself made during the test.
        library.videos().filter { it.addedSec >= started }.forEach { runCatching { library.discard(it.uri) } }
    }

    private val started = System.currentTimeMillis() / 1000

    private fun shell(cmd: String) {
        val fd = inst.uiAutomation.executeShellCommand(cmd)
        android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).use { it.readBytes() }
    }

    /**
     * A picture of what is on screen, kept with the job's artifact. It is taken once the filmstrip's pictures are in (a slow
     * emulator draws them long after the panel is up), so the strip is a strip of pictures and not a grey bar.
     * [still] is false while the recording plays: nothing waits for the screen to be at rest then.
     */
    private fun save(name: String, still: Boolean = true) {
        if (still) {
            compose.waitForIdle()
            if (count("scrub") > 0 && count("tiles-loaded") == 0) runCatching { compose.waitUntil(90_000) { count("tiles-loaded") > 0 } }
        }
        Thread.sleep(if (still) 1200L else 300L)
        val dm = context.resources.displayMetrics
        shell("mkdir -p /sdcard/Download/snapeye-store")
        shell("screencap -p /sdcard/Download/snapeye-store/$name-${dm.widthPixels}x${dm.heightPixels}.png")
    }

    /** A recording [seconds] long: SnapEye's dark screen for [darkMs], then a new bright colour each second. */
    private fun recording(seconds: Int, width: Int = 640, height: Int = 360, darkMs: Long = 0): Recording {
        val p = library.newVideo()
        made += p.uri
        val rec = Mp4Recorder(width, height, 30, 2_000_000, SineSource(), p.fd.fileDescriptor)
        val surface = rec.start()
        // No white: a white picture turns the floating panels flat grey in the pictures, and hides a poster on a white card.
        val bright = listOf(Color.GREEN, Color.rgb(90, 140, 255), Color.CYAN, Color.MAGENTA, Color.rgb(255, 120, 120))
        val begin = System.currentTimeMillis()
        while (true) {
            val t = System.currentTimeMillis() - begin
            if (t >= seconds * 1000L) break
            val c = surface.lockHardwareCanvas()
            c.drawColor(if (t < darkMs) Color.rgb(0x0B, 0x0D, 0x14) else bright[((t - darkMs) / 1000).toInt() % bright.size])
            surface.unlockCanvasAndPost(c)
            Thread.sleep(33)
        }
        rec.stop()
        surface.release()
        p.fd.close()
        library.finish(p.uri)
        return row(p.uri)
    }

    private fun row(uri: Uri): Recording {
        val end = System.currentTimeMillis() + 15_000
        while (System.currentTimeMillis() < end) {
            library.videos().firstOrNull { it.uri == uri && it.durationMs > 0 }?.let { return it }
            Thread.sleep(200)
        }
        return library.videos().first { it.uri == uri }
    }

    private fun duration(uri: Uri): Long = MediaMetadataRetriever().run {
        try { setDataSource(context, uri); extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)!!.toLong() } finally { release() }
    }

    // While the activity is being made again (a turn of the device) there is, for a moment, nothing to search.
    @Volatile private var lastError: Throwable? = null
    private fun count(tag: String): Int =
        runCatching { compose.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().size }.onFailure { lastError = it }.getOrDefault(0)

    /** What was on screen and what the app was doing, for a wait that ran out: a picture too, kept with the job's artifact. */
    private fun whatHappened(waitedFor: String): String {
        val main = android.os.Looper.getMainLooper().thread.stackTrace.take(30).joinToString("\n    ")
        runCatching {
            shell("mkdir -p /sdcard/Download/snapeye-store")
            shell("screencap -p /sdcard/Download/snapeye-store/viewer-failed-${waitedFor.replace(Regex("[^a-z0-9-]"), "")}.png")
        }
        val tags = runCatching {
            compose.onAllNodes(androidx.compose.ui.test.SemanticsMatcher("has a tag") { it.config.getOrNull(SemanticsProperties.TestTag) != null })
                .fetchSemanticsNodes().map { it.config[SemanticsProperties.TestTag] }.toString()
        }.getOrElse { "could not be read: $it" }
        return "waited for $waitedFor\n  on screen: $tags\n  last error: ${lastError?.let { it.toString().take(1500) }}\n  main thread:\n    $main"
    }
    private fun sideways(): Boolean = runCatching { bounds("player-root").let { it.width > it.height } }.getOrDefault(false)
    private fun upright(): Boolean = runCatching { bounds("player-root").let { it.height > it.width } }.getOrDefault(false)
    private fun progress(tag: String): Float =
        compose.onNodeWithTag(tag).fetchSemanticsNode().config.getOrNull(SemanticsProperties.ProgressBarRangeInfo)?.current ?: -1f
    private fun await(tag: String, ms: Long = 30_000) {
        lastError = null
        try {
            compose.waitUntil(ms) { count(tag) > 0 }
        } catch (e: androidx.compose.ui.test.ComposeTimeoutException) {
            throw AssertionError(whatHappened(tag), e)
        }
    }
    private fun bounds(tag: String): Rect = compose.onNodeWithTag(tag).fetchSemanticsNode().boundsInWindow
    private fun text(tag: String): String =
        compose.onNodeWithTag(tag).fetchSemanticsNode().config.getOrNull(SemanticsProperties.Text)?.joinToString("") { it.text }.orEmpty()
    private fun described(tag: String): String =
        compose.onNodeWithTag(tag).fetchSemanticsNode().config.getOrNull(SemanticsProperties.ContentDescription)?.joinToString(" ").orEmpty()
    private fun seek(ms: Float) {
        compose.onNodeWithTag("scrub").performSemanticsAction(SemanticsActions.SetProgress) { it(ms) }
        compose.waitForIdle()
    }

    private val tools = listOf("player-back", "play", "frame-back", "frame-forward", "scrub", "share-video", "mark", "save-frame", "trim", "delete-recording")

    /** Every control is on screen, inside the window, and nothing in the viewer can scroll. */
    private fun assertEverythingFitsWithoutScrolling() {
        val root = bounds("player-root")
        for (tag in tools) {
            compose.onNodeWithTag(tag).assertIsDisplayed()
            val b = bounds(tag)
            assertTrue("$tag $b lies inside $root", b.left >= root.left - 1 && b.right <= root.right + 1 && b.top >= root.top - 1 && b.bottom <= root.bottom + 1)
        }
        assertEquals("nothing scrolls", 0, compose.onAllNodes(hasScrollAction() and hasAnyAncestor(hasTestTag("player-root"))).fetchSemanticsNodes().size)
        // The top bar and the bottom panel float clear of one another.
        assertTrue(bounds("player-top-bar").bottom < bounds("player-bottom-panel").top)
        // Delete stands apart from its neighbour.
        assertTrue("delete does not touch trim", bounds("delete-recording").left > bounds("trim").right + 8)
    }

    /** The middle of the screen shows a picture, not black: the proof for "the preview is not a playback fault". */
    private fun awaitAPictureInTheMiddle() {
        val end = System.currentTimeMillis() + 20_000
        var luma = 0.0
        while (System.currentTimeMillis() < end) {
            val shot = inst.uiAutomation.takeScreenshot()
            if (shot != null) {
                luma = Viewer.luma(intArrayOf(shot.getPixel(shot.width / 2, shot.height / 2)))
                shot.recycle()
                if (!Viewer.isDark(luma)) return
            }
            Thread.sleep(300)
        }
        throw AssertionError("the middle of the viewer stayed dark (luma $luma)")
    }

    /**
     * Beside the picture the viewer is black. Whatever is behind the viewer's window is light in these tests
     * (the app's own page, or an empty one), so anything showing through is seen here.
     */
    private fun awaitBlackAt(x: Float, y: Float, where: String) {
        val end = System.currentTimeMillis() + 10_000
        var luma = 1.0
        while (System.currentTimeMillis() < end) {
            val shot = inst.uiAutomation.takeScreenshot()
            if (shot != null) {
                luma = Viewer.luma(intArrayOf(shot.getPixel((shot.width * x).toInt(), (shot.height * y).toInt())))
                shot.recycle()
                if (luma < 0.03) return
            }
            Thread.sleep(300)
        }
        throw AssertionError("$where is not black (luma $luma): what is behind the viewer shows through")
    }

    private fun host(r: Recording, onDeleted: () -> Unit = {}): ActivityScenario<ComponentActivity> =
        ActivityScenario.launch(ComponentActivity::class.java).onActivity { a ->
            // In the window the app itself shows it in, so the pictures are what a person sees.
            a.setContent { SnapEyeTheme { com.blainemiller.snapeye.ui.ViewerDialog(onClose = {}) { PlayerScreen(r, onDeleted = onDeleted) {} } } }
        }

    /** The viewer's own window, without the rest of the app around it. */
    @Test fun theViewerOpensInAWindowOfItsOwn() {
        val wide = recording(2)
        ActivityScenario.launch(ComponentActivity::class.java).onActivity { a ->
            a.setContent { SnapEyeTheme { com.blainemiller.snapeye.ui.ViewerDialog(onClose = {}) { PlayerScreen(wide) {} } } }
        }.use {
            await("scrub")
            assertEverythingFitsWithoutScrolling()
        }
    }

    @Test fun theViewerFillsTheWindowOpensOnAPictureAndSurvivesATurn() {
        val tall = recording(5, width = 360, height = 800, darkMs = 2000)
        ActivityScenario.launch(MainActivity::class.java).use {
            compose.onNodeWithTag("tab-capture").performClick()
            await("recording-0")
            // The newest recording's own row gets its picture (the first moment that is not dark).
            compose.waitUntil(60_000) {
                compose.onAllNodes(hasTestTag("thumbnail") and hasAnyAncestor(hasTestTag("recording-0")), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
            }
            // The recordings are below the controls on a small phone: bring the newest into view.
            compose.onNodeWithTag("recording-0").performScrollTo()
            compose.waitForIdle()
            save("viewer-list")
            // Delete from the list asks first, in the list's own look; Cancel keeps the recording.
            compose.onNodeWithTag("delete-recording-0").performClick()
            await("confirm-delete-row", 10_000)
            save("viewer-list-delete-confirm")
            compose.onNodeWithTag("cancel-delete").performClick()
            compose.waitUntil(5_000) { count("confirm-delete-row") == 0 }
            compose.onNodeWithTag("recording-0").performClick()
            await("scrub")

            // The app's own tab bar is covered, the picture is as tall as the window, and everything fits.
            val root = bounds("player-root")
            val video = bounds("player-video")
            assertTrue("the tall picture $video is as tall as the window $root", kotlin.math.abs(video.height - root.height) <= 2f)
            assertTrue(video.width < root.width)
            assertEverythingFitsWithoutScrolling()

            // It opens past the dark lead-in, on a picture.
            assertFalse("opened at ${text("position")}", text("position").startsWith("0:00.0"))
            awaitAPictureInTheMiddle()
            awaitBlackAt(0.012f, 0.5f, "the strip beside the tall picture")
            save("viewer-tall-open")

            // One tap puts the controls away; the picture does not move. Another brings them back.
            compose.onNodeWithTag("player-surface").performClick()
            compose.waitUntil(5_000) { count("player-back") == 0 }
            assertEquals(0, count("delete-recording"))
            assertEquals(video, bounds("player-video"))
            save("viewer-chrome-hidden")
            compose.onNodeWithTag("player-surface").performClick()
            await("player-back", 5_000)

            // Marks: a tick each, the tick jumps to its mark, and on a mark the button takes it away.
            for (at in listOf(1000f, 3000f, 4500f)) { seek(at); compose.onNodeWithTag("mark").performClick() }
            assertEquals(context.getString(R.string.viewer_marked, "0:04.5"), text("player-message"))
            await("mark-2", 5_000)
            val strip = bounds("scrub")
            val tick = bounds("mark-0").center.x
            assertTrue("the first tick is a fifth of the way along", tick > strip.left + strip.width * 0.1f && tick < strip.left + strip.width * 0.35f)
            seek(2000f)
            assertEquals(context.getString(R.string.stills_mark), described("mark"))
            compose.onNodeWithTag("mark-0").performClick()
            compose.waitUntil(5_000) { text("position").startsWith("0:01.0") }
            assertEquals(context.getString(R.string.viewer_remove_mark), described("mark"))
            await("save-stills", 5_000)
            // Over a lit picture and on a mark, so the Mark button is shown in its selected state over a real colour.
            seek(3000f)
            compose.waitUntil(5_000) { described("mark") == context.getString(R.string.viewer_remove_mark) }
            save("viewer-marks")
            compose.onNodeWithTag("mark").performClick()
            compose.waitUntil(5_000) { count("mark-2") == 0 }
            assertEquals(context.getString(R.string.viewer_mark_removed), text("player-message"))
            assertEquals(1, count("mark-1"))

            // One frame forward and back.
            seek(2000f)
            compose.onNodeWithTag("frame-forward").performClick()
            compose.waitForIdle()
            val stepped = progress("scrub")
            assertTrue("one frame on from 2000 is $stepped", stepped > 2000f && stepped <= 2110f)
            compose.onNodeWithTag("frame-back").performClick()
            compose.waitForIdle()
            assertTrue("and one frame back is ${progress("scrub")}", kotlin.math.abs(progress("scrub") - 2000f) <= 2f)

            // Turned on its side the viewer is still open, with its marks, and still fits without scrolling.
            shell("settings put system user_rotation 1")
            compose.waitUntil(30_000) { sideways() }
            await("scrub")
            await("mark-1", 10_000)
            assertEquals(0, count("mark-2"))
            assertTrue(text("position").startsWith("0:02.0"))
            assertEverythingFitsWithoutScrolling()
            save("viewer-tall-landscape")
            shell("settings put system user_rotation 0")
            compose.waitUntil(30_000) { upright() }

            // Done closes it and the list is there again.
            await("player-back")
            compose.onNodeWithTag("player-back").performClick()
            compose.waitUntil(10_000) { count("player-root") == 0 }
            await("recording-0")
        }
        assertTrue("viewing changes nothing", library.videos().any { it.uri == tall.uri })
    }

    @Test fun aRecordingOpenedToWatchPlaysByItselfFromItsStart() {
        ViewerLook.playsOnOpen = true
        host(recording(4)).use {
            await("play")
            // Nothing is pressed: the playhead runs along the strip to the end, and there Play is offered again.
            compose.waitUntil(30_000) { progress("scrub") > 1200f }
            compose.waitUntil(30_000) { described("play") == context.getString(R.string.player_play) }
        }
    }

    @Test fun trimSavesANumberedCopyThatStartsWhereTheHandleRestsAndCancelSavesNothing() {
        val wide = recording(5)
        val before = library.videos().size
        host(wide).use {
            await("scrub")
            val root = bounds("player-root")
            val video = bounds("player-video")
            assertTrue("the wide picture $video is as wide as the window $root", kotlin.math.abs(video.width - root.width) <= 2f)
            assertTrue(text("position").startsWith("0:00.0"))   // bright from its first frame: it opens at the start
            awaitAPictureInTheMiddle()
            awaitBlackAt(0.5f, 0.25f, "the band above the wide picture")
            save("viewer-wide-open")

            // Playing: the playhead runs along the strip, and pausing leaves it where it stopped.
            compose.onNodeWithTag("play").performClick()
            compose.waitUntil(30_000) { progress("scrub") > 1200f }
            save("viewer-playing", still = false)
            compose.onNodeWithTag("play").performClick()
            compose.waitUntil(10_000) { described("play") == context.getString(R.string.player_play) }

            compose.onNodeWithTag("trim").performClick()
            await("save-trim", 5_000)
            compose.onNodeWithTag("save-trim").assertIsNotEnabled()
            val whole = text("trim-length")
            assertTrue(whole.isNotEmpty())
            // The screen says the original is kept (in a short window, in the row between Cancel and Save).
            assertEquals(context.getString(R.string.viewer_original_kept), text("trim-original"))
            assertEquals(0, count("player-back"))
            assertEquals(0, count("delete-recording"))
            compose.onNodeWithTag("trim-start").performSemanticsAction(SemanticsActions.SetProgress) { it(2300f) }
            compose.onNodeWithTag("trim-end").performSemanticsAction(SemanticsActions.SetProgress) { it(4000f) }
            compose.waitForIdle()
            compose.onNodeWithTag("save-trim").assertIsEnabled()
            assertTrue("the kept length follows the handles: ${text("trim-length")}", text("trim-length") != whole)
            save("viewer-trim")
            compose.onNodeWithTag("trim-cancel").performClick()
            await("delete-recording", 5_000)
            assertEquals("Cancel saves nothing", before, library.videos().size)

            compose.onNodeWithTag("trim").performClick()
            await("save-trim", 5_000)
            compose.onNodeWithTag("trim-start").performSemanticsAction(SemanticsActions.SetProgress) { it(2300f) }
            compose.onNodeWithTag("trim-end").performSemanticsAction(SemanticsActions.SetProgress) { it(4000f) }
            // The start comes to rest on the key frame the copy will really begin with.
            val key = Edits.keyFrame(context, wide.uri, 2300)
            assertNotNull(key)
            compose.waitUntil(10_000) { stateOf("trim-start") == Viewer.clock(key!!) }
            compose.onNodeWithTag("save-trim").performClick()
            compose.waitUntil(60_000) { library.videos().size == before + 1 && count("delete-recording") > 0 }
            val copy = library.videos().first { it.uri != wide.uri && it.addedSec >= wide.addedSec && Viewer.title(it.name) == Viewer.Title.TrimmedCopy }
            assertTrue(copy.name, copy.name.endsWith(" (trimmed).mp4"))
            val length = duration(copy.uri)
            assertTrue("the copy is $length ms, from $key to 4000", kotlin.math.abs(length - (4000 - key!!)) <= 300)
            assertTrue(text("player-message"), text("player-message").isNotEmpty())
            save("viewer-trim-saved")
            // Again: a second copy beside the first, which is not replaced; the original is untouched.
            val second = Edits.trim(context, wide.uri, 0, 1500)
            made += second
            assertTrue(library.name(second), library.name(second)!!.endsWith(" (trimmed 2).mp4"))
            assertEquals(length, duration(copy.uri))
            assertTrue(kotlin.math.abs(duration(wide.uri) - wide.durationMs) <= 200)
        }
    }

    private fun stateOf(tag: String): String =
        compose.onNodeWithTag(tag).fetchSemanticsNode().config.getOrNull(SemanticsProperties.StateDescription).orEmpty()

    @Test fun deleteAsksFirstAndRemovesExactlyTheRecordingItAskedAbout() {
        val mine = recording(3)
        val copy = Edits.trim(context, mine.uri, 0, 1500).also { made += it }
        val deleted = AtomicBoolean(false)
        host(mine, onDeleted = { deleted.set(true) }).use {
            await("scrub")
            compose.onNodeWithTag("delete-recording").performClick()
            await("confirm-delete", 10_000)
            val question = text("delete-text")
            assertTrue(question, question.startsWith(context.getString(R.string.viewer_described_screen, "").trim()))
            assertFalse("as a sentence, not a comma-joined list: $question", question.contains(context.getString(R.string.viewer_screen_recording) + ","))
            assertEquals(question, context.getString(R.string.player_delete_text, question.substringBefore(" will be removed")))
            save("viewer-delete-confirm")
            // Cancel keeps everything.
            compose.onNodeWithTag("cancel-delete").performClick()
            compose.waitUntil(5_000) { count("confirm-delete") == 0 }
            assertTrue(library.videos().any { it.uri == mine.uri })
            assertFalse(deleted.get())
            await("scrub")

            // Asked again; a newer recording arrives while the question is up; the answer still means the first.
            compose.onNodeWithTag("delete-recording").performClick()
            await("confirm-delete", 10_000)
            val newer = recording(1)
            compose.onNodeWithTag("confirm-delete").performClick()
            compose.waitUntil(30_000) { deleted.get() }
            val left = library.videos().map { it.uri }
            assertFalse("the recording is gone", mine.uri in left)
            assertTrue("its trimmed copy is a recording of its own and stays", copy in left)
            assertTrue("the newer recording stays", newer.uri in left)
        }
    }

    @Test fun aRowThatChangedIsLeftAloneAndUnfinishedFilesAreNeverListed() {
        val r = recording(1)
        assertEquals(Removal.Changed, library.remove(r.uri, Stamp(1, 1)))
        assertTrue(library.videos().any { it.uri == r.uri })
        assertEquals(Removal.Done, library.remove(r.uri, library.stamp(r.uri)))
        assertTrue(library.videos().none { it.uri == r.uri })
        assertEquals("already gone counts as deleted", Removal.Done, library.remove(r.uri, null))

        val unfinished = library.newVideo()
        try {
            assertTrue("a file still being written is not listed", library.videos().none { it.uri == unfinished.uri })
        } finally {
            unfinished.fd.close()
            library.discard(unfinished.uri)
        }
    }

    @Test fun aBrokenRecordingSaysSoAndCanStillBeDeleted() {
        val p = library.newVideo()
        made += p.uri
        p.fd.close()
        library.finish(p.uri)
        val broken = library.videos().first { it.uri == p.uri }
        val deleted = AtomicBoolean(false)
        host(broken, onDeleted = { deleted.set(true) }).use {
            await("player-unplayable")
            assertEquals(0, count("play"))
            assertEquals(0, count("trim"))
            assertEquals(0, count("scrub"))
            compose.onNodeWithTag("delete-recording").assertIsDisplayed().assertIsEnabled()
            save("viewer-unplayable")
            compose.onNodeWithTag("delete-recording").performClick()
            await("confirm-delete", 10_000)
            compose.onNodeWithTag("confirm-delete").performClick()
            compose.waitUntil(30_000) { deleted.get() }
            assertTrue(library.videos().none { it.uri == p.uri })
        }
    }

    /** A wide window (a tablet): the panels keep their width and sit in the middle, and everything still fits. */
    @Test fun onATabletTheViewerIsCentredAndEverythingFits() {
        shell("wm size 1600x2560")
        shell("wm density 320")   // 800 dp wide
        val wide = recording(3)
        host(wide).use {
            await("scrub")
            compose.waitUntil(30_000) { upright() }
            // Before Android 15 a dialog window keeps its phone-sized width when the display is resized, so the wide layout can only be
            // seen from Android 15 (the limit is in the spec); the check is skipped there rather than passed on a window that is not wide.
            val wideWindow = try { compose.waitUntil(10_000) { bounds("player-root").width > 1000f }; true } catch (e: androidx.compose.ui.test.ComposeTimeoutException) { false }
            org.junit.Assume.assumeTrue("the window did not widen (before Android 15)", wideWindow)
            assertEverythingFitsWithoutScrolling()
            val root = bounds("player-root")
            val panel = bounds("player-bottom-panel")
            val most = Viewer.PANEL_MAX * context.resources.displayMetrics.density
            assertTrue("the panel keeps its width ($panel against $most)", panel.width <= most + 2f)
            assertTrue("and is centred ($panel in $root)", kotlin.math.abs((panel.left + panel.right) / 2 - (root.left + root.right) / 2) <= 3f)
            val bar = bounds("player-top-bar")
            assertTrue("the top bar keeps its width too ($bar against $most)", bar.width <= most + 2f)
            assertTrue("and is centred ($bar in $root)", kotlin.math.abs((bar.left + bar.right) / 2 - (root.left + root.right) / 2) <= 3f)
            save("viewer-tablet")
        }
    }

    /** The system's largest text: nothing scrolls and every control is still there and inside the window. */
    @Test fun atALargeTextSizeEverythingStillFits() {
        shell("settings put system font_scale 1.5")
        val tall = recording(5, width = 360, height = 800, darkMs = 2000)
        host(tall).use {
            await("scrub")
            assertEverythingFitsWithoutScrolling()
            save("viewer-large-text")
        }
    }

    private fun hostIn(r: Recording, language: String): ActivityScenario<ComponentActivity> =
        ActivityScenario.launch(ComponentActivity::class.java).onActivity { a ->
            // The activity itself speaks the language, so every string (the dialog's too) is looked up in it.
            val config = android.content.res.Configuration(a.resources.configuration).apply { setLocale(java.util.Locale.forLanguageTag(language)) }
            @Suppress("DEPRECATION") a.resources.updateConfiguration(config, a.resources.displayMetrics)
            a.setContent { SnapEyeTheme { com.blainemiller.snapeye.ui.ViewerDialog(onClose = {}) { PlayerScreen(r) {} } } }
        }

    /** Other languages' words are longer or shorter: everything still fits, and the new words are said in them. */
    @Test fun theViewerSpeaksOtherLanguagesAndStillFits() {
        val tall = recording(5, width = 360, height = 800, darkMs = 2000)
        for (language in listOf("de", "ja")) {
            val config = android.content.res.Configuration(context.resources.configuration).apply { setLocale(java.util.Locale.forLanguageTag(language)) }
            val words = context.createConfigurationContext(config)
            assertTrue("$language has its own words", words.getString(R.string.viewer_original_kept) != context.getString(R.string.viewer_original_kept))
            hostIn(tall, language).use {
                await("scrub")
                assertEverythingFitsWithoutScrolling()
                save("viewer-$language-tall-open")
                compose.onNodeWithTag("trim").performClick()
                await("trim-original", 5_000)
                assertEquals(words.getString(R.string.viewer_original_kept), text("trim-original"))
                save("viewer-$language-trim")
                compose.onNodeWithTag("trim-cancel").performClick()
                await("delete-recording", 5_000)
                compose.onNodeWithTag("delete-recording").performClick()
                await("confirm-delete", 10_000)
                // The date goes where the language puts it (after the words in Japanese), so check the words either side of it.
                val template = words.getString(R.string.viewer_described_screen, "\u0000").split('\u0000')
                assertTrue(text("delete-text"), text("delete-text").startsWith(template[0]) && text("delete-text").contains(template[1].trim()))
                save("viewer-$language-delete-confirm")
                compose.onNodeWithTag("cancel-delete").performClick()
                compose.waitUntil(5_000) { count("confirm-delete") == 0 }
            }
        }
    }
}
