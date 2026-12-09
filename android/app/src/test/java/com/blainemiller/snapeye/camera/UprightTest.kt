package com.blainemiller.snapeye.camera

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class UprightTest {
    /** What the camera library works out from the display (Camera2Session.getFrameOrientation). */
    private fun libraryRotation(sensor: Int, display: Int, front: Boolean) = (sensor + (if (front) display else 360 - display)) % 360

    @Test fun whenThePhoneIsHeldAsTheScreenIsNothingChanges() {
        for (front in listOf(false, true)) for (turn in listOf(0, 90, 180, 270)) {
            val given = libraryRotation(if (front) 270 else 90, turn, front)
            assertEquals(given, uprightRotation(given, turn, turn, front))
        }
    }

    @Test fun aPhoneHeldSidewaysWithAScreenThatStaysInPortraitIsStillStoodUp() {
        // The screen stays at 0 (auto-rotate off); the phone is really turned a quarter either way.
        for (front in listOf(false, true)) for (physical in listOf(90, 180, 270)) {
            val sensor = if (front) 270 else 90
            val sent = uprightRotation(libraryRotation(sensor, 0, front), 0, physical, front)
            assertEquals("front=$front physical=$physical", libraryRotation(sensor, physical, front), sent)
        }
    }

    @Test fun beforeTheSensorHasSpokenTheLibrarysTurnStands() {
        assertEquals(90, uprightRotation(90, 0, null, false))
    }

    @Test fun theSensorsClockwiseDegreesAreTheDisplaysCounterClockwiseOnes() {
        val t = PhysicalTurn()
        assertNull(t.surfaceDegrees)
        t.update(3); assertEquals(0, t.surfaceDegrees)
        t.update(90); assertEquals(270, t.surfaceDegrees)
        t.update(180); assertEquals(180, t.surfaceDegrees)
        t.update(270); assertEquals(90, t.surfaceDegrees)
        t.update(358); assertEquals(0, t.surfaceDegrees)
    }

    @Test fun aHeldPhoneDoesNotFlickerAtACorner() {
        val t = PhysicalTurn()
        t.update(0)
        for (d in listOf(40, 50, 46, 52, 44)) { t.update(d); assertEquals("at $d", 0, t.surfaceDegrees) }
        t.update(60); assertEquals(270, t.surfaceDegrees)
        for (d in listOf(50, 62, 55, 48)) { t.update(d); assertEquals("at $d", 270, t.surfaceDegrees) }
    }

    @Test fun anUnknownReadingChangesNothing() {
        val t = PhysicalTurn()
        t.update(-1); assertNull(t.surfaceDegrees)
        t.update(90); t.update(-1); assertEquals(270, t.surfaceDegrees)
    }
}
