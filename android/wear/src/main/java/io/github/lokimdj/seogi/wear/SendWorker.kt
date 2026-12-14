package io.github.lokimdj.seogi.wear

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.google.android.gms.wearable.CapabilityClient
import com.google.android.gms.wearable.Wearable
import kotlinx.coroutines.delay
import kotlinx.coroutines.tasks.await
import kotlinx.coroutines.withTimeoutOrNull
import java.util.concurrent.TimeUnit

/**
 * Sends the finished recordings to Seogi on the phone, oldest first. A file
 * is deleted when the phone answers that it saved it ([LinkListener]); a
 * phone out of reach, or one that does not answer, means trying again later.
 */
class SendWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val outbox = WatchRecorder.outbox(applicationContext)
        outbox.recoverLeftovers(WatchRecorder.activeStart())
        val waiting = outbox.waiting()
        if (waiting.isEmpty()) return Result.success()
        val phone = try {
            Wearable.getCapabilityClient(applicationContext)
                .getCapability(Link.PHONE, CapabilityClient.FILTER_REACHABLE).await()
                .nodes.let { nodes -> nodes.firstOrNull { it.isNearby } ?: nodes.firstOrNull() }
        } catch (_: Exception) {
            null
        } ?: return Result.retry()
        val channels = Wearable.getChannelClient(applicationContext)
        for ((startedAt, file) in waiting) {
            val bytes = file.length()
            try {
                val channel = channels.openChannel(phone.id, Link.recording(startedAt, bytes)).await()
                try {
                    channels.getOutputStream(channel).await().use { out -> file.inputStream().use { it.copyTo(out) } }
                    // The phone saves it, then answers; the listener deletes the file.
                    withTimeoutOrNull(ANSWER_MS) { while (file.exists()) delay(1000) }
                } finally {
                    try { channels.close(channel).await() } catch (_: Exception) {}
                }
            } catch (_: Exception) {
                return Result.retry()
            }
            if (file.exists()) return Result.retry()
        }
        return Result.success()
    }

    companion object {
        private const val NAME = "send-recordings"
        private const val ANSWER_MS = 3 * 60 * 1000L

        private fun request() = OneTimeWorkRequestBuilder<SendWorker>()
            .setBackoffCriteria(BackoffPolicy.LINEAR, 1, TimeUnit.MINUTES)
            .build()

        /** A recording just finished: after whatever is being sent now. */
        fun soon(context: Context) {
            WorkManager.getInstance(context).enqueueUniqueWork(NAME, ExistingWorkPolicy.APPEND_OR_REPLACE, request())
        }

        /** The phone is back in reach: try now, without waiting out the backoff. */
        fun now(context: Context) {
            WorkManager.getInstance(context).enqueueUniqueWork(NAME, ExistingWorkPolicy.REPLACE, request())
        }

        /** The screen opened: send what waits, unless that is under way. */
        fun ifIdle(context: Context) {
            WorkManager.getInstance(context).enqueueUniqueWork(NAME, ExistingWorkPolicy.KEEP, request())
        }
    }
}
