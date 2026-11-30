package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.data.ComputerMark
import io.github.lokimdj.seogi.upload.DriveApi
import io.github.lokimdj.seogi.upload.DriveFile
import io.github.lokimdj.seogi.upload.DriveHttpException
import io.github.lokimdj.seogi.upload.Http
import io.github.lokimdj.seogi.upload.HttpResponse
import io.github.lokimdj.seogi.upload.UploadStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class DriveApiTest {
    private class Fake(vararg answers: HttpResponse) : Http {
        val queue = answers.toMutableList()
        val sent = mutableListOf<Triple<String, String, Map<String, String>>>()
        override fun send(method: String, url: String, headers: Map<String, String>, body: ByteArray?): HttpResponse {
            sent += Triple(method, url, headers)
            return queue.removeAt(0)
        }
    }

    private fun decoded(url: String) = java.net.URLDecoder.decode(url, "UTF-8")

    /** Another device of the same account already made it: find it by the marker, oldest first. */
    @Test fun findsTheMarkedFolderNotByName() {
        val http = Fake(HttpResponse(200, emptyMap(), """{"files":[{"id":"OLDEST"},{"id":"NEWER"}]}"""))
        assertEquals("OLDEST", DriveApi(http).ensureFolder("t"))
        val url = decoded(http.sent[0].second)
        assertTrue(url, url.contains("appProperties has { key='seogi' and value='recordings-root' }"))
        assertTrue(url.contains("trashed = false"))
        assertTrue(url.contains("mimeType = 'application/vnd.google-apps.folder'"))
        assertTrue(url.contains("orderBy=createdTime"))
        assertTrue(!url.contains("name ="))
        assertEquals("Bearer t", http.sent[0].third["Authorization"])
    }

    /** Issue #123: every marked folder, oldest first, so the phone sees the newer ones too. */
    @Test fun listsEveryMarkedFolderOldestFirst() {
        val http = Fake(HttpResponse(200, emptyMap(), """{"files":[{"id":"OLDEST"},{"id":"NEWER"}]}"""))
        assertEquals(listOf("OLDEST", "NEWER"), DriveApi(http).markedFolders("t"))
        assertTrue(decoded(http.sent[0].second).contains("orderBy=createdTime"))
    }

    /** #232: when the computer last looked is read off the shared folder itself, nothing else. */
    @Test fun readsWhenTheComputerLastLookedOffTheFolder() {
        val http = Fake(
            HttpResponse(200, emptyMap(), """{"appProperties":{"seogi":"recordings-root","seogi_computer_seen":"1795741200000"}}"""),
            HttpResponse(200, emptyMap(), """{}"""),
        )
        assertEquals(1795741200000L, DriveApi(http).computerSeen("t", "ROOT"))
        assertEquals(null, DriveApi(http).computerSeen("t", "ROOT"))
        assertEquals("GET", http.sent[0].first)
        assertTrue(http.sent[0].second, http.sent[0].second.contains("/files/ROOT?fields=appProperties"))
    }

    /** #232: since when the computer was awake comes in the same call; a computer from before says only when it looked. */
    @Test fun readsSinceWhenTheComputerWasAwake() {
        val http = Fake(
            HttpResponse(200, emptyMap(), """{"appProperties":{"seogi_computer_seen":"1795741200000","seogi_computer_awake_since":"1795740000000"}}"""),
            HttpResponse(200, emptyMap(), """{"appProperties":{"seogi_computer_seen":"1795741200000"}}"""),
        )
        assertEquals(ComputerMark(1795741200000L, 1795740000000L), DriveApi(http).computerMark("t", "ROOT"))
        assertEquals(ComputerMark(1795741200000L, null), DriveApi(http).computerMark("t", "ROOT"))
        assertEquals(2, http.sent.size)
    }

    /** A move changes the file's folder in one call: the same file, no copy, nothing trashed. */
    @Test fun aMoveChangesTheFolderOfTheSameFile() {
        val http = Fake(HttpResponse(200, emptyMap(), """{"id":"A1"}"""))
        DriveApi(http).move("t", "A1", "NEW", "OLD")
        val (method, url, _) = http.sent.single()
        assertEquals("PATCH", method)
        assertTrue(url, url.contains("/files/A1?"))
        assertTrue(url, url.contains("addParents=OLD") && url.contains("removeParents=NEW"))
        assertTrue(url, !url.contains("copy") && !url.contains("upload"))
    }

    private class Recording(vararg answers: HttpResponse) : Http {
        val queue = answers.toMutableList()
        var lastBody: String? = null
        override fun send(method: String, url: String, headers: Map<String, String>, body: ByteArray?): HttpResponse {
            if (method == "POST") lastBody = body?.decodeToString()
            return queue.removeAt(0)
        }
    }

    @Test fun makesTheFolderWithTheMarkerWhenThereIsNone() {
        val http = Recording(HttpResponse(200, emptyMap(), """{"files":[]}"""), HttpResponse(200, emptyMap(), """{"id":"F2"}"""))
        assertEquals("F2", DriveApi(http).ensureFolder("t"))
        val body = http.lastBody!!
        assertTrue(body, body.contains("\"appProperties\":{\"seogi\":\"recordings-root\"}"))
        assertTrue(body.contains("\"name\":\"서기\""))
    }

    @Test fun sessionAddressComesFromLocation() {
        val http = Fake(HttpResponse(200, mapOf("location" to "https://up/s1"), ""))
        assertEquals("https://up/s1", DriveApi(http).startSession("t", "F", "a.m4a", "audio/mp4", 100))
        assertEquals("100", http.sent[0].third["X-Upload-Content-Length"])
    }

    /** Review focus 3: the status query says where to continue. */
    @Test fun statusReadsTheRange() {
        val http = Fake(
            HttpResponse(308, mapOf("range" to "bytes=0-8388607"), ""),
            HttpResponse(308, emptyMap(), ""),
            HttpResponse(201, emptyMap(), """{"id":"A"}"""),
            HttpResponse(404, emptyMap(), ""),
        )
        val d = DriveApi(http)
        assertEquals(UploadStatus.Incomplete(8_388_608), d.status("t", "s", 20_000_000))
        assertEquals("bytes */20000000", http.sent[0].third["Content-Range"])
        assertEquals(UploadStatus.Incomplete(0), d.status("t", "s", 20_000_000))
        assertEquals(UploadStatus.Complete("A"), d.status("t", "s", 20_000_000))
        assertEquals(UploadStatus.Expired, d.status("t", "s", 20_000_000))
    }

    @Test fun chunkSaysWhichBytes() {
        val http = Fake(HttpResponse(308, mapOf("range" to "bytes=0-1023"), ""))
        assertEquals(UploadStatus.Incomplete(1024), DriveApi(http).putChunk("t", "s", ByteArray(1024), 0, 4096))
        assertEquals("bytes 0-1023/4096", http.sent[0].third["Content-Range"])
    }

    @Test fun folderIsUsableOnlyWhenThereAndNotTrashed() {
        val folder = "application/vnd.google-apps.folder"
        val http = Fake(
            HttpResponse(200, emptyMap(), """{"id":"F","trashed":false,"mimeType":"$folder","appProperties":{"seogi":"recordings-root"}}"""),
            HttpResponse(200, emptyMap(), """{"id":"F","trashed":true,"mimeType":"$folder","appProperties":{"seogi":"recordings-root"}}"""),
            HttpResponse(404, emptyMap(), "not found"),
            HttpResponse(200, emptyMap(), """{"id":"F","trashed":false,"mimeType":"$folder"}"""),
        )
        val d = DriveApi(http)
        assertTrue(d.folderUsable("t", "F"))
        assertEquals(false, d.folderUsable("t", "F")) // trashed
        assertEquals(false, d.folderUsable("t", "F")) // gone
        assertEquals(false, d.folderUsable("t", "F")) // same name, no marker
        assertTrue(http.sent[0].second.contains("trashed"))
    }

    /** Review 2: the trash is files.update trashed=true sent as a real PATCH, never a delete of the file. */
    @Test fun trashIsAPatchNotADelete() {
        val http = Fake(HttpResponse(200, emptyMap(), """{"id":"A"}"""), HttpResponse(404, emptyMap(), ""))
        val d = DriveApi(http)
        assertTrue(d.trash("t", "A"))
        assertEquals(false, d.trash("t", "GONE"))
        assertEquals("PATCH", http.sent[0].first)
        assertTrue(http.sent[0].third["X-HTTP-Method-Override"] == null)
        assertTrue(http.sent.none { it.first == "DELETE" })
    }

    @Test fun givingUpASessionIsADeleteOfTheSessionOnly() {
        val http = Fake(HttpResponse(499, emptyMap(), ""))
        DriveApi(http).cancelSession("https://up/s1")
        assertEquals("DELETE", http.sent[0].first)
        assertEquals("https://up/s1", http.sent[0].second)
    }

    /** Looks only in the folder, by exact names, with quotes kept inside the search. */
    @Test fun findsFilesByNameInTheFolder() {
        val http = Fake(
            HttpResponse(
                200, emptyMap(),
                """{"files":[{"id":"J1","name":"it's.json","appProperties":{"seogi_rec":"r1"},"createdTime":"2026-11-26T09:42:55.000Z"},{"id":"A1","name":"a.m4a","sha256Checksum":"ab"}]}""",
            ),
        )
        val found = DriveApi(http).findByName("t", "F", listOf("it's.json", "a.m4a"))
        assertEquals(
            listOf(DriveFile("J1", "it's.json", null, "r1", 1_795_686_175_000), DriveFile("A1", "a.m4a", "ab", null)),
            found,
        )
        val url = decoded(http.sent[0].second)
        assertTrue(url, url.contains("'F' in parents and trashed = false and (name = 'it\\'s.json' or name = 'a.m4a')"))
        assertTrue(url.contains("orderBy=createdTime"))
    }

    @Test fun updatingASmallFileReplacesItsContentOnly() {
        val http = Fake(HttpResponse(200, emptyMap(), """{"id":"J1"}"""))
        DriveApi(http).updateSmall("t", "J1", "application/json", "{}".toByteArray())
        assertEquals("PATCH", http.sent[0].first)
        assertTrue(http.sent[0].second, http.sent[0].second.startsWith("https://www.googleapis.com/upload/drive/v3/files/J1?uploadType=media"))
    }

    @Test fun uploadsCarryTheirRecording() {
        val mark = "\"appProperties\":{\"seogi_rec\":\"rec-1\"}"
        val http = Recording(HttpResponse(200, mapOf("location" to "https://up/s1"), ""), HttpResponse(200, emptyMap(), """{"id":"J1"}"""))
        DriveApi(http).startSession("t", "F", "a.m4a", "audio/mp4", 100, "rec-1")
        assertTrue(http.lastBody!!, http.lastBody!!.contains(mark))
        DriveApi(http).uploadSmall("t", "F", "a.json", "application/json", "{}".toByteArray(), "rec-1")
        assertTrue(http.lastBody!!, http.lastBody!!.contains(mark))
    }

    /** The phone reads the meetings' folders page after page, by their marker. */
    @Test fun listsMeetingFoldersAcrossPages() {
        val http = Fake(
            HttpResponse(200, emptyMap(), """{"nextPageToken":"P2","files":[{"id":"F1","name":"a","appProperties":{"seogi_meeting":"m1"}}]}"""),
            HttpResponse(200, emptyMap(), """{"files":[{"id":"F2","name":"b"}]}"""),
        )
        val got = DriveApi(http).folders("t", "ROOT")
        assertEquals(listOf("m1", null), got.map { it.meetingId })
        val first = decoded(http.sent[0].second)
        assertTrue(first, first.contains("'ROOT' in parents"))
        assertTrue(first.contains("trashed = false"))
        assertTrue(decoded(http.sent[1].second).contains("pageToken=P2"))
    }

    @Test fun filesInSeveralFoldersComeWithTheirFolder() {
        val http = Fake(
            HttpResponse(
                200, emptyMap(),
                """{"files":[{"id":"J","name":"회의.json","parents":["F2"],"version":"7","size":"300"},
                   {"id":"A","name":"a.m4a","parents":["F1"],"appProperties":{"seogi_rec":"r1"}}]}""",
            ),
        )
        val got = DriveApi(http).filesIn("t", listOf("F1", "F2"))
        assertEquals("F2", got[0].parent)
        assertEquals(7L, got[0].version)
        assertEquals(300L, got[0].size)
        assertEquals("r1", got[1].recordingId)
        val q = decoded(http.sent[0].second)
        assertTrue(q, q.contains("('F1' in parents or 'F2' in parents)"))
    }

    @Test fun readsASmallFile() {
        val http = Fake(HttpResponse(200, emptyMap(), """{"id":"m1"}"""))
        assertEquals("""{"id":"m1"}""", DriveApi(http).readText("t", "J"))
        assertTrue(http.sent[0].second.endsWith("/files/J?alt=media"))
    }

    /**
     * Drive's answer when the account has no room left. Its reason comes
     * after the first 200 characters, which is all the message keeps.
     */
    private fun refusal(reason: String) = """{
 "error": {
  "code": 403,
  "message": "The user's Drive storage quota has been exceeded.",
  "errors": [
   {
    "message": "The user's Drive storage quota has been exceeded.",
    "domain": "usageLimits",
    "reason": "$reason"
   }
  ]
 }
}"""

    @Test fun aFullDriveIsToldApartFromOtherRefusals() {
        assertTrue(refusal("storageQuotaExceeded").indexOf("storageQuotaExceeded") > 200)
        val full = assertThrows(DriveHttpException::class.java) {
            DriveApi(Fake(HttpResponse(403, emptyMap(), refusal("storageQuotaExceeded")))).putChunk("t", "s", ByteArray(1024), 0, 4096)
        }
        assertTrue(full.driveFull)
        val small = assertThrows(DriveHttpException::class.java) {
            DriveApi(Fake(HttpResponse(403, emptyMap(), refusal("storageQuotaExceeded")))).uploadSmall("t", "F", "a.json", "application/json", ByteArray(1), "a")
        }
        assertTrue(small.driveFull)
        val busy = assertThrows(DriveHttpException::class.java) {
            DriveApi(Fake(HttpResponse(403, emptyMap(), refusal("userRateLimitExceeded")))).putChunk("t", "s", ByteArray(1024), 0, 4096)
        }
        assertFalse(busy.driveFull)
    }
}
