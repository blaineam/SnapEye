package com.blainemiller.snapeye

import android.graphics.Color
import android.media.MediaExtractor
import android.media.MediaFormat
import com.blainemiller.snapeye.capture.Mp4Recorder
import java.io.File
import java.io.RandomAccessFile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The MediaCodec pipeline with a drawn surface standing in for the screen. No projection consent needed. */
class Mp4RecorderTest {
    private fun record(withAudio: Boolean, seconds: Int): File {
        val file = File.createTempFile("snapeye", ".mp4")
        RandomAccessFile(file, "rw").use { raf ->
            val rec = Mp4Recorder(640, 360, 30, 2_000_000, if (withAudio) SineSource() else null, raf.fd)
            val surface = rec.start()
            val end = System.currentTimeMillis() + seconds * 1000L
            var i = 0
            while (System.currentTimeMillis() < end) {
                val c = surface.lockHardwareCanvas()
                c.drawColor(Color.HSVToColor(floatArrayOf((i * 9 % 360).toFloat(), 1f, 1f)))
                surface.unlockCanvasAndPost(c)
                i++
                Thread.sleep(33)
            }
            rec.stop()
            surface.release()
            assertEquals(null, rec.failure)
        }
        return file
    }

    private fun tracks(f: File): Map<String, MediaFormat> {
        val ex = MediaExtractor().apply { setDataSource(f.absolutePath) }
        return (0 until ex.trackCount).associate { ex.getTrackFormat(it).getString(MediaFormat.KEY_MIME)!! to ex.getTrackFormat(it) }.also { ex.release() }
    }

    @Test fun screenVideoOnlyPlaysBack() {
        val f = record(false, 2)
        val t = tracks(f)
        assertTrue(t.keys.toString(), t.containsKey("video/avc"))
        assertEquals(640, t["video/avc"]!!.getInteger(MediaFormat.KEY_WIDTH))
        val ex = MediaExtractor().apply { setDataSource(f.absolutePath); selectTrack(0) }
        var n = 0
        while (ex.sampleTime >= 0) { n++; ex.advance() }
        ex.release()
        assertTrue("frames: $n", n >= 20)
        f.delete()
    }

    @Test fun screenAndMicrophoneStayInStep() {
        val f = record(true, 3)
        val t = tracks(f)
        assertNotNull(t["video/avc"]); assertNotNull(t["audio/mp4a-latm"])
        val ex = MediaExtractor().apply { setDataSource(f.absolutePath) }
        val firstAndLast = HashMap<String, Pair<Long, Long>>()
        for (i in 0 until ex.trackCount) {
            val mime = ex.getTrackFormat(i).getString(MediaFormat.KEY_MIME)!!
            ex.selectTrack(i)
            ex.seekTo(0, MediaExtractor.SEEK_TO_CLOSEST_SYNC)
            val first = ex.sampleTime
            var last = first
            while (ex.sampleTime >= 0) { last = ex.sampleTime; ex.advance() }
            firstAndLast[mime] = first to last
            ex.unselectTrack(i)
        }
        ex.release()
        val v = firstAndLast["video/avc"]!!; val a = firstAndLast["audio/mp4a-latm"]!!
        assertTrue("starts within 300 ms: video ${v.first}, audio ${a.first}", Math.abs(v.first - a.first) < 300_000)
        assertTrue("ends within 600 ms: video ${v.second}, audio ${a.second}", Math.abs(v.second - a.second) < 600_000)
        assertTrue("about 3 seconds: ${a.second}", a.second in 2_000_000..4_500_000)
        f.delete()
    }
}
