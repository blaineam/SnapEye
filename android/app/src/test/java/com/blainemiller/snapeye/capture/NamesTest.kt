package com.blainemiller.snapeye.capture

import java.time.LocalDateTime
import org.junit.Assert.assertEquals
import org.junit.Test

/** Same names as `fileName` and `uniqueName` in docs/app/lib.js and the Windows app. */
class NamesTest {
    @Test fun `names match the browser client`() {
        assertEquals("SnapEye 2026-12-02 at 14.03.09.png", Names.file(LocalDateTime.of(2026, 12, 2, 14, 3, 9), "png"))
    }

    @Test fun `names never overwrite one another`() {
        val taken = setOf("SnapEye a.png", "SnapEye a 2.png")
        assertEquals("SnapEye a 3.png", Names.unique("SnapEye a.png", taken))
        assertEquals("SnapEye b.png", Names.unique("SnapEye b.png", taken))
    }
}
