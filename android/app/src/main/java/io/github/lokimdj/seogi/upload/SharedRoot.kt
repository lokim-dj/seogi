package io.github.lokimdj.seogi.upload

import java.io.IOException

/**
 * The Drive calls that find the shared `서기` folder and gather the phone's
 * files into it (issue #123). Both [Drive] and [DriveReader] have them.
 */
interface RootDrive {
    /** The marked `서기` folder; made when there is none. */
    fun ensureFolder(token: String): String
    /** Every marked folder (`seogi=recordings-root`), not in the trash, oldest first. */
    fun markedFolders(token: String): List<String>
    /** The files in any of [parents] (not in the trash, not folders). */
    fun filesIn(token: String, parents: List<String>): List<DriveItem>
    /**
     * Moves a file from folder [from] to folder [to] in one change: the same
     * Drive file with the same id, never a copy; nothing is deleted.
     */
    fun move(token: String, fileId: String, from: String, to: String)
}

/**
 * Which marked folder is the shared one, decided the way the computer does
 * (docs/drive-folder.md): the oldest marked folder not in the trash, asked
 * of Drive every time [resolve] runs. The saved folder is used only when
 * Drive cannot answer (offline).
 *
 * When there is more than one marked folder, the phone's recordings and
 * their JSON lying loose in the newer ones are moved into the oldest. The
 * newer folders themselves are left where they are.
 */
class SharedRoot(
    private val drive: RootDrive,
    private val folder: Uploader.FolderCache,
    /** Drive files this phone knows as its own, for files uploaded before they carried `seogi_rec`. */
    private val known: () -> Set<String> = { emptySet() },
) {
    /**
     * The folder found. [savedGone]: the saved folder is no longer a marked
     * folder (trashed or deleted), so uploads half done in it start over.
     * [others]: the newer marked folders, still there after the move.
     */
    data class Root(val id: String, val savedGone: Boolean = false, val others: List<String> = emptyList())

    /**
     * The shared folder now. Throws what Drive threw when it cannot answer and
     * nothing is saved, or when the user must sign in again. Blocks; one at a
     * time across the app, so the uploader and the meetings list never move
     * the same file at once.
     */
    fun resolve(token: String): Root = synchronized(LOCK) {
        val saved = folder.folderId
        val roots = try {
            drive.markedFolders(token)
        } catch (e: IOException) {
            return Root(saved ?: throw e)
        } catch (e: DriveHttpException) {
            if (!cannotAnswer(e)) throw e
            return Root(saved ?: throw e)
        }
        val oldest = roots.firstOrNull() ?: drive.ensureFolder(token)
        val others = roots.drop(1)
        folder.folderId = oldest
        if (others.isNotEmpty()) gather(token, oldest, others)
        Root(oldest, savedGone = saved != null && saved != oldest && saved !in roots, others = others)
    }

    /**
     * Moves the phone's files lying loose in [others] into [oldest]: every
     * file carrying `seogi_rec` (a phone recording or its JSON) and every
     * file this phone knows by id. A file the oldest folder already has
     * (same name, same recording) stays where it is, so nothing is doubled;
     * a file Drive refuses to move stays too and is tried again next time.
     * Meeting folders and anything else are left alone.
     */
    private fun gather(token: String, oldest: String, others: List<String>) {
        val mine = known()
        val loose = drive.filesIn(token, others).filter { it.parent != oldest && (it.recordingId != null || it.id in mine) }
        if (loose.isEmpty()) return
        val there = drive.filesIn(token, listOf(oldest)).filter { it.parent == oldest }.toMutableList()
        for (f in loose) {
            val clash = there.any { it.name == f.name && (it.recordingId == null || f.recordingId == null || it.recordingId == f.recordingId) }
            if (clash) continue
            try {
                drive.move(token, f.id, f.parent, oldest)
                there += f // the same recording in two newer folders goes over once
            } catch (e: DriveHttpException) {
                // A file gone meanwhile, or one Drive will not move: it stays
                // where it is, nothing lost. Signed out or offline stops here.
                if (needsLogin(e) || cannotAnswer(e)) throw e
            }
        }
    }

    private fun needsLogin(e: DriveHttpException) =
        e.code == 401 || (e.code == 403 && e.message.orEmpty().contains("insufficient", true))

    private fun cannotAnswer(e: DriveHttpException) = e.code == 429 || e.code >= 500

    private companion object {
        val LOCK = Any()
    }
}
