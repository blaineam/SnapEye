package com.blainemiller.snapeye.capture

import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.roundToLong

/**
 * The recording viewer's arithmetic, with no screen types in it (design/RECORDING-VIEWER.md, section 9).
 * Times are milliseconds; lengths are in whatever unit the caller draws in.
 */
object Viewer {
    const val MIN_TILES = 4
    const val MAX_TILES = 40

    /** The timeline is inset by a trim handle's width at each end, in every mode, so nothing jumps on entering Trim. */
    const val INSET = 16f

    /** A tap this near a mark's tick lands exactly on the mark. */
    const val SNAP = 14f

    /** A trim handle is taken by a touch within this distance of its inner edge. */
    const val REACH = 22f

    // ---- the filmstrip

    fun tileCount(width: Float, height: Float, aspect: Float): Int {
        if (!(width > 0f) || !(height > 0f) || !(aspect > 0f)) return MIN_TILES
        val n = ceil(width / (height * aspect))
        return if (n.isNaN() || n > MAX_TILES) MAX_TILES else n.toInt().coerceIn(MIN_TILES, MAX_TILES)
    }

    /** The moment each tile shows: the middle of its slot. */
    fun tileTimes(durationMs: Long, count: Int): List<Long> =
        if (durationMs <= 0 || count <= 0) emptyList() else List(count) { ((it + 0.5) / count * durationMs).toLong() }

    /**
     * Whether each tile shows the very frame of its moment. A key frame can be seconds from it, which nobody
     * sees when a tile stands for a minute and everybody sees when it stands for a second.
     */
    fun tilesAreExact(durationMs: Long, count: Int): Boolean = count > 0 && durationMs / count < 5000

    /** Where a moment lies on a strip [width] wide. Time 0 is at the start handle's inner edge, the end at the end handle's. */
    fun x(ms: Long, durationMs: Long, width: Float, inset: Float = INSET): Float {
        val track = (width - 2 * inset).coerceAtLeast(0f)
        if (durationMs <= 0) return inset.coerceAtMost(width.coerceAtLeast(0f))
        return inset + track * (ms.coerceIn(0, durationMs).toFloat() / durationMs)
    }

    fun time(x: Float, durationMs: Long, width: Float, inset: Float = INSET): Long {
        val track = width - 2 * inset
        if (durationMs <= 0 || !(track > 0f)) return 0
        return (((x - inset) / track).coerceIn(0f, 1f).toDouble() * durationMs).roundToLong()
    }

    /** The mark a tap at [x] means, if it is within [radius] of one; the nearest wins, the earlier on a tie. */
    fun snap(tapX: Float, marks: List<Long>, durationMs: Long, width: Float, inset: Float = INSET, radius: Float = SNAP): Long? =
        marks.map { it to abs(x(it, durationMs, width, inset) - tapX) }.filter { it.second <= radius }.minByOrNull { it.second }?.first

    // ---- frames

    /** One frame of a recording, from its stated rate; a thirtieth of a second when the file does not say. */
    fun frameMs(rate: Float): Double =
        if (rate.isNaN() || rate.isInfinite() || rate <= 0f) 1000.0 / 30 else (1000.0 / rate).coerceIn(1000.0 / 120, 1000.0 / 10)

    fun step(fromMs: Long, frames: Int, frameMs: Double, durationMs: Long): Long =
        (fromMs + frames * frameMs).roundToLong().coerceIn(0, durationMs.coerceAtLeast(0))

    // ---- trimming

    fun canTrim(durationMs: Long): Boolean = durationMs >= 1000

    enum class Handle { Start, End }
    enum class Pick { None, Start, End, Either }

    /**
     * Which trim handle a touch at [x] takes. Where both are in reach, the side of the midpoint between them
     * decides; where they lie on one another, [Pick.Either] says the direction of the drag must decide.
     */
    fun pick(x: Float, startX: Float, endX: Float, reach: Float = REACH): Pick {
        val start = abs(x - startX) <= reach
        val end = abs(x - endX) <= reach
        return when {
            start && end -> if (endX - startX < 1f) Pick.Either else if (x < (startX + endX) / 2) Pick.Start else Pick.End
            start -> Pick.Start
            end -> Pick.End
            else -> Pick.None
        }
    }

    // ---- marks

    /** The mark under the playhead, for the Mark toggle; -1 when there is none within [toleranceMs]. */
    fun markIndex(atMs: Long, marks: List<Long>, toleranceMs: Long): Int {
        val i = marks.indices.minByOrNull { abs(marks[it] - atMs) } ?: return -1
        return if (abs(marks[i] - atMs) <= toleranceMs) i else -1
    }

    // ---- words

    /** "0:03.4" under an hour, "1:02:03" above: a viewer's position, to the tenth where a tenth can be seen. */
    fun clock(ms: Long, tenths: Boolean = true): String {
        val t = ms.coerceAtLeast(0)
        val s = t / 1000
        val h = s / 3600
        val m = s % 3600 / 60
        val sec = "%02d".format(java.util.Locale.ROOT, s % 60)
        return when {
            h > 0 -> "$h:%02d:$sec".format(java.util.Locale.ROOT, m)
            tenths -> "$m:$sec.${t % 1000 / 100}"
            else -> "$m:$sec"
        }
    }

    sealed interface Title {
        data object ScreenRecording : Title
        data object TrimmedCopy : Title
        data class Other(val name: String) : Title
    }

    private val own = Regex("""SnapEye \d{4}-\d{2}-\d{2} at \d{2}\.\d{2}\.\d{2}( \d+)?""")
    private val trimmed = Regex(""" \(trimmed( \d+)?\)( \d+)?$""")

    private fun stem(name: String): String = name.lastIndexOf('.').let { if (it <= 0) name else name.substring(0, it) }
    private fun ext(name: String): String = name.lastIndexOf('.').let { if (it <= 0) "" else name.substring(it) }

    /** What a recording is called on screen: never SnapEye's own file name, always a person's own. */
    fun title(fileName: String): Title {
        val s = stem(fileName)
        val cut = trimmed.find(s)
        val base = if (cut == null) s else s.substring(0, cut.range.first)
        return when {
            !own.matches(base) -> Title.Other(s)
            cut != null -> Title.TrimmedCopy
            else -> Title.ScreenRecording
        }
    }

    /** "X (trimmed).mp4", then "(trimmed 2)", "(trimmed 3)": an earlier copy is never replaced. A copy of a copy does not stack the word. */
    fun trimmedName(fileName: String, taken: Set<String>): String {
        val s = stem(fileName)
        val base = trimmed.find(s)?.let { s.substring(0, it.range.first) } ?: s
        val e = ext(fileName).ifEmpty { ".mp4" }
        var n = 1
        while (true) {
            val name = if (n == 1) "$base (trimmed)$e" else "$base (trimmed $n)$e"
            if (name !in taken) return name
            n++
        }
    }

    // ---- the poster moment

    const val DARK = 0.10

    fun isDark(luma: Double): Boolean = luma < DARK

    /** Mean luma, 0 to 1, of ARGB pixels. */
    fun luma(pixels: IntArray): Double {
        if (pixels.isEmpty()) return 0.0
        var sum = 0.0
        for (p in pixels) sum += 0.2126 * (p shr 16 and 0xFF) + 0.7152 * (p shr 8 and 0xFF) + 0.0722 * (p and 0xFF)
        return sum / pixels.size / 255.0
    }

    val posterCandidates = listOf(0L, 500L, 1000L, 1500L, 2000L, 3000L)

    /**
     * The first moment that is not dark, tried at 0 to 3 s: a screen recording begins on SnapEye's own dark
     * screen, and that is not a picture of the recording. A recording dark throughout gives 0.
     */
    fun posterTime(durationMs: Long, isDark: (Long) -> Boolean): Long =
        posterCandidates.filter { it == 0L || it < durationMs }.firstOrNull { !isDark(it) } ?: 0

    // ---- the thumbnail cache

    /** A folder name for one recording's thumbnails; a replaced file gets another, so it never shows old pictures. */
    fun cacheKey(id: Long, sizeBytes: Long, modifiedSec: Long): String = "$id-$sizeBytes-$modifiedSec"

    // ---- layout

    /** What the window's own size decides. Nothing here looks at the kind of device. */
    data class Layout(val compact: Boolean, val stripHeight: Float, val barHeight: Float, val toolbarHeight: Float, val panelWidth: Float)

    const val PANEL_MAX = 720f

    fun layout(width: Float, height: Float, margin: Float = 8f): Layout {
        val compact = height < 500f
        return Layout(
            compact = compact,
            stripHeight = if (compact) 44f else 48f,
            barHeight = if (compact) 44f else 52f,
            toolbarHeight = if (compact) 44f else 52f,
            panelWidth = (width - 2 * margin).coerceIn(0f, PANEL_MAX),
        )
    }

    /**
     * Toolbar labels are all or nothing: they show only when every one fits its equal slot, never cut short
     * and never some of them. [extra] is the width the row gives to things that are not buttons (the divider
     * and gap before Delete).
     */
    fun labelsFit(labelWidths: List<Float>, rowWidth: Float, extra: Float = 0f, padding: Float = 4f): Boolean {
        if (labelWidths.isEmpty()) return true
        val slot = (rowWidth - extra) / labelWidths.size
        return labelWidths.all { it + 2 * padding <= slot }
    }
}
