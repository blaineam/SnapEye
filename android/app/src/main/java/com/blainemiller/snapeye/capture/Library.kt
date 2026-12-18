package com.blainemiller.snapeye.capture

import android.content.ContentResolver
import android.content.ContentUris
import android.content.ContentValues
import android.content.IntentSender
import android.graphics.Bitmap
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import java.time.LocalDateTime

/** A screen recording in the gallery. */
data class Recording(
    val uri: Uri, val name: String, val durationMs: Long, val addedSec: Long, val sizeBytes: Long = 0, val modifiedSec: Long = 0,
) {
    /** Names this recording's thumbnail folder; a file replaced under the same row gets another. */
    val key: String get() = Viewer.cacheKey(runCatching { ContentUris.parseId(uri) }.getOrDefault(0), sizeBytes, modifiedSec)
}

/** What a gallery row measured when a person was asked about deleting it; the same row must still measure so when they answer. */
data class Stamp(val sizeBytes: Long, val modifiedSec: Long)

/** How a delete ended. Only [Done] may be reported as deleted. */
sealed interface Removal {
    data object Done : Removal
    /** The row is not the file the person was asked about any more. Nothing was removed. */
    data object Changed : Removal
    /** The system wants to ask the person itself (a row this install does not own). Its answer decides. */
    class NeedsConsent(val sender: IntentSender) : Removal
    data object Failed : Removal
}

/** Saves into the phone's own gallery (Pictures/SnapEye, Movies/SnapEye); no storage permission is needed. */
class Library(private val resolver: ContentResolver) {
    class Pending(val uri: Uri, val fd: ParcelFileDescriptor)

    private fun taken(collection: Uri): Set<String> =
        resolver.query(collection, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), "${MediaStore.MediaColumns.DISPLAY_NAME} LIKE ?", arrayOf("SnapEye %"), null)
            ?.use { c -> buildSet { while (c.moveToNext()) add(c.getString(0)) } } ?: emptySet()

    private fun create(collection: Uri, ext: String, mime: String, folder: String, now: LocalDateTime, called: ((Set<String>) -> String)? = null): Pending {
        val taken = taken(collection)
        val name = Names.unique(called?.invoke(taken) ?: Names.file(now, ext), taken)
        val v = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.MIME_TYPE, mime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, "$folder/SnapEye")
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val uri = checkNotNull(resolver.insert(collection, v)) { "The gallery refused the new file." }
        return Pending(uri, checkNotNull(resolver.openFileDescriptor(uri, "rw")))
    }

    fun newVideo(now: LocalDateTime = LocalDateTime.now()): Pending =
        create(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, "mp4", "video/mp4", "Movies", now)

    /**
     * A new recording that is a shorter copy of [source]: "… (trimmed).mp4", numbered when that exists, so an
     * earlier copy is never replaced. It stays out of every list until [finish].
     */
    fun newTrimmedCopy(source: Uri): Pending {
        val from = name(source)
        return create(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, "mp4", "video/mp4", "Movies", LocalDateTime.now()) { taken ->
            Viewer.trimmedName(from ?: Names.file(LocalDateTime.now(), "mp4"), taken)
        }
    }

    fun name(uri: Uri): String? = runCatching {
        resolver.query(uri, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), null, null, null)?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
    }.getOrNull()

    fun savePng(bitmap: Bitmap, now: LocalDateTime = LocalDateTime.now()): Uri {
        val p = create(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, "png", "image/png", "Pictures", now)
        ParcelFileDescriptor.AutoCloseOutputStream(p.fd).use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        finish(p.uri)
        return p.uri
    }

    /**
     * SnapEye's own screen recordings, newest first. No storage permission: an app sees what it saved.
     * A recording or a trimmed copy that is still being written is never in this list.
     */
    fun videos(): List<Recording> {
        val collection = MediaStore.Video.Media.EXTERNAL_CONTENT_URI
        val columns = arrayOf(
            MediaStore.Video.Media._ID, MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.Video.Media.DURATION, MediaStore.MediaColumns.DATE_ADDED,
            MediaStore.MediaColumns.SIZE, MediaStore.MediaColumns.DATE_MODIFIED,
        )
        return resolver.query(
            collection, columns, "${MediaStore.MediaColumns.DISPLAY_NAME} LIKE ?", arrayOf("SnapEye %"),
            "${MediaStore.MediaColumns.DATE_ADDED} DESC, ${MediaStore.Video.Media._ID} DESC",
        )?.use { c ->
            buildList {
                while (c.moveToNext()) add(Recording(ContentUris.withAppendedId(collection, c.getLong(0)), c.getString(1), c.getLong(2), c.getLong(3), c.getLong(4), c.getLong(5)))
            }
        } ?: emptyList()
    }

    fun finish(uri: Uri) {
        resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
    }

    fun discard(uri: Uri) { resolver.delete(uri, null, null) }

    /** What the row measures now; null when it is gone. */
    fun stamp(uri: Uri): Stamp? =
        resolver.query(uri, arrayOf(MediaStore.MediaColumns.SIZE, MediaStore.MediaColumns.DATE_MODIFIED), null, null, null)
            ?.use { c -> if (c.moveToFirst()) Stamp(c.getLong(0), c.getLong(1)) else null }

    /**
     * Deletes one recording for good: its gallery row and file, and nothing else. Its trimmed copies and the
     * stills saved from it are rows of their own and stay. A row that is already gone counts as deleted. A row
     * that no longer measures [asked] is left alone, and a row the system will not let this install remove
     * comes back as [Removal.NeedsConsent], to be put to the person by the system itself.
     */
    fun remove(uri: Uri, asked: Stamp?): Removal {
        val now = try { stamp(uri) } catch (e: Exception) { return Removal.Failed }
        if (now == null) return Removal.Done
        if (asked != null && asked != now) return Removal.Changed
        try {
            resolver.delete(uri, null, null)
        } catch (e: SecurityException) {
            return consent(uri)
        } catch (e: Exception) {
            return Removal.Failed
        }
        val left = try { stamp(uri) } catch (e: Exception) { return Removal.Failed }
        return if (left == null) Removal.Done else consent(uri)
    }

    private fun consent(uri: Uri): Removal =
        runCatching<Removal> { Removal.NeedsConsent(MediaStore.createDeleteRequest(resolver, listOf(uri)).intentSender) }.getOrDefault(Removal.Failed)
}
