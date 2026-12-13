package io.github.qwlp.rustzone

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.File
import java.io.FileNotFoundException

/**
 * Lightweight, AndroidX-free [ContentProvider] that grants temporary read-only `content://` URIs
 * for local files inside RustZone's own app directories when opening downloads in external apps.
 */
class RustZoneFileProvider : ContentProvider() {

    override fun onCreate(): Boolean = true

    private fun resolveSafeFile(uri: Uri): File? {
        val ctx = context ?: return null
        if (uri.authority != AUTHORITY || uri.scheme != "content") return null
        val rawPath = uri.path ?: return null
        val target = try {
            File(rawPath).canonicalFile
        } catch (_: Throwable) {
            return null
        }
        val allowedRoots = listOfNotNull(
            File(ctx.filesDir, "downloads"),
            ctx.cacheDir,
            ctx.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS),
        ).mapNotNull {
            try {
                it.canonicalFile
            } catch (_: Throwable) {
                null
            }
        }
        val allowed = allowedRoots.any { root ->
            target == root || target.path.startsWith(root.path + File.separator)
        }
        return if (allowed && target.isFile) target else null
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw FileNotFoundException("Read only")
        val file = resolveSafeFile(uri) ?: throw FileNotFoundException("File not found: $uri")
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun getType(uri: Uri): String {
        val file = resolveSafeFile(uri) ?: return "application/octet-stream"
        val ext = file.extension.lowercase()
        if (ext == "apk") {
            return "application/vnd.android.package-archive"
        }
        return MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "application/octet-stream"
    }

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?,
    ): Cursor? {
        val file = resolveSafeFile(uri) ?: return null
        val cols = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val cursor = MatrixCursor(cols, 1)
        val row = arrayOfNulls<Any>(cols.size)
        for (i in cols.indices) {
            row[i] = when (cols[i]) {
                OpenableColumns.DISPLAY_NAME -> file.name
                OpenableColumns.SIZE -> file.length()
                else -> null
            }
        }
        cursor.addRow(row)
        return cursor
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = 0
    override fun update(
        uri: Uri,
        values: ContentValues?,
        selection: String?,
        selectionArgs: Array<out String>?,
    ): Int = 0

    companion object {
        const val AUTHORITY = "io.github.qwlp.rustzone.files"


        fun uriForFile(file: File): Uri {
            return Uri.Builder()
                .scheme("content")
                .authority(AUTHORITY)
                .path(file.canonicalPath)
                .build()
        }
    }
}
