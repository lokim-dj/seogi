package io.github.lokimdj.seogi.upload

import io.github.lokimdj.seogi.data.Recording
import io.github.lokimdj.seogi.data.RecordingStore
import io.github.lokimdj.seogi.data.Sidecar
import io.github.lokimdj.seogi.data.UploadError
import io.github.lokimdj.seogi.data.UploadState
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import kotlinx.coroutines.runInterruptible
import java.io.Closeable
import java.io.IOException

/** The phone's copy of a recording, read in pieces. */
interface AudioSource : Closeable {
    val size: Long
    /** Reads up to [length] bytes from [offset] into [buf] at [at]; returns how many were read. */
    fun read(offset: Long, buf: ByteArray, at: Int, length: Int): Int
}

/** An access token, the user has to sign in (again), or Google could not be reached. */
sealed interface TokenResult {
    data class Ok(val token: String) : TokenResult
    data object NeedLogin : TokenResult
    /** No internet (or Google too slow) while asking for the token: try again later, quietly (#142). */
    data object Offline : TokenResult

    companion object {
        /** Google's `CommonStatusCodes.NETWORK_ERROR` and `TIMEOUT`. */
        private val OFFLINE_CODES = setOf(7, 15)

        /** What a failed token request means, by Google's status code. */
        fun afterError(statusCode: Int): TokenResult = if (statusCode in OFFLINE_CODES) Offline else NeedLogin
    }
}

/**
 * Whether a pass that ended needing a login says so with a notification:
 * only to someone who signed in once (#142). Someone who skipped signing in
 * has the home's "로그인" line, and the recordings wait on the phone.
 */
fun Uploader.Outcome.needsLoginNotice(everSignedIn: Boolean) = this == Uploader.Outcome.NEED_LOGIN && everSignedIn

/**
 * The user asked to try [r] again: it waits for the queue once more. A full
 * Drive held up every recording, so all it held up wait again together.
 */
suspend fun RecordingStore.tryAgain(r: Recording) {
    val again = if (r.error == UploadError.DRIVE_FULL) heldByFullDrive(this) else listOf(r.id)
    again.forEach { id -> update(id) { it.copy(upload = UploadState.WAITING, error = null) } }
}

/**
 * Looks again for the files said to be gone: one that could not be opened for
 * a moment, or came back from the trash, waits for the queue once more. True
 * when there was one. Those in [skip] are being deleted.
 */
suspend fun RecordingStore.findAgain(skip: Set<String>, opens: (Recording) -> Boolean): Boolean {
    fun gone(r: Recording) = r.upload == UploadState.FAILED && r.error == UploadError.MISSING_ON_PHONE
    val back = all.value.filter { gone(it) && it.id !in skip && opens(it) }
    back.forEach { r -> update(r.id) { if (gone(it)) it.copy(upload = UploadState.WAITING, error = null) else it } }
    return back.isNotEmpty()
}

/** The recordings a full Drive stopped. */
private fun heldByFullDrive(store: RecordingStore) =
    store.all.value.filter { it.upload == UploadState.FAILED && it.error == UploadError.DRIVE_FULL }.map { it.id }

/**
 * Uploads every recording that still needs it, oldest first, one at a time:
 * the sidecar JSON, then the audio in 8 MB pieces through a resumable
 * session. Progress is saved after every piece, so an upload stopped by the
 * network or by the system continues where it was, not from the start.
 */
class Uploader(
    private val store: RecordingStore,
    private val drive: Drive,
    private val tokens: suspend () -> TokenResult,
    private val open: (Recording) -> AudioSource?,
    private val folder: FolderCache,
    private val device: String,
    private val appVersion: String,
    private val chunkSize: Int = CHUNK,
    /** Recordings the user is deleting right now (the few seconds of "되돌리기"). */
    private val skip: (String) -> Boolean = { false },
    /** The signed-in account, written on each recording it uploads. */
    private val account: String? = null,
) {
    /** The user started deleting this recording while it was uploading. */
    private class Skipped : Exception()

    /** The shared folder, decided as the computer does; the phone's own files known by id too. */
    private val root = SharedRoot(drive, folder) {
        store.all.value.flatMap { listOfNotNull(it.driveFileId, it.sidecarFileId) }.toSet()
    }

    /** Remembers the Drive folder between runs. */
    interface FolderCache {
        var folderId: String?
    }

    enum class Outcome { DONE, RETRY, NEED_LOGIN, DRIVE_FULL }

    /**
     * One pass over everything waiting, oldest first. A recording that fails
     * for a reason the queue handles itself does not hold up the ones after
     * it; the pass then ends with [Outcome.RETRY] so the queue comes back.
     *
     * A full Drive stops the pass: every recording waiting is marked as held
     * up by it, and none is sent again until one goes through (a new
     * recording after space was freed) or the user tries again.
     */
    suspend fun runAll(): Outcome {
        var outcome = Outcome.DONE
        val tried = mutableSetOf<String>()
        while (true) {
            currentCoroutineContext().ensureActive()
            val next = store.all.value
                .filter { it.needsUpload && it.id !in tried && !skip(it.id) }
                .minByOrNull { it.startedAt } ?: break
            tried += next.id
            val before = finished
            when (uploadOne(next)) {
                Outcome.DONE -> if (finished > before) roomAgain()
                Outcome.NEED_LOGIN -> return Outcome.NEED_LOGIN
                Outcome.RETRY -> outcome = Outcome.RETRY
                Outcome.DRIVE_FULL -> {
                    holdForFullDrive()
                    return Outcome.DRIVE_FULL
                }
            }
        }
        gatherLate()
        return outcome
    }

    /**
     * An upload begun before the folders were sorted out finishes in the
     * folder it began in. When there is a newer marked folder and something
     * finished this run, the move is made once more, so it does not wait for
     * the next run. Best effort: the next run makes it anyway.
     */
    private suspend fun gatherLate() {
        val seen = checked ?: return
        if (seen.others.isEmpty() || finished == 0) return
        val token = (tokens() as? TokenResult.Ok)?.token ?: return
        try {
            io { root.resolve(token) }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // Offline or refused: the next run moves it.
        }
    }

    private suspend fun uploadOne(start: Recording): Outcome {
        val id = start.id
        val source = open(start)
        if (source == null) {
            fail(id, UploadError.MISSING_ON_PHONE)
            return Outcome.DONE
        }
        source.use { src ->
            var authRetried = false
            var folderRetried = false
            while (true) {
                val token = when (val t = tokens()) {
                    is TokenResult.Ok -> t.token
                    TokenResult.NeedLogin -> {
                        fail(id, UploadError.NEED_LOGIN)
                        return Outcome.NEED_LOGIN
                    }
                    TokenResult.Offline -> return failRetry(id, UploadError.OFFLINE)
                }
                try {
                    store.update(id) { it.copy(upload = UploadState.UPLOADING, error = null) }
                    send(token, store.get(id) ?: return Outcome.DONE, src)
                    return Outcome.DONE
                } catch (e: DriveHttpException) {
                    when {
                        e.driveFull -> {
                            fail(id, UploadError.DRIVE_FULL)
                            return Outcome.DRIVE_FULL
                        }
                        e.code == 401 && !authRetried -> authRetried = true
                        e.code == 401 || (e.code == 403 && e.message.orEmpty().contains("insufficient", true)) -> {
                            fail(id, UploadError.NEED_LOGIN)
                            return Outcome.NEED_LOGIN
                        }
                        e.code == 404 && folder.folderId != null && !folderRetried -> {
                            // The folder was deleted in Drive: find the shared one again (made when none), once.
                            folder.folderId = null
                            checked = null
                            store.update(id) { it.copy(sidecarFileId = null, sessionUri = null) }
                            folderRetried = true
                        }
                        else -> return failRetry(id, UploadError.SERVER)
                    }
                } catch (e: IOException) {
                    if (!currentCoroutineContext().isActive) {
                        // Interrupted by a cancel, not "offline".
                        backToWaiting(id)
                        throw CancellationException("upload stopped")
                    }
                    return failRetry(id, UploadError.OFFLINE)
                } catch (e: Skipped) {
                    backToWaiting(id)
                    return Outcome.DONE
                } catch (e: CancellationException) {
                    // Stopped by the system or a changed network rule: the
                    // session stays, the next run continues from Drive's count.
                    backToWaiting(id)
                    throw e
                } catch (e: Exception) {
                    // An answer we did not expect: never leave it "uploading".
                    return failRetry(id, UploadError.SERVER)
                }
            }
        }
    }

    private suspend fun send(token: String, start: Recording, src: AudioSource) {
        val folderId = usableFolder(token)
        // An upload Drive already finished (its answer lost) is done, wherever
        // its files are now: the computer may have brought it in and moved
        // them into a meeting's folder, where [leftBehind] cannot see them.
        store.get(start.id)?.sessionUri?.let { open ->
            val s = io { drive.status(token, open, src.size) }
            if (s is UploadStatus.Complete) return done(start.id, s.fileId)
        }
        store.get(start.id)?.let { leftBehind(token, folderId, it) }
        val r = store.get(start.id) ?: return // re-read: a new folder clears old sessions
        if (skip(r.id)) throw Skipped()
        if (r.sidecarFileId == null) {
            val fileId = sidecar(token, folderId, r)
            store.update(r.id) { it.copy(sidecarFileId = fileId, account = account) }
        }
        val size = src.size
        var session = r.sessionUri
        var offset = 0L
        if (session != null) {
            val open = session
            when (val s = io { drive.status(token, open, size) }) {
                is UploadStatus.Complete -> return done(r.id, s.fileId)
                is UploadStatus.Incomplete -> offset = s.next
                UploadStatus.Expired -> session = null
            }
        }
        if (session == null) {
            val made = io { drive.startSession(token, folderId, r.fileName, r.mimeType, size, r.id) }
            session = made
            store.update(r.id) { it.copy(sessionUri = made, progress = 0f) }
        }
        val current: String = session
        val buf = ByteArray(chunkSize)
        while (true) {
            currentCoroutineContext().ensureActive()
            if (skip(r.id)) throw Skipped() // being deleted: no more pieces
            val want = minOf(chunkSize.toLong(), size - offset).toInt()
            var got = 0
            while (got < want) {
                val n = src.read(offset + got, buf, got, want - got)
                if (n <= 0) throw IOException("short read")
                got += n
            }
            val piece = if (want == chunkSize) buf else buf.copyOf(want)
            when (val s = io { drive.putChunk(token, current, piece, offset, size) }) {
                is UploadStatus.Complete -> return done(r.id, s.fileId)
                is UploadStatus.Incomplete -> {
                    offset = s.next
                    val p = if (size == 0L) 1f else offset.toFloat() / size
                    store.update(r.id) { it.copy(progress = p) }
                }
                UploadStatus.Expired -> {
                    store.update(r.id) { it.copy(sessionUri = null) }
                    throw DriveHttpException(410, "upload session expired")
                }
            }
        }
    }

    /**
     * Puts the sidecar JSON in the folder and returns its file id. A sidecar
     * an earlier try already made (its answer lost to a cut connection, a
     * stopped run, or a list that forgot the id) is updated and reused, never
     * made a second time; any further copies of it go to the Drive trash.
     */
    private suspend fun sidecar(token: String, folderId: String, r: Recording): String {
        val name = Sidecar.fileName(r.fileName)
        val bytes = Sidecar.json(r, device, appVersion).toByteArray()
        val mine = io { drive.findByName(token, folderId, listOf(name)) }
            .filter { it.name == name && it.isOf(r) }
        val keep = mine.firstOrNull()
            ?: return io { drive.uploadSmall(token, folderId, name, JSON_MIME, bytes, r.id) }
        io { drive.updateSmall(token, keep.id, JSON_MIME, bytes) }
        mine.drop(1).forEach { extra -> io { drive.trash(token, extra.id) } }
        return keep.id
    }

    /** Drive is full: everything waiting is held up by it, not sent only to be refused. */
    private suspend fun holdForFullDrive() {
        store.all.value.filter { it.needsUpload && !skip(it.id) }.forEach { r ->
            store.update(r.id) { it.copy(upload = UploadState.FAILED, error = UploadError.DRIVE_FULL) }
        }
    }

    /** An upload went through, so Drive has room: the ones a full Drive held up wait again. */
    private suspend fun roomAgain() {
        heldByFullDrive(store).forEach { id ->
            store.update(id) { it.copy(upload = UploadState.WAITING, error = null) }
        }
    }

    private suspend fun backToWaiting(id: String) = withContext(NonCancellable) {
        store.update(id) { if (it.upload == UploadState.UPLOADING) it.copy(upload = UploadState.WAITING) else it }
    }

    /** The shared folder as found this run; asked of Drive once a run. */
    private var checked: SharedRoot.Root? = null

    /** Uploads finished this run. */
    private var finished = 0

    /**
     * The shared folder to upload into, found once a run the way the
     * computer finds it: the oldest marked folder (issue #123). The phone's
     * files in a newer marked folder are moved into it. When the saved
     * folder was trashed or deleted, uploads half done in it start over in
     * the shared one; finished uploads are left alone (the user removed them
     * on purpose).
     */
    private suspend fun usableFolder(token: String): String {
        checked?.let { return it.id }
        val found = io { root.resolve(token) }
        checked = found
        if (found.savedGone) {
            store.all.value.filter { it.upload != UploadState.UPLOADED }.forEach { r ->
                store.update(r.id) { it.copy(sessionUri = null, sidecarFileId = null, progress = 0f) }
            }
        }
        return found.id
    }

    /**
     * A JSON made earlier that is in neither the shared folder nor a newer
     * marked one was left in a folder that went to the trash or was deleted
     * (found by the meetings list before this run, so [usableFolder] did not
     * see the change). Reusing it would leave the recording without its JSON
     * where the computer looks, so the upload starts over in the shared
     * folder: the open session is given up and the JSON made again (or a
     * copy already there reused). A JSON in a newer marked folder that could
     * not be moved is kept; the next move takes it with its recording.
     */
    private suspend fun leftBehind(token: String, root: String, r: Recording) {
        val sidecarId = r.sidecarFileId ?: return
        val name = Sidecar.fileName(r.fileName)
        val folders = listOf(root) + checked?.others.orEmpty()
        val there = folders.any { f -> io { drive.findByName(token, f, listOf(name)) }.any { it.id == sidecarId } }
        if (there) return
        r.sessionUri?.let { s -> runCatching { io { drive.cancelSession(s) } } }
        store.update(r.id) { it.copy(sessionUri = null, sidecarFileId = null, progress = 0f) }
    }

    /** Network calls block; this lets a cancelled run stop at the next piece. */
    private suspend fun <T> io(block: () -> T): T = runInterruptible(Dispatchers.IO) { block() }

    private suspend fun done(id: String, fileId: String) {
        finished++
        store.update(id) {
            it.copy(
                upload = UploadState.UPLOADED, progress = 1f, error = null, driveFileId = fileId, sessionUri = null, account = account,
                uploadedAt = System.currentTimeMillis(), computerSawAt = null,
            )
        }
    }

    private suspend fun fail(id: String, error: UploadError) =
        store.update(id) { it.copy(upload = UploadState.FAILED, error = error) }

    private suspend fun failRetry(id: String, error: UploadError): Outcome {
        fail(id, error)
        return Outcome.RETRY
    }

    companion object {
        /** A multiple of 256 KiB, as Drive asks for every piece but the last. */
        const val CHUNK = 8 * 1024 * 1024
        private const val JSON_MIME = "application/json"
    }
}
