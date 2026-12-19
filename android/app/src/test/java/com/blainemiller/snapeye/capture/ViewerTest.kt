package com.blainemiller.snapeye.capture

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** The recording viewer's arithmetic, and exactly what a delete removes from the thumbnail cache. */
class ViewerTest {
    @get:Rule val tmp = TemporaryFolder()

    // A strip 332 wide has a 300-wide timeline between its two 16-wide ends.
    private val wide = 332f

    @Test fun aTallRecordingGetsManyTilesAndAWideOneFew() {
        assertEquals(14, Viewer.tileCount(300f, 48f, 9f / 19.5f))
        assertEquals(40, Viewer.tileCount(4000f, 48f, 9f / 19.5f))
        assertEquals(4, Viewer.tileCount(300f, 48f, 16f / 9f))
        assertEquals(4, Viewer.tileCount(0f, 48f, 1f))
        assertEquals(4, Viewer.tileCount(300f, 0f, 1f))
        assertEquals(4, Viewer.tileCount(300f, 48f, Float.NaN))
        assertEquals(listOf(750L, 2250L, 3750L, 5250L), Viewer.tileTimes(6000, 4))
        assertTrue(Viewer.tileTimes(3_600_000, 40).zipWithNext().all { (a, b) -> a < b })
        assertEquals(emptyList<Long>(), Viewer.tileTimes(0, 4))
        // A tile that stands for a second shows its very frame; one that stands for a minute, the key frame nearby.
        assertTrue(Viewer.tilesAreExact(5000, 4))
        assertFalse(Viewer.tilesAreExact(600_000, 10))
        assertFalse(Viewer.tilesAreExact(5000, 0))
    }

    @Test fun aPlaceOnTheStripAndAMomentAreTheSameThingBothWays() {
        assertEquals(16f, Viewer.x(0, 6000, wide), 0.01f)
        assertEquals(166f, Viewer.x(3000, 6000, wide), 0.01f)
        assertEquals(316f, Viewer.x(6000, 6000, wide), 0.01f)
        assertEquals(316f, Viewer.x(99_000, 6000, wide), 0.01f)
        for (ms in listOf(0L, 1L, 1234L, 3000L, 5999L, 6000L)) {
            val back = Viewer.time(Viewer.x(ms, 6000, wide), 6000, wide)
            assertTrue("$ms came back as $back", kotlin.math.abs(back - ms) <= 10)   // half a point is 10 ms here
        }
        assertEquals(0L, Viewer.time(-50f, 6000, wide))
        assertEquals(0L, Viewer.time(10f, 6000, wide))
        assertEquals(6000L, Viewer.time(1000f, 6000, wide))
        assertEquals(0L, Viewer.time(100f, 0, wide))
        assertEquals(0L, Viewer.time(10f, 6000, 20f))
        assertEquals(16f, Viewer.x(500, 0, wide), 0.01f)
    }

    @Test fun aTapNearATickMeansThatMarkAndTheNearestWins() {
        val marks = listOf(1000L, 1100L, 4000L)   // the first two are 5 apart on this strip: 66 and 71
        assertEquals(1000L, Viewer.snap(67f, marks, 6000, wide))
        assertEquals(1100L, Viewer.snap(70f, marks, 6000, wide))
        assertEquals(1100L, Viewer.snap(84f, marks, 6000, wide))
        assertEquals(1000L, Viewer.snap(53f, marks, 6000, wide))
        assertNull(Viewer.snap(120f, marks, 6000, wide))
        assertEquals(4000L, Viewer.snap(216f, marks, 6000, wide))
        assertNull(Viewer.snap(100f, emptyList(), 6000, wide))
    }

    @Test fun oneFrameIsTheRecordingsOwn() {
        assertEquals(1000.0 / 30, Viewer.frameMs(30f), 0.001)
        assertEquals(1000.0 / 60, Viewer.frameMs(60f), 0.001)
        assertEquals(1000.0 / 30, Viewer.frameMs(0f), 0.001)
        assertEquals(1000.0 / 30, Viewer.frameMs(Float.NaN), 0.001)
        assertEquals(1000.0 / 120, Viewer.frameMs(1000f), 0.001)
        assertEquals(100.0, Viewer.frameMs(2f), 0.001)
        assertEquals(1033L, Viewer.step(1000, 1, Viewer.frameMs(30f), 6000))
        assertEquals(967L, Viewer.step(1000, -1, Viewer.frameMs(30f), 6000))
        assertEquals(0L, Viewer.step(10, -1, Viewer.frameMs(30f), 6000))
        assertEquals(6000L, Viewer.step(5990, 1, Viewer.frameMs(30f), 6000))
    }

    @Test fun aTrimHandleStopsHalfASecondFromTheOtherWhichNeverMoves() {
        val whole = TrimRange(0, 6000, 6000)
        assertFalse(whole.isCut())
        assertEquals(TrimRange(5500, 6000, 6000), whole.movingStart(5900))
        assertEquals(TrimRange(0, 500, 6000), whole.movingEnd(100))
        assertEquals(TrimRange(2000, 4000, 6000), whole.movingStart(2000).movingEnd(4000))
        assertEquals(TrimRange(2000, 2500, 6000), TrimRange(2000, 4000, 6000).movingEnd(-5))
        assertEquals(TrimRange(3500, 4000, 6000), TrimRange(2000, 4000, 6000).movingStart(99_999))
        assertTrue(whole.movingStart(1).isCut())
        assertEquals(2000L, TrimRange(2000, 4000, 6000).length)
        // Shorter than the least a cut may keep: it keeps itself whole.
        val tiny = TrimRange.of(0, 300, 300)
        assertEquals(tiny, tiny.movingStart(200))
        assertEquals(tiny, tiny.movingEnd(10))
        assertFalse(Viewer.canTrim(999))
        assertTrue(Viewer.canTrim(1000))
    }

    @Test fun onAnHourLongRecordingADragIsCoarseAndANudgeIsOneFrame() {
        val hour = 3_600_000L
        val onePoint = Viewer.time(17f, hour, wide) - Viewer.time(16f, hour, wide)
        assertTrue("one point is $onePoint ms", onePoint > 10_000)
        val range = TrimRange(0, hour, hour)
        val nudged = range.movingEnd(Viewer.step(1_800_000, 1, Viewer.frameMs(30f), hour))
        assertEquals(1_800_033L, nudged.end)
        assertEquals(0L, nudged.start)
    }

    @Test fun aTouchTakesTheHandleItIsNearest() {
        assertEquals(Viewer.Pick.Start, Viewer.pick(20f, 16f, 316f))
        assertEquals(Viewer.Pick.End, Viewer.pick(300f, 16f, 316f))
        assertEquals(Viewer.Pick.None, Viewer.pick(150f, 16f, 316f))
        // Both in reach: the side of the midpoint decides.
        assertEquals(Viewer.Pick.Start, Viewer.pick(105f, 100f, 120f))
        assertEquals(Viewer.Pick.End, Viewer.pick(115f, 100f, 120f))
        // On one another (a long recording's shortest cut is under a point wide): the drag's direction decides.
        assertEquals(Viewer.Pick.Either, Viewer.pick(100f, 100f, 100.2f))
    }

    @Test fun theMarkUnderThePlayheadIsFoundAndOneFurtherAwayIsNot() {
        val marks = Marks().add(5000).add(1000).add(1100)
        assertEquals(listOf(1000L, 5000L), marks.at)
        assertEquals(0, Viewer.markIndex(1000, marks.at, 199))
        assertEquals(0, Viewer.markIndex(1150, marks.at, 199))
        assertEquals(-1, Viewer.markIndex(1300, marks.at, 199))
        assertEquals(1, Viewer.markIndex(5001, marks.at, 199))
        assertEquals(-1, Viewer.markIndex(0, emptyList(), 199))
    }

    @Test fun aPositionReadsToTheTenth() {
        assertEquals("0:00.0", Viewer.clock(0))
        assertEquals("0:03.4", Viewer.clock(3440))
        assertEquals("1:05.0", Viewer.clock(65_000))
        assertEquals("1:02:03", Viewer.clock(3_723_000))
        assertEquals("1:05", Viewer.clock(65_400, tenths = false))
        assertEquals("0:00.0", Viewer.clock(-9))
    }

    @Test fun aRecordingIsNeverCalledByItsFileNameUnlessAPersonNamedIt() {
        assertEquals(Viewer.Title.ScreenRecording, Viewer.title("SnapEye 2026-12-02 at 14.03.09.mp4"))
        assertEquals(Viewer.Title.ScreenRecording, Viewer.title("SnapEye 2026-12-02 at 14.03.09 2.mp4"))
        assertEquals(Viewer.Title.TrimmedCopy, Viewer.title("SnapEye 2026-12-02 at 14.03.09 (trimmed).mp4"))
        assertEquals(Viewer.Title.TrimmedCopy, Viewer.title("SnapEye 2026-12-02 at 14.03.09 (trimmed 3).mp4"))
        assertEquals(Viewer.Title.TrimmedCopy, Viewer.title("SnapEye 2026-12-02 at 14.03.09 (trimmed) 2.mp4"))
        assertEquals(Viewer.Title.Other("SnapEye holiday"), Viewer.title("SnapEye holiday.mp4"))
        assertEquals(Viewer.Title.Other("SnapEye holiday (trimmed)"), Viewer.title("SnapEye holiday (trimmed).mp4"))
    }

    @Test fun trimmedCopiesAreNumberedAndNeverTakeANameInUse() {
        val name = "SnapEye 2026-12-02 at 14.03.09.mp4"
        val first = Viewer.trimmedName(name, emptySet())
        assertEquals("SnapEye 2026-12-02 at 14.03.09 (trimmed).mp4", first)
        val second = Viewer.trimmedName(name, setOf(name, first))
        assertEquals("SnapEye 2026-12-02 at 14.03.09 (trimmed 2).mp4", second)
        assertEquals("SnapEye 2026-12-02 at 14.03.09 (trimmed 3).mp4", Viewer.trimmedName(name, setOf(name, first, second)))
        // A copy of a copy is numbered beside it, without stacking the word.
        assertEquals(second, Viewer.trimmedName(first, setOf(name, first)))
        assertEquals("clip (trimmed).mp4", Viewer.trimmedName("clip", emptySet()))
    }

    @Test fun thePosterIsTheFirstMomentThatIsNotDark() {
        assertEquals(0L, Viewer.posterTime(6000) { false })
        assertEquals(2000L, Viewer.posterTime(6000) { it < 2000 })
        assertEquals(3000L, Viewer.posterTime(6000) { it < 2500 })
        assertEquals(0L, Viewer.posterTime(6000) { true })
        val tried = mutableListOf<Long>()
        assertEquals(0L, Viewer.posterTime(800) { tried += it; true })
        assertEquals(listOf(0L, 500L), tried)
        assertTrue(Viewer.isDark(0.0999))
        assertFalse(Viewer.isDark(0.10))
        assertEquals(0.0, Viewer.luma(IntArray(16) { 0xFF000000.toInt() }), 0.0001)
        assertEquals(1.0, Viewer.luma(IntArray(16) { 0xFFFFFFFF.toInt() }), 0.0001)
        // SnapEye's own dark screen is dark; a mid grey is not.
        assertTrue(Viewer.isDark(Viewer.luma(IntArray(16) { 0xFF0B0D14.toInt() })))
        assertFalse(Viewer.isDark(Viewer.luma(IntArray(16) { 0xFF808080.toInt() })))
    }

    @Test fun theLayoutFollowsTheWindowAndLabelsAreAllOrNothing() {
        val small = Viewer.layout(320f, 568f)
        assertFalse(small.compact)
        assertEquals(304f, small.panelWidth, 0.01f)
        assertEquals(48f, small.stripHeight, 0.01f)
        val sideways = Viewer.layout(568f, 320f)
        assertTrue(sideways.compact)
        assertEquals(44f, sideways.stripHeight, 0.01f)
        assertEquals(44f, sideways.barHeight, 0.01f)
        // Two short rows and the top bar leave most of even the shortest window to the picture.
        assertTrue(320f - (8 + sideways.barHeight) - (8 + 8 + sideways.stripHeight + 8 + sideways.toolbarHeight + 8) > 130f)
        assertFalse(Viewer.layout(375f, 667f).compact)
        assertTrue(Viewer.layout(667f, 375f).compact)
        assertEquals(720f, Viewer.layout(1024f, 1366f).panelWidth, 0.01f)
        assertFalse(Viewer.layout(320f, 1366f).compact)

        val words = listOf(28f, 25f, 58f, 22f, 34f)
        assertFalse(Viewer.labelsFit(words, 288f, extra = 17f))   // one word too wide: none are shown
        assertTrue(Viewer.labelsFit(words, 400f, extra = 17f))
        assertTrue(Viewer.labelsFit(emptyList(), 0f))
    }

    // ---- what Delete removes besides the gallery row

    private fun cacheWith(vararg keys: String): File {
        val cache = tmp.newFolder()
        for (k in keys) {
            val f = Thumbs.folder(cache, k).apply { mkdirs() }
            for (n in listOf("poster.jpg", "poster.txt", "strip-4-0.jpg", "strip-4-1.jpg")) File(f, n).writeText(k)
        }
        return cache
    }

    @Test fun deleteRemovesTheRecordingsOwnThumbnailsAndNoOneElses() {
        // The second key begins with the first: a prefix must never match.
        val mine = Viewer.cacheKey(12, 100, 5)
        val other = Viewer.cacheKey(12, 1000, 5)
        val copy = Viewer.cacheKey(13, 40, 6)
        val cache = cacheWith(mine, other, copy)
        val plan = Thumbs.removal(cache, mine)
        assertEquals(5, plan.size)
        assertTrue(plan.all { it == Thumbs.folder(cache, mine) || it.parentFile == Thumbs.folder(cache, mine) })
        Thumbs.remove(cache, mine)
        assertFalse(Thumbs.folder(cache, mine).exists())
        for (k in listOf(other, copy)) assertEquals(4, Thumbs.folder(cache, k).listFiles()!!.size)
        // Again, on what is already gone: nothing to do, nothing else touched.
        assertEquals(emptyList<File>(), Thumbs.removal(cache, mine))
        Thumbs.remove(cache, mine)
        for (k in listOf(other, copy)) assertEquals(4, Thumbs.folder(cache, k).listFiles()!!.size)
        // A key can never reach outside its own folder.
        assertEquals(emptyList<File>(), Thumbs.removal(cache, ""))
        assertEquals(emptyList<File>(), Thumbs.removal(cache, ".."))
        assertEquals(emptyList<File>(), Thumbs.removal(cache, "$other/../$copy"))
    }

    @Test fun theListsTidyUpRemovesOnlyThumbnailsOfRecordingsThatAreGone() {
        val cache = cacheWith("1-1-1", "2-2-2", "3-3-3")
        Thumbs.sweep(cache, setOf("2-2-2"))
        assertEquals(listOf("2-2-2"), Thumbs.root(cache).list()!!.toList())
        assertEquals(4, Thumbs.folder(cache, "2-2-2").listFiles()!!.size)
        Thumbs.sweep(tmp.newFolder(), setOf("x"))   // no cache yet: nothing to do
    }

    @Test fun onlyTheTwoNewestFilmstripSetsAreKept() {
        val cache = tmp.newFolder()
        val f = Thumbs.folder(cache, "9-9-9").apply { mkdirs() }
        File(f, "poster.jpg").writeText("p")
        for ((age, count) in listOf(4, 8, 12).withIndex()) for (i in 0 until 3) {
            File(f, "strip-$count-$i.jpg").apply { writeText("t"); setLastModified(1_700_000_000_000 + age * 60_000L) }
        }
        Thumbs.pruneStrips(f)
        val left = f.list()!!.sorted()
        assertTrue(left.toString(), left.none { it.startsWith("strip-4-") })
        assertEquals(3, left.count { it.startsWith("strip-8-") })
        assertEquals(3, left.count { it.startsWith("strip-12-") })
        assertTrue(left.contains("poster.jpg"))
    }
}
