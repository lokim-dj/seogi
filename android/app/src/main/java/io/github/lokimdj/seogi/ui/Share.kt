package io.github.lokimdj.seogi.ui

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.widget.Toast
import androidx.core.content.FileProvider
import io.github.lokimdj.seogi.R
import java.io.File

/**
 * Hands a meeting's summary to the app the user picks in Android's share
 * sheet (issue #240): the text as text, the picture through the app's
 * FileProvider (`content://`, read permission for that one share), never as
 * a `file://` address.
 */
object Share {
    /** Where the picture to send is written: `cache/share/`, the only place the FileProvider shows. */
    private fun folder(context: Context) = File(context.cacheDir, "share")

    /** Writes `picture` as `한 장 요약.png` for sending, over the one sent before. */
    fun save(context: Context, picture: Bitmap): File {
        val dir = folder(context).apply { mkdirs() }
        val file = File(dir, context.getString(R.string.card_file))
        val part = File(dir, "${file.name}.part")
        part.outputStream().use { out -> check(picture.compress(Bitmap.CompressFormat.PNG, 100, out)) { "png" } }
        if (!part.renameTo(file)) {
            file.delete()
            check(part.renameTo(file)) { "rename" }
        }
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
