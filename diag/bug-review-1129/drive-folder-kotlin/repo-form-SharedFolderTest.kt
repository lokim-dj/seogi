// Would go in android/app/src/test/java/io/github/lokimdj/seogi/SharedFolderTest.kt
package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.data.MeetingLibrary
import io.github.lokimdj.seogi.upload.DriveFolder
import io.github.lokimdj.seogi.upload.DriveItem
import io.github.lokimdj.seogi.upload.DriveReader
import io.github.lokimdj.seogi.upload.TokenResult
import io.github.lokimdj.seogi.upload.Uploader
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * docs/drive-folder.md: the shared folder is "the oldest one when there are
 * several", and the computer (google.rs find_or_make_folder) asks for it
 * every time. The phone must not keep a newer marked folder it cached.
 */
class SharedFolderTest {
    @get:Rule val tmp = TemporaryFolder()

    /** Two marked folders: OLD (restored from the trash) and NEW (made while OLD was in it). */
    private class TwoRoots : DriveReader {
        override fun ensureFolder(token: String) = "OLD" // the oldest marked folder, as Drive orders it
        override fun folderUsable(token: String, folderId: String) = folderId == "OLD" || folderId == "NEW"
        override fun folders(token: String, root: String) = emptyList<DriveFolder>()
        override fun filesIn(token: String, parents: List<String>) = emptyList<DriveItem>()
        override fun readText(token: String, fileId: String) = error("not read")
        override fun download(token: String, fileId: String, to: java.io.File, onProgress: (Long, Long) -> Unit) = error("no")
        override fun writeJson(token: String, folderId: String, name: String, text: String) = error("no")
        override fun rewriteJson(token: String, fileId: String, text: String) = error("no")
        override fun trash(token: String, fileId: String) = false
    }

    @Test fun thePhoneFollowsTheOldestMarkedFolderLikeTheComputer() = runBlocking {
        val cache = object : Uploader.FolderCache { override var folderId: String? = "NEW" }
        val library = MeetingLibrary(tmp.root, TwoRoots(), { TokenResult.Ok("t") }, cache)
        library.refresh()
        assertEquals("OLD", cache.folderId)
    }
}
