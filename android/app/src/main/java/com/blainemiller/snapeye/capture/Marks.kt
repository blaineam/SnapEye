package com.blainemiller.snapeye.capture

/** The moments a person marked in a recording, in time order; two taps within a fifth of a second are one. */
data class Marks(val at: List<Long> = emptyList()) {
    fun add(ms: Long): Marks = if (at.any { kotlin.math.abs(it - ms) < 200 }) this else Marks((at + ms.coerceAtLeast(0)).sorted())
    fun remove(ms: Long): Marks = Marks(at - ms)
    val size get() = at.size
}

/** The part of a recording to keep, in milliseconds. A cut keeps at least half a second. */
data class TrimRange(val start: Long, val end: Long, val duration: Long) {
    fun isCut(): Boolean = start > 0 || end < duration
    val length: Long get() = end - start

    /** Moves the start; it stops half a second short of the end, and the end never moves. */
    fun movingStart(to: Long): TrimRange = copy(start = to.coerceIn(0, (end - MIN_MS).coerceAtLeast(0)))

    /** Moves the end; it stops half a second after the start, and the start never moves. */
    fun movingEnd(to: Long): TrimRange = copy(end = to.coerceIn((start + MIN_MS).coerceAtMost(duration), duration))

    companion object {
        const val MIN_MS = 500L
        fun of(start: Long, end: Long, duration: Long): TrimRange {
            val d = duration.coerceAtLeast(0)
            val s = start.coerceIn(0, (d - MIN_MS).coerceAtLeast(0))
            return TrimRange(s, end.coerceIn((s + MIN_MS).coerceAtMost(d), d), d)
        }
    }
}

/** "1:05" or "1:02:03", the way a player shows a position. */
fun clockText(ms: Long): String {
    val s = ms.coerceAtLeast(0) / 1000
    val h = s / 3600
    val m = s % 3600 / 60
    val tail = "%02d".format(java.util.Locale.ROOT, s % 60)
    return if (h > 0) "$h:%02d:$tail".format(java.util.Locale.ROOT, m) else "$m:$tail"
}
