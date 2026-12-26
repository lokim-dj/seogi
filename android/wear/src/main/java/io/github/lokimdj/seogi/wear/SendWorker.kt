package io.github.lokimdj.seogi.wear

import android.app.ActivityManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import androidx.core.app.NotificationCompat
import androidx.work.BackoffPolicy
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkInfo
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import com.google.android.gms.wearable.CapabilityClient
import com.google.android.gms.wearable.Wearable
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.tasks.await
import kotlinx.coroutines.withTimeoutOrNull
import java.io.File
import java.util.concurrent.TimeUnit

/**
 * Sends the finished recordings to Seogi on the phone; [SendRun] says which
 * and how many a run, and what comes after. A file is deleted when the phone
 * answers that it saved it ([LinkListener]); a phone out of reach, or one
 * that does not answer, means trying again.
 *
 * Over Bluetooth a long meeting takes longer than the ten minutes Android
 * gives a job, and a transfer cut there starts over from nothing, so the run
 * becomes a foreground service (kind "connected device": it talks to the
 * paired phone), which has no such limit. Android allows that only while the
 * app is on the screen: as it is when a recording is stopped, or whenever
 * the user opens it. Until then the run is an ordinary one, and when Android
 * ends it the watch says the app has to be open ([Outbox.cut]).
 */
class SendWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    private val outbox = WatchRecorder.outbox(applicationContext)

    override suspend fun doWork(): Result {
        outbox.recoverLeftovers(WatchRecorder.activeStart())
        // After a pause a new round begins: everything may be tried again.
        val failed = if (runAttemptCount == 0) inputData.getLongArray(KEY_FAILED)?.toSet().orEmpty() else emptySet()
        val round = inputData.getInt(KEY_ROUND, 0) + runAttemptCount
        return when (val after = SendRun(outbox, failed, round, ::phone, ::holdForeground, ::send).go()) {
            After.Nothing -> Result.success()
            After.Later -> Result.retry()
            is After.Again -> {
                WorkManager.getInstance(applicationContext)
                    .enqueueUniqueWork(NAME, ExistingWorkPolicy.APPEND_OR_REPLACE, request(after.failed, after.round))
                Result.success()
            }
        }
    }

    private suspend fun phone(): String? = try {
        Wearable.getCapabilityClient(applicationContext)
            .getCapability(Link.PHONE, CapabilityClient.FILTER_REACHABLE).await()
            .nodes.let { nodes -> nodes.firstOrNull { it.isNearby } ?: nodes.firstOrNull() }?.id
    } catch (_: Exception) {
        null
    }

    private suspend fun send(phone: String, startedAt: Long, file: File): Boolean {
        holdForeground()
        val channels = Wearable.getChannelClient(applicationContext)
        try {
            val channel = channels.openChannel(phone, Link.recording(startedAt, file.length()))
                .awaitWithin(ANSWER_MS, late = { channels.close(it) }) ?: return false
            try {
                writeWhileMoving(
                    file, looks = STALL_LOOKS, everyMs = LOOK_MS,
                    open = { channels.getOutputStream(channel).await() },
                    cut = { try { channels.close(channel).await() } catch (_: Exception) {} },
                    atLook = { holdForeground() },
                )
                // The phone saves it, then answers; the listener deletes the file.
                withTimeoutOrNull(ANSWER_MS) { while (file.exists()) delay(1000) }
            } finally {
                try { channels.close(channel).await() } catch (_: Exception) {}
            }
        } catch (e: Exception) {
            if (!currentCoroutineContext().isActive) {
                if (SendRun.cutByLimit(stopReason, held)) outbox.cut(startedAt)
                throw e
            }
        }
        return !file.exists()
    }

    private var held = false

    /**
     * Keeps this run past ten minutes, once the app is on the screen. Not
     * even asked otherwise: WorkManager counts a refused run as held all the
     * same and would no longer stop it when Android ends its job. True while
     * it is held.
     */
    private suspend fun holdForeground(): Boolean {
        if (held) return true
        val me = ActivityManager.RunningAppProcessInfo().also(ActivityManager::getMyMemoryState)
        if (me.importance > ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND) return false
        try {
            setForeground(ForegroundInfo(NOTIFICATION_ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE))
            held = true
            outbox.forgetCuts()
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            // Left the screen just then: an ordinary run, asked again at the next look.
        }
        return held
    }

    /** Android holds it back for ten seconds, so a short recording sends without showing it. */
    private fun notification(): Notification {
        val c = applicationContext
        c.getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, c.getString(R.string.sending), NotificationManager.IMPORTANCE_LOW),
        )
        return NotificationCompat.Builder(c, CHANNEL)
            .setSmallIcon(R.drawable.ic_mark)
            .setColor(c.getColor(R.color.seal_red))
            .setContentTitle(c.getString(R.string.app_name))
            .setContentText(c.getString(R.string.sending))
            .setOngoing(true)
            .setSilent(true)
            .setLocalOnly(true)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setContentIntent(
                PendingIntent.getActivity(
                    c, 0, Intent(c, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE,
                ),
            )
            .build()
    }

    companion object {
        private const val CHANNEL = "sending"
        private const val NOTIFICATION_ID = 2
        private const val NAME = "send-recordings"
        private const val ANSWER_MS = 2 * 60 * 1000L
        /** Given up when nothing moved for two minutes: this many looks, this far apart. */
        private const val STALL_LOOKS = 12
        private const val LOOK_MS = 10_000L

        private const val KEY_FAILED = "failed"
        private const val KEY_ROUND = "round"
        /** A night without the phone must not make the pauses after it hours long. */
        private const val MAX_ROUND = 9

        /** [failed] were tried already; the pause before the next try is a minute longer with each [round] in vain. */
        private fun request(failed: Set<Long> = emptySet(), round: Int = 0) = OneTimeWorkRequestBuilder<SendWorker>()
            .setInputData(workDataOf(KEY_FAILED to failed.toLongArray(), KEY_ROUND to round))
            .setBackoffCriteria(BackoffPolicy.LINEAR, 1L + round.coerceAtMost(MAX_ROUND), TimeUnit.MINUTES)
            .build()

        /**
         * A recording just finished: after what is being sent now, else at
         * once, not after the wait an earlier one that did not get through
         * left behind.
         */
        fun after(context: Context) {
            val wm = WorkManager.getInstance(context)
            val infos = wm.getWorkInfosForUniqueWork(NAME)
            infos.addListener({
                val running = try { infos.get().any { it.state == WorkInfo.State.RUNNING } } catch (_: Exception) { false }
                wm.enqueueUniqueWork(NAME, if (running) ExistingWorkPolicy.APPEND_OR_REPLACE else ExistingWorkPolicy.REPLACE, request())
            }, Runnable::run)
        }

        /**
         * The phone came back in reach or the screen opened: try now instead
         * of waiting out the backoff, but never cut a send under way.
         */
        fun nudge(context: Context) {
            val wm = WorkManager.getInstance(context)
            val running = try {
                wm.getWorkInfosForUniqueWork(NAME).get().any { it.state == WorkInfo.State.RUNNING }
            } catch (_: Exception) {
                false
            }
            if (!running) wm.enqueueUniqueWork(NAME, ExistingWorkPolicy.REPLACE, request())
        }
    }
}
