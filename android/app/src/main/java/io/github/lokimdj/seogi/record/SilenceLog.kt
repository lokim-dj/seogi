package io.github.lokimdj.seogi.record

import kotlinx.serialization.Serializable

/**
 * A stretch of a recording in which Android gave it no sound, in ms into the
 * recording like the important marks. [endMs] is null while it goes on, or
 * when the recording was cut off in it.
 */
@Serializable
data class SilentSpan(val startMs: Long, val endMs: Long? = null)

/**
 * When Android silenced our microphone (a call, another app, the microphone switched off) and gave it
 * back, during one recording. Fed with what Android says of our own
 * recording each time it changes; says when that is news, and when it is
 * worth a nudge. The watch has its own copy, `wear/.../SilenceLog.kt`.
 */
class SilenceLog {
    var spans: List<SilentSpan> = emptyList()
        private set
    private var alertedAt: Long? = null

    /**
     * Android says our microphone is [silenced] or not, [atMs] into the
     * recording. Null when that is no change; else whether to [Change.alert]:
     * when it falls silent, but not again within [QUIET_MS], so an app that
     * keeps taking and leaving the microphone does not buzz each time.
     */
    fun hear(silenced: Boolean, atMs: Long): Change? {
        if (silenced == spans.silentNow()) return null
        if (!silenced) {
            spans = spans.dropLast(1) + spans.last().copy(endMs = atMs)
            return Change(alert = false)
        }
        spans = spans + SilentSpan(atMs)
        val alert = alertedAt.let { it == null || atMs - it >= QUIET_MS }
        if (alert) alertedAt = atMs
        return Change(alert)
    }

    data class Change(val alert: Boolean)

    companion object {
        const val QUIET_MS = 10 * 60_000L
    }
}

/** The microphone is silenced right now: the last stretch has no end yet. */
fun List<SilentSpan>.silentNow(): Boolean = isNotEmpty() && last().endMs == null

/** The stretches of a finished recording of [durationMs]: each with an end, none past it. */
fun List<SilentSpan>.within(durationMs: Long): List<SilentSpan> = mapNotNull { s ->
    val end = minOf(s.endMs ?: durationMs, durationMs)
    if (end > s.startMs) s.copy(endMs = end) else null
}

/** How long a finished recording was silent in all. */
fun List<SilentSpan>.totalMs(): Long = sumOf { (it.endMs ?: it.startMs) - it.startMs }
