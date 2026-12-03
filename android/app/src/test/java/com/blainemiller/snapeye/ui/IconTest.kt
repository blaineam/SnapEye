package com.blainemiller.snapeye.ui

import android.graphics.drawable.AdaptiveIconDrawable
import androidx.test.core.app.ApplicationProvider
import com.blainemiller.snapeye.R
import java.io.File
import java.nio.ByteBuffer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The launcher, themed and notification icons exist at the sizes Android and Play expect (brand: design/BRAND.md). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class IconTest {
    private val res get() = ApplicationProvider.getApplicationContext<android.content.Context>().resources

    @Test fun `the launcher icon is adaptive with a themed layer`() {
        for (id in listOf(R.mipmap.ic_launcher, R.mipmap.ic_launcher_round)) {
            val d = res.getDrawable(id, null) as AdaptiveIconDrawable
            assertNotNull(d.background); assertNotNull(d.foreground)
            assertNotNull("themed icon layer", d.monochrome)
        }
    }

    @Test fun `layers are 108 dp and the notification glyph 24 dp`() {
        val density = res.displayMetrics.density
        assertEquals((108 * density).toInt(), res.getDrawable(R.drawable.ic_launcher_foreground, null).intrinsicWidth)
        assertEquals((108 * density).toInt(), res.getDrawable(R.drawable.ic_launcher_monochrome, null).intrinsicWidth)
        assertEquals((24 * density).toInt(), res.getDrawable(R.drawable.ic_stat_snapeye, null).intrinsicWidth)
    }

    @Test fun `the Play Store icon is 512 by 512`() {
        val f = generateSequence(File("").absoluteFile) { it.parentFile }.map { File(it, "android/store/play-icon-512.png") }.first { it.exists() }
        val head = ByteBuffer.wrap(f.readBytes().copyOf(24))   // PNG signature, then the IHDR chunk with the size
        assertEquals(0x89504E47.toInt(), head.getInt(0))
        assertEquals(512, head.getInt(16)); assertEquals(512, head.getInt(20))
        assertTrue("under Play's 1 MB limit", f.length() < 1_000_000)
    }
}
