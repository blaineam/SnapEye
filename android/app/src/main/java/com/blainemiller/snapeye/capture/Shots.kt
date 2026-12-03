package com.blainemiller.snapeye.capture

import android.graphics.Bitmap
import android.media.Image

object Shots {
    /** An RGBA_8888 frame from an ImageReader as a Bitmap, without the padding at the end of each row. */
    fun bitmapFrom(img: Image): Bitmap {
        val plane = img.planes[0]
        val stride = plane.rowStride / plane.pixelStride
        val padded = Bitmap.createBitmap(stride, img.height, Bitmap.Config.ARGB_8888)
        padded.copyPixelsFromBuffer(plane.buffer)
        return if (stride == img.width) padded else Bitmap.createBitmap(padded, 0, 0, img.width, img.height)
    }
}
