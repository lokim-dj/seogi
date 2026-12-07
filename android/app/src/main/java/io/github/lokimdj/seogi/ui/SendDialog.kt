package io.github.lokimdj.seogi.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import io.github.lokimdj.seogi.R
import io.github.lokimdj.seogi.data.Card
import io.github.lokimdj.seogi.data.MeetingDoc
import io.github.lokimdj.seogi.data.SharePicture
import io.github.lokimdj.seogi.data.Summary
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.File
import java.time.ZoneId

/** A picture written for sending, and the card it was drawn from. */
private data class Drawn(val card: Card, val dark: Boolean, val file: File)

/**
 * "보내기" (issue #240): the one-page summary picture or the summary text,
 * each to Android's share sheet. The picture is drawn here from `doc` (the
 * minutes with every change on either side), so it is never older than
 * what the screen shows; while it is being drawn again, or when it could
 * not be, only the text can be chosen. The text needs no network.
 */
@Composable
fun SendDialog(title: String, startedAt: Long, durationMs: Long, doc: MeetingDoc, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val dark = isSystemInDarkTheme()
    val words = cardWords()
    val card = remember(title, doc) { Card.of(title, doc, words) }
    var drawn by remember { mutableStateOf<Drawn?>(null) }
    var failed by remember { mutableStateOf(false) }
    LaunchedEffect(card, dark) {
        failed = false
        val made = withContext(Dispatchers.Default) {
            runCatching {
                val picture = CardPicture.draw(context, dark) { fit -> Card.of(title, doc, words, fit) }
                try {
                    Share.save(context, picture, title)
                } finally {
                    picture.recycle()
                }
            }
        }
        // A draw of a card since replaced was cancelled: it neither stands nor fails.
        ensureActive()
        made.onSuccess { drawn = Drawn(card, dark, it) }.onFailure { failed = true }
    }
    // Only a picture of the card as it is now; an older one is never sent.
    val ready = drawn?.takeIf { SharePicture.fresh(it.card, card) && it.dark == dark }
    val textWords = Summary.Words(
        tasks = stringResource(R.string.m_tasks),
        done = stringResource(R.string.card_done),
        check = stringResource(R.string.m_needs_check),
        length = Format::length,
    )

    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(pal.s1)
                .padding(start = 22.dp, end = 22.dp, top = 20.dp, bottom = 8.dp),
        ) {
            T(stringResource(R.string.s_title), size = 16.sp)
            Choice(
                name = stringResource(R.string.s_picture),
                why = when {
                    ready != null -> stringResource(R.string.s_picture_why)
                    failed -> stringResource(R.string.s_picture_failed)
                    else -> stringResource(R.string.s_picture_making)
                },
                enabled = ready != null,
                modifier = Modifier.padding(top = 12.dp),
            ) {
                ready?.let {
                    onDismiss()
                    Share.picture(context, it.file, title)
                }
            }
            Hairline()
            Choice(
                name = stringResource(R.string.s_text),
                why = stringResource(R.string.s_text_why),
                enabled = true,
            ) {
                onDismiss()
                Share.text(context, Summary.text(title, startedAt, durationMs, doc, ZoneId.systemDefault(), textWords), title)
            }
            Row(Modifier.fillMaxWidth().padding(top = 4.dp), horizontalArrangement = Arrangement.End) {
                T(
                    stringResource(R.string.cancel), size = 14.sp, color = pal.t3, quiet = true,
                    modifier = Modifier.clickable(role = Role.Button, onClick = onDismiss).padding(12.dp),
                )
            }
        }
    }
}

@Composable
private fun Choice(name: String, why: String, enabled: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Column(
        modifier.fillMaxWidth().clickable(enabled = enabled, role = Role.Button, onClick = onClick).padding(vertical = 12.dp),
    ) {
        T(name, size = 15.sp, color = if (enabled) pal.t1 else pal.t3)
        T(why, size = 12.5.sp, color = pal.t3, quiet = true, modifier = Modifier.padding(top = 2.dp))
    }
}

/** The card's words, from the app's strings. */
@Composable
private fun cardWords(): Card.Words {
    val untitled = stringResource(R.string.untitled)
    val tasks = stringResource(R.string.m_tasks)
    val context = LocalContext.current
    return remember(untitled, tasks) {
        Card.Words(untitled = untitled, tasks = tasks) { name ->
            MeetingDoc.unnamedNumber(name)?.let { context.getString(R.string.m_speaker_n, it) } ?: name
        }
    }
}
