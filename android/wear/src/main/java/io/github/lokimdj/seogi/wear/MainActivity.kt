package io.github.lokimdj.seogi.wear

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.wear.compose.material.MaterialTheme
import androidx.wear.compose.material.Text
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The watch's one screen, for recording only (reading and fixing happen on
 * the phone or the computer): Seogi's mark as the key that starts and stops
 * the recording (it turns red while recording), the running time above it,
 * the Google account the recordings go to below it, and a dot for each
 * recording still waiting for the phone. The tile opens this screen with
 * what to do.
 */
class MainActivity : ComponentActivity() {
    private var startWhenAllowed = false
    /** What the tile asked for, done once the screen is in front ([onResume]). */
    private var asked: String? = null
    private var micRefused by mutableStateOf(false)

    private val askMic = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->
        val ok = granted[Manifest.permission.RECORD_AUDIO] == true || hasMic()
        micRefused = !ok
        if (ok && startWhenAllowed) WatchRecorder.start(this)
        startWhenAllowed = false
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) asked = intent?.getStringExtra(EXTRA_DO)
        setContent { Screen(onKey = ::toggle, micRefused = micRefused) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        asked = intent.getStringExtra(EXTRA_DO)
    }

    override fun onResume() {
        super.onResume()
        // A microphone service may start only with the app in front: now it is.
        when (asked) {
            DO_START -> if (WatchRecorder.state.value == WatchState.Idle) start()
            DO_STOP -> WatchRecorder.stop(this)
        }
        asked = null
        // Off the main thread: it looks up the queue first.
        lifecycleScope.launch(Dispatchers.IO) { SendWorker.nudge(this@MainActivity) }
    }

    override fun onStop() {
        super.onStop()
        // Said once, right after stopping; back later, the screen is its usual self.
        WatchRecorder.clearWasSilent()
    }

    private fun toggle() {
        if (WatchRecorder.state.value is WatchState.Recording) WatchRecorder.stop(this) else start()
    }

    private fun hasMic() = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    private fun start() {
        WatchRecorder.clearFailed()
        if (hasMic()) {
            micRefused = false
            WatchRecorder.start(this)
            return
        }
        startWhenAllowed = true
        val ask = buildList {
            add(Manifest.permission.RECORD_AUDIO)
            add(Manifest.permission.POST_NOTIFICATIONS)
        }
        askMic.launch(ask.toTypedArray())
    }

    companion object {
        const val EXTRA_DO = "do"
        const val DO_START = "start"
        const val DO_STOP = "stop"
    }
}

private val Red = Color(0xFFE64537)
private val Paper = Color(0xFFF2F0ED)
private val Ground = Color(0xFF161311)

@Composable
private fun Screen(onKey: () -> Unit, micRefused: Boolean) {
    val state by WatchRecorder.state.collectAsStateWithLifecycle()
    val failed by WatchRecorder.failed.collectAsStateWithLifecycle()
    val wasSilent by WatchRecorder.wasSilentMs.collectAsStateWithLifecycle()
    val recording = state as? WatchState.Recording
    val context = androidx.compose.ui.platform.LocalContext.current
    var now by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    var waiting by remember { mutableIntStateOf(0) }
    val account by Account.state.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { Account.load(context) }
    LaunchedEffect(Unit) {
        while (true) {
            now = SystemClock.elapsedRealtime()
            waiting = WatchRecorder.outbox(context).waiting().size
            delay(500)
        }
    }
    MaterialTheme {
        Box(Modifier.fillMaxSize().background(Ground), contentAlignment = Alignment.Center) {
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Text(
                    text = recording?.let { clock(now - it.startedElapsed) } ?: "",
                    color = Paper,
                    fontSize = 22.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.height(30.dp),
                )
                val label = stringResource(if (recording != null) R.string.stop else R.string.start)
                // The key is Seogi's own mark: paper while idle, red while it records.
                Box(
                    Modifier
                        .size(108.dp)
                        .clip(CircleShape)
                        .clickable(onClick = onKey)
                        .semantics { contentDescription = label },
                    contentAlignment = Alignment.Center,
                ) {
                    Image(
                        painter = painterResource(R.drawable.ic_mark),
                        contentDescription = null,
                        colorFilter = ColorFilter.tint(if (recording != null) Red else Paper),
                        // The drawing has room around the mark. Everything on this screen
                        // (30 + 108 + 30 + 4 + 16 dp) fits the smallest round watch, 192 dp.
                        modifier = Modifier.size(108.dp),
                    )
                }
                // One line under the key: why it cannot record when it cannot,
                // otherwise where the recordings go (the phone's Google account).
                val (line, lineColor) = when {
                    micRefused -> stringResource(R.string.need_mic) to Red
                    failed -> stringResource(R.string.cannot_record) to Red
                    recording?.silenced == true -> stringResource(R.string.mic_silenced) to Red
                    recording == null && wasSilent >= 1000 -> stringResource(R.string.was_silent, length(wasSilent)) to Paper.copy(alpha = 0.6f)
                    else -> when (val a = account) {
                        is Account.Known.SignedIn -> (a.email.ifEmpty { stringResource(R.string.account_unknown_address) }) to Paper.copy(alpha = 0.6f)
                        Account.Known.SignedOut -> stringResource(R.string.account_none) to Red
                        Account.Known.Unknown -> "" to Paper
                    }
                }
                Text(
                    text = line,
                    color = lineColor,
                    fontSize = 12.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    textAlign = TextAlign.Center,
                    lineHeight = 15.sp,
                    modifier = Modifier.width(156.dp).height(30.dp),
                )
                Spacer(Modifier.height(4.dp))
                // One dot for each recording the phone does not have yet.
                val waitingLabel = stringResource(R.string.waiting_for_phone, waiting)
                Row(
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                    modifier = Modifier.height(16.dp).semantics { if (waiting > 0) contentDescription = waitingLabel },
                ) {
                    repeat(waiting.coerceAtMost(5)) {
                        Box(Modifier.size(6.dp).clip(CircleShape).background(Paper.copy(alpha = 0.45f)))
                    }
                }
            }
        }
    }
}

/** `45초`, `3분`. */
@Composable
private fun length(ms: Long): String {
    val s = (ms / 1000).toInt()
    return if (s < 60) stringResource(R.string.seconds, s) else stringResource(R.string.minutes, s / 60)
}

private fun clock(ms: Long): String {
    val s = (ms / 1000).coerceAtLeast(0)
    return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
}
