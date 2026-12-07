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
        val link = "snapeye://pair?v=2&h=192.168.1.20&h=studio-pc.local&p=8723&k=0H8Cg1cC9po305Qt9m6nD7vg6b1BGEwrUr5a7swTWxU&c=0123456789abcdef0123456789abcdef"
        val (y, w, h) = frame(link)
        val read = QrDecoder.decode(y, w, h)
        assertEquals(link, read)
        assertEquals("0123456789abcdef0123456789abcdef", PairingLink.parse(read!!)!!.code)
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
