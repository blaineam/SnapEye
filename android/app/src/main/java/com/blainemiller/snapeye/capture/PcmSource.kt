package com.blainemiller.snapeye.capture

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder

/** 16-bit mono PCM at [SAMPLE_RATE]. The recorder pulls from it on its own thread. */
interface PcmSource {
    fun open()
    /** Blocks until some samples are ready; returns the byte count, or -1 when finished. */
    fun read(buffer: ByteArray): Int
    fun close()

    companion object { const val SAMPLE_RATE = 44100 }
}

/** The microphone. Needs RECORD_AUDIO. */
class MicSource : PcmSource {
    private var rec: AudioRecord? = null

    @SuppressLint("MissingPermission")
    override fun open() {
        val min = AudioRecord.getMinBufferSize(PcmSource.SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        rec = AudioRecord(
            MediaRecorder.AudioSource.MIC, PcmSource.SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT, min * 4,
        ).also { it.startRecording() }
    }
    override fun read(buffer: ByteArray): Int = rec?.read(buffer, 0, buffer.size) ?: -1
    override fun close() { rec?.stop(); rec?.release(); rec = null }
}

/**
 * What other apps are playing (music, video, games), captured through the screen-capture grant with
 * AudioPlaybackCaptureConfiguration (Android 10+). Needs RECORD_AUDIO and a live projection. Apps can opt
 * out of being captured, and some audio (calls, system sounds) is never captured: that is Android's rule.
 */
class PlaybackSource private constructor(private val rec: AudioRecord) : PcmSource {
    override fun open() = rec.startRecording()
    override fun read(buffer: ByteArray): Int = rec.read(buffer, 0, buffer.size)
    override fun close() { runCatching { rec.stop() }; rec.release() }

    companion object {
        /** Returns null when the system will not give us playback capture, so the caller can fall back. */
        @SuppressLint("MissingPermission")
        fun create(projection: android.media.projection.MediaProjection): PlaybackSource? = try {
            val cfg = android.media.AudioPlaybackCaptureConfiguration.Builder(projection)
                .addMatchingUsage(android.media.AudioAttributes.USAGE_MEDIA)
                .addMatchingUsage(android.media.AudioAttributes.USAGE_GAME)
                .addMatchingUsage(android.media.AudioAttributes.USAGE_UNKNOWN)
                .build()
            val format = AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(PcmSource.SAMPLE_RATE).setChannelMask(AudioFormat.CHANNEL_IN_MONO).build()
            val min = AudioRecord.getMinBufferSize(PcmSource.SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
            val rec = AudioRecord.Builder().setAudioPlaybackCaptureConfig(cfg).setAudioFormat(format).setBufferSizeInBytes(min * 4).build()
            if (rec.state == AudioRecord.STATE_INITIALIZED) PlaybackSource(rec) else { rec.release(); null }
        } catch (_: Exception) { null }   // no permission, or the system refused
    }
}
