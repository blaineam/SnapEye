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

/** The microphone (the one the person chose, or the phone's pick). Needs RECORD_AUDIO. [onLevel] gets the real level of what is read. */
class MicSource(private val preferred: android.media.AudioDeviceInfo? = null, private val onLevel: (Float) -> Unit = {}) : PcmSource {
    private var rec: AudioRecord? = null
    private var level = 0f

    @SuppressLint("MissingPermission")
    override fun open() {
        val min = AudioRecord.getMinBufferSize(PcmSource.SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        rec = AudioRecord(
            MediaRecorder.AudioSource.MIC, PcmSource.SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT, min * 4,
        ).also { preferred?.let { d -> it.preferredDevice = d }; it.startRecording() }
    }
    override fun read(buffer: ByteArray): Int {
        val n = rec?.read(buffer, 0, buffer.size) ?: return -1
        if (n > 0) { level = com.blainemiller.snapeye.audio.Level.fall(level, com.blainemiller.snapeye.audio.Level.ofPcm16(buffer, n)); onLevel(level) }
        return n
    }
    override fun close() { rec?.stop(); rec?.release(); rec = null; onLevel(0f) }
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
