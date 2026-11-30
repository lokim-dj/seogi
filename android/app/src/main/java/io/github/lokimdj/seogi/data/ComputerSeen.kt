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

    /**
     * A computer last looked at the folder at [atMs], and had been looking
     * without a long gap (asleep or off) since [awakeSinceMs], when it said.
     */
    data class Seen(val atMs: Long, val awakeSinceMs: Long? = null) : ComputerState
}

/**
 * What a computer wrote on the shared folder: when it last looked, and since
 * when it had been looking without a long gap (null from one that does not
 * say).
 */
data class ComputerMark(val seenMs: Long, val awakeSinceMs: Long? = null)

/** The computer's line under the meetings (#232). */
enum class ComputerNote {
    /** Looked within [ComputerSeen.FRESH_MS]: "컴퓨터 서기가 켜져 있어요". */
    ON,

    /** Looked longer ago: in red, "꺼져 있거나 잠든 것 같아요". */
    ASLEEP,

    /**
     * Looked longer ago, but this phone's last read failed too (offline, a
     * refusal): only when the mark it has was written, quietly, since the
     * computer may well be on.
     */
    LAST_CHECKED,

    /** None ever connected to this account: in red, with the way to the guide. */
    NONE,

    /** Nothing said: nothing known, or nothing waits. */
    SILENT,
}

/** What the home and the meeting list show of the computer (#232). */
data class Shown(val needsComputer: Boolean, val note: ComputerNote)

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

    /** Written beside [KEY]: since when that computer has been looking without a gap of more than half an hour. */
    const val AWAKE_KEY = "seogi_computer_awake_since"

    /** The time in [appProperties] under [key]; null when it is missing or not such a time. */
    fun parse(appProperties: JsonObject?, key: String = KEY): Long? {
        val p = appProperties?.get(key) as? JsonPrimitive ?: return null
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
    fun state(seenMs: Long?, meetingsInDrive: Boolean, folderRead: Boolean, awakeSinceMs: Long? = null): ComputerState = when {
        seenMs != null -> ComputerState.Seen(seenMs, awakeSinceMs)
        // Before the folder was read even once (offline at first, a failed
        // first read), nothing is known: never "none" from not having looked.
        meetingsInDrive || !folderRead -> ComputerState.Unknown
        else -> ComputerState.None
    }

    /**
     * The computer writes its mark at most once in 15 minutes and looks every
     * 5, so a mark younger than this says it is on now; an older one, that it
     * is off or asleep.
     */
    const val FRESH_MS = 30 * 60_000L

    /**
     * A computer that kept looking this long after it first had a recording
     * and still wrote no minutes will not write them: the meeting was deleted
     * on the computer, or the recording taken out of Drive.
     */
    const val GIVE_UP_MS = 24 * 3600_000L

    /** The computer looked within [FRESH_MS] of [nowMs]: it is on. A mark ahead of the phone's clock counts. */
    fun fresh(state: ComputerState, nowMs: Long): Boolean =
        state is ComputerState.Seen && nowMs - state.atMs <= FRESH_MS

    /**
     * The computer's first look this phone has read since [r] reached Drive
     * (the end of the recording for one uploaded before the time was kept),
     * to keep as [Recording.computerSawAt]; null when there is nothing new to
     * keep. The computer marks the start of a look, and that look takes the
     * recording in: a long meeting is written from then on.
     */
    fun firstLook(r: Recording, seenMs: Long?, account: String?): Long? {
        if (seenMs == null || r.upload != UploadState.UPLOADED || r.computerSawAt != null) return null
        // The mark is the current account's computer's; one uploaded elsewhere is not its to have.
        if (r.account != null && r.account != account) return null
        val inDrive = r.uploadedAt ?: (r.startedAt + r.durationMs)
        return seenMs.takeIf { it > inDrive }
    }

    /**
     * Its minutes will not come by waiting: the computer kept looking for
     * more than [GIVE_UP_MS] after the first look that had the recording, and
     * wrote none. Not from the upload: a computer asleep over a weekend
     * takes the recording in at its first look after and needs time to
     * write it. Nor across a sleep: counted from when the computer last
     * woke, when it says, so one opened for ten minutes each evening is
     * still writing.
     */
    fun neverComing(r: Recording, state: ComputerState): Boolean {
        if (r.upload != UploadState.UPLOADED || state !is ComputerState.Seen) return false
        val first = r.computerSawAt ?: return false
        return state.atMs - maxOf(first, state.awakeSinceMs ?: first) > GIVE_UP_MS
    }

    /**
     * A recording made here whose minutes this phone is still to see, in
     * whatever state its upload is: from the moment it stops, the user should
     * know a computer writes them. Not one uploaded to another Google account
     * than [account] (the one signed in now; its minutes may be there, out of
     * this phone's sight), nor one whose minutes are [neverComing].
     */
    fun awaitsMinutes(e: ListEntry, account: String?, state: ComputerState = ComputerState.Unknown): Boolean {
        val r = e.recording ?: return false
        if (e.meeting != null) return false
        if (r.upload == UploadState.UPLOADED && r.account != null && r.account != account) return false
        return !neverComing(r, state)
    }

    /**
     * A line waits for the computer when its recording is in Drive and its
     * minutes are not yet: nothing more happens on the phone until a
     * computer's Seogi writes them.
     */
    fun waitsForComputer(e: ListEntry, account: String?, state: ComputerState = ComputerState.Unknown): Boolean =
        e.recording?.upload == UploadState.UPLOADED && awaitsMinutes(e, account, state)

    /**
     * Whether the meetings are read again as the clock moves: while a
     * recording here awaits its minutes in any upload state, the same lines
     * that say so, and even past [neverComing], which can be wrong (the
     * minutes still show up by themselves if they come).
     */
    fun readsAgain(entries: List<ListEntry>, account: String?): Boolean =
        account != null && entries.any { awaitsMinutes(it, account) }

    /**
     * What the line under the meetings says of the computer, when it says
     * anything. When this phone's last read failed ([readFailed]), an old
     * mark says only when it was written: the phone cannot see a newer one.
     */
    fun note(state: ComputerState, nowMs: Long, readFailed: Boolean = false): ComputerNote = when (state) {
        is ComputerState.Seen -> when {
            fresh(state, nowMs) -> ComputerNote.ON
            readFailed -> ComputerNote.LAST_CHECKED
            else -> ComputerNote.ASLEEP
        }
        ComputerState.None -> ComputerNote.NONE
        ComputerState.Unknown -> ComputerNote.SILENT
    }

    /**
     * What the home and the meeting list show above the lines' end: the
     * sentence that a computer writes the minutes whenever a recording here
     * awaits them, and under it where the computer stands. Signed out,
     * nothing is known of the computer; on the list, a computer never
     * connected is said even with nothing waiting.
     */
    fun shown(
        entries: List<ListEntry>, account: String?, state: ComputerState, nowMs: Long, list: Boolean, readFailed: Boolean = false,
    ): Shown {
        val waiting = entries.any { awaitsMinutes(it, account, state) }
        val note = note(state, nowMs, readFailed).takeIf { account != null && (waiting || (list && it == ComputerNote.NONE)) }
            ?: ComputerNote.SILENT
        return Shown(needsComputer = waiting, note = note)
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
