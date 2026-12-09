package com.blainemiller.snapeye.audio

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LevelTest {
    private fun pcm(vararg samples: Int): ByteArray = ByteArray(samples.size * 2).also { b ->
        samples.forEachIndexed { i, s -> b[2 * i] = (s and 0xff).toByte(); b[2 * i + 1] = (s shr 8).toByte() }
    }

    @Test fun silenceIsZeroAndFullScaleIsOne() {
        assertEquals(0f, Level.ofPcm16(pcm(0, 0, 0, 0)), 0f)
        assertEquals(1f, Level.ofPcm16(pcm(32767, -32768, 32767, -32768)), 0.001f)
    }

    @Test fun halfAmplitudeIsAboutMinusSixDecibels() {
        // 20 * log10(0.5) = -6.02 dBFS; the bar spans -60..0.
        assertEquals((60f - 6.02f) / 60f, Level.ofPcm16(pcm(16384, -16384, 16384, -16384)), 0.002f)
    }

    @Test fun veryQuietSoundStaysOnTheFloor() {
        assertEquals(0f, Level.ofPcm16(pcm(1, -1, 1, -1)), 0f)   // about -90 dBFS
    }

    @Test fun onlyTheBytesReadCount() {
        val buffer = pcm(20000, -20000, 0, 0, 0, 0)
        assertTrue(Level.ofPcm16(buffer, 4) > Level.ofPcm16(buffer, 12))
        assertEquals(0f, Level.ofPcm16(buffer, 0), 0f)
    }

    @Test fun aMeterRisesAtOnceAndFallsAway() {
        assertEquals(0.9f, Level.fall(0.1f, 0.9f), 0f)
        assertEquals(0.85f, Level.fall(1f, 0f), 0.0001f)
        var v = 1f
        repeat(40) { v = Level.fall(v, 0f) }
        assertTrue(v < 0.01f)
    }
}
