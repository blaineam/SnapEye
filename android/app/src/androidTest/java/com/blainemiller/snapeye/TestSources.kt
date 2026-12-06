package com.blainemiller.snapeye

import android.content.Context
import com.blainemiller.snapeye.capture.PcmSource
import org.webrtc.CapturerObserver
import org.webrtc.JavaI420Buffer
import org.webrtc.SurfaceTextureHelper
import org.webrtc.VideoCapturer
import org.webrtc.VideoFrame
import kotlin.concurrent.thread

/** A camera stand-in: solid frames at 15 fps, so the tests don't depend on the emulator's camera. */
class FakeCamera : VideoCapturer {
    private var observer: CapturerObserver? = null
    @Volatile private var running = false
    override fun initialize(helper: SurfaceTextureHelper?, context: Context?, observer: CapturerObserver?) { this.observer = observer }
    override fun startCapture(width: Int, height: Int, fps: Int) {
        running = true
        thread(name = "fake-camera") {
            val w = 320; val h = 240
            while (running) {
                val buf = JavaI420Buffer.allocate(w, h)
                buf.dataY.let { for (i in 0 until it.capacity()) it.put(i, 120.toByte()) }
                buf.dataU.let { for (i in 0 until it.capacity()) it.put(i, 90.toByte()) }
                buf.dataV.let { for (i in 0 until it.capacity()) it.put(i, 200.toByte()) }
                val frame = VideoFrame(buf, 0, System.nanoTime())
                observer?.onFrameCaptured(frame)
                frame.release()
                Thread.sleep(66)
            }
        }
    }
    override fun stopCapture() { running = false }
    override fun changeCaptureFormat(width: Int, height: Int, fps: Int) = Unit
    override fun dispose() { running = false }
    override fun isScreencast() = false
}

/** A 440 Hz tone, produced at real-time speed. */
class SineSource : PcmSource {
    private var n = 0L
    @Volatile private var open = false
    override fun open() { open = true }
    override fun read(buffer: ByteArray): Int {
        if (!open) return -1
        val samples = buffer.size / 2
        for (i in 0 until samples) {
            val v = (Math.sin(2 * Math.PI * 440 * (n + i) / PcmSource.SAMPLE_RATE) * 8000).toInt()
            buffer[2 * i] = v.toByte(); buffer[2 * i + 1] = (v shr 8).toByte()
        }
        n += samples
        Thread.sleep(samples * 1000L / PcmSource.SAMPLE_RATE)
        return buffer.size
    }
    override fun close() { open = false }
}

/** A camera stand-in that shows one still picture (a staged angle), steadily, at 10 fps. */
class StillCamera(private val still: android.graphics.Bitmap) : VideoCapturer {
    private var observer: CapturerObserver? = null
    @Volatile private var running = false
    private var pump: Thread? = null
    private val buffer: JavaI420Buffer by lazy {
        val w = still.width and 1.inv(); val h = still.height and 1.inv()
        val px = IntArray(w * h); still.getPixels(px, 0, w, 0, 0, w, h)
        val buf = JavaI420Buffer.allocate(w, h)
        for (y in 0 until h) for (x in 0 until w) {
            val c = px[y * w + x]; val r = c shr 16 and 255; val g = c shr 8 and 255; val b = c and 255
            buf.dataY.put(y * buf.strideY + x, (((66 * r + 129 * g + 25 * b + 128) shr 8) + 16).coerceIn(0, 255).toByte())
            if (x % 2 == 0 && y % 2 == 0) {
                buf.dataU.put(y / 2 * buf.strideU + x / 2, (((-38 * r - 74 * g + 112 * b + 128) shr 8) + 128).coerceIn(0, 255).toByte())
                buf.dataV.put(y / 2 * buf.strideV + x / 2, (((112 * r - 94 * g - 18 * b + 128) shr 8) + 128).coerceIn(0, 255).toByte())
            }
        }
        buf
    }
    override fun initialize(helper: SurfaceTextureHelper?, context: Context?, observer: CapturerObserver?) { this.observer = observer }
    override fun startCapture(width: Int, height: Int, fps: Int) {
        running = true
        pump = thread(name = "still-camera") {
            // The session may tear down underneath us (the observer and its buffers go away): stop quietly then.
            while (running) {
                try {
                    buffer.retain()
                    val frame = VideoFrame(buffer, 0, System.nanoTime())
                    observer?.onFrameCaptured(frame)
                    frame.release()
                } catch (_: Throwable) { running = false }
                Thread.sleep(100)
            }
        }
    }
    override fun stopCapture() {
        running = false
        // Wait for the frame in flight: the app disposes the video source right after this returns.
        pump?.join(2_000)
        pump = null
    }
    override fun changeCaptureFormat(width: Int, height: Int, fps: Int) = Unit
    override fun dispose() { running = false }
    override fun isScreencast() = false
}
