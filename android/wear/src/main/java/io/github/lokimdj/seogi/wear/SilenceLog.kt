package io.github.lokimdj.seogi.wear

/**
 * When Android silenced the watch's microphone (a call, another app, the microphone switched off) and
 * gave it back, during one recording: the phone's rule
 * (`app/.../record/SilenceLog.kt`), kept here as a sum, since the watch only
 * says how long it was.
 */
class SilenceLog {
    private var since: Long? = null
    private var sum = 0L
    private var alertedAt: Long? = null

    /**
     * Our microphone is [silenced] or not, [atMs] into the recording. Null
     * when that is no change; else whether to nudge: when it falls silent,
     * but not again within [QUIET_MS].
     */
    fun hear(silenced: Boolean, atMs: Long): Boolean? {
        val from = since
        if (silenced == (from != null)) return null
        if (from != null) {
            sum += atMs - from
            since = null
            return false
        }
        since = atMs
        val alert = alertedAt.let { it == null || atMs - it >= QUIET_MS }
        if (alert) alertedAt = atMs
        return alert
    }

    /** How long there was no sound in all, up to [atMs]. */
    fun totalMs(atMs: Long): Long = sum + (since?.let { atMs - it } ?: 0)

    companion object {
        const val QUIET_MS = 10 * 60_000L
    }
}
