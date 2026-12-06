package com.blainemiller.snapeye.capture

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.MediaMuxer
import android.os.Bundle
import android.view.Surface
import java.io.FileDescriptor
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/**
 * Screen video without MediaRecorder: an H.264 MediaCodec fed from a Surface (the virtual display
 * draws into [start]'s return value), optional AAC audio from a [PcmSource], and a MediaMuxer.
 * Video and audio share one clock (the monotonic clock), so they stay in sync.
 */
class Mp4Recorder(
    private val width: Int,
    private val height: Int,
    private val fps: Int,
    private val bitrate: Int,
    private val audio: PcmSource?,
    private val out: FileDescriptor,
) {
    private val lock = Object()
    private var muxer: MediaMuxer? = null
    private var videoTrack = -1
    private var audioTrack = -1
    private var muxing = false
    private var video: MediaCodec? = null
    private var aac: MediaCodec? = null
    private var threads = emptyList<Thread>()
    @Volatile private var stopping = false
    private var t0Us = 0L
    private val videoDone = CountDownLatch(1)
    @Volatile var videoFrames = 0; private set
    @Volatile var failure: Throwable? = null; private set

    private fun nowUs() = System.nanoTime() / 1000

    /** Starts encoding. Returns the surface to draw the screen into. */
    fun start(): Surface {
        t0Us = nowUs()
        val m = MediaMuxer(out, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
        muxer = m
        val vf = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
            setInteger(MediaFormat.KEY_FRAME_RATE, fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
            // A still screen sends no frames; repeat the last one so the video keeps its length.
            setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 1_000_000L / 5)
        }
        val v = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        v.configure(vf, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        val surface = v.createInputSurface()
        v.start()
        video = v
        val list = mutableListOf<Thread>()
        list += thread(name = "snapeye-video") { guarded { drain(v, true) } }
        if (audio != null) {
            val af = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, PcmSource.SAMPLE_RATE, 1).apply {
                setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
                setInteger(MediaFormat.KEY_BIT_RATE, 128_000)
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 16384)
            }
            val a = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC)
            a.configure(af, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            a.start()
            aac = a
            audio.open()
            list += thread(name = "snapeye-audio-in") { guarded { feedAudio(a, audio) } }
            list += thread(name = "snapeye-audio-out") { guarded { drain(a, false) } }
        }
        threads = list
        return surface
    }

    /** Ends the file. Everything captured so far is kept and playable. */
    fun stop() {
        stopping = true
        video?.signalEndOfInputStream()
        threads.forEach { it.join(10_000) }
        runCatching { audio?.close() }
        synchronized(lock) {
            runCatching { if (muxing) muxer?.stop() }
            runCatching { muxer?.release() }
            muxer = null; muxing = false
        }
        runCatching { video?.stop() }; video?.release(); video = null
        runCatching { aac?.stop() }; aac?.release(); aac = null
    }

    private fun guarded(block: () -> Unit) { try { block() } catch (t: Throwable) { failure = t } }

    private fun feedAudio(codec: MediaCodec, src: PcmSource) {
        val buf = ByteArray(4096)
        while (!stopping) {
            val n = src.read(buf)
            if (n < 0) break
            if (n == 0) continue
            val atUs = nowUs() - n * 1_000_000L / (PcmSource.SAMPLE_RATE * 2)   // when the first sample was taken
            var off = 0
            while (off < n) {
                val i = codec.dequeueInputBuffer(20_000)
                if (i < 0) { if (stopping) return else continue }
                val ib = codec.getInputBuffer(i)!!
                val len = minOf(ib.capacity(), n - off)
                ib.clear(); ib.put(buf, off, len)
                codec.queueInputBuffer(i, 0, len, maxOf(0, atUs - t0Us + off * 1_000_000L / (PcmSource.SAMPLE_RATE * 2)), 0)
                off += len
            }
        }
        val i = codec.dequeueInputBuffer(1_000_000)
        if (i >= 0) codec.queueInputBuffer(i, 0, 0, maxOf(0, nowUs() - t0Us), MediaCodec.BUFFER_FLAG_END_OF_STREAM)
    }

    private fun drain(codec: MediaCodec, isVideo: Boolean) {
        val info = MediaCodec.BufferInfo()
        var lastPts = -1L
        var keyAsked = nowUs()
        while (true) {
            // A trim can only start at a key frame, and encoders count the interval above in frames, which a
            // still or slow screen produces few of; so also ask for one each second by the clock.
            if (isVideo && !stopping && nowUs() - keyAsked >= 1_000_000) {
                keyAsked = nowUs()
                runCatching { codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) }) }
            }
            val i = codec.dequeueOutputBuffer(info, 50_000)
            when {
                i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> addTrack(codec.outputFormat, isVideo)
                i >= 0 -> {
                    val data = codec.getOutputBuffer(i)
                    if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) info.size = 0
                    if (info.size > 0 && data != null) {
                        // The muxer needs timestamps from the shared start, and strictly increasing.
                        var pts = info.presentationTimeUs - (if (isVideo) t0Us else 0)
                        if (pts < 0) pts = 0
                        if (pts <= lastPts) pts = lastPts + 1
                        lastPts = pts
                        info.presentationTimeUs = pts
                        data.position(info.offset); data.limit(info.offset + info.size)
                        synchronized(lock) {
                            if (muxing) { muxer?.writeSampleData(if (isVideo) videoTrack else audioTrack, data, info); if (isVideo) videoFrames++ }
                        }
                    }
                    val end = info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0
                    codec.releaseOutputBuffer(i, false)
                    if (end) break
                }
                else -> if (stopping && !isVideo && audio == null) break
            }
        }
        if (isVideo) videoDone.countDown()
    }

    private fun addTrack(format: MediaFormat, isVideo: Boolean) = synchronized(lock) {
        val m = muxer ?: return@synchronized
        if (isVideo) videoTrack = m.addTrack(format) else audioTrack = m.addTrack(format)
        if (videoTrack >= 0 && (audio == null || audioTrack >= 0)) { m.start(); muxing = true }
    }

    @Suppress("unused") fun awaitVideoEnd(ms: Long) = videoDone.await(ms, TimeUnit.MILLISECONDS)
}
