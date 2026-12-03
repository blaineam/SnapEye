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
