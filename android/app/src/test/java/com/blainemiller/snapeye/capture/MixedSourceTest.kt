package com.blainemiller.snapeye.capture

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** A finite stream of constant samples, delivered in chunks like a real recorder would. */
private class Constant(private val value: Short, private var samples: Int, private val delayMs: Long = 0) : PcmSource {
    override fun open() = Unit
    override fun read(buffer: ByteArray): Int {
        if (samples <= 0) return -1
        if (delayMs > 0) Thread.sleep(delayMs)
        val n = minOf(samples, buffer.size / 2, 512)
        for (i in 0 until n) { buffer[2 * i] = value.toByte(); buffer[2 * i + 1] = (value.toInt() shr 8).toByte() }
        samples -= n
        return n * 2
    }
    override fun close() = Unit
}

class MixedSourceTest {
    private fun drain(src: PcmSource): List<Short> {
        src.open()
        val out = ArrayList<Short>()
        val buf = ByteArray(2048)
        while (true) {
            val n = src.read(buf)
            if (n < 0) break
            for (i in 0 until n / 2) out += ((buf[2 * i].toInt() and 0xFF) or (buf[2 * i + 1].toInt() shl 8)).toShort()
        }
        src.close()
        return out
    }

    @Test fun addingStreamsSumsSamples() {
        val into = ShortArray(2)
        PcmMix.add(into, byteArrayOf(0x10, 0x00, 0xF0.toByte(), 0xFF.toByte()), 4)   // 16, -16
        PcmMix.add(into, byteArrayOf(0x20, 0x00, 0x10, 0x00), 4)                     // 32, 16
        assertEquals(listOf<Short>(48, 0), into.toList())
    }

    @Test fun loudStreamsClipInsteadOfWrapping() {
        val into = ShortArray(2)
        val loud = byteArrayOf(0x00, 0x70, 0x00, 0x90.toByte())   // 28672, -28672
        PcmMix.add(into, loud, 4); PcmMix.add(into, loud, 4)
        assertEquals(listOf<Short>(32767, -32768), into.toList())
    }

    @Test fun twoSourcesAreHeardTogether() {
        val out = drain(MixedSource(listOf(Constant(1000, 8000), Constant(2000, 8000))))
        assertTrue("got ${out.size} samples", out.size >= 7000)
        val middle = out.subList(out.size / 4, out.size * 3 / 4)
        assertTrue("both present: ${middle.toSet()}", middle.count { it == 3000.toShort() } > middle.size * 3 / 4)
    }

    @Test fun aSilentSourceDoesNotStallTheOther() {
        val out = drain(MixedSource(listOf(Constant(1500, 6000), Constant(0, 0))))
        assertTrue("got ${out.size} samples", out.size >= 5000)
        assertTrue(out.all { it == 1500.toShort() || it == 0.toShort() })
    }

    @Test fun endsWhenEverySourceHasEnded() {
        val src = MixedSource(listOf(Constant(5, 100), Constant(7, 300)))
        src.open()
        val buf = ByteArray(1024)
        var total = 0
        while (true) { val n = src.read(buf); if (n < 0) break; total += n }
        assertEquals(600, total)   // the longer source decides the length
        src.close()
    }
}
