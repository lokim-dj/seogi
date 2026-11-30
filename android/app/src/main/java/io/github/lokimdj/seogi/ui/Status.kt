package io.github.lokimdj.seogi.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.lokimdj.seogi.R
import io.github.lokimdj.seogi.data.Ago
import io.github.lokimdj.seogi.data.ComputerSeen
import io.github.lokimdj.seogi.data.ComputerState
import io.github.lokimdj.seogi.data.DriveMeeting
import io.github.lokimdj.seogi.data.ListEntry
import io.github.lokimdj.seogi.data.Recording
import io.github.lokimdj.seogi.data.UploadError
import io.github.lokimdj.seogi.data.UploadState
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

/** [detailed] is the uploads screen: "지금 다시" and the longer reasons. */
@Composable
fun lineText(r: Recording, all: List<Recording>, wifiOnly: Boolean, now: Long, detailed: Boolean, account: String? = null): LineText {
    val p = pal
    val zone = ZoneId.systemDefault()
    val base = buildList {
        add(Format.day(r.startedAt, now, zone, stringResource(R.string.today), stringResource(R.string.yesterday)))
        add(Format.length(r.durationMs))
        if (r.recovered) add(stringResource(R.string.sub_recovered))
    }.joinToString(" · ")
    return when (r.upload) {
        UploadState.UPLOADING -> LineText(
            stringResource(R.string.st_uploading, (r.progress * 100).toInt()), p.t1, false, base, r.progress,
        )
        // In Drive, and nothing more happens here: the computer's Seogi writes the minutes (#232).
        UploadState.UPLOADED -> if (ComputerSeen.waitsForComputer(ListEntry(r, null), account)) {
            LineText(stringResource(R.string.st_waiting_computer), p.t3, true, "$base · ${stringResource(R.string.sub_waiting_computer)}", null)
        } else {
            // In another account's Drive: its minutes are out of this phone's sight.
            LineText(stringResource(R.string.st_uploaded), p.t3, true, base, null)
        }
        UploadState.WAITING -> {
            val behind = all.any { it.upload == UploadState.UPLOADING && it.id != r.id }
            val state = stringResource(if (wifiOnly) R.string.st_waiting_wifi else R.string.st_waiting)
            val sub = if (behind && detailed) "$base · ${stringResource(R.string.sub_after_previous)}" else base
            LineText(state, p.t3, true, sub, null)
        }
        UploadState.FAILED -> {
            val why = reason(r.error)
            val auto = r.error?.retriesByItself ?: true
            if (detailed) {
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
fun entryLineText(e: ListEntry, recordings: List<Recording>, wifiOnly: Boolean, now: Long, detailed: Boolean, account: String? = null): LineText =
    e.meeting?.let { meetingLineText(it, now) } ?: lineText(e.recording!!, recordings, wifiOnly, now, detailed, account)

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
 * Under recordings waiting for their minutes (#232): when the computer's
 * Seogi last looked at the shared folder, or, when none ever did, that none
 * is connected yet and where to get it. Nothing for a computer from before
 * #232, which does not say when it looked.
 */
@Composable
fun ComputerLine(state: ComputerState, now: Long, onGetComputer: () -> Unit, modifier: Modifier = Modifier) {
    when (state) {
        is ComputerState.Seen -> T(
            stringResource(R.string.computer_seen, agoText(state.atMs, now)), size = 12.5.sp, color = pal.t3, quiet = true,
            modifier = modifier,
        )
        ComputerState.None -> Column(modifier) {
            T(stringResource(R.string.computer_none), size = 12.5.sp, color = pal.rt)
            T(
                "${stringResource(R.string.set_computer_app)} ↗", size = 12.5.sp, color = pal.t2,
                modifier = Modifier.clickable(role = Role.Button, onClick = onGetComputer).padding(top = 4.dp, bottom = 4.dp, end = 16.dp),
            )
        }
        ComputerState.Unknown -> Unit
    }
}
