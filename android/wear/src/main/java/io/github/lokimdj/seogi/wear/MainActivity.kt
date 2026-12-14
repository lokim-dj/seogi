package io.github.lokimdj.seogi.wear

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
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
 * The watch's one screen: a red key that starts and stops the recording,
 * the running time above it, and a dot for each recording still waiting for
 * the phone. The tile opens this screen with what to do.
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
    val recording = state as? WatchState.Recording
    val context = androidx.compose.ui.platform.LocalContext.current
    var now by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    var waiting by remember { mutableIntStateOf(0) }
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
                Spacer(Modifier.height(8.dp))
                val label = stringResource(if (recording != null) R.string.stop else R.string.start)
                Box(
                    Modifier
                        .size(88.dp)
                        .clip(CircleShape)
                        .background(Red)
                        .clickable(onClick = onKey)
                        .semantics { contentDescription = label },
                    contentAlignment = Alignment.Center,
                ) {
                    if (recording != null) {
                        Box(Modifier.size(28.dp).clip(RoundedCornerShape(6.dp)).background(Paper))
                    }
                }
                Spacer(Modifier.height(12.dp))
                when {
                    micRefused || failed -> Text(
                        text = stringResource(if (micRefused) R.string.need_mic else R.string.cannot_record),
                        color = Red,
                        fontSize = 13.sp,
                        textAlign = TextAlign.Center,
                    )
                    else -> {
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
    }
}

private fun clock(ms: Long): String {
    val s = (ms / 1000).coerceAtLeast(0)
    return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
}
