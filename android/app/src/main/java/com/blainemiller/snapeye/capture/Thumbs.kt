package com.blainemiller.snapeye.capture

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.net.Uri
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** What the viewer needs to know about a recording before it draws it: its upright shape, length and frame rate. */
data class Clip(val width: Int, val height: Int, val durationMs: Long, val frameRate: Float) {
    val aspect: Float get() = if (width > 0 && height > 0) width.toFloat() / height else 16f / 9f

    sealed interface Opened {
        data class Ok(val clip: Clip) : Opened
        /** The file cannot be read as a video: damaged, or never finished. */
        data object Broken : Opened
        /** It stopped before any picture was saved. */
        data object Empty : Opened
        /** Its gallery row is gone (removed outside SnapEye while it was listed). */
        data object Gone : Opened
    }

    companion object {
        fun open(context: Context, uri: Uri): Opened {
            val there = runCatching { Library(context.contentResolver).stamp(uri) != null }.getOrDefault(false)
            if (!there) return Opened.Gone
            val retriever = MediaMetadataRetriever()
            try {
                retriever.setDataSource(context, uri)
                if (retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_HAS_VIDEO) != "yes") return Opened.Broken
                val w = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)?.toIntOrNull() ?: 0
                val h = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)?.toIntOrNull() ?: 0
                val turn = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION)?.toIntOrNull() ?: 0
                val length = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: 0
                if (w <= 0 || h <= 0) return Opened.Broken
                if (length < 100) return Opened.Empty
                val sideways = turn == 90 || turn == 270
                return Opened.Ok(Clip(if (sideways) h else w, if (sideways) w else h, length, frameRate(context, uri)))
            } catch (e: Exception) {
                return Opened.Broken
            } finally {
                retriever.release()
            }
        }

        private fun frameRate(context: Context, uri: Uri): Float {
            val extractor = MediaExtractor()
            try {
                extractor.setDataSource(context, uri, null)
                for (i in 0 until extractor.trackCount) {
                    val f = extractor.getTrackFormat(i)
                    if (!f.getString(MediaFormat.KEY_MIME).orEmpty().startsWith("video/") || !f.containsKey(MediaFormat.KEY_FRAME_RATE)) continue
                    return runCatching { f.getInteger(MediaFormat.KEY_FRAME_RATE).toFloat() }.getOrElse { f.getFloat(MediaFormat.KEY_FRAME_RATE) }
                }
                return 0f
            } catch (e: Exception) {
                return 0f
            } finally {
                extractor.release()
            }
        }
    }
}

/**
 * Small pictures of a recording, kept in the app's cache: the poster the list shows and the filmstrip's tiles.
 * One folder per recording, named by [Recording.key]. Losing any of it is harmless; deleting a recording
 * removes its folder, and each refresh of the list removes folders whose recording is gone.
 */
object Thumbs {
    const val DIR = "recording-thumbs"
    private const val POSTER = "poster.jpg"
    private const val POSTER_TIME = "poster.txt"

    /** The newest filmstrip sets kept per recording (one set per tile count, so resizing does not pile them up). */
    const val KEPT_SETS = 2

    fun root(cache: File): File = File(cache, DIR)
    fun folder(cache: File, key: String): File = File(root(cache), key)

    // ---- what Delete and the list's tidy-up remove (plain files, so a test can state it exactly)

    /** Every file Delete removes from the cache for the recording [key]: its own folder's, and no other's. */
    fun removal(cache: File, key: String): List<File> {
        val f = folder(cache, key)
        if (key.isEmpty() || key.contains('/') || key.contains("..") || !f.isDirectory) return emptyList()
        return f.walkBottomUp().toList()
    }

    fun remove(cache: File, key: String) { removal(cache, key).forEach { it.delete() } }

    /** Removes the folders of recordings that are no longer listed. */
    fun sweep(cache: File, live: Set<String>) {
        root(cache).listFiles()?.filter { it.isDirectory && it.name !in live }?.forEach { remove(cache, it.name) }
    }

    private val strip = Regex("""strip-(\d+)-(\d+)\.jpg""")

    /** Keeps the [keep] most recently made filmstrip sets in one recording's folder and removes the older ones. */
    fun pruneStrips(folder: File, keep: Int = KEPT_SETS) {
        val sets = folder.listFiles().orEmpty().mapNotNull { f -> strip.matchEntire(f.name)?.let { it.groupValues[1].toInt() to f } }.groupBy({ it.first }, { it.second })
        sets.entries.sortedByDescending { e -> e.value.maxOf { it.lastModified() } }.drop(keep).forEach { e -> e.value.forEach { it.delete() } }
    }

    // ---- making them

    class Poster(val picture: Bitmap, val atMs: Long)

    // One recording at a time, however many rows ask: decoding a frame is the costly part.
    private val one = Mutex()

    private fun save(bitmap: Bitmap, to: File) {
        runCatching {
            to.parentFile?.mkdirs()
            val part = File(to.parentFile, to.name + ".part")
            part.outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, 82, it) }
            if (!part.renameTo(to)) part.delete()
        }
    }

    private fun luma(bitmap: Bitmap): Double {
        val small = Bitmap.createScaledBitmap(bitmap, 32, 32, true)
        val px = IntArray(32 * 32)
        small.getPixels(px, 0, 32, 0, 0, 32, 32)
        if (small !== bitmap) small.recycle()
        return Viewer.luma(px)
    }

    /** The poster moment, when it has been worked out before; quick, and waits for nothing. */
    fun knownPosterTime(context: Context, r: Recording): Long? =
        runCatching { File(folder(context.cacheDir, r.key), POSTER_TIME).takeIf { it.isFile }?.readText()?.trim()?.toLong() }.getOrNull()

    /**
     * The picture that stands for a recording, and the moment it is from: the first moment that is not dark
     * ([Viewer.posterTime]). The list shows it, and the viewer opens showing it.
     */
    suspend fun poster(context: Context, r: Recording): Poster? = one.withLock {
        withContext(Dispatchers.IO) {
            val dir = folder(context.cacheDir, r.key)
            val file = File(dir, POSTER)
            val time = File(dir, POSTER_TIME)
            runCatching {
                if (file.isFile && time.isFile) BitmapFactory.decodeFile(file.path)?.let { return@withContext Poster(it, time.readText().trim().toLong()) }
            }
            val retriever = MediaMetadataRetriever()
            try {
                retriever.setDataSource(context, r.uri)
                val length = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: r.durationMs
                var chosen: Bitmap? = null
                val at = Viewer.posterTime(length) { ms ->
                    val frame = retriever.getScaledFrameAtTime(ms * 1000, MediaMetadataRetriever.OPTION_CLOSEST, 256, 256) ?: return@posterTime true
                    val dark = Viewer.isDark(luma(frame))
                    if (dark) frame.recycle() else chosen = frame
                    dark
                }
                val picture = chosen ?: retriever.getScaledFrameAtTime(0, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, 256, 256) ?: return@withContext null
                save(picture, file)
                runCatching { time.writeText(at.toString()) }
                Poster(picture, at)
            } catch (e: Exception) {
                null
            } finally {
                retriever.release()
            }
        }
    }

    /**
     * The filmstrip's [count] tiles, handed over one by one from the left as they are made or found in the
     * cache. In a long recording the nearest key frame is near enough for a tile; in a short one, where a tile
     * stands for a second or two, it is the very frame. Stops when the caller is cancelled (the viewer closed,
     * or the recording was deleted).
     */
    suspend fun tiles(context: Context, r: Recording, durationMs: Long, count: Int, each: suspend (Int, Bitmap) -> Unit) = withContext(Dispatchers.IO) {
        val dir = folder(context.cacheDir, r.key)
        var retriever: MediaMetadataRetriever? = null
        try {
            val how = if (Viewer.tilesAreExact(durationMs, count)) MediaMetadataRetriever.OPTION_CLOSEST else MediaMetadataRetriever.OPTION_CLOSEST_SYNC
            for ((i, ms) in Viewer.tileTimes(durationMs, count).withIndex()) {
                ensureActive()
                val file = File(dir, "strip-$count-$i.jpg")
                val cached = if (file.isFile) runCatching { BitmapFactory.decodeFile(file.path) }.getOrNull() else null
                val tile = cached ?: run {
                    val m = retriever ?: MediaMetadataRetriever().also { it.setDataSource(context, r.uri); retriever = it }
                    m.getScaledFrameAtTime(ms * 1000, how, 192, 192)?.also { save(it, file) }
                } ?: continue
                each(i, tile)
            }
            pruneStrips(dir)
        } catch (e: java.io.IOException) {
            // A recording that cannot be read has no tiles; the viewer says what is wrong with it elsewhere.
        } catch (e: RuntimeException) {
            if (e is kotlinx.coroutines.CancellationException) throw e
        } finally {
            retriever?.release()
        }
    }
}
