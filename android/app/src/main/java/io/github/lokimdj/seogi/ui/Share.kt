package io.github.lokimdj.seogi.ui

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.widget.Toast
import androidx.core.content.FileProvider
import io.github.lokimdj.seogi.R
import io.github.lokimdj.seogi.data.FileNames
import java.io.File

/**
 * Hands a meeting's summary to the app the user picks in Android's share
 * sheet (issue #240): the text as text, the picture through the app's
 * FileProvider (`content://`, read permission for that one share), never as
 * a `file://` address.
 */
object Share {
    /** Where the pictures to send are written: `cache/share/`, the only place the FileProvider shows. */
    private fun folder(context: Context) = File(context.cacheDir, "share")

    /** How long a picture written for sending is kept, so an app still reading one it was handed can finish. */
    private const val KEEP_MS = 60 * 60 * 1000L

    /**
     * Writes `picture` as `<회의 이름> 한 장 요약.png` (issue #241) in a folder of its own, so a draw
     * of an older card still running can never write over the picture of
     * the card as it is now (issue #240). Folders older than an hour go.
     */
    fun save(context: Context, picture: Bitmap, title: String): File {
        val root = folder(context)
        val now = System.currentTimeMillis()
        root.listFiles()?.filter { now - it.lastModified() > KEEP_MS }?.forEach { it.deleteRecursively() }
        val dir = File(root, "${now}-${System.nanoTime()}").apply { mkdirs() }
        val file = File(dir, FileNames.sharedName(title, context.getString(R.string.card_file)))
        file.outputStream().use { out -> check(picture.compress(Bitmap.CompressFormat.PNG, 100, out)) { "png" } }
        return file
    }

    fun picture(context: Context, file: File, title: String) {
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.share", file)
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "image/png"
            putExtra(Intent.EXTRA_STREAM, uri)
            putExtra(Intent.EXTRA_TITLE, title)
            clipData = ClipData.newUri(context.contentResolver, file.name, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        open(context, send)
    }

    fun text(context: Context, text: String, title: String) {
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_TEXT, text)
            putExtra(Intent.EXTRA_SUBJECT, title)
            putExtra(Intent.EXTRA_TITLE, title)
        }
        open(context, send)
    }

    private fun open(context: Context, send: Intent) {
        val chooser = Intent.createChooser(send, context.getString(R.string.s_chooser))
        if (send.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0) chooser.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        try {
            context.startActivity(chooser)
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(context, R.string.s_no_app, Toast.LENGTH_SHORT).show()
        }
    }
}
