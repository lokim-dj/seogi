package io.github.lokimdj.seogi.wear

import android.app.ActivityManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.SystemClock
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.work.BackoffPolicy
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.OneTimeWorkRequest
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import com.google.android.gms.wearable.CapabilityClient
import com.google.android.gms.wearable.Wearable
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.tasks.await
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.File
import java.util.UUID
import java.util.concurrent.ExecutionException
import java.util.concurrent.Executors
import java.util.concurrent.Future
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
 * ends it that recording waits for the app to be open, and the watch says so
 * ([Outbox.cut], [LeftNotice]).
 */
class SendWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    private val outbox = WatchRecorder.outbox(applicationContext)

    override suspend fun doWork(): Result {
        outbox.recoverLeftovers(WatchRecorder.activeStart())
        LeftNotice.update(applicationContext, outbox)
        val failed = inputData.getLongArray(KEY_FAILED)?.toSet().orEmpty()
        val round = inputData.getInt(KEY_ROUND, 0)
        try {
            val next = when (val after = SendRun(outbox, failed, round, ::phone, ::holdForeground, ::onScreen, ::send).go()) {
                // Something queued is what brings WorkManager back after a restart of the watch, and the notice with it.
                After.Nothing -> if (outbox.needsScreen()) request(waitMinutes = LOOK_AGAIN_MINUTES).build() else null
                is After.Again -> request(after.failed, after.round).build()
                // Everything may be tried again after the pause.
                is After.Later -> request(round = after.round + 1, waitMinutes = SendRun.pauseMinutes(after.round)).build()
            }
            if (next != null) withContext(Dispatchers.IO) { follow(applicationContext, atOnce = false, next).get() }
            return Result.success()
        } finally {
            if (held) {
                holding = false
                LeftNotice.update(applicationContext, outbox)
            }
        }
    }

    private fun onScreen(): Boolean {
        val me = ActivityManager.RunningAppProcessInfo().also(ActivityManager::getMyMemoryState)
        return me.importance <= ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND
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
        var began: Long? = null
        try {
            val channel = channels.openChannel(phone, Link.recording(startedAt, file.length()))
                .awaitWithin(ANSWER_MS, late = { channels.close(it) }) ?: return false
            began = SystemClock.elapsedRealtime()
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
                val ranMs = began?.let { SystemClock.elapsedRealtime() - it } ?: 0
                if (SendRun.cutByLimit(stopReason, held, ranMs) && outbox.cut(startedAt)) {
                    LeftNotice.update(applicationContext, outbox, first = true)
                }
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
        if (!onScreen()) return false
        try {
            setForeground(ForegroundInfo(NOTIFICATION_ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE))
            held = true
            holding = true
            LeftNotice.update(applicationContext, outbox)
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
        private const val TAG = "Seogi"
        private const val CHANNEL = "sending"
        private const val NOTIFICATION_ID = 2
        private const val NAME = "send-recordings"
        private const val ANSWER_MS = 2 * 60 * 1000L
        /** Given up when nothing moved for two minutes: this many looks, this far apart. */
        private const val STALL_LOOKS = 12
        private const val LOOK_MS = 10_000L

        /** Such a run sends nothing in the background and ends at once. */
        private const val LOOK_AGAIN_MINUTES = 6 * 60L

        private const val KEY_FAILED = "failed"
        private const val KEY_ROUND = "round"

        /** A run goes on whether or not the app stays open, so the screen need not ask for that now. */
        @Volatile
        var holding = false
            private set

        /** [failed] were tried already in this [round]. The backoff is only for a run Android itself stopped. */
        private fun request(failed: Set<Long> = emptySet(), round: Int = 0, waitMinutes: Long = 0) = OneTimeWorkRequestBuilder<SendWorker>()
            .setInitialDelay(waitMinutes, TimeUnit.MINUTES)
            .setInputData(workDataOf(KEY_FAILED to failed.toLongArray(), KEY_ROUND to round))
            .setBackoffCriteria(BackoffPolicy.LINEAR, 1, TimeUnit.MINUTES)

        /**
         * A recording just finished, the screen opened (the only time a long
         * one may go) or the phone came back in reach: a run as soon as the
         * one going on ends, never after a pause an earlier failure left
         * behind. One under way is never cut; it may have looked just before.
         */
        fun now(context: Context): Future<*> = follow(context.applicationContext, atOnce = true, request().build())

        /** Looking at the queue and changing it go together, one after another. */
        private val line = Executors.newSingleThreadExecutor()

        private fun follow(context: Context, atOnce: Boolean, next: OneTimeWorkRequest): Future<*> = line.submit {
            val wm = WorkManager.getInstance(context)
            // The run going on can end between the look and the change: then look again.
            repeat(3) {
                val queue = try {
                    wm.getWorkInfosForUniqueWork(NAME).get()
                } catch (e: ExecutionException) {
                    Log.w(TAG, "the queue could not be read", e)
                    emptyList()
                }
                when (Follow.of(atOnce, queue.map { it.state })) {
                    Follow.LEAVE -> return@submit
                    Follow.APPEND -> return@submit add(wm, ExistingWorkPolicy.APPEND_OR_REPLACE, next)
                    Follow.REPLACE -> return@submit add(wm, ExistingWorkPolicy.REPLACE, next)
                    Follow.HURRY -> if (queue.filter { Follow.waits(it.state) }.all { hurry(wm, it.id) }) return@submit
                }
            }
            add(wm, ExistingWorkPolicy.APPEND_OR_REPLACE, next)
        }

        private fun add(wm: WorkManager, policy: ExistingWorkPolicy, next: OneTimeWorkRequest) {
            try {
                wm.enqueueUniqueWork(NAME, policy, next).result.get()
            } catch (e: ExecutionException) {
                Log.w(TAG, "a run could not be queued", e)
                throw e
            }
        }

        /** Changed where it stands, so it never leaves the queue. False when it began meanwhile, or is gone. */
        private fun hurry(wm: WorkManager, id: UUID): Boolean = try {
            wm.updateWork(request().setId(id).build()).get() == WorkManager.UpdateResult.APPLIED_IMMEDIATELY
        } catch (e: ExecutionException) {
            Log.w(TAG, "the run that waits could not be hurried", e)
            false
        }
    }
}
