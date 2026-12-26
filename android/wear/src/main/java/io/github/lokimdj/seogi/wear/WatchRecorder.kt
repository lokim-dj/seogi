package io.github.lokimdj.seogi.wear

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioManager
import android.media.AudioRecordingConfiguration
import android.media.MediaRecorder
import android.os.IBinder
import android.os.PowerManager
import android.os.StatFs
import android.os.SystemClock
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.wear.ongoing.OngoingActivity
import androidx.wear.tiles.TileService
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.File

/** What the watch's recorder is doing, for the screen and the tile. */
sealed interface WatchState {
    data object Idle : WatchState
    data class Recording(
        val startedAt: Long,
        val startedElapsed: Long,
        /** Android silences the microphone (a call, another app, switched off): the recording goes on without sound. */
        val silenced: Boolean = false,
    ) : WatchState
}

/**
 * Records the watch's microphone in a foreground service, so it keeps going
 * with the screen off. Started only from the app's screen or its tile (both
 * open the screen first): Android lets a microphone service start only while
 * the app is in front.
 */
class WatchRecorder : Service() {
    private var recorder: MediaRecorder? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var silence = SilenceLog()

    /** Android tells a recorder's own callback about that recorder only, so other apps' recordings never count. */
    private val micChanged = object : AudioManager.AudioRecordingCallback() {
        override fun onRecordingConfigChanged(configs: List<AudioRecordingConfiguration>) {
            configs.firstOrNull()?.let { heard(it.isClientSilenced) }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_START -> if (_state.value == WatchState.Idle) begin()
            ACTION_STOP -> finish()
        }
        if (_state.value == WatchState.Idle) stopSelf()
        return START_NOT_STICKY
    }

    private fun begin() {
        val startedAt = System.currentTimeMillis()
        // Claimed before the file exists, so the sender never takes it for a crash's leftover.
        claimed = startedAt
        val outbox = outbox(this)
        outbox.dir.mkdirs()
        try {
            startForeground(NOTIFICATION_ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        } catch (e: Exception) {
            fail(R.string.cannot_record)
            return
        }
        val free = try { StatFs(outbox.dir.path).availableBytes } catch (_: Exception) { Long.MAX_VALUE }
        if (free < MIN_FREE) {
            fail(R.string.no_space)
            return
        }
        try {
            // Kept at once, so a setup that fails part way is still released below.
            recorder = MediaRecorder(this)
            recorder?.apply {
                setAudioSource(MediaRecorder.AudioSource.MIC)
                setOutputFormat(MediaRecorder.OutputFormat.AAC_ADTS)
                setAudioEncoder(MediaRecorder.AudioEncoder.AAC)
                setAudioChannels(1)
                setAudioSamplingRate(SAMPLE_RATE)
                setAudioEncodingBitRate(BIT_RATE)
                setOutputFile(outbox.recording(startedAt))
                setOnErrorListener { _, _, _ -> finish() }
                prepare()
            }
        } catch (e: Exception) {
            giveUp(outbox, startedAt, R.string.cannot_record)
            return
        }
        try {
            // Opening the microphone: this is where another app holding it shows.
            recorder?.start()
        } catch (e: Exception) {
            giveUp(outbox, startedAt, R.string.mic_busy)
            return
        }
        wakeLock = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "seogi:watch-recording")
            .apply { acquire(MAX_WAKE_MS) }
        _state.value = WatchState.Recording(startedAt, SystemClock.elapsedRealtime())
        refreshTile(this)
        silence = SilenceLog()
        _wasSilentMs.value = 0
        try {
            recorder?.registerAudioRecordingCallback(mainExecutor, micChanged)
            // Silenced from the start (a call already going): no change will come to say so.
            recorder?.activeRecordingConfiguration?.let { heard(it.isClientSilenced) }
        } catch (_: Exception) { /* the recording matters more than knowing this */ }
    }

    /** Android silenced the watch's microphone, or gave it back: shown, and one short buzz about it. */
    private fun heard(silenced: Boolean) {
        val s = _state.value as? WatchState.Recording ?: return
        val nudge = silence.hear(silenced, SystemClock.elapsedRealtime() - s.startedElapsed) ?: return
        _state.value = s.copy(silenced = silenced)
        try {
            getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification(silenced))
        } catch (_: SecurityException) {}
        if (nudge) {
            getSystemService(Vibrator::class.java)?.vibrate(
                VibrationEffect.createPredefined(VibrationEffect.EFFECT_DOUBLE_CLICK),
                VibrationAttributes.createForUsage(VibrationAttributes.USAGE_NOTIFICATION),
            )
        }
    }

    private fun finish() {
        val s = _state.value as? WatchState.Recording ?: return
        try { recorder?.unregisterAudioRecordingCallback(micChanged) } catch (_: Exception) {}
        _wasSilentMs.value = silence.totalMs(SystemClock.elapsedRealtime() - s.startedElapsed)
        try { recorder?.stop() } catch (_: Exception) { /* too short: the stream may be empty */ }
        recorder?.release()
        recorder = null
        wakeLock?.takeIf { it.isHeld }?.release()
        outbox(this).finish(s.startedAt)
        claimed = null
        _state.value = WatchState.Idle
        refreshTile(this)
        SendWorker.after(this)
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    private fun giveUp(outbox: Outbox, startedAt: Long, why: Int) {
        recorder?.release()
        recorder = null
        outbox.recording(startedAt).delete()
        fail(why)
    }

    private fun fail(why: Int) {
        claimed = null
        _state.value = WatchState.Idle
        _failure.value = why
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        // Ended by the system while recording: keep what there is and send it.
        if (recorder != null) finish()
        wakeLock?.takeIf { it.isHeld }?.release()
        super.onDestroy()
    }

    private fun notification(silenced: Boolean = false): android.app.Notification {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL, getString(R.string.channel_recording), NotificationManager.IMPORTANCE_LOW),
        )
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE,
        )
        val builder = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_mark)
            .setColor(getColor(R.color.seal_red))
            .setContentTitle(getString(R.string.app_name))
            .setContentText(getString(if (silenced) R.string.mic_silenced else R.string.recording).replace("\n", " "))
            .setOngoing(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_STOPWATCH)
            .setContentIntent(open)
        // The mark on the watch face that leads back to the recording.
        OngoingActivity.Builder(this, NOTIFICATION_ID, builder)
            .setStaticIcon(R.drawable.ic_mark)
            .setTouchIntent(open)
            .build()
            .apply(this)
        return builder.build()
    }

    companion object {
        const val ACTION_START = "io.github.lokimdj.seogi.wear.START"
        const val ACTION_STOP = "io.github.lokimdj.seogi.wear.STOP"
        private const val CHANNEL = "recording"
        private const val NOTIFICATION_ID = 1

        /** AAC-LC mono at 16 kHz, 32 kbps: speech as the computer transcribes it, about 14 MB an hour. */
        const val SAMPLE_RATE = 16_000
        const val BIT_RATE = 32_000
        private const val MIN_FREE = 100L * 1024 * 1024
        private const val MAX_WAKE_MS = 6 * 60 * 60 * 1000L

        private val _state = MutableStateFlow<WatchState>(WatchState.Idle)
        val state: StateFlow<WatchState> = _state.asStateFlow()

        private val _failure = MutableStateFlow<Int?>(null)
        /** Why the last start did not work, as a string resource (microphone busy, no room); the screen shows it once. */
        val failure: StateFlow<Int?> = _failure.asStateFlow()
        fun clearFailure() { _failure.value = null }

        private val _wasSilentMs = MutableStateFlow(0L)
        /** How long the recording that just ended had no sound; the screen says it once. */
        val wasSilentMs: StateFlow<Long> = _wasSilentMs.asStateFlow()
        fun clearWasSilent() { _wasSilentMs.value = 0 }

        fun outbox(context: Context) = Outbox(File(context.filesDir, "recordings"))

        /** The recording being started or running, whose file the sender must leave alone. */
        @Volatile private var claimed: Long? = null

        fun activeStart(): Long? = claimed

        fun start(context: Context) = ContextCompat.startForegroundService(
            context, Intent(context, WatchRecorder::class.java).setAction(ACTION_START),
        )

        fun stop(context: Context) = context.startService(Intent(context, WatchRecorder::class.java).setAction(ACTION_STOP))

        /** The tile shows the key's new face; a watch that refuses only keeps the old one. */
        fun refreshTile(context: Context) {
            try {
                TileService.getUpdater(context.applicationContext).requestUpdate(RecordTile::class.java)
            } catch (_: Exception) {}
        }
    }
}
