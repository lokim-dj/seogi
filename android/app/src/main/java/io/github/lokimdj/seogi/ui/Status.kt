package io.github.lokimdj.seogi.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.lokimdj.seogi.R
import io.github.lokimdj.seogi.data.Ago
import io.github.lokimdj.seogi.data.ComputerNote
import io.github.lokimdj.seogi.data.ComputerSeen
import io.github.lokimdj.seogi.data.ComputerState
import io.github.lokimdj.seogi.data.DriveMeeting
import io.github.lokimdj.seogi.data.Held
import io.github.lokimdj.seogi.data.ListEntry
import io.github.lokimdj.seogi.data.Net
import io.github.lokimdj.seogi.data.Recording
import io.github.lokimdj.seogi.data.UploadError
import io.github.lokimdj.seogi.data.UploadState
import io.github.lokimdj.seogi.record.totalMs
import java.time.ZoneId

/** How one recording's upload reads on a list line. */
data class LineText(val state: String, val color: Color, val quiet: Boolean, val sub: String, val progress: Float?)

@Composable
private fun reason(e: UploadError?) = stringResource(
    when (e) {
        UploadError.OFFLINE -> R.string.err_offline
        UploadError.NEED_LOGIN -> R.string.err_need_login
        UploadError.MISSING_ON_PHONE -> R.string.err_missing
        UploadError.DRIVE_FULL -> R.string.err_drive_full
        UploadError.SERVER, null -> R.string.err_server
    },
)

/**
 * [detailed] is the uploads screen: "지금 다시" and the longer reasons. [account]
 * is null only before the first login.
 */
@Composable
fun lineText(
    r: Recording, all: List<Recording>, wifiOnly: Boolean, now: Long, detailed: Boolean, account: String? = null,
    computer: ComputerState = ComputerState.Unknown, net: Net = Net.UNMETERED,
): LineText {
    val p = pal
    val zone = ZoneId.systemDefault()
    val base = buildList {
        add(Format.day(r.startedAt, now, zone, stringResource(R.string.today), stringResource(R.string.yesterday)))
        add(Format.length(r.durationMs))
        if (r.recovered) add(stringResource(R.string.sub_recovered))
        r.silences.totalMs().takeIf { it >= 1000 }?.let { add(stringResource(R.string.sub_silent, Format.length(it))) }
    }.joinToString(" · ")
    when (Held.of(r, account, wifiOnly, net)) {
        Held.ON_PHONE -> R.string.st_on_phone
        Held.INTERNET -> R.string.st_waiting_internet
        Held.WIFI -> R.string.st_waiting_wifi
        Held.QUEUE -> R.string.st_waiting
        null -> null
    }?.let { state ->
        val behind = r.upload == UploadState.WAITING && all.any { it.upload == UploadState.UPLOADING && it.id != r.id }
        val sub = if (behind && detailed) "$base · ${stringResource(R.string.sub_after_previous)}" else base
        return LineText(stringResource(state), p.t3, true, sub, null)
    }
    return when (r.upload) {
        UploadState.UPLOADING -> LineText(
            stringResource(R.string.st_uploading, (r.progress * 100).toInt()), p.t1, false, base, r.progress,
        )
        // In Drive, and nothing more happens here: the computer's Seogi writes the minutes (#232).
        // Short, so the name keeps its room; the sentence is said once, under the list.
        UploadState.UPLOADED -> when {
            ComputerSeen.waitsForComputer(ListEntry(r, null), account, computer) ->
                LineText(stringResource(R.string.st_waiting_computer), p.t3, true, base, null)
            // The computer looked long after and wrote none: waiting will not bring them.
            ComputerSeen.neverComing(r, computer) ->
                LineText(stringResource(R.string.st_uploaded), p.t3, true, "$base · ${stringResource(R.string.sub_not_coming)}", null)
            // In another account's Drive: its minutes are out of this phone's sight.
            else -> LineText(stringResource(R.string.st_uploaded), p.t3, true, base, null)
        }
        // Waiting is always held by something, above.
        UploadState.WAITING, UploadState.FAILED -> {
            val why = reason(r.error)
            val auto = r.error?.retriesByItself ?: true
            if (!Held.triesAgain(r, account)) {
                LineText(why, p.rt, false, base, null)
            } else if (detailed) {
                val sub = stringResource(if (auto) R.string.sub_failed_auto else R.string.sub_failed, why)
                LineText(stringResource(R.string.st_retry_now), p.rt, false, "$base · $sub", null)
            } else {
                LineText(stringResource(R.string.st_failed_retry), p.rt, false, "$base · $why", null)
            }
        }
    }
}

/** How a meeting from the shared Drive folder reads on a list line. */
@Composable
fun meetingLineText(m: DriveMeeting, now: Long): LineText {
    val p = pal
    val zone = ZoneId.systemDefault()
    val sub = buildList {
        add(Format.day(m.startedAtMs, now, zone, stringResource(R.string.today), stringResource(R.string.yesterday)))
        add(Format.length(m.durationMs))
        if (m.origin != "phone") add(stringResource(R.string.sub_from_computer))
    }.joinToString(" · ")
    return if (m.openTasks > 0) {
        LineText(stringResource(R.string.st_open_tasks, m.openTasks), p.t1, false, sub, null)
    } else {
        LineText(stringResource(R.string.st_minutes), p.t3, true, sub, null)
    }
}

/** One line of the meeting list: the meeting when its minutes are in, else the recording's upload. */
@Composable
fun entryLineText(
    e: ListEntry, recordings: List<Recording>, wifiOnly: Boolean, now: Long, detailed: Boolean, account: String? = null,
    computer: ComputerState = ComputerState.Unknown, net: Net = Net.UNMETERED,
): LineText = e.meeting?.let { meetingLineText(it, now) } ?: lineText(e.recording!!, recordings, wifiOnly, now, detailed, account, computer, net)

/** `방금`, `20분 전`, `3시간 전`, `2일 전`. */
@Composable
fun agoText(seenMs: Long, now: Long): String {
    val a = ComputerSeen.ago(seenMs, now)
    return when (a.scale) {
        Ago.Scale.JUST_NOW -> stringResource(R.string.ago_just_now)
        Ago.Scale.MINUTES -> stringResource(R.string.ago_minutes, a.n.toInt())
        Ago.Scale.HOURS -> stringResource(R.string.ago_hours, a.n.toInt())
        Ago.Scale.DAYS -> stringResource(R.string.ago_days, a.n.toInt())
    }
}

/**
 * The quiet sentence that the computer's Seogi writes the minutes (#232):
 * always on the recording screen and while saving, and under recordings
 * here without minutes. A tap opens the guide. [strong] (recording screen
 * only, #236) makes it red and bold, so nobody recording misses it.
 */
@Composable
fun NeedsComputerLine(onGuide: () -> Unit, modifier: Modifier = Modifier, strong: Boolean = false) {
    Row(
        modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onGuide).padding(vertical = 6.dp),
        verticalAlignment = Alignment.Top,
    ) {
        T(
            stringResource(R.string.needs_computer), size = 11.5.sp,
            color = if (strong) pal.rt else pal.t3, quiet = !strong, title = strong, modifier = Modifier.weight(1f),
        )
        T("›", size = 12.5.sp, color = pal.t2, maxLines = 1, modifier = Modifier.padding(start = 10.dp))
    }
}

/**
 * Where the computer's Seogi stands, under [NeedsComputerLine] (#232): on
 * when it looked lately, in red when it looks off or asleep (quietly, only
 * when it last looked, when this phone could not read lately), in red when no
 * computer was ever connected to [account]. A tap opens the guide.
 */
@Composable
fun ComputerLine(note: ComputerNote, state: ComputerState, account: String?, now: Long, onGuide: () -> Unit, modifier: Modifier = Modifier) {
    if (note == ComputerNote.SILENT) return
    Column(modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onGuide).padding(vertical = 4.dp)) {
        when (note) {
            ComputerNote.ON -> T(stringResource(R.string.computer_on), size = 12.5.sp, color = pal.t2, quiet = true)
            ComputerNote.ASLEEP -> T(
                stringResource(R.string.computer_asleep, (state as? ComputerState.Seen)?.let { agoText(it.atMs, now) }.orEmpty()),
                size = 12.5.sp, color = pal.rt,
            )
            ComputerNote.LAST_CHECKED -> T(
                stringResource(R.string.computer_last_checked, (state as? ComputerState.Seen)?.let { agoText(it.atMs, now) }.orEmpty()),
                size = 12.5.sp, color = pal.t2, quiet = true,
            )
            ComputerNote.NONE -> {
                T(stringResource(R.string.computer_none, account?.ifEmpty { null } ?: "Google"), size = 12.5.sp, color = pal.rt)
                T(stringResource(R.string.computer_none_hint), size = 12.sp, color = pal.t2, modifier = Modifier.padding(top = 3.dp))
            }
            ComputerNote.SILENT -> Unit
        }
    }
}
