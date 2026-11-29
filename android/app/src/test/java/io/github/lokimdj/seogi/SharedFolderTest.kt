package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.data.MeetingLibrary
import io.github.lokimdj.seogi.data.RecordingStore
import io.github.lokimdj.seogi.data.UploadState
import io.github.lokimdj.seogi.upload.AudioSource
import io.github.lokimdj.seogi.upload.Drive
import io.github.lokimdj.seogi.upload.DriveFile
import io.github.lokimdj.seogi.upload.DriveFolder
import io.github.lokimdj.seogi.upload.DriveHttpException
import io.github.lokimdj.seogi.upload.DriveItem
import io.github.lokimdj.seogi.upload.DriveReader
import io.github.lokimdj.seogi.upload.TokenResult
import io.github.lokimdj.seogi.upload.UploadStatus
import io.github.lokimdj.seogi.upload.Uploader
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException

/**
 * Issue #123. docs/drive-folder.md: the shared folder is "the oldest one when
 * there are several", and the computer (google.rs find_or_make_folder) asks
 * for it every time. The phone must not keep a newer marked folder it saved;
 * what it put in the newer one is moved (never copied) into the oldest.
 */
class SharedFolderTest {
    @get:Rule val tmp = TemporaryFolder()

    /**
     * Two marked folders in memory: OLD (restored from the trash) and NEW
     * (made while OLD was in it). Every file keeps its id wherever it moves.
     */
    private class TwoRoots : Drive, DriveReader {
        val roots = mutableListOf("OLD", "NEW") // oldest first, as Drive orders them
        /** id to file; a file's parent is the folder it is in. */
        val files = linkedMapOf<String, DriveItem>()
        val subfolders = mutableListOf<DriveFolder>()
        val moves = mutableListOf<String>()
        val made = mutableListOf<String>()
        val trashed = mutableListOf<String>()
        var offline = false
        var refuseMove: String? = null
        /** Folders in the Drive trash: their files are found by no search. */
        val trashedFolders = mutableSetOf<String>()
        val cancelled = mutableListOf<String>()

        fun put(id: String, name: String, parent: String, rec: String?) {
            files[id] = DriveItem(id, name, parent, 1, null, 1, rec)
        }
        fun parentOf(id: String) = files.getValue(id).parent

        override fun ensureFolder(token: String) = roots.firstOrNull() ?: "MADE".also { roots += it }
        override fun markedFolders(token: String): List<String> {
            if (offline) throw IOException("offline")
            return roots.toList()
        }
        override fun folderUsable(token: String, folderId: String) = folderId in roots
        override fun filesIn(token: String, parents: List<String>) =
            files.values.filter { it.parent in parents && it.parent !in trashedFolders }
        override fun move(token: String, fileId: String, from: String, to: String) {
            if (fileId == refuseMove) throw DriveHttpException(403, "cannotAddParent")
            val f = files.getValue(fileId)
            check(f.parent == from) { "$fileId is in ${f.parent}, not $from" }
            files[fileId] = f.copy(parent = to)
            moves += fileId
        }
        override fun trash(token: String, fileId: String): Boolean { trashed += fileId; return true }

        // DriveReader: no meetings yet.
        override fun folders(token: String, root: String) = subfolders.filter { it.id.startsWith(root) }
        override fun readText(token: String, fileId: String) = error("not read")
        override fun download(token: String, fileId: String, to: File, onProgress: (Long, Long) -> Unit) = error("no")
        override fun writeJson(token: String, folderId: String, name: String, text: String) = error("no copy is ever made")
        override fun rewriteJson(token: String, fileId: String, text: String) = error("no")

        // Drive: uploads land in the folder they were started in.
        private val sessionFolder = mutableMapOf<String, Pair<String, String>>()
        private val sessionRec = mutableMapOf<String, String?>()
        /** An upload session opened before this run, into [folder]. */
        fun openSession(s: String, folder: String, name: String, rec: String) {
            sessionFolder[s] = folder to name
            sessionRec[s] = rec
        }
        override fun uploadSmall(token: String, folderId: String, name: String, mime: String, bytes: ByteArray, recordingId: String?): String {
            val id = "J${made.size + 1}"
            made += id
            put(id, name, folderId, recordingId)
            return id
        }
        override fun updateSmall(token: String, fileId: String, mime: String, bytes: ByteArray) = Unit
        override fun findByName(token: String, folderId: String, names: List<String>) =
            files.values.filter { it.parent == folderId && it.parent !in trashedFolders && it.name in names }.map { DriveFile(it.id, it.name, recordingId = it.recordingId) }
        override fun startSession(token: String, folderId: String, name: String, mime: String, size: Long, recordingId: String?): String {
            val s = "s${sessionFolder.size + 1}"
            sessionFolder[s] = folderId to name
            sessionRec[s] = recordingId
            return s
        }
        /** Sessions Drive finished, by the file each made. */
        val completed = mutableMapOf<String, String>()
        override fun status(token: String, session: String, size: Long): UploadStatus =
            completed[session]?.let { UploadStatus.Complete(it) } ?: UploadStatus.Incomplete(0)
        override fun putChunk(token: String, session: String, bytes: ByteArray, from: Long, size: Long): UploadStatus {
            val (folder, name) = sessionFolder.getValue(session)
            val id = "A-$session"
            made += id
            put(id, name, folder, sessionRec[session])
            return UploadStatus.Complete(id)
        }
        override fun email(token: String) = null
        override fun cancelSession(session: String) { cancelled += session }
    }

    private class Cache(override var folderId: String?) : Uploader.FolderCache

    private fun library(drive: TwoRoots, cache: Uploader.FolderCache, known: Set<String> = emptySet()) =
        MeetingLibrary(tmp.root, drive, { TokenResult.Ok("t") }, cache, { known })

    @Test fun thePhoneFollowsTheOldestMarkedFolderLikeTheComputer() = runBlocking {
        val cache = Cache("NEW")
        library(TwoRoots(), cache).refresh()
        assertEquals("OLD", cache.folderId)
    }

    /** What the phone put in the newer folder is moved, the same files, into the oldest; nothing else. */
    @Test fun thePhonesFilesInTheNewerFolderMoveToTheOldest() = runBlocking {
        val d = TwoRoots()
        d.put("A1", "a.m4a", "NEW", "a")
        d.put("J1", "a.json", "NEW", "a")
        d.put("X", "메모.txt", "NEW", null) // not the phone's: stays
        d.subfolders += DriveFolder("NEW-meeting", "회의", "m1") // a meeting's folder: stays
        library(d, Cache("NEW")).refresh()
        assertEquals("OLD", d.parentOf("A1"))
        assertEquals("OLD", d.parentOf("J1"))
        assertEquals("NEW", d.parentOf("X"))
        assertEquals(emptyList<String>(), d.made) // moved, never copied
        assertEquals(emptyList<String>(), d.trashed) // nothing deleted, the newer folder left in place
        assertEquals(listOf("OLD", "NEW"), d.roots)
        assertEquals(3, d.files.size)
    }

    /** A file uploaded before files carried `seogi_rec` is the phone's when the phone knows its id. */
    @Test fun anOlderUploadKnownByIdMovesToo() = runBlocking {
        val d = TwoRoots()
        d.put("A0", "old.m4a", "NEW", null)
        library(d, Cache("NEW"), known = setOf("A0")).refresh()
        assertEquals("OLD", d.parentOf("A0"))
    }

    /** The oldest folder already holds the same recording: the one in the newer folder stays, not doubled. */
    @Test fun aRecordingTheOldestAlreadyHasIsNotDoubled() = runBlocking {
        val d = TwoRoots()
        d.put("A-old", "a.m4a", "OLD", "a")
        d.put("A-new", "a.m4a", "NEW", "a")
        library(d, Cache("NEW")).refresh()
        assertEquals("NEW", d.parentOf("A-new"))
        assertEquals(1, d.files.values.count { it.parent == "OLD" && it.name == "a.m4a" })
    }

    /** The same recording in two newer folders goes over once. */
    @Test fun theSameRecordingInTwoNewerFoldersGoesOverOnce() = runBlocking {
        val d = TwoRoots().apply { roots += "NEWER" }
        d.put("A2", "a.m4a", "NEW", "a")
        d.put("A3", "a.m4a", "NEWER", "a")
        library(d, Cache("NEWER")).refresh()
        assertEquals(1, d.files.values.count { it.parent == "OLD" && it.name == "a.m4a" })
        assertEquals(3, d.roots.size)
    }

    /** A file Drive will not move stays where it is; the rest still go, and the oldest is used. */
    @Test fun aFileDriveRefusesStaysAndTheRestGo() = runBlocking {
        val d = TwoRoots().apply { refuseMove = "A1" }
        d.put("A1", "a.m4a", "NEW", "a")
        d.put("B1", "b.m4a", "NEW", "b")
        val cache = Cache("NEW")
        assertEquals(MeetingLibrary.Outcome.DONE, library(d, cache).refresh())
        assertEquals("NEW", d.parentOf("A1"))
        assertEquals("OLD", d.parentOf("B1"))
        assertEquals("OLD", cache.folderId)
    }

    /** Offline, the search cannot answer: the saved folder is kept, nothing moves. */
    @Test fun offlineTheSavedFolderIsKept() = runBlocking {
        val d = TwoRoots().apply { offline = true }
        d.put("A1", "a.m4a", "NEW", "a")
        val cache = Cache("NEW")
        library(d, cache).refresh()
        assertEquals("NEW", cache.folderId)
        assertEquals("NEW", d.parentOf("A1"))
    }

    private class Bytes : AudioSource {
        override val size = 10L
        override fun read(offset: Long, buf: ByteArray, at: Int, length: Int): Int {
            val n = minOf(length, (size - offset).toInt())
            buf.fill(1, at, at + n)
            return n
        }
        override fun close() {}
    }

    /**
     * A recording not uploaded yet whose JSON went to the newer folder: the
     * JSON is moved (same id, reused), the recording goes to the oldest, and
     * one copy of each is there.
     */
    @Test fun recordingsNotYetUploadedGoToTheOldest() = runBlocking {
        val d = TwoRoots()
        d.put("J-a", "a.json", "NEW", "a")
        val store = RecordingStore(File(tmp.root, "r.json")).apply {
            upsert(recording("a").copy(sidecarFileId = "J-a"))
            upsert(recording("b", startedAt = 2000))
        }
        val cache = Cache("NEW")
        val u = Uploader(store, d, { TokenResult.Ok("t") }, { Bytes() }, cache, "Phone X", "0.1.0", chunkSize = 1024)
        assertEquals(Uploader.Outcome.DONE, u.runAll())
        assertEquals("OLD", cache.folderId)
        assertEquals("OLD", d.parentOf("J-a"))
        assertEquals("J-a", store.get("a")!!.sidecarFileId)
        for (id in listOf("a", "b")) {
            val r = store.get(id)!!
            assertEquals(UploadState.UPLOADED, r.upload)
            assertEquals("OLD", d.parentOf(r.driveFileId!!))
        }
        assertTrue(d.files.values.none { it.parent == "NEW" })
        assertEquals(listOf("a.json", "a.m4a", "b.json", "b.m4a"), d.files.values.map { it.name }.sorted())
    }

    private fun uploader(store: RecordingStore, d: TwoRoots, cache: Uploader.FolderCache) =
        Uploader(store, d, { TokenResult.Ok("t") }, { Bytes() }, cache, "Phone X", "0.1.0", chunkSize = 1024)

    /**
     * An upload begun into the newer folder before the switch finishes there;
     * the run moves it over at its end, so the recording and its JSON are in
     * the oldest folder once each.
     */
    @Test fun anUploadBegunInTheNewerFolderEndsUpInTheOldest() = runBlocking {
        val d = TwoRoots()
        d.put("J-a", "a.json", "NEW", "a")
        d.openSession("sOld", "NEW", "a.m4a", "a")
        val store = RecordingStore(File(tmp.root, "r.json")).apply {
            upsert(recording("a").copy(sidecarFileId = "J-a", sessionUri = "sOld"))
        }
        assertEquals(Uploader.Outcome.DONE, uploader(store, d, Cache("NEW")).runAll())
        val r = store.get("a")!!
        assertEquals("OLD", d.parentOf("J-a"))
        assertEquals("OLD", d.parentOf(r.driveFileId!!))
        assertEquals(listOf("a.json", "a.m4a"), d.files.values.map { it.name }.sorted())
        assertEquals(emptyList<String>(), d.cancelled)
    }

    /**
     * Review: the saved folder went to the trash with a recording's JSON in
     * it, and the meetings list noticed first. The upload still puts the
     * recording and a JSON in the shared folder; the one in the trash is not reused.
     */
    @Test fun aJsonLeftInATrashedFolderIsMadeAgainInTheShared() = runBlocking {
        val d = TwoRoots().apply {
            roots.remove("NEW")
            trashedFolders += "NEW"
        }
        d.put("J-a", "a.json", "NEW", "a")
        d.openSession("sOld", "NEW", "a.m4a", "a")
        val store = RecordingStore(File(tmp.root, "r.json")).apply {
            upsert(recording("a").copy(sidecarFileId = "J-a", sessionUri = "sOld"))
        }
        val cache = Cache("NEW")
        library(d, cache).refresh()
        assertEquals("OLD", cache.folderId)
        assertEquals(Uploader.Outcome.DONE, uploader(store, d, cache).runAll())
        val r = store.get("a")!!
        assertEquals(UploadState.UPLOADED, r.upload)
        assertEquals("OLD", d.parentOf(r.sidecarFileId!!))
        assertEquals("OLD", d.parentOf(r.driveFileId!!))
        assertEquals(listOf("sOld"), d.cancelled)
        assertEquals(1, d.files.values.count { it.parent == "OLD" && it.name == "a.json" })
    }

    /**
     * Review: the last piece reached Drive but its answer was lost, and the
     * computer then brought the recording in and moved both files into the
     * meeting's own folder. The phone marks it uploaded; it is not sent again.
     */
    @Test fun anUploadDriveFinishedIsNotSentAgainAfterTheComputerMovedIt() = runBlocking {
        val d = TwoRoots()
        d.put("J-a", "a.json", "OLD-meeting", "a")
        d.put("A-a", "a.m4a", "OLD-meeting", "a")
        d.openSession("sDone", "OLD", "a.m4a", "a")
        d.completed["sDone"] = "A-a"
        val store = RecordingStore(File(tmp.root, "r.json")).apply {
            upsert(recording("a").copy(sidecarFileId = "J-a", sessionUri = "sDone"))
        }
        assertEquals(Uploader.Outcome.DONE, uploader(store, d, Cache("OLD")).runAll())
        val r = store.get("a")!!
        assertEquals(UploadState.UPLOADED, r.upload)
        assertEquals("A-a", r.driveFileId)
        assertEquals(emptyList<String>(), d.made)
        assertEquals(emptyList<String>(), d.cancelled)
    }
}
