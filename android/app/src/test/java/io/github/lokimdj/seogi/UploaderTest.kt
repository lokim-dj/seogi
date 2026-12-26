package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.data.Recording
import io.github.lokimdj.seogi.data.RecordingStore
import io.github.lokimdj.seogi.data.UploadError
import io.github.lokimdj.seogi.data.UploadState
import io.github.lokimdj.seogi.upload.AudioSource
import io.github.lokimdj.seogi.upload.Drive
import io.github.lokimdj.seogi.upload.DriveFile
import io.github.lokimdj.seogi.upload.DriveHttpException
import io.github.lokimdj.seogi.upload.DriveItem
import io.github.lokimdj.seogi.upload.TokenResult
import io.github.lokimdj.seogi.upload.UploadStatus
import io.github.lokimdj.seogi.upload.needsLoginNotice
import io.github.lokimdj.seogi.upload.findAgain
import io.github.lokimdj.seogi.upload.tryAgain
import io.github.lokimdj.seogi.upload.Uploader
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException

class UploaderTest {
    @get:Rule val tmp = TemporaryFolder()

    /** A Drive in memory: keeps what each session received. */
    private class FakeDrive : Drive {
        val received = mutableMapOf<String, ByteArrayOutputStream>()
        val small = mutableListOf<String>()
        var sessions = 0
        var failAfterChunks = Int.MAX_VALUE
        var chunkError: Exception = IOException("network")
        var unauthorizedCalls = 0
        var folderCalls = 0
        var failSession: String? = null
        var onChunk: () -> Unit = {}

        val usable = mutableSetOf<String>()
        var usableChecks = 0
        val parents = mutableListOf<String>()
        override fun ensureFolder(token: String): String { folderCalls++; return "F$folderCalls".also { usable += it } }
        override fun folderUsable(token: String, folderId: String): Boolean = folderId in usable
        override fun markedFolders(token: String): List<String> { usableChecks++; return usable.toList() }
        override fun filesIn(token: String, parents: List<String>) = files.values
            .filter { (folder, f) -> folder in parents && f.id !in trashed }
            .map { (folder, f) -> DriveItem(f.id, f.name, folder, null, null, null, f.recordingId) }
        val moved = mutableListOf<String>()
        override fun move(token: String, fileId: String, from: String, to: String) {
            moved += fileId
            files[fileId] = to to files.getValue(fileId).second
        }
        /** Small files in Drive: id to (folder, file). */
        val files = linkedMapOf<String, Pair<String, DriveFile>>()
        val updated = mutableListOf<String>()
        val trashed = mutableListOf<String>()
        /** Drive makes the file, then the answer is lost this many times. */
        var lostAnswers = 0
        override fun uploadSmall(token: String, folderId: String, name: String, mime: String, bytes: ByteArray, recordingId: String?): String {
            if (unauthorizedCalls > 0) { unauthorizedCalls--; throw DriveHttpException(401, "") }
            small += name
            parents += folderId
            val id = "J${small.size}"
            files[id] = folderId to DriveFile(id, name, recordingId = recordingId)
            if (lostAnswers > 0) { lostAnswers--; throw IOException("answer lost") }
            return id
        }
        override fun updateSmall(token: String, fileId: String, mime: String, bytes: ByteArray) { updated += fileId }
        override fun findByName(token: String, folderId: String, names: List<String>): List<DriveFile> =
            files.values.filter { (folder, f) -> folder == folderId && f.name in names && f.id !in trashed }.map { it.second }
        val sessionRecordings = mutableListOf<String?>()
        override fun startSession(token: String, folderId: String, name: String, mime: String, size: Long, recordingId: String?): String {
            sessions++
            sessionRecordings += recordingId
            parents += folderId
            return "s$sessions".also { received[it] = ByteArrayOutputStream() }
        }
        override fun status(token: String, session: String, size: Long): UploadStatus =
            received[session]?.let { UploadStatus.Incomplete(it.size().toLong()) } ?: UploadStatus.Expired
        override fun putChunk(token: String, session: String, bytes: ByteArray, from: Long, size: Long): UploadStatus {
            if (session == failSession) throw DriveHttpException(400, "bad request")
            if (failAfterChunks-- <= 0) throw chunkError
            onChunk()
            val out = received.getValue(session)
            check(from == out.size().toLong()) { "chunk at $from but drive has ${out.size()}" }
            out.write(bytes)
            return if (out.size().toLong() == size) UploadStatus.Complete("A-$session") else UploadStatus.Incomplete(out.size().toLong())
        }
        override fun email(token: String) = null
        override fun trash(token: String, fileId: String): Boolean { trashed += fileId; return true }
        override fun cancelSession(session: String) {}
    }

    private class Bytes(val data: ByteArray) : AudioSource {
        override val size = data.size.toLong()
        override fun read(offset: Long, buf: ByteArray, at: Int, length: Int): Int {
            val n = minOf(length, (data.size - offset).toInt(), 300) // short reads on purpose
            System.arraycopy(data, offset.toInt(), buf, at, n)
            return n
        }
        override fun close() {}
    }

    private val audio = ByteArray(2500) { (it % 251).toByte() }

    private class Folder(override var folderId: String? = null) : Uploader.FolderCache

    private fun uploader(
        store: RecordingStore,
        drive: Drive,
        token: TokenResult = TokenResult.Ok("t"),
        missing: Set<String> = emptySet(),
        folder: Uploader.FolderCache = Folder(),
        skip: Set<String> = emptySet(),
    ) =
        Uploader(
            store = store, drive = drive, tokens = { token },
            open = { r: Recording -> if (r.id in missing) null else Bytes(audio) },
            folder = folder,
            device = "Phone X", appVersion = "0.1.0", chunkSize = 1024, skip = { it in skip },
        )

    private fun store() = RecordingStore(File(tmp.root, "r.json"))

    @Test fun uploadsSidecarThenAudioInPieces() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive()
        assertEquals(Uploader.Outcome.DONE, uploader(s, d).runAll())
        assertEquals(listOf("a.json"), d.small)
        assertArrayEquals(audio, d.received.getValue("s1").toByteArray())
        val r = s.get("a")!!
        assertEquals(UploadState.UPLOADED, r.upload)
        assertEquals("A-s1", r.driveFileId)
        assertEquals(1f, r.progress)
    }

    /** Review focus 3: a cut-off upload continues where it stopped. */
    @Test fun continuesWhereItStopped() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive().apply { failAfterChunks = 1 }
        assertEquals(Uploader.Outcome.RETRY, uploader(s, d).runAll())
        assertEquals(UploadError.OFFLINE, s.get("a")!!.error)
        assertEquals(1024, d.received.getValue("s1").size())
        d.failAfterChunks = Int.MAX_VALUE
        assertEquals(Uploader.Outcome.DONE, uploader(s, d).runAll())
        assertEquals(1, d.sessions)
        assertEquals(listOf("a.json"), d.small)
        assertArrayEquals(audio, d.received.getValue("s1").toByteArray())
    }

    /** Review focus 4: a lost login stops loudly, not silently. */
    @Test fun lostLoginIsShown() = runTest {
        val s = store().apply { upsert(recording("a")) }
        assertEquals(Uploader.Outcome.NEED_LOGIN, uploader(s, FakeDrive(), TokenResult.NeedLogin).runAll())
        assertEquals(UploadState.FAILED, s.get("a")!!.upload)
        assertEquals(UploadError.NEED_LOGIN, s.get("a")!!.error)
    }

    /** #142: no internet while asking Google for a token is not a lost login; the queue tries again. */
    @Test fun noInternetForTheTokenIsRetriedNotALostLogin() = runTest {
        val s = store().apply { upsert(recording("a")) }
        assertEquals(Uploader.Outcome.RETRY, uploader(s, FakeDrive(), TokenResult.Offline).runAll())
        assertEquals(UploadError.OFFLINE, s.get("a")!!.error)
    }

    /** #142: Google's network and timeout answers are "offline"; every other answer still asks for a login. */
    @Test fun tokenErrorsAreSortedByWhatHappened() {
        assertEquals(TokenResult.Offline, TokenResult.afterError(7)) // NETWORK_ERROR
        assertEquals(TokenResult.Offline, TokenResult.afterError(15)) // TIMEOUT
        assertEquals(TokenResult.NeedLogin, TokenResult.afterError(4)) // SIGN_IN_REQUIRED
        assertEquals(TokenResult.NeedLogin, TokenResult.afterError(8)) // INTERNAL_ERROR
    }

    /** #142: someone who never signed in is not told their login "came off" after every recording. */
    @Test fun aLoginNoticeOnlyForSomeoneWhoSignedIn() {
        assertEquals(true, Uploader.Outcome.NEED_LOGIN.needsLoginNotice(everSignedIn = true))
        assertEquals(false, Uploader.Outcome.NEED_LOGIN.needsLoginNotice(everSignedIn = false))
        assertEquals(false, Uploader.Outcome.RETRY.needsLoginNotice(everSignedIn = true))
    }

    @Test fun oneExpiredTokenIsRetriedTwoAreALostLogin() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive().apply { unauthorizedCalls = 1 }
        assertEquals(Uploader.Outcome.DONE, uploader(s, d).runAll())
        val s2 = RecordingStore(File(tmp.root, "r2.json")).apply { upsert(recording("b")) }
        val d2 = FakeDrive().apply { unauthorizedCalls = 2 }
        assertEquals(Uploader.Outcome.NEED_LOGIN, uploader(s2, d2).runAll())
        assertEquals(UploadError.NEED_LOGIN, s2.get("b")!!.error)
    }

    /** Review focus 5: a file deleted on the phone is marked, the next one still goes. */
    @Test fun missingFileIsMarkedAndTheRestGoOn() = runTest {
        val s = store().apply {
            upsert(recording("old", startedAt = 1))
            upsert(recording("new", startedAt = 2))
        }
        assertEquals(Uploader.Outcome.DONE, uploader(s, FakeDrive(), missing = setOf("old")).runAll())
        assertEquals(UploadError.MISSING_ON_PHONE, s.get("old")!!.error)
        assertEquals(UploadState.UPLOADED, s.get("new")!!.upload)
    }

    @Test fun serverErrorWaitsAndRetries() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive().apply { failAfterChunks = 0; chunkError = DriveHttpException(503, "busy") }
        assertEquals(Uploader.Outcome.RETRY, uploader(s, d).runAll())
        assertEquals(UploadError.SERVER, s.get("a")!!.error)
    }

    @Test fun oldestFirst() = runTest {
        val s = store().apply {
            upsert(recording("b", startedAt = 2))
            upsert(recording("a", startedAt = 1))
        }
        val d = FakeDrive()
        uploader(s, d).runAll()
        assertEquals(listOf("a.json", "b.json"), d.small)
    }

    /** Review: an answer we did not expect must not leave it "uploading" for ever. */
    @Test fun unexpectedErrorIsAFailureNotAStuckUpload() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive().apply { failAfterChunks = 0; chunkError = IllegalStateException("odd answer") }
        assertEquals(Uploader.Outcome.RETRY, uploader(s, d).runAll())
        assertEquals(UploadState.FAILED, s.get("a")!!.upload)
        assertEquals(UploadError.SERVER, s.get("a")!!.error)
    }

    /** Review: one recording that keeps failing does not hold up the newer ones. */
    @Test fun aFailingRecordingDoesNotBlockTheRest() = runTest {
        val s = store().apply {
            upsert(recording("old", startedAt = 1))
            upsert(recording("new", startedAt = 2))
        }
        val d = FakeDrive().apply { failSession = "s1" }
        assertEquals(Uploader.Outcome.RETRY, uploader(s, d).runAll())
        assertEquals(UploadState.FAILED, s.get("old")!!.upload)
        assertEquals(UploadState.UPLOADED, s.get("new")!!.upload)
    }

    /** Review: a cancelled run (Wi-Fi-only switched on, system stop) sends no more pieces. */
    @Test fun cancelStopsAtTheNextPiece() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive()
        val job = launch(kotlinx.coroutines.Dispatchers.Default) { uploader(s, d).runAll() }
        d.onChunk = { job.cancel() }
        job.join()
        assertEquals(1024, d.received.getValue("s1").size())
        assertEquals(UploadState.WAITING, s.get("a")!!.upload)
        assertEquals("s1", s.get("a")!!.sessionUri)
    }

    /** A folder the user trashed or deleted in Drive is replaced, never written into. */
    @Test fun trashedFolderIsReplacedAndSaved() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive() // "OLD" is not usable: trashed or gone
        val folder = Folder("OLD")
        assertEquals(Uploader.Outcome.DONE, uploader(s, d, folder = folder).runAll())
        assertEquals("F1", folder.folderId)
        assertEquals(listOf("F1", "F1"), d.parents)
        assertEquals(UploadState.UPLOADED, s.get("a")!!.upload)
    }

    @Test fun halfDoneUploadStartsOverInTheNewFolder() = runTest {
        val s = store().apply { upsert(recording("a").copy(sidecarFileId = "Jold", sessionUri = "sOld", upload = UploadState.UPLOADING)) }
        val d = FakeDrive()
        uploader(s, d, folder = Folder("OLD")).runAll()
        assertEquals(listOf("a.json"), d.small)
        assertEquals(1, d.sessions)
        assertEquals(listOf("F1", "F1"), d.parents)
        assertEquals("A-s1", s.get("a")!!.driveFileId)
    }

    /** Files the user deleted in Drive stay deleted: finished uploads are not sent again. */
    @Test fun finishedUploadsAreNotSentAgain() = runTest {
        val s = store().apply { upsert(recording("a").copy(upload = UploadState.UPLOADED, driveFileId = "A-old")) }
        val d = FakeDrive()
        assertEquals(Uploader.Outcome.DONE, uploader(s, d, folder = Folder("OLD")).runAll())
        assertEquals(emptyList<String>(), d.small)
        assertEquals(0, d.sessions)
        assertEquals("A-old", s.get("a")!!.driveFileId)
    }

    @Test fun aGoodFolderIsKeptAndCheckedOncePerRun() = runTest {
        val s = store().apply {
            upsert(recording("a", startedAt = 1))
            upsert(recording("b", startedAt = 2))
        }
        val d = FakeDrive().apply { usable += "KEEP" }
        val folder = Folder("KEEP")
        uploader(s, d, folder = folder).runAll()
        assertEquals("KEEP", folder.folderId)
        assertEquals(0, d.folderCalls)
        assertEquals(1, d.usableChecks)
        assertEquals(List(4) { "KEEP" }, d.parents)
    }

    /** A recording in its "되돌리기" seconds is not uploaded. */
    @Test fun recordingsBeingDeletedAreSkipped() = runTest {
        val s = store().apply {
            upsert(recording("gone", startedAt = 1))
            upsert(recording("keep", startedAt = 2))
        }
        val d = FakeDrive()
        uploader(s, d, skip = setOf("gone")).runAll()
        assertEquals(listOf("keep.json"), d.small)
        assertEquals(UploadState.WAITING, s.get("gone")!!.upload)
    }

    /** Review 1: deleting while it uploads stops at the next piece; nothing more goes up. */
    @Test fun deletingMidUploadStopsAtTheNextPiece() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive()
        val deleting = mutableSetOf<String>()
        d.onChunk = { deleting += "a" }
        val u = Uploader(
            store = s, drive = d, tokens = { TokenResult.Ok("t") }, open = { Bytes(audio) },
            folder = Folder(), device = "Phone X", appVersion = "0.1.0", chunkSize = 1024,
            skip = { it in deleting },
        )
        assertEquals(Uploader.Outcome.DONE, u.runAll())
        assertEquals(1024, d.received.getValue("s1").size())
        assertEquals(UploadState.WAITING, s.get("a")!!.upload)
        assertEquals(null, s.get("a")!!.driveFileId)
    }

    @Test fun theAccountIsWrittenOnEachUpload() = runTest {
        val s = store().apply { upsert(recording("a")) }
        Uploader(
            store = s, drive = FakeDrive(), tokens = { TokenResult.Ok("t") }, open = { Bytes(audio) },
            folder = Folder(), device = "Phone X", appVersion = "0.1.0", chunkSize = 1024, account = "me@example.com",
        ).runAll()
        assertEquals("me@example.com", s.get("a")!!.account)
    }

    /** The sidecar was made but its answer was lost: the next try reuses it, never makes a second. */
    @Test fun aSidecarWhoseAnswerWasLostIsReusedNotDoubled() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive().apply { lostAnswers = 1 }
        val folder = Folder()
        assertEquals(Uploader.Outcome.RETRY, uploader(s, d, folder = folder).runAll())
        assertEquals(null, s.get("a")!!.sidecarFileId)
        assertEquals(Uploader.Outcome.DONE, uploader(s, d, folder = folder).runAll())
        assertEquals(listOf("a.json"), d.small)
        assertEquals(listOf("J1"), d.updated)
        assertEquals("J1", s.get("a")!!.sidecarFileId)
        assertEquals(UploadState.UPLOADED, s.get("a")!!.upload)
    }

    /** The list forgot the sidecar's id (another sign-in): the one in the folder is reused. */
    @Test fun aSidecarAlreadyInTheFolderIsReusedAndExtraCopiesTrashed() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive().apply {
            usable += "KEEP"
            // Made before this recording ended: another, older recording's with the same name.
            files["BEFORE"] = "KEEP" to DriveFile("BEFORE", "a.json", createdMs = 2_000)
            files["OLD1"] = "KEEP" to DriveFile("OLD1", "a.json", createdMs = 70_000)
            files["OLD2"] = "KEEP" to DriveFile("OLD2", "a.json", recordingId = "a")
            files["OTHER"] = "KEEP" to DriveFile("OTHER", "a.json", recordingId = "someone-else")
        }
        assertEquals(Uploader.Outcome.DONE, uploader(s, d, folder = Folder("KEEP")).runAll())
        assertEquals(emptyList<String>(), d.small)
        assertEquals(listOf("OLD1"), d.updated)
        assertEquals(listOf("OLD2"), d.trashed)
        assertEquals("OLD1", s.get("a")!!.sidecarFileId)
    }

    /** An id-less sidecar made before this recording ended is another recording's: a new one is made. */
    @Test fun anOlderRecordingsSidecarWithTheSameNameIsLeftAlone() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive().apply {
            usable += "KEEP"
            files["BEFORE"] = "KEEP" to DriveFile("BEFORE", "a.json", createdMs = 2_000)
        }
        uploader(s, d, folder = Folder("KEEP")).runAll()
        assertEquals(listOf("a.json"), d.small)
        assertEquals(emptyList<String>(), d.updated)
        assertEquals(emptyList<String>(), d.trashed)
    }

    @Test fun eachUploadCarriesItsRecording() = runTest {
        val s = store().apply { upsert(recording("a")) }
        val d = FakeDrive()
        uploader(s, d).runAll()
        assertEquals("a", d.files.getValue("J1").second.recordingId)
        assertEquals(listOf<String?>("a"), d.sessionRecordings)
    }

    /** A 403 from a Drive with no room left, as Drive words it. */
    private fun fullDrive() = DriveHttpException(403, "storage quota", reason = "storageQuotaExceeded")

    /** A full Drive is said so, and nothing more is sent until there is room or the user asks. */
    @Test fun aFullDriveStopsTheQueueAndSaysSo() = runTest {
        val s = store().apply {
            upsert(recording("old", startedAt = 1))
            upsert(recording("new", startedAt = 2))
        }
        val d = FakeDrive().apply { failAfterChunks = 0; chunkError = fullDrive() }
        assertEquals(Uploader.Outcome.DRIVE_FULL, uploader(s, d).runAll())
        assertEquals(1, d.sessions) // the newer one was not tried against a full Drive
        for (id in listOf("old", "new")) {
            assertEquals(UploadState.FAILED, s.get(id)!!.upload)
            assertEquals(UploadError.DRIVE_FULL, s.get(id)!!.error)
            assertFalse(s.get(id)!!.needsUpload)
        }
        // The next pass (a new recording, the system's retry) does not send them again.
        val again = FakeDrive()
        assertEquals(Uploader.Outcome.DONE, uploader(s, again).runAll())
        assertEquals(0, again.sessions)
    }

    /** "지금 다시" on one recording held up by a full Drive lets them all try again. */
    @Test fun tryingAgainAfterAFullDriveWakesEveryOneItHeldUp() = runTest {
        val s = store().apply {
            upsert(recording("a", startedAt = 1, upload = UploadState.FAILED, error = UploadError.DRIVE_FULL))
            upsert(recording("b", startedAt = 2, upload = UploadState.FAILED, error = UploadError.DRIVE_FULL))
            upsert(recording("c", startedAt = 3, upload = UploadState.FAILED, error = UploadError.MISSING_ON_PHONE))
        }
        s.tryAgain(s.get("a")!!)
        assertEquals(UploadState.WAITING, s.get("a")!!.upload)
        assertEquals(UploadState.WAITING, s.get("b")!!.upload)
        assertEquals(UploadError.MISSING_ON_PHONE, s.get("c")!!.error)
        // Any other recording tries again alone.
        s.tryAgain(s.get("c")!!)
        assertEquals(UploadState.WAITING, s.get("c")!!.upload)
    }

    /** Not to be opened for a moment, or back from the trash: it goes up after all. */
    @Test fun aFileThatIsThereAgainWaitsOnceMore() = runTest {
        val s = store().apply {
            listOf("back", "gone", "deleting").forEachIndexed { i, id ->
                upsert(recording(id, startedAt = i + 1L, upload = UploadState.FAILED, error = UploadError.MISSING_ON_PHONE))
            }
            upsert(recording("full", startedAt = 9, upload = UploadState.FAILED, error = UploadError.DRIVE_FULL))
            upsert(recording("up", startedAt = 10, upload = UploadState.UPLOADED))
        }
        val looked = mutableListOf<String>()
        assertTrue(s.findAgain(skip = setOf("deleting")) { looked += it.id; it.id == "back" })
        assertEquals("only the missing ones are opened", setOf("back", "gone"), looked.toSet())
        assertEquals(UploadState.WAITING, s.get("back")!!.upload)
        assertEquals(UploadError.MISSING_ON_PHONE, s.get("gone")!!.error)
        assertEquals(UploadError.MISSING_ON_PHONE, s.get("deleting")!!.error)
        assertEquals(UploadError.DRIVE_FULL, s.get("full")!!.error)
        assertEquals(UploadState.UPLOADED, s.get("up")!!.upload)
        assertFalse(s.findAgain(emptySet()) { false })
        uploader(s, FakeDrive(), missing = setOf("gone", "deleting")).runAll()
        assertEquals(UploadState.UPLOADED, s.get("back")!!.upload)
    }

    /** Room again (a new recording went up): the ones a full Drive held up go too, in the same pass. */
    @Test fun anUploadThatGoesThroughWakesTheOnesAFullDriveHeldUp() = runTest {
        val s = store().apply {
            upsert(recording("held", startedAt = 1, upload = UploadState.FAILED, error = UploadError.DRIVE_FULL))
            upsert(recording("new", startedAt = 2))
        }
        assertEquals(Uploader.Outcome.DONE, uploader(s, FakeDrive()).runAll())
        assertEquals(UploadState.UPLOADED, s.get("new")!!.upload)
        assertEquals(UploadState.UPLOADED, s.get("held")!!.upload)
    }
}
