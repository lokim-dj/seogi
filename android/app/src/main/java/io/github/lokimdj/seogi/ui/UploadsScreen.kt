package io.github.lokimdj.seogi.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.lokimdj.seogi.R
import io.github.lokimdj.seogi.data.ComputerSeen
import io.github.lokimdj.seogi.data.ComputerState
import io.github.lokimdj.seogi.data.ListEntry
import io.github.lokimdj.seogi.data.Recording
import io.github.lokimdj.seogi.data.Net
import io.github.lokimdj.seogi.data.UploadState

/**
 * Every meeting: the recordings made here with their upload state, and the
 * meetings in the shared Drive folder (the computer's too) with their
 * minutes; where uploads go, and the Wi-Fi rule.
 */
@Composable
fun UploadsScreen(
    recordings: List<Recording>,
    entries: List<ListEntry>,
    account: String?,
    wifiOnly: Boolean,
    /** What the phone is connected to now, for what a recording waits for. */
    net: Net = Net.UNMETERED,
    now: Long,
    onBack: () -> Unit,
    onRetry: (Recording) -> Unit,
    onOpenFolder: () -> Unit,
    onLogin: () -> Unit,
    onWifiOnly: (Boolean) -> Unit,
    onDelete: (Recording) -> Unit = {},
    onOpen: (ListEntry) -> Unit = {},
    onDeleteMeeting: (ListEntry) -> Unit = {},
    listProblem: String? = null,
    onRefresh: () -> Unit = {},
    reading: Boolean = false,
    onPull: () -> Unit = {},
    computer: ComputerState = ComputerState.Unknown,
    /** Opens the guide to the computer's Seogi (#232). */
    onGuide: () -> Unit = {},
) {
    Column(Modifier.fillMaxSize().padding(horizontal = Gutter)) {
        Spacer(Modifier.height(10.dp))
        BackBar(stringResource(R.string.uploads), onBack)
        // The header scrolls with the list, so a sideways phone still shows the lines.
        // Pulled down, the meetings are read from Drive again (#102).
        PullToRead(reading, onPull, Modifier.weight(1f)) {
            LazyColumn(Modifier.fillMaxSize()) {
                item {
                    Column {
                        T(stringResource(R.string.upload_dest), size = 12.5.sp, color = pal.t3, quiet = true, modifier = Modifier.padding(top = 22.dp))
                        // Opens the folder in Drive; "열기" says it can be tapped (#197).
                        Row(
                            Modifier.padding(top = 2.dp).clickable(enabled = account != null, role = Role.Button, onClick = onOpenFolder),
                            verticalAlignment = Alignment.Bottom,
                        ) {
                            T(stringResource(R.string.upload_dest_path), size = 17.sp)
                            if (account != null) {
                                T(
                                    stringResource(R.string.upload_dest_open), size = 12.5.sp, color = pal.t3, quiet = true,
                                    modifier = Modifier.padding(start = 10.dp, bottom = 2.dp),
                                )
                            }
                        }
                        val shown = ComputerSeen.shown(entries, account, computer, now, list = true, readFailed = listProblem != null)
                        if (account != null) {
                            // No computer yet: where the minutes will be, not that they are (#232).
                            val dest = if (computer == ComputerState.None) R.string.upload_dest_account_none else R.string.upload_dest_account
                            T(stringResource(dest, account.ifEmpty { "Google" }), size = 12.5.sp, color = pal.t3, quiet = true)
                        } else {
                            T(
                                stringResource(R.string.upload_not_logged_in), size = 12.5.sp, color = pal.rt,
                                modifier = Modifier.clickable(onClick = onLogin),
                            )
                        }
                        // The minutes come from the computer (#232): said once while a recording
                        // here has none, with where the computer stands under it.
                        if (shown.needsComputer) NeedsComputerLine(onGuide, Modifier.padding(top = 8.dp))
                        ComputerLine(shown.note, computer, account, now, onGuide, Modifier.padding(top = if (shown.needsComputer) 0.dp else 8.dp))
                        if (listProblem != null) {
                            T(
                                listProblem, size = 12.5.sp, color = pal.rt, quiet = true,
                                modifier = Modifier.padding(top = 10.dp).clickable(onClick = onRefresh),
                            )
                        }
                        Spacer(Modifier.height(22.dp))
                    }
                }
                items(entries, key = { it.key }) { e ->
                    val l = entryLineText(e, recordings, wifiOnly, now, detailed = true, account = account, computer = computer, net = net)
                    val r = e.recording
                    Hairline()
                    ListLine(
                        e.title, l.state, l.sub, l.color, l.quiet, l.progress,
                        onClick = when {
                            e.meeting != null -> ({ onOpen(e) })
                            r != null && account != null && r.upload == UploadState.FAILED -> ({ onRetry(r) })
                            ComputerSeen.waitsForComputer(e, account, computer) -> onGuide
                            else -> null
                        },
                        onLongClick = when {
                            e.meeting != null -> ({ onDeleteMeeting(e) })
                            r != null -> ({ onDelete(r) })
                            else -> null
                        },
                        longClickLabel = stringResource(R.string.delete_confirm),
                    )
                }
                if (entries.isNotEmpty()) item { Hairline() }
            }
        }
        Column(Modifier.padding(top = 14.dp, bottom = 12.dp)) {
            Row(Modifier.fillMaxWidth().clickable { onWifiOnly(!wifiOnly) }.padding(bottom = 8.dp)) {
                T(stringResource(R.string.wifi_only), size = 14.sp, modifier = Modifier.weight(1f))
                T(stringResource(if (wifiOnly) R.string.on else R.string.off), size = 14.sp, color = if (wifiOnly) pal.t1 else pal.t3, quiet = !wifiOnly)
            }
            T(stringResource(R.string.originals_stay), size = 11.5.sp, color = pal.t3, quiet = true)
            T(stringResource(R.string.delete_hint), size = 11.5.sp, color = pal.t3, quiet = true)
        }
    }
}
