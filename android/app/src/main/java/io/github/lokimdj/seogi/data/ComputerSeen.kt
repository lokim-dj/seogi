package io.github.lokimdj.seogi.data

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * Where the computer's Seogi stands, as far as the phone can tell (issue
 * #232). The phone only records and uploads; the transcript and the
 * minutes are written by Seogi on a computer, while it is on.
 */
sealed interface ComputerState {
    /** No computer has looked at the shared folder, and none put a meeting in it. */
    data object None : ComputerState

    /** A computer put meetings in the folder but did not say when it last looked (one from before #232). */
    data object Unknown : ComputerState

    /** A computer last looked at the folder at [atMs]. */
    data class Seen(val atMs: Long) : ComputerState
}

/** How long ago, in the one unit the line says. */
data class Ago(val scale: Scale, val n: Long) {
    enum class Scale { JUST_NOW, MINUTES, HOURS, DAYS }
}

/**
 * What a computer's Seogi writes on the shared folder when it has looked at
 * it: `appProperties seogi_computer_seen`, the time in ms since 1970 as
 * decimal digits (docs/drive-folder.md). Read here, never written.
 */
object ComputerSeen {
    const val KEY = "seogi_computer_seen"

    /** The time in [appProperties]; null when it is missing or not such a time. */
    fun parse(appProperties: JsonObject?): Long? {
        val p = appProperties?.get(KEY) as? JsonPrimitive ?: return null
        if (!p.isString) return null
        val v = p.content
        // Up to year 33658 in ms; anything longer, signed or spaced is not ours.
        if (v.isEmpty() || v.length > 15 || !v.all { it in '0'..'9' }) return null
        return v.toLong().takeIf { it > 0 }
    }

    /**
     * Where the computer stands: when it last looked, else whether any
     * meeting in Drive shows one is connected (every meeting there was put
     * there by a computer).
     */
    fun state(seenMs: Long?, meetingsInDrive: Boolean, folderRead: Boolean): ComputerState = when {
        seenMs != null -> ComputerState.Seen(seenMs)
        // Before the folder was read even once (offline at first, a failed
        // first read), nothing is known: never "none" from not having looked.
        meetingsInDrive || !folderRead -> ComputerState.Unknown
        else -> ComputerState.None
    }

    /**
     * A line waits for the computer when its recording is in Drive and its
     * minutes are not yet: nothing more happens on the phone until a
     * computer's Seogi writes them. A recording that went to another Google
     * account than [account] (the one signed in now) is not counted: its
     * minutes may be there, out of this phone's sight.
     */
    fun waitsForComputer(e: ListEntry, account: String?): Boolean {
        val r = e.recording ?: return false
        return e.meeting == null && r.upload == UploadState.UPLOADED && (r.account == null || r.account == account)
    }

    /** How long ago [seenMs] was at [nowMs]; a time ahead of the phone's clock counts as just now. */
    fun ago(seenMs: Long, nowMs: Long): Ago {
        val minutes = (nowMs - seenMs).coerceAtLeast(0) / 60_000
        return when {
            minutes < 1 -> Ago(Ago.Scale.JUST_NOW, 0)
            minutes < 60 -> Ago(Ago.Scale.MINUTES, minutes)
            minutes < 48 * 60 -> Ago(Ago.Scale.HOURS, minutes / 60)
            else -> Ago(Ago.Scale.DAYS, minutes / (24 * 60))
        }
    }
}
