package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.data.Ago
import io.github.lokimdj.seogi.data.ComputerNote
import io.github.lokimdj.seogi.data.ComputerSeen
import io.github.lokimdj.seogi.data.ComputerState
import io.github.lokimdj.seogi.data.DriveMeeting
import io.github.lokimdj.seogi.data.ListEntry
import io.github.lokimdj.seogi.data.Recording
import io.github.lokimdj.seogi.data.Shown
import io.github.lokimdj.seogi.data.UploadState
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Issue #232: the phone says plainly that the minutes wait for the computer's Seogi. */
class ComputerSeenTest {
    private val me = "a@example.com"

    private fun props(json: String): JsonObject = Json.parseToJsonElement(json).jsonObject

    /** What the computer writes (docs/drive-folder.md): ms since 1970 as decimal digits. */
    @Test fun readsTheTimeTheComputerWrote() {
        assertEquals(1795741200000L, ComputerSeen.parse(props("""{"seogi":"recordings-root","seogi_computer_seen":"1795741200000"}""")))
    }

    @Test fun anythingElseIsNoTime() {
        assertNull(ComputerSeen.parse(null))
        assertNull(ComputerSeen.parse(props("""{"seogi":"recordings-root"}""")))
        for (bad in listOf("\"\"", "\"-5\"", "\"0\"", "\" 17\"", "\"17.5\"", "\"1e12\"", "\"abc\"", "\"9999999999999999\"", "17", "true", "null")) {
            assertNull(bad, ComputerSeen.parse(props("""{"seogi_computer_seen":$bad}""")))
        }
    }

    /** No mark and no meeting: no computer yet. Meetings without a mark: one from before, connected. */
    @Test fun whereTheComputerStands() {
        assertEquals(ComputerState.Seen(5L), ComputerSeen.state(5L, meetingsInDrive = false, folderRead = true))
        assertEquals(ComputerState.Seen(5L), ComputerSeen.state(5L, meetingsInDrive = true, folderRead = true))
        assertEquals(ComputerState.Unknown, ComputerSeen.state(null, meetingsInDrive = true, folderRead = true))
        assertEquals(ComputerState.None, ComputerSeen.state(null, meetingsInDrive = false, folderRead = true))
        // Never read yet (offline at first): not "none".
        assertEquals(ComputerState.Unknown, ComputerSeen.state(null, meetingsInDrive = false, folderRead = false))
    }

    /** Only a recording in Drive without its minutes waits for the computer. */
    @Test fun whichLinesWaitForTheComputer() {
        fun entry(state: UploadState, minutes: Boolean, to: String? = "a@example.com") =
            ListEntry(rec(state).copy(account = to), if (minutes) meeting() else null)
        assertTrue(ComputerSeen.waitsForComputer(entry(UploadState.UPLOADED, minutes = false), me))
        assertFalse(ComputerSeen.waitsForComputer(entry(UploadState.UPLOADED, minutes = true), me))
        for (s in listOf(UploadState.WAITING, UploadState.UPLOADING, UploadState.FAILED)) {
            assertFalse(s.name, ComputerSeen.waitsForComputer(entry(s, minutes = false), me))
        }
        // Uploaded before the account was kept: counted.
        assertTrue(ComputerSeen.waitsForComputer(entry(UploadState.UPLOADED, minutes = false, to = null), me))
        // Uploaded to another account than the one signed in now: its minutes are out of sight.
        assertFalse(ComputerSeen.waitsForComputer(entry(UploadState.UPLOADED, minutes = false, to = "b@example.com"), me))
        // A meeting from the computer alone is done, not waiting.
        assertFalse(ComputerSeen.waitsForComputer(ListEntry(null, meeting()), me))
    }

    /** The computer writes at most every 15 min and looks every 5: up to 30 min it is on, after that off or asleep. */
    @Test fun onNowOrOffOrAsleep() {
        val now = 10L * 24 * 3600_000
        assertTrue(ComputerSeen.fresh(ComputerState.Seen(now - 1_000), now))
        assertTrue(ComputerSeen.fresh(ComputerState.Seen(now - 30 * 60_000), now))
        assertFalse(ComputerSeen.fresh(ComputerState.Seen(now - 30 * 60_000 - 1), now))
        assertFalse(ComputerSeen.fresh(ComputerState.Seen(now - 3 * 3600_000), now))
        // Its clock ahead of the phone's: on.
        assertTrue(ComputerSeen.fresh(ComputerState.Seen(now + 120_000), now))
        assertFalse(ComputerSeen.fresh(ComputerState.None, now))
        assertFalse(ComputerSeen.fresh(ComputerState.Unknown, now))

        assertEquals(ComputerNote.ON, ComputerSeen.note(ComputerState.Seen(now - 10 * 60_000), now))
        assertEquals(ComputerNote.ASLEEP, ComputerSeen.note(ComputerState.Seen(now - 2 * 3600_000), now))
        assertEquals(ComputerNote.NONE, ComputerSeen.note(ComputerState.None, now))
        assertEquals(ComputerNote.SILENT, ComputerSeen.note(ComputerState.Unknown, now))
    }

    /** The first look after the upload is kept: from then on the computer has the recording. */
    @Test fun theComputersFirstLookAfterTheUpload() {
        val day = 24 * 3600_000L
        val up = rec(UploadState.UPLOADED).copy(account = me, uploadedAt = 100 * day)
        assertEquals(100 * day + 5, ComputerSeen.firstLook(up, 100 * day + 5, me))
        // A mark from before the upload: the computer has not looked since.
        assertNull(ComputerSeen.firstLook(up, 100 * day - 5, me))
        assertNull(ComputerSeen.firstLook(up, null, me))
        // Kept already: not moved by later looks.
        assertNull(ComputerSeen.firstLook(up.copy(computerSawAt = 100 * day + 5), 103 * day, me))
        // Not in Drive yet.
        assertNull(ComputerSeen.firstLook(up.copy(upload = UploadState.UPLOADING), 103 * day, me))
        // Uploaded before the time was kept: after the end of the recording.
        val old = up.copy(uploadedAt = null, startedAt = 100 * day, durationMs = 3600_000)
        assertNull(ComputerSeen.firstLook(old, 100 * day + 1800_000, me))
        assertEquals(100 * day + 7200_000, ComputerSeen.firstLook(old, 100 * day + 7200_000, me))
        // Uploaded to another account: the mark read now is another computer's.
        assertNull(ComputerSeen.firstLook(up, 100 * day + 5, "b@example.com"))
        // Uploaded before the account was kept: counted.
        assertEquals(100 * day + 5, ComputerSeen.firstLook(up.copy(account = null), 100 * day + 5, me))
    }

    /**
     * Opened for ten minutes each evening: the computer took the recording on
     * Monday at 20:00 and wakes again on Tuesday at 21:00. It has not looked
     * for a day on end, so its minutes are still coming; only a day awake
     * after the look that had it gives up.
     */
    @Test fun aComputerThatSleptBetweenIsStillWriting() {
        val hour = 3600_000L
        val day = 24 * hour
        val had = rec(UploadState.UPLOADED).copy(account = me, uploadedAt = 100 * day, computerSawAt = 100 * day + 20 * hour)
        val tuesday = 101 * day + 21 * hour
        assertFalse(ComputerSeen.neverComing(had, ComputerState.Seen(tuesday, awakeSinceMs = tuesday)))
        assertFalse(ComputerSeen.neverComing(had, ComputerState.Seen(tuesday + 10 * 60_000, awakeSinceMs = tuesday)))
        // Awake from then on for more than a day, and still nothing: not coming.
        assertTrue(ComputerSeen.neverComing(had, ComputerState.Seen(tuesday + day + 1, awakeSinceMs = tuesday)))
        // Awake all along since the look that had it: a day from that look.
        val awake = ComputerState.Seen(100 * day + 20 * hour + day + 1, awakeSinceMs = 99 * day)
        assertTrue(ComputerSeen.neverComing(had, awake))
        // A computer that does not say (one from before): as before.
        assertTrue(ComputerSeen.neverComing(had, ComputerState.Seen(tuesday)))
        // The meetings are read again whatever that guess says.
        val gaveUp = ComputerState.Seen(tuesday + day + 1, awakeSinceMs = tuesday)
        assertFalse(ComputerSeen.waitsForComputer(ListEntry(had, null), me, gaveUp))
        assertTrue(ComputerSeen.readsAgain(listOf(ListEntry(had, null)), me))
    }

    /** Read again while any line says it awaits minutes, in any upload state; not signed out, not once they are in. */
    @Test fun whenTheMeetingsAreReadAgain() {
        for (s in UploadState.entries) {
            assertTrue(s.name, ComputerSeen.readsAgain(listOf(ListEntry(rec(s).copy(account = me), null)), me))
        }
        assertFalse(ComputerSeen.readsAgain(listOf(ListEntry(rec(UploadState.WAITING), null)), null))
        assertFalse(ComputerSeen.readsAgain(listOf(ListEntry(rec(UploadState.UPLOADED).copy(account = me), meeting())), me))
        assertFalse(ComputerSeen.readsAgain(emptyList(), me))
    }

    /** The phone could not read lately: an old mark says only when it was written, not that the computer sleeps. */
    @Test fun anOldMarkReadOfflineIsOnlyWhenItWasWritten() {
        val now = 10L * 24 * 3600_000
        val old = ComputerState.Seen(now - 2 * 3600_000)
        assertEquals(ComputerNote.LAST_CHECKED, ComputerSeen.note(old, now, readFailed = true))
        assertEquals(ComputerNote.ASLEEP, ComputerSeen.note(old, now, readFailed = false))
        // A fresh mark still says on.
        assertEquals(ComputerNote.ON, ComputerSeen.note(ComputerState.Seen(now - 60_000), now, readFailed = true))
        val uploaded = listOf(ListEntry(rec(UploadState.WAITING).copy(account = me), null))
        assertEquals(Shown(true, ComputerNote.LAST_CHECKED), ComputerSeen.shown(uploaded, me, old, now, list = false, readFailed = true))
    }

    /** A computer that kept looking for more than a day after it first had the recording will not write it by waiting. */
    @Test fun minutesThatAreNeverComing() {
        val day = 24 * 3600_000L
        val up = rec(UploadState.UPLOADED).copy(account = me, uploadedAt = 100 * day)
        // Asleep over the weekend: its first look comes three days after the upload, and it is writing now.
        assertFalse(ComputerSeen.neverComing(up, ComputerState.Seen(103 * day)))
        val had = up.copy(computerSawAt = 103 * day)
        assertFalse(ComputerSeen.neverComing(had, ComputerState.Seen(103 * day)))
        assertFalse(ComputerSeen.neverComing(had, ComputerState.Seen(104 * day)))
        assertTrue(ComputerSeen.neverComing(had, ComputerState.Seen(104 * day + 1)))
        // Nothing known of the computer, or none: keeps waiting.
        assertFalse(ComputerSeen.neverComing(had, ComputerState.Unknown))
        assertFalse(ComputerSeen.neverComing(had, ComputerState.None))
        // Such a line no longer waits, nor asks for the sentence.
        val seen = ComputerState.Seen(105 * day)
        assertFalse(ComputerSeen.waitsForComputer(ListEntry(had, null), me, seen))
        assertFalse(ComputerSeen.awaitsMinutes(ListEntry(had, null), me, seen))
        assertTrue(ComputerSeen.waitsForComputer(ListEntry(up, null), me, seen))
    }

    /** From the stop on, whatever the upload: a recording here without minutes awaits the computer. */
    @Test fun whichRecordingsAwaitTheirMinutes() {
        for (s in UploadState.entries) {
            assertTrue(s.name, ComputerSeen.awaitsMinutes(ListEntry(rec(s).copy(account = me), null), me))
        }
        // Not yet uploaded, signed out (the login was skipped): awaits too.
        assertTrue(ComputerSeen.awaitsMinutes(ListEntry(rec(UploadState.WAITING), null), null))
        assertFalse(ComputerSeen.awaitsMinutes(ListEntry(rec(UploadState.UPLOADED).copy(account = me), meeting()), me))
        assertFalse(ComputerSeen.awaitsMinutes(ListEntry(rec(UploadState.UPLOADED).copy(account = "b@example.com"), null), me))
        assertFalse(ComputerSeen.awaitsMinutes(ListEntry(null, meeting()), me))
    }

    /** Which lines the home and the list show of the computer. */
    @Test fun whichLineShowsWhen() {
        val now = 10L * 24 * 3600_000
        val on = ComputerState.Seen(now - 5 * 60_000)
        val asleep = ComputerState.Seen(now - 5 * 3600_000)
        val uploading = listOf(ListEntry(rec(UploadState.UPLOADING), null))
        val uploaded = listOf(ListEntry(rec(UploadState.UPLOADED).copy(account = me, uploadedAt = now - 60_000), null))
        val done = listOf(ListEntry(rec(UploadState.UPLOADED).copy(account = me), meeting()))

        // Still uploading: the sentence already, and where the computer stands.
        assertEquals(Shown(true, ComputerNote.ON), ComputerSeen.shown(uploading, me, on, now, list = false))
        assertEquals(Shown(true, ComputerNote.ASLEEP), ComputerSeen.shown(uploaded, me, asleep, now, list = false))
        assertEquals(Shown(true, ComputerNote.NONE), ComputerSeen.shown(uploaded, me, ComputerState.None, now, list = false))
        assertEquals(Shown(true, ComputerNote.SILENT), ComputerSeen.shown(uploaded, me, ComputerState.Unknown, now, list = false))
        // Signed out: the sentence, nothing of a computer this phone cannot see.
        assertEquals(Shown(true, ComputerNote.SILENT), ComputerSeen.shown(uploading, null, ComputerState.None, now, list = false))
        // Every recording has its minutes: nothing on the home; on the list, only a computer never connected.
        assertEquals(Shown(false, ComputerNote.SILENT), ComputerSeen.shown(done, me, asleep, now, list = false))
        assertEquals(Shown(false, ComputerNote.SILENT), ComputerSeen.shown(done, me, ComputerState.None, now, list = false))
        assertEquals(Shown(false, ComputerNote.SILENT), ComputerSeen.shown(done, me, asleep, now, list = true))
        assertEquals(Shown(false, ComputerNote.NONE), ComputerSeen.shown(emptyList(), me, ComputerState.None, now, list = true))
        assertEquals(Shown(false, ComputerNote.SILENT), ComputerSeen.shown(emptyList(), null, ComputerState.None, now, list = true))
    }

    @Test fun howLongAgo() {
        val now = 10L * 24 * 3600_000
        assertEquals(Ago(Ago.Scale.JUST_NOW, 0), ComputerSeen.ago(now - 30_000, now))
        // The computer's clock a little ahead of the phone's.
        assertEquals(Ago(Ago.Scale.JUST_NOW, 0), ComputerSeen.ago(now + 120_000, now))
        assertEquals(Ago(Ago.Scale.MINUTES, 20), ComputerSeen.ago(now - 20 * 60_000, now))
        assertEquals(Ago(Ago.Scale.HOURS, 3), ComputerSeen.ago(now - 3 * 3600_000 - 59 * 60_000, now))
        assertEquals(Ago(Ago.Scale.HOURS, 47), ComputerSeen.ago(now - 47 * 3600_000, now))
        assertEquals(Ago(Ago.Scale.DAYS, 2), ComputerSeen.ago(now - 48 * 3600_000, now))
    }

    private fun rec(state: UploadState) = Recording(
        id = "r1", title = "폰 녹음", startedAt = 1000, zone = "Asia/Seoul", durationMs = 1000,
        fileName = "r1.m4a", mimeType = "audio/mp4", sizeBytes = 10, sha256 = "", upload = state,
    )

    private fun meeting() = DriveMeeting(
        id = "m1", folderId = "F", folderName = "회의", jsonFileId = "J", title = "회의",
        startedAtMs = 1000, durationMs = 1000, origin = "phone",
    )
}
