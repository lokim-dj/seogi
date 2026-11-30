package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.data.Ago
import io.github.lokimdj.seogi.data.ComputerSeen
import io.github.lokimdj.seogi.data.ComputerState
import io.github.lokimdj.seogi.data.DriveMeeting
import io.github.lokimdj.seogi.data.ListEntry
import io.github.lokimdj.seogi.data.Recording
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
        val me = "a@example.com"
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
