package com.blainemiller.snapeye.capture

import android.content.ContentResolver
import android.content.ContentUris
import android.content.ContentValues
import android.graphics.Bitmap
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import java.time.LocalDateTime

/** A screen recording in the gallery. */
data class Recording(val uri: Uri, val name: String, val durationMs: Long, val addedSec: Long)

/** Saves into the phone's own gallery (Pictures/SnapEye, Movies/SnapEye); no storage permission is needed. */
class Library(private val resolver: ContentResolver) {
    class Pending(val uri: Uri, val fd: ParcelFileDescriptor)

    private fun taken(collection: Uri): Set<String> =
        resolver.query(collection, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), "${MediaStore.MediaColumns.DISPLAY_NAME} LIKE ?", arrayOf("SnapEye %"), null)
            ?.use { c -> buildSet { while (c.moveToNext()) add(c.getString(0)) } } ?: emptySet()

    private fun create(collection: Uri, ext: String, mime: String, folder: String, now: LocalDateTime): Pending {
        val name = Names.unique(Names.file(now, ext), taken(collection))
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

    fun savePng(bitmap: Bitmap, now: LocalDateTime = LocalDateTime.now()): Uri {
        val p = create(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, "png", "image/png", "Pictures", now)
        ParcelFileDescriptor.AutoCloseOutputStream(p.fd).use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        finish(p.uri)
        return p.uri
    }

    /** SnapEye's own screen recordings, newest first. No storage permission: an app sees what it saved. */
    fun videos(): List<Recording> {
        val collection = MediaStore.Video.Media.EXTERNAL_CONTENT_URI
        val columns = arrayOf(
            MediaStore.Video.Media._ID, MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.Video.Media.DURATION, MediaStore.MediaColumns.DATE_ADDED,
        )
        return resolver.query(
            collection, columns, "${MediaStore.MediaColumns.DISPLAY_NAME} LIKE ?", arrayOf("SnapEye %"),
            "${MediaStore.MediaColumns.DATE_ADDED} DESC, ${MediaStore.Video.Media._ID} DESC",
        )?.use { c ->
            buildList {
                while (c.moveToNext()) add(Recording(ContentUris.withAppendedId(collection, c.getLong(0)), c.getString(1), c.getLong(2), c.getLong(3)))
            }
        } ?: emptyList()
    }

    fun finish(uri: Uri) {
        resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
    }

    fun discard(uri: Uri) { resolver.delete(uri, null, null) }
}
