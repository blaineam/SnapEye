package com.blainemiller.snapeye

import android.graphics.Color
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import com.blainemiller.snapeye.capture.MixedSource
import com.blainemiller.snapeye.capture.Mp4Recorder
import com.blainemiller.snapeye.capture.PcmSource
import java.io.File
import java.io.RandomAccessFile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** A pure tone at real-time speed, standing in for what other apps play. */
private class Tone(private val hz: Double, private val amp: Int) : PcmSource {
    private var n = 0L
    @Volatile private var open = false
    override fun open() { open = true }
    override fun read(buffer: ByteArray): Int {
        if (!open) return -1
        val samples = buffer.size / 2
        for (i in 0 until samples) {
            val v = (Math.sin(2 * Math.PI * hz * (n + i) / PcmSource.SAMPLE_RATE) * amp).toInt()
            buffer[2 * i] = v.toByte(); buffer[2 * i + 1] = (v shr 8).toByte()
        }
        n += samples
        Thread.sleep(samples * 1000L / PcmSource.SAMPLE_RATE)
        return buffer.size
    }
    override fun close() { open = false }
}

/**
 * Microphone and "sound from other apps" mixed, encoded to AAC in an MP4, then decoded again and measured:
 * both tones must be in the recording. The system's playback capture itself (AudioPlaybackCaptureConfiguration)
 * needs the screen-capture consent dialog, which no CI can press, so a tone source stands in for it here.
 */
class SystemAudioRecordingTest {
    private fun record(source: PcmSource, seconds: Int): File {
        val file = File.createTempFile("snapeye-audio", ".mp4")
        RandomAccessFile(file, "rw").use { raf ->
            val rec = Mp4Recorder(320, 240, 30, 1_000_000, source, raf.fd)
            val surface = rec.start()
            val end = System.currentTimeMillis() + seconds * 1000L
            var i = 0
            while (System.currentTimeMillis() < end) {
                val c = surface.lockHardwareCanvas()
                c.drawColor(Color.HSVToColor(floatArrayOf((i * 9 % 360).toFloat(), 1f, 1f)))
                surface.unlockCanvasAndPost(c)
                i++; Thread.sleep(33)
            }
            rec.stop(); surface.release()
            assertEquals(null, rec.failure)
        }
        return file
    }

    /** Decodes the AAC track to mono 16-bit samples. */
    private fun decode(f: File): ShortArray {
        val ex = MediaExtractor().apply { setDataSource(f.absolutePath) }
        val idx = (0 until ex.trackCount).first { ex.getTrackFormat(it).getString(MediaFormat.KEY_MIME)!!.startsWith("audio/") }
        ex.selectTrack(idx)
        val fmt = ex.getTrackFormat(idx)
        val codec = MediaCodec.createDecoderByType(fmt.getString(MediaFormat.KEY_MIME)!!)
        codec.configure(fmt, null, null, 0); codec.start()
        val out = ArrayList<Short>()
        val info = MediaCodec.BufferInfo()
        var inputDone = false; var outputDone = false
        val channels = fmt.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
        while (!outputDone) {
            if (!inputDone) {
                val i = codec.dequeueInputBuffer(10_000)
                if (i >= 0) {
                    val n = ex.readSampleData(codec.getInputBuffer(i)!!, 0)
                    if (n < 0) { codec.queueInputBuffer(i, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM); inputDone = true }
                    else { codec.queueInputBuffer(i, 0, n, ex.sampleTime, 0); ex.advance() }
                }
            }
            val o = codec.dequeueOutputBuffer(info, 10_000)
            if (o >= 0) {
                val b = codec.getOutputBuffer(o)!!.order(java.nio.ByteOrder.LITTLE_ENDIAN).asShortBuffer()
                var k = 0
                while (b.remaining() >= channels) { out += b.get(); for (c in 1 until channels) b.get(); k++ }
                codec.releaseOutputBuffer(o, false)
                if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) outputDone = true
            }
        }
        codec.stop(); codec.release(); ex.release()
        return out.toShortArray()
    }

    /** Signal power at one frequency (Goertzel), over the middle of the recording. */
    private fun power(s: ShortArray, hz: Double): Double {
        val from = s.size / 5; val to = s.size * 4 / 5
        val w = 2 * Math.PI * hz / PcmSource.SAMPLE_RATE
        val coeff = 2 * Math.cos(w)
        var q1 = 0.0; var q2 = 0.0
        for (i in from until to) { val q0 = coeff * q1 - q2 + s[i]; q2 = q1; q1 = q0 }
        return (q1 * q1 + q2 * q2 - coeff * q1 * q2) / (to - from)
    }

    @Test fun microphoneAndOtherAppsSoundAreBothInTheRecording() {
        val f = record(MixedSource(listOf(Tone(440.0, 6000), Tone(1320.0, 6000))), 3)
        val pcm = decode(f)
        assertTrue("decoded ${pcm.size} samples", pcm.size > PcmSource.SAMPLE_RATE)
        val mic = power(pcm, 440.0); val apps = power(pcm, 1320.0); val control = power(pcm, 2750.0)
        assertTrue("440 Hz present: $mic vs $control", mic > control * 100)
        assertTrue("1320 Hz present: $apps vs $control", apps > control * 100)
        f.delete()
    }

    @Test fun otherAppsSoundAloneIsRecorded() {
        val f = record(Tone(880.0, 8000), 2)
        val pcm = decode(f)
        assertTrue("880 Hz present", power(pcm, 880.0) > power(pcm, 2750.0) * 100)
        f.delete()
    }
}
