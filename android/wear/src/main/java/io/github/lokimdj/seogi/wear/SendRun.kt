package io.github.lokimdj.seogi.wear

import androidx.work.WorkInfo
import java.io.File

/** What comes after a run of [SendWorker]. */
sealed interface After {
    /** Nothing waits any more, or only what needs the app on the screen: opening it starts a run. */
    data object Nothing : After

    /** Others wait that were not tried yet: a new run at once, which leaves [failed] alone. */
    data class Again(val failed: Set<Long>, val round: Int) : After

    /** The phone is out of reach, or everything this run may take was tried and failed: a new [round] after a pause. */
    data class Later(val round: Int) : After
}

/**
 * One run of sending, and what comes after it.
 *
 * An ordinary run sends one recording, since Android ends it after ten
 * minutes; one [held] as a foreground service goes on to the next, as the
 * run after it could no longer be held once the screen is off. A recording
 * that needed longer than those ten minutes ([Outbox.cut]) would only begin
 * from nothing again, so a run takes it only when it is held, or when the
 * app is [onScreen] and could not be: nothing is then left out for good.
 *
 * A recording that fails does not make the others wait: they are tried at
 * once, each run leaving out what already failed in this [round]. When all
 * of them failed the round is over and only then is there a wait, longer
 * with every round in which nothing got through ([pauseMinutes]), so a phone
 * that takes nothing is not tried without a pause.
 */
class SendRun(
    private val outbox: Outbox,
    private val failedBefore: Set<Long>,
    private val round: Int,
    /** The phone's id, null when it is out of reach. */
    private val phone: suspend () -> String?,
    private val held: suspend () -> Boolean,
    private val onScreen: () -> Boolean,
    /** True once the phone has the recording. */
    private val send: suspend (phone: String, startedAt: Long, file: File) -> Boolean,
    private val now: () -> Long = System::currentTimeMillis,
) {
    suspend fun go(): After {
        val failed = failedBefore.toMutableSet()
        var sent = false
        var long = false
        while (outbox.next(except = failed) != null) {
            long = held() || onScreen()
            val (startedAt, file) = outbox.next(except = failed, long = long) ?: break
            val node = phone() ?: return After.Later(if (sent) 0 else round)
            outbox.tried(startedAt, now())
            if (send(node, startedAt, file)) sent = true else failed += startedAt
            if (!held()) break
        }
        val next = if (sent) 0 else round
        return when {
            outbox.next(long = long) == null -> After.Nothing
            outbox.next(except = failed, long = long) != null -> After.Again(failed, next)
            else -> After.Later(next)
        }
    }

    companion object {
        /** The wait after a [round] in vain: a minute longer each time, up to an hour. */
        fun pauseMinutes(round: Int): Long = (round + 1L).coerceIn(1, 60)

        /**
         * Android ended the run because a background job may take no longer,
         * not because the transfer stood still: it goes across only with the
         * app on the screen. A day's share of background work that is used up
         * can hit a short recording just as well, so then only a transfer
         * that had gone on for long ([ranMs]) counts.
         */
        fun cutByLimit(stopReason: Int, held: Boolean, ranMs: Long): Boolean = !held && when (stopReason) {
            WorkInfo.STOP_REASON_TIMEOUT -> true
            WorkInfo.STOP_REASON_QUOTA -> ranMs >= LONG_MS
            else -> false
        }

        /** Close to the ten minutes a run gets: the next one would hardly fare better. */
        private const val LONG_MS = 8 * 60_000L
    }
}
