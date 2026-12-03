package com.blainemiller.snapeye.ui

import com.blainemiller.snapeye.remote.PairingLink
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** A QR code like the one SnapEye shows in its settings is read back into a pairing link. */
class QrDecoderTest {
    private fun frame(text: String, size: Int = 400): Triple<ByteArray, Int, Int> {
        val m = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, size, size)
        val y = ByteArray(size * size) { i -> if (m.get(i % size, i / size)) 0 else 255.toByte() }
        return Triple(y, size, size)
    }

    @Test fun `the pairing code is read`() {
        val link = "http://192.168.1.20:7878/?t=4f0c9a7be21d"
        val (y, w, h) = frame(link)
        val read = QrDecoder.decode(y, w, h)
        assertEquals(link, read)
        assertEquals("4f0c9a7be21d", PairingLink.parse(read!!)!!.token)
    }

    @Test fun `a camera link in a code is read too`() {
        val link = "https://example.org/app/camera/#o=1AbC_-9"
        val (y, w, h) = frame(link)
        assertEquals(link, QrDecoder.decode(y, w, h))
    }

    @Test fun `a blank picture reads nothing`() {
        assertNull(QrDecoder.decode(ByteArray(200 * 200) { 128.toByte() }, 200, 200))
    }
}
