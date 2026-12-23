package com.blainemiller.snapeye.camera

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LensesTest {
    // Typical phone sensors; each comment gives the focal length in 35 mm terms (focal * 36 / sensor width).
    private val front = CameraFacts("1", true, 2.2f, 4.0f)
    private val main = CameraFacts("0", false, 4.5f, 6.4f)          // 25 mm equivalent
    private val ultra = CameraFacts("2", false, 1.6f, 5.6f)         // 10 mm equivalent
    private val tele = CameraFacts("3", false, 9.0f, 5.6f)          // 58 mm equivalent

    @Test fun aPhoneWithFourLensesOffersThemInOrderWhateverOrderTheSystemListsThem() {
        val list = Lenses.choices(listOf(tele, main, front, ultra))
        assertEquals(listOf(Lens.Front, Lens.Back, Lens.UltraWide, Lens.Telephoto), list.map { it.lens })
        assertEquals(listOf("1", "0", "2", "3"), list.map { it.name })
        assertTrue(Lenses.offersChoice(list))
    }

    @Test fun aPhoneWithFrontAndBackOnlyJustFlips() {
        val list = Lenses.choices(listOf(main, front))
        assertEquals(listOf(Lens.Front, Lens.Back), list.map { it.lens })
        assertFalse(Lenses.offersChoice(list))
    }

    @Test fun eachLensOnceAndAnUnknownBackCameraIsTheOrdinaryOne() {
        assertEquals(listOf("0"), Lenses.choices(listOf(main, CameraFacts("9", false, 4.6f, 6.4f))).map { it.name })
        assertEquals(Lens.Back, Lenses.lens(CameraFacts("5", false, null, null)))
        assertEquals(Lens.Back, Lenses.lens(CameraFacts("5", false, 4.0f, 0f)))
        assertTrue(Lenses.choices(emptyList()).isEmpty())
    }

    @Test fun theLimitsAreInclusive() {
        assertEquals(Lens.UltraWide, Lenses.lens(CameraFacts("a", false, Lenses.ULTRA, 36f)))
        assertEquals(Lens.Telephoto, Lenses.lens(CameraFacts("b", false, Lenses.TELE, 36f)))
        assertEquals(Lens.Back, Lenses.lens(CameraFacts("c", false, 35f, 36f)))
    }
}
