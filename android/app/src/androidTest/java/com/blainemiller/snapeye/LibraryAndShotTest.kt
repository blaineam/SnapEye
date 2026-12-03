package com.blainemiller.snapeye

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.PixelFormat
import android.media.ImageReader
import android.provider.MediaStore
import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.capture.Library
import com.blainemiller.snapeye.capture.Shots
import java.time.LocalDateTime
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LibraryAndShotTest {
    private val resolver = InstrumentationRegistry.getInstrumentation().targetContext.contentResolver

    @Test fun aScreenFrameBecomesAPictureInTheGalleryWithTheRightName() {
        // A frame of a known colour through the same ImageReader path the capture service uses.
        val reader = ImageReader.newInstance(333, 200, PixelFormat.RGBA_8888, 2)   // odd width: rows are padded
        val c = reader.surface.lockHardwareCanvas()
        c.drawColor(Color.rgb(10, 200, 30)); reader.surface.unlockCanvasAndPost(c)
        var image = reader.acquireLatestImage()
        val end = System.currentTimeMillis() + 5000
        while (image == null && System.currentTimeMillis() < end) { Thread.sleep(50); image = reader.acquireLatestImage() }
        assertNotNull("a frame arrived", image)
        val bmp: Bitmap = Shots.bitmapFrom(image!!)
        assertEquals(333, bmp.width)
        assertEquals(Color.rgb(10, 200, 30), bmp.getPixel(332, 199))
        image.close(); reader.close()

        val lib = Library(resolver)
        val at = LocalDateTime.of(2026, 12, 2, 14, 3, 9)
        val uri = lib.savePng(bmp, at)
        try {
            resolver.query(uri, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.RELATIVE_PATH, MediaStore.MediaColumns.IS_PENDING), null, null, null)!!.use {
                assertTrue(it.moveToFirst())
                assertTrue(it.getString(0), it.getString(0).startsWith("SnapEye 2026-12-02 at 14.03.09"))
                assertTrue(it.getString(1), it.getString(1).startsWith("Pictures/SnapEye"))
                assertEquals(0, it.getInt(2))
            }
            val back = resolver.openInputStream(uri)!!.use { android.graphics.BitmapFactory.decodeStream(it) }
            assertEquals(Color.rgb(10, 200, 30), back.getPixel(5, 5))
            // Saving again in the same second must not overwrite.
            val second = lib.savePng(bmp, at)
            try {
                val n1 = resolver.query(uri, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), null, null, null)!!.use { it.moveToFirst(); it.getString(0) }
                val n2 = resolver.query(second, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), null, null, null)!!.use { it.moveToFirst(); it.getString(0) }
                assertTrue("$n1 vs $n2", n1 != n2 && n2.endsWith(" 2.png"))
            } finally { lib.discard(second) }
        } finally { lib.discard(uri) }
    }
}
