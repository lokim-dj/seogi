package io.github.lokimdj.seogi.wear

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkInfo
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.google.android.gms.wearable.CapabilityClient
import com.google.android.gms.wearable.Wearable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.tasks.await
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.coroutineScope
import java.util.concurrent.TimeUnit

/**
 * Sends the oldest finished recording to Seogi on the phone, one a run (a
 * run must end within WorkManager's ten minutes), and queues the next. A
 * file is deleted when the phone answers that it saved it ([LinkListener]);
 * a phone out of reach, or one that does not answer, means trying again.
 */
class SendWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val outbox = WatchRecorder.outbox(applicationContext)
        outbox.recoverLeftovers(WatchRecorder.activeStart())
        val (startedAt, file) = outbox.waiting().firstOrNull() ?: return Result.success()
        val phone = try {
            Wearable.getCapabilityClient(applicationContext)
                .getCapability(Link.PHONE, CapabilityClient.FILTER_REACHABLE).await()
                .nodes.let { nodes -> nodes.firstOrNull { it.isNearby } ?: nodes.firstOrNull() }
        } catch (_: Exception) {
            null
        } ?: return Result.retry()
        val channels = Wearable.getChannelClient(applicationContext)
        val bytes = file.length()
        try {
            val channel = channels.openChannel(phone.id, Link.recording(startedAt, bytes)).await()
            try {
                coroutineScope {
                    // A phone that stops reading would hold the write forever:
                    // closing the channel ends it with an error.
                    val watchdog = launch {
                        delay(WRITE_MS)
                        try { channels.close(channel).await() } catch (_: Exception) {}
                    }
                    try {
                        withContext(Dispatchers.IO) {
                            channels.getOutputStream(channel).await().use { out -> file.inputStream().use { it.copyTo(out) } }
                        }
                    } finally {
                        watchdog.cancel()
                    }
                }
                // The phone saves it, then answers; the listener deletes the file.
                withTimeoutOrNull(ANSWER_MS) { while (file.exists()) delay(1000) }
            } finally {
                try { channels.close(channel).await() } catch (_: Exception) {}
            }
        } catch (_: Exception) {
            return Result.retry()
        }
        if (file.exists()) return Result.retry()
        if (outbox.waiting().isNotEmpty()) after(applicationContext)
        return Result.success()
    }

    companion object {
        private const val NAME = "send-recordings"
        private const val ANSWER_MS = 2 * 60 * 1000L
        /** Long enough for a few hours' recording over Bluetooth, short of the ten minutes. */
        private const val WRITE_MS = 7 * 60 * 1000L

        private fun request() = OneTimeWorkRequestBuilder<SendWorker>()
            .setBackoffCriteria(BackoffPolicy.LINEAR, 1, TimeUnit.MINUTES)
            .build()

        /** A recording just finished, or one more waits: after whatever is being sent now. */
        fun after(context: Context) {
            WorkManager.getInstance(context).enqueueUniqueWork(NAME, ExistingWorkPolicy.APPEND_OR_REPLACE, request())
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
