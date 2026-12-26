package io.github.lokimdj.seogi.wear

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.os.SystemClock
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.requiredSize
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
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import androidx.wear.compose.material.MaterialTheme
import androidx.wear.compose.material.Text
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The watch's one screen, for recording only (reading and fixing happen on
 * the phone or the computer): Seogi's mark as the key that starts and stops
 * the recording (it turns red while recording), above it the running time or
 * how many recordings still wait for the phone, and below it the Google
 * account the recordings go to. The tile opens this screen with what to do.
 */
class MainActivity : ComponentActivity() {
    private var startWhenAllowed = false
    /** What the tile asked for, done once the screen is in front ([onResume]). */
    private var asked: String? = null
    private var micRefused by mutableStateOf(false)

    private val askMic = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->
        val ok = granted[Manifest.permission.RECORD_AUDIO] == true || hasMic()
        noteMic(refused = !ok)
        if (ok && startWhenAllowed) WatchRecorder.start(this)
        startWhenAllowed = false
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) asked = intent?.getStringExtra(EXTRA_DO)
        lifecycleScope.launch { repeatOnLifecycle(Lifecycle.State.RESUMED) { SendWorker.opened(applicationContext) } }
        setContent { Screen(onKey = ::toggle, micRefused = micRefused) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        asked = intent.getStringExtra(EXTRA_DO)
    }

    override fun onResume() {
        super.onResume()
        // Allowed in the settings meanwhile, or still refused from last time.
        noteMic(refused = !hasMic() && prefs.getBoolean(KEY_REFUSED, false))
        // A microphone service may start only with the app in front: now it is.
        when (asked) {
            DO_START -> if (WatchRecorder.state.value == WatchState.Idle) start()
            DO_STOP -> WatchRecorder.stop(this)
        }
        asked = null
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

    private val prefs get() = getPreferences(MODE_PRIVATE)

    /** Kept across restarts, so the screen says it at once and the key knows not to ask in vain. */
    private fun noteMic(refused: Boolean) {
        micRefused = refused
        prefs.edit().putBoolean(KEY_REFUSED, refused).apply()
    }

    private fun start() {
        WatchRecorder.clearFailure()
        if (hasMic()) {
            noteMic(refused = false)
            WatchRecorder.start(this)
            return
        }
        // Refused before and Android would show no dialog any more: only its settings can allow it.
        if (micRefused && !shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO)) {
            try {
                startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
            } catch (_: ActivityNotFoundException) {}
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
        private const val KEY_REFUSED = "mic_refused"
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
    val failure by WatchRecorder.failure.collectAsStateWithLifecycle()
    val wasSilent by WatchRecorder.wasSilentMs.collectAsStateWithLifecycle()
    val recording = state as? WatchState.Recording
    val context = androidx.compose.ui.platform.LocalContext.current
    var now by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    var waiting by remember { mutableIntStateOf(0) }
    var needsScreen by remember { mutableStateOf(false) }
    val account by Account.state.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { Account.load(context) }
    LaunchedEffect(Unit) {
        while (true) {
            now = SystemClock.elapsedRealtime()
            val outbox = WatchRecorder.outbox(context)
            waiting = outbox.waiting().size
            needsScreen = !SendWorker.holding && outbox.needsScreen()
            delay(500)
        }
    }
    MaterialTheme {
        Box(Modifier.fillMaxSize().background(Ground), contentAlignment = Alignment.Center) {
            // Text sizes grow with the watch's setting, so the room for them does too: nothing is
            // cut, and the key stays put whatever the lines say. All of it fits a 192 dp round watch.
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                val waitingLabel = stringResource(R.string.waiting_for_phone, waiting)
                Box(Modifier.heightIn(min = room(TIME_LINE)), contentAlignment = Alignment.BottomCenter) {
                    if (recording != null) {
                        Text(clock(now - recording.startedElapsed), color = Paper, fontSize = 22.sp, fontWeight = FontWeight.Medium, lineHeight = TIME_LINE)
                    } else if (waiting > 0) {
                        // The phone does not have these yet; they go by themselves once it is near.
                        Text(
                            stringResource(R.string.waiting, waiting), color = Paper.copy(alpha = 0.6f), fontSize = 12.sp, lineHeight = LINE,
                            modifier = Modifier.semantics { contentDescription = waitingLabel },
                        )
                    }
                }
                val label = stringResource(if (recording != null) R.string.stop else R.string.start)
                // The key is Seogi's own mark: paper while idle, red while it records.
                Box(
                    Modifier
                        .size(84.dp)
                        .clip(CircleShape)
                        .clickable(onClick = onKey)
                        .semantics { contentDescription = label },
                    contentAlignment = Alignment.Center,
                ) {
                    Image(
                        painter = painterResource(R.drawable.ic_mark),
                        contentDescription = null,
                        colorFilter = ColorFilter.tint(if (recording != null) Red else Paper),
                        // The drawing has empty room around the mark, which may lie under the text.
                        modifier = Modifier.requiredSize(108.dp),
                    )
                }
                // Under the key: why it cannot record when it cannot, that no sound comes in,
                // otherwise where the recordings go (the phone's Google account).
                val quiet = Paper.copy(alpha = 0.6f)
                val why = failure
                val (line, lineColor) = when {
                    micRefused -> stringResource(R.string.need_mic) to Red
                    why != null -> stringResource(why) to Red
                    recording?.silenced == true -> stringResource(R.string.mic_silenced) to Red
                    recording == null && wasSilent >= 1000 -> stringResource(R.string.was_silent, length(wasSilent)) to quiet
                    // One that is too long for the background; not said while the sending goes on by itself.
                    recording == null && needsScreen -> stringResource(R.string.needs_screen) to Paper
                    else -> when (val a = account) {
                        is Account.Known.SignedIn -> (shortAddress(a.email).ifEmpty { stringResource(R.string.account_unknown_address) }) to quiet
                        Account.Known.SignedOut -> stringResource(R.string.account_none) to Red
                        Account.Known.Unknown -> "" to Paper
                    }
                }
                Text(
                    text = line,
                    color = lineColor,
                    fontSize = 12.sp,
                    textAlign = TextAlign.Center,
                    lineHeight = LINE,
                    modifier = Modifier.width(156.dp).heightIn(min = room(LINE) * 2)
                        .then(if (micRefused) Modifier.clickable(onClick = onKey) else Modifier),
                )
            }
        }
    }
}

private val TIME_LINE = 26.sp
private val LINE = 15.sp

/** The height a line of text takes at the watch's text size. */
@Composable
private fun room(line: TextUnit): Dp = with(LocalDensity.current) { line.toDp() }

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
