package io.github.lokimdj.seogi.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.unit.Dp
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.lokimdj.seogi.R
import io.github.lokimdj.seogi.data.ComputerSeen
import io.github.lokimdj.seogi.data.ComputerState
import io.github.lokimdj.seogi.data.ListEntry
import io.github.lokimdj.seogi.data.Recording
import io.github.lokimdj.seogi.data.Net
import io.github.lokimdj.seogi.data.UploadState
import io.github.lokimdj.seogi.record.HomeEvent
import io.github.lokimdj.seogi.record.RecState
import java.time.ZoneId

/**
 * Home, A: the symbol is the record key. One line for the next event above,
 * the last three meetings below: a recording made here with its upload
 * state, or a meeting whose minutes are in the shared Drive folder.
 */
@Composable
fun HomeScreen(
    rec: RecState,
    event: HomeEvent?,
    now: Long,
    recordings: List<Recording>,
    entries: List<ListEntry>,
    wifiOnly: Boolean,
    /** What the phone is connected to now, for what a recording waits for. */
    net: Net = Net.UNMETERED,
    signedIn: Boolean,
    computer: ComputerState = ComputerState.Unknown,
    /** The Google account signed in now, for which recordings wait for its computer. */
    account: String? = null,
    /** Opens the guide to the computer's Seogi (#232). */
    onGuide: () -> Unit = {},
    onRecord: () -> Unit,
    onSettings: () -> Unit,
    onUploads: () -> Unit,
    onRetry: (Recording) -> Unit,
    onLogin: () -> Unit,
    onDelete: (Recording) -> Unit = {},
    saveProblem: Boolean = false,
    onOpen: (ListEntry) -> Unit = {},
    onDeleteMeeting: (ListEntry) -> Unit = {},
    a11yProblem: Boolean = false,
    onFixA11y: () -> Unit = {},
    reading: Boolean = false,
    onPull: () -> Unit = {},
    listProblem: String? = null,
    onRefresh: () -> Unit = {},
) {
    val zone = ZoneId.systemDefault()
    val eventLine: @Composable () -> Unit = {
        Column(Modifier.height(44.dp)) {
            val e = event?.event
            if (e != null) {
                val running = e.begin <= now
                T(
                    stringResource(if (running) R.string.now_event else R.string.next_event, Format.hm(e.begin, zone)),
                    size = 12.5.sp, color = pal.t3, quiet = true,
                )
                T(e.title, size = 16.sp, maxLines = 1, modifier = Modifier.padding(top = 2.dp))
            }
        }
    }
    val silenced = (rec as? RecState.Recording)?.silenced == true
    val hint = when {
        silenced -> R.string.mic_silenced
        rec is RecState.Recording -> R.string.record_hint_running
        rec is RecState.Saving -> R.string.record_hint_saving
        // Only when a recording now would really take the event's name (#143).
        event?.namesRecording == true -> R.string.record_hint_event
        else -> R.string.record_hint
    }
    val keyBlock: @Composable (Dp) -> Unit = { size ->
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
            RecordKey(rec, onRecord, size, Modifier.padding(top = 14.dp))
            T(
                stringResource(hint), size = 12.5.sp, color = if (silenced) pal.rt else pal.t3, quiet = !silenced, align = TextAlign.Center,
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }
    val recent: @Composable () -> Unit = {
        Column {
            Label(stringResource(R.string.recent), stringResource(R.string.see_all), onUploads)
            Hairline()
            if (saveProblem) {
                T(
                    stringResource(R.string.save_failed_line), size = 13.sp, color = pal.rt,
                    modifier = Modifier.padding(vertical = 11.dp),
                )
                Hairline()
            }
            // Signed out, the line below already asks for a login.
            if (listProblem != null && signedIn) {
                T(
                    listProblem, size = 13.sp, color = pal.rt, quiet = true,
                    modifier = Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onRefresh).padding(vertical = 11.dp),
                )
                Hairline()
            }
            if (!signedIn) {
                ListLine(
                    stringResource(R.string.need_login_line), stringResource(R.string.login), null,
                    stateColor = pal.rt, onClick = onLogin,
                )
                Hairline()
            }
            if (entries.isEmpty()) {
                T(
                    stringResource(R.string.no_recordings), size = 12.5.sp, color = pal.t3, quiet = true,
                    modifier = Modifier.padding(vertical = 14.dp),
                )
                Hairline()
            }
            entries.take(3).forEach { e ->
                val l = entryLineText(e, recordings, wifiOnly, now, detailed = false, account = account, computer = computer, net = net)
                val r = e.recording
                ListLine(
                    e.title, l.state, l.sub, l.color, l.quiet, l.progress,
                    onClick = when {
                        e.meeting != null -> ({ onOpen(e) })
                        r != null && account != null && r.upload == UploadState.FAILED -> ({ onRetry(r) })
                        ComputerSeen.waitsForComputer(e, account, computer) -> onGuide
                        else -> onUploads
                    },
                    onLongClick = when {
                        e.meeting != null -> ({ onDeleteMeeting(e) })
                        r != null -> ({ onDelete(r) })
                        else -> null
                    },
                    longClickLabel = stringResource(R.string.delete_confirm),
                )
                Hairline()
            }
            // While a recording here has no minutes, whatever its upload: that the
            // computer writes them, once, and where it stands (#232).
            val shown = ComputerSeen.shown(entries, account, computer, now, list = false, readFailed = listProblem != null)
            if (shown.needsComputer) {
                NeedsComputerLine(onGuide, Modifier.padding(top = 8.dp))
                ComputerLine(shown.note, computer, account, now, onGuide)
            }
            Spacer(Modifier.height(10.dp))
        }
    }
    val bar: @Composable () -> Unit = {
        Spacer(Modifier.height(10.dp))
        BrandBar(named = false) {
            // Dictation is set up once, so it lives in settings, not here.
            Icon(
                R.drawable.ic_settings, 22.dp, pal.t2, label = stringResource(R.string.settings),
                modifier = Modifier.clickable(role = Role.Button, onClick = onSettings),
            )
        }
        // The floating key's accessibility dropped (#98): one tap to its switch, at the top.
        if (a11yProblem) {
            Spacer(Modifier.height(8.dp))
            ListLine(
                stringResource(R.string.a11y_dropped_line), stringResource(R.string.a11y_dropped_action), null,
                stateColor = pal.rt, onClick = onFixA11y,
            )
            Hairline()
        }
    }

    BoxWithConstraints(Modifier.fillMaxSize().padding(horizontal = Gutter)) {
        val h = maxHeight
        if (isWide()) {
            // Sideways or unfolded: the key on the left, the recordings on the right.
            Column(Modifier.fillMaxSize()) {
                bar()
                Row(Modifier.weight(1f)) {
                    Column(Modifier.weight(1f).fillMaxHeight().verticalScroll(rememberScrollState())) {
                        Spacer(Modifier.height(10.dp))
                        eventLine()
                        keyBlock(minOf(240.dp, h * 0.42f))
                    }
                    Spacer(Modifier.width(40.dp))
                    // Pulled down, the meetings are read from Drive again (#102).
                    PullToRead(reading, onPull, Modifier.weight(1f).fillMaxHeight()) {
                        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                            Spacer(Modifier.height(20.dp))
                            recent()
                        }
                    }
                }
            }
        } else {
            // Upright: one column that scrolls when the screen is short; pulled down, it reads the meetings again.
            PullToRead(reading, onPull, Modifier.fillMaxSize()) {
                Column(
                    Modifier.fillMaxWidth().heightIn(min = h).verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column {
                        bar()
                        Spacer(Modifier.height(26.dp))
                        eventLine()
                        keyBlock(minOf(240.dp, h * 0.32f))
                    }
                    Column(Modifier.padding(top = 24.dp)) { recent() }
                }
            }
        }
    }
}

/** The big tilted oval: white when idle; red and beating calmly while recording (still while saving). */
@Composable
private fun RecordKey(rec: RecState, onClick: () -> Unit, size: Dp, modifier: Modifier = Modifier) {
    Box(
        modifier.size(size).clip(CircleShape).clickable(role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        val scale = heartbeat(rec is RecState.Recording)
        Image(
            painterResource(R.drawable.ic_mark), stringResource(R.string.record_hint),
            Modifier.fillMaxSize().graphicsLayer { scaleX = scale; scaleY = scale },
            colorFilter = ColorFilter.tint(if (rec is RecState.Idle) pal.t1 else pal.red),
        )
    }
}
