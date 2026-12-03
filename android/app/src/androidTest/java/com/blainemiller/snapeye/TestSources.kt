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
