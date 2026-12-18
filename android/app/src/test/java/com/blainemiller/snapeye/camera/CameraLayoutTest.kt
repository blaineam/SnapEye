package com.blainemiller.snapeye.camera

import com.blainemiller.snapeye.R
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Where the camera screen puts its controls and how it sizes the picture (design/CAMERA-SCREEN.md 2 and 9.1). */
class CameraLayoutTest {
    @Test fun aTallWindowHasItsControlsAlongTheBottom() {
        assertEquals(CameraLayout.Edge.Bottom, CameraLayout.controlEdge(411f, 915f))   // phone, portrait
        assertEquals(CameraLayout.Edge.Bottom, CameraLayout.controlEdge(800f, 1280f))  // tablet, portrait
        assertEquals(CameraLayout.Edge.Bottom, CameraLayout.controlEdge(320f, 700f))   // a narrow split screen
        assertEquals(CameraLayout.Edge.Bottom, CameraLayout.controlEdge(600f, 600f))   // square: bottom
    }

    @Test fun aWideWindowHasThemAtTheEndSide() {
        assertEquals(CameraLayout.Edge.End, CameraLayout.controlEdge(915f, 411f))      // phone, landscape
        assertEquals(CameraLayout.Edge.End, CameraLayout.controlEdge(1280f, 800f))     // tablet, landscape
        assertEquals(CameraLayout.Edge.End, CameraLayout.controlEdge(601f, 600f))
    }

    @Test fun aShortSideEdgeHoldsItsSmallControlsInPairs() {
        assertTrue(CameraLayout.sideInPairs(296f))   // a small phone on its side
        assertFalse(CameraLayout.sideInPairs(360f))
        assertFalse(CameraLayout.sideInPairs(752f))  // a tablet on its side
    }

    @Test fun thePictureStandsAsItsRotationSays() {
        assertEquals(16f / 9f, CameraLayout.uprightAspect(1920, 1080, 0)!!, 1e-4f)
        assertEquals(9f / 16f, CameraLayout.uprightAspect(1920, 1080, 90)!!, 1e-4f)
        assertEquals(16f / 9f, CameraLayout.uprightAspect(1920, 1080, 180)!!, 1e-4f)
        assertEquals(9f / 16f, CameraLayout.uprightAspect(1920, 1080, 270)!!, 1e-4f)
        assertEquals(9f / 16f, CameraLayout.uprightAspect(1920, 1080, -90)!!, 1e-4f)
        assertNull(CameraLayout.uprightAspect(0, 1080, 0))
    }

    @Test fun fitShowsTheWholePictureInsideTheWindow() {
        // A 16:9 picture on a phone held upright: full width, bands above and below.
        val (w, h) = CameraLayout.fitted(411f, 915f, 16f / 9f)
        assertEquals(411f, w, 1e-3f); assertEquals(411f * 9f / 16f, h, 1e-3f)
        // A 9:16 picture on a tablet on its side: full height, bands at the sides.
        val (w2, h2) = CameraLayout.fitted(1280f, 800f, 9f / 16f)
        assertEquals(800f * 9f / 16f, w2, 1e-3f); assertEquals(800f, h2, 1e-3f)
        // The same shape fills the window exactly.
        assertEquals(1280f to 720f, CameraLayout.fitted(1280f, 720f, 16f / 9f))
        // Not known yet: the whole window.
        assertEquals(400f to 300f, CameraLayout.fitted(400f, 300f, 0f))
    }

    @Test fun theNotificationSaysWhatIsReallyHappening() {
        for (phase in LinkPhase.entries) assertEquals(R.string.camera_sample_note, PhoneCameraService.noticeText(phase, previewOnly = true))
        assertEquals(R.string.notif_camera_text, PhoneCameraService.noticeText(LinkPhase.Streaming, previewOnly = false))
        assertEquals(R.string.notif_camera_text, PhoneCameraService.noticeText(LinkPhase.Lost, previewOnly = false))
        for (phase in listOf(LinkPhase.Starting, LinkPhase.Ready, LinkPhase.Connecting, LinkPhase.Failed))
            assertEquals(R.string.notif_camera_waiting, PhoneCameraService.noticeText(phase, previewOnly = false))
    }
}
