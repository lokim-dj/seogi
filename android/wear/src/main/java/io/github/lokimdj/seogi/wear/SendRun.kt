package io.github.lokimdj.seogi.wear

import androidx.work.WorkInfo
import java.io.File

/** What comes after a run of [SendWorker]. */
sealed interface After {
    /** Nothing waits any more. */
    data object Nothing : After

    /** Others wait that were not tried yet: a new run at once, which leaves [failed] alone. */
    data class Again(val failed: Set<Long>, val round: Int) : After

    /** The phone is out of reach, or everything waiting was tried and failed: later. */
    data object Later : After
}

/**
 * One run of sending, and what comes after it.
 *
 * An ordinary run sends one recording, since Android ends it after ten
 * minutes; one [held] as a foreground service goes on to the next, as the
 * run after it could no longer be held once the screen is off.
 *
 * A recording that fails does not make the others wait: they are tried at
 * once, each run leaving out what already failed in this [round]. When all
 * of them failed the round is over and only then is there a wait, longer
 * with every round in which nothing got through, so a phone that takes
 * nothing is not tried without a pause.
 */
class SendRun(
    private val outbox: Outbox,
    private val failedBefore: Set<Long>,
    private val round: Int,
    /** The phone's id, null when it is out of reach. */
    private val phone: suspend () -> String?,
    private val held: suspend () -> Boolean,
    /** True once the phone has the recording. */
    private val send: suspend (phone: String, startedAt: Long, file: File) -> Boolean,
    private val now: () -> Long = System::currentTimeMillis,
) {
    suspend fun go(): After {
        val failed = failedBefore.toMutableSet()
        var sent = false
        while (true) {
            val (startedAt, file) = outbox.next(except = failed) ?: break
            val node = phone() ?: return After.Later
            outbox.tried(startedAt, now())
            if (send(node, startedAt, file)) sent = true else failed += startedAt
            if (!held()) break
        }
        return when {
            outbox.waiting().isEmpty() -> After.Nothing
            outbox.next(except = failed) != null -> After.Again(failed, if (sent) 0 else round)
            else -> After.Later
        }
    }

    companion object {
        /**
         * Android ended the run because a background job may take no longer,
         * not because the transfer stood still: it goes across only with the
         * app on the screen.
         */
        fun cutByLimit(stopReason: Int, held: Boolean): Boolean =
            !held && (stopReason == WorkInfo.STOP_REASON_TIMEOUT || stopReason == WorkInfo.STOP_REASON_QUOTA)
    }
}
