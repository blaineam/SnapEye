package com.blainemiller.snapeye.capture

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MarksTest {
    @Test fun marksStayInOrderAndADoubleTapIsOne() {
        val m = Marks().add(5000).add(1000).add(1100).add(9000)
        assertEquals(listOf(1000L, 5000L, 9000L), m.at)
        assertEquals(listOf(1000L, 9000L), m.remove(5000).at)
    }

    @Test fun aTrimKeepsAtLeastHalfASecondInsideTheRecording() {
        assertEquals(TrimRange(0, 10_000, 10_000), TrimRange.of(-5, 99_999, 10_000))
        assertFalse(TrimRange.of(0, 10_000, 10_000).isCut())
        assertEquals(TrimRange(4000, 4500, 10_000), TrimRange.of(4000, 4001, 10_000))
        assertEquals(TrimRange(9500, 10_000, 10_000), TrimRange.of(10_000, 10_000, 10_000))
        assertTrue(TrimRange.of(100, 10_000, 10_000).isCut())
        assertEquals(TrimRange(0, 200, 200), TrimRange.of(50, 60, 200))
    }

    @Test fun positionsReadLikeAPlayer() {
        assertEquals("0:00", clockText(0))
        assertEquals("1:05", clockText(65_400))
        assertEquals("1:02:03", clockText(3_723_000))
    }
}
