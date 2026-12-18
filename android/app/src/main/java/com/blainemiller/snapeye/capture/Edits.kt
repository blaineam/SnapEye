package com.blainemiller.snapeye.capture

import android.content.Context
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.media.MediaMuxer
import android.net.Uri
import java.nio.ByteBuffer

/** What can be made from a recording: a shorter copy, and full-size stills. The original is never changed. */
object Edits {
    /**
     * Saves the part between [startMs] and [endMs] as a new recording, named as a trimmed copy of its source.
     * The video is not re-encoded, so it is fast and loses nothing; the cut starts at the nearest earlier key
     * frame (about a second apart in SnapEye's recordings), which is why the viewer rests its start handle on
     * one ([keyFrame]) and so shows the copy's real first picture. The copy is invisible until it is complete.
     */
    fun trim(context: Context, source: Uri, startMs: Long, endMs: Long, library: Library = Library(context.contentResolver)): Uri {
        val extractor = MediaExtractor()
        val out = library.newTrimmedCopy(source)
        var muxer: MediaMuxer? = null
        try {
            extractor.setDataSource(context, source, null)
            val rotation = MediaMetadataRetriever().run {
                try {
                    setDataSource(context, source)
                    extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION)?.toIntOrNull() ?: 0
                } finally { release() }
            }
            val m = MediaMuxer(out.fd.fileDescriptor, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            muxer = m
            val tracks = HashMap<Int, Int>()
            var biggest = 4 * 1024 * 1024
            for (i in 0 until extractor.trackCount) {
                val f = extractor.getTrackFormat(i)
                val mime = f.getString(MediaFormat.KEY_MIME).orEmpty()
                if (!mime.startsWith("video/") && !mime.startsWith("audio/")) continue
                tracks[i] = m.addTrack(f)
                if (f.containsKey(MediaFormat.KEY_MAX_INPUT_SIZE)) biggest = maxOf(biggest, f.getInteger(MediaFormat.KEY_MAX_INPUT_SIZE))
                extractor.selectTrack(i)
            }
            m.setOrientationHint(rotation)
            m.start()
            extractor.seekTo(startMs * 1000, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
            val buffer = ByteBuffer.allocate(biggest)
            val info = MediaCodec.BufferInfo()
            var base = -1L
            while (true) {
                val track = extractor.sampleTrackIndex
                val time = extractor.sampleTime
                if (track < 0 || time < 0 || time > endMs * 1000) break
                val size = extractor.readSampleData(buffer, 0)
                if (size < 0) break
                if (base < 0) base = time
                val key = extractor.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC != 0
                info.set(0, size, (time - base).coerceAtLeast(0), if (key) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
                m.writeSampleData(tracks.getValue(track), buffer, info)
                extractor.advance()
            }
            m.stop()
            m.release()
            muxer = null
            out.fd.close()
            library.finish(out.uri)
            return out.uri
        } catch (e: Exception) {
            runCatching { muxer?.release() }
            runCatching { out.fd.close() }
            library.discard(out.uri)
            throw e
        } finally {
            extractor.release()
        }
    }

    enum class Key { AtOrBefore, After }

    /**
     * The key frame at or before [ms], or the first one after it: the only places a copy made without
     * re-encoding can begin. Null when the file cannot be read or has no later key frame.
     *
     * A key frame's own time is in microseconds; the answer is that time rounded UP to a millisecond, so that
     * [trim] asked to start there finds this key frame at or before it. Rounded down, the start would fall a
     * hair before the key frame and the copy would begin at the one before, up to seconds early.
     */
    fun keyFrame(context: Context, source: Uri, ms: Long, which: Key = Key.AtOrBefore): Long? {
        val extractor = MediaExtractor()
        try {
            extractor.setDataSource(context, source, null)
            val video = (0 until extractor.trackCount).firstOrNull {
                extractor.getTrackFormat(it).getString(MediaFormat.KEY_MIME).orEmpty().startsWith("video/")
            } ?: return null
            extractor.selectTrack(video)
            if (which == Key.AtOrBefore) {
                extractor.seekTo(ms * 1000, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
            } else {
                extractor.seekTo((ms + 1) * 1000, MediaExtractor.SEEK_TO_NEXT_SYNC)
            }
            val at = extractor.sampleTime
            if (at < 0) return null
            val found = (at + 999) / 1000
            return if (which == Key.After && found <= ms) null else found
        } catch (e: Exception) {
            return null
        } finally {
            extractor.release()
        }
    }

    /** Saves the frame at each of [positionsMs] as a picture at the recording's own size. */
    fun stills(context: Context, source: Uri, positionsMs: List<Long>, library: Library = Library(context.contentResolver)): List<Uri> {
        val retriever = MediaMetadataRetriever()
        try {
            retriever.setDataSource(context, source)
            return positionsMs.mapNotNull { ms ->
                val frame = retriever.getFrameAtTime(ms * 1000, MediaMetadataRetriever.OPTION_CLOSEST) ?: return@mapNotNull null
                try { library.savePng(frame) } finally { frame.recycle() }
            }
        } finally { retriever.release() }
    }
}
