package io.github.lokimdj.seogi.upload

import io.github.lokimdj.seogi.data.ComputerMark
import io.github.lokimdj.seogi.data.ComputerSeen
import io.github.lokimdj.seogi.data.Recording
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.net.URLEncoder
import java.time.Instant

/**
 * A status Drive answered with that is not what the call expects. [reason]
 * is Drive's own word for it (`errors[].reason`), read from the whole
 * answer: the message keeps only its first 200 characters.
 */
class DriveHttpException(val code: Int, message: String, val reason: String? = null) : Exception("Drive $code: $message") {
    /** The account's Drive has no room left: nothing goes up until some is freed. */
    val driveFull: Boolean get() = code == 403 && reason == "storageQuotaExceeded"

    companion object {
        private val REASON = Regex(""""reason"\s*:\s*"([^"]+)"""")

        /** From Drive's answer [body] to a call that failed with [code]. */
        fun of(code: Int, body: String) =
            DriveHttpException(code, body.take(200), REASON.find(body)?.groupValues?.get(1))
    }
}

/** Where a resumable upload stands. */
sealed interface UploadStatus {
    /** Drive has bytes `0 until next`. */
    data class Incomplete(val next: Long) : UploadStatus
    data class Complete(val fileId: String) : UploadStatus
    /** The upload session is gone (about a week old); start a new one. */
    data object Expired : UploadStatus
}

/**
 * A file the app made in the recordings folder, as a lookup by name finds it.
 * [recordingId] is the recording it was uploaded for (`appProperties
 * seogi_rec`), null on files uploaded before that was written.
 */
data class DriveFile(
    val id: String,
    val name: String,
    val sha256: String? = null,
    val recordingId: String? = null,
    /** When Drive made it, in milliseconds since 1970. */
    val createdMs: Long? = null,
) {
    /**
     * Whether this file is [r]'s: it carries [r]'s id, or (made before files
     * carried one) it has [r]'s name and was made after [r] ended, so an
     * older recording that had the same name is not taken for it.
     */
    fun isOf(r: Recording): Boolean {
        if (recordingId != null) return recordingId == r.id
        val ended = r.startedAt + r.durationMs - CLOCK_SLACK_MS
        return createdMs != null && createdMs >= ended
    }

    companion object {
        /** The phone's clock may be a little ahead of Drive's. */
        const val CLOCK_SLACK_MS = 5_000L
    }
}

/** The Drive calls the uploader makes, with the `drive.file` scope only. */
interface Drive : RootDrive {
    /** The saved folder still exists, is a marked folder, and is not in the trash. */
    fun folderUsable(token: String, folderId: String): Boolean
    /** Uploads a small file; [recordingId] is written on it, so it can be found again. */
    fun uploadSmall(token: String, folderId: String, name: String, mime: String, bytes: ByteArray, recordingId: String? = null): String
    /** Replaces the content of a small file the app made. */
    fun updateSmall(token: String, fileId: String, mime: String, bytes: ByteArray)
    /** The app's files in [folderId] called one of [names], not in the trash, oldest first. */
    fun findByName(token: String, folderId: String, names: List<String>): List<DriveFile>
    /** Opens a resumable upload; returns the session address. */
    fun startSession(token: String, folderId: String, name: String, mime: String, size: Long, recordingId: String? = null): String
    fun status(token: String, session: String, size: Long): UploadStatus
    fun putChunk(token: String, session: String, bytes: ByteArray, from: Long, size: Long): UploadStatus
    fun email(token: String): String?
    /**
     * Moves a file the app made to the Drive trash (files.update trashed=true,
     * never a permanent delete). False when Drive does not know the file (404).
     */
    fun trash(token: String, fileId: String): Boolean
    /** Gives up a resumable upload that was not finished, so no half file stays behind. */
    fun cancelSession(session: String)
}

/** A folder in the `서기` folder, as a listing finds it. */
data class DriveFolder(
    val id: String,
    val name: String,
    /** `appProperties seogi_meeting`: the meeting it holds, null on any other folder. */
    val meetingId: String?,
)

/** A file in a meeting's folder, as a listing finds it. */
data class DriveItem(
    val id: String,
    val name: String,
    val parent: String,
    val size: Long?,
    val mime: String?,
    /** Drive's own version number; it goes up whenever the file changes. */
    val version: Long?,
    /** `appProperties seogi_rec`: the phone recording it was uploaded for. */
    val recordingId: String?,
)

/**
 * The Drive calls the phone makes to read the meetings in the shared folder
 * (issue #67), with the `drive.file` scope only: it sees what a Seogi app,
 * the phone's or the computer's, made.
 */
interface DriveReader : RootDrive {
    /**
     * When a computer's Seogi last looked at the shared folder [folderId]
     * (`appProperties seogi_computer_seen`, issue #232); null when none said.
     */
    fun computerSeen(token: String, folderId: String): Long? = null

    /**
     * [computerSeen] with since when that computer has been awake
     * (`seogi_computer_awake_since`), read in the same call.
     */
    fun computerMark(token: String, folderId: String): ComputerMark? =
        computerSeen(token, folderId)?.let { ComputerMark(it, null) }
    /** The saved folder still exists, is a marked folder, and is not in the trash. */
    fun folderUsable(token: String, folderId: String): Boolean
    /** The folders in [root] (not in the trash). */
    fun folders(token: String, root: String): List<DriveFolder>
    /** A small file's content, as text. */
    fun readText(token: String, fileId: String): String
    /**
     * Downloads a file into [to], going on from what [to] already holds;
     * [onProgress] gets the bytes so far and the whole size (0 when unknown).
     */
    fun download(token: String, fileId: String, to: java.io.File, onProgress: (Long, Long) -> Unit)
    /** Stops the [download] running on [thread] at once, even in a stalled read (#195); it then throws. */
    fun stopDownload(thread: Thread) {}
    /** Makes a small JSON file in [folderId]; returns its id. */
    fun writeJson(token: String, folderId: String, name: String, text: String): String
    /** Replaces a small JSON file's content. */
    fun rewriteJson(token: String, fileId: String, text: String)
    /** Moves a file or folder to Drive's trash (never a permanent delete); false when Drive does not know it. */
    fun trash(token: String, fileId: String): Boolean
}

/** [Drive] over the Drive REST API v3. */
class DriveApi(private val http: Http = OkHttpHttp) : Drive, DriveReader {
    private val json = Json { ignoreUnknownKeys = true }

    /**
     * Finds the recordings folder by its marker, not by its name, so the
     * phone, the Mac and Windows signed in to one account share one folder:
     * `appProperties seogi=recordings-root`, a folder, not trashed; the oldest
     * when there are several. A folder that only has the same name is never
     * used. Makes one, with the marker, only when there is none.
     */
    override fun ensureFolder(token: String): String {
        markedFolders(token).firstOrNull()?.let { return it }
        val body = buildJsonObject {
            put("name", FOLDER_NAME)
            put("mimeType", FOLDER_MIME)
            put("appProperties", buildJsonObject { put(MARK_KEY, MARK_VALUE) })
        }.toString().toByteArray()
        val made = call("POST", "$API/files?fields=id", token, mapOf("Content-Type" to JSON_UTF8), body)
        return idOf(made.body)
    }

    override fun markedFolders(token: String): List<String> {
        val q = "appProperties has { key='$MARK_KEY' and value='$MARK_VALUE' } and " +
            "mimeType = '$FOLDER_MIME' and trashed = false"
        val found = call("GET", "$API/files?spaces=drive&orderBy=createdTime&fields=files(id,createdTime)&q=${enc(q)}", token)
        val files = json.parseToJsonElement(found.body).jsonObject["files"]?.jsonArray ?: return emptyList()
        return files.map { it.jsonObject["id"]!!.jsonPrimitive.content }
    }

    override fun move(token: String, fileId: String, from: String, to: String) {
        call(
            "PATCH", "$API/files/${enc(fileId)}?addParents=${enc(to)}&removeParents=${enc(from)}&fields=id", token,
            mapOf("Content-Type" to JSON_UTF8), "{}".toByteArray(),
        )
    }

    override fun computerSeen(token: String, folderId: String): Long? = computerMark(token, folderId)?.seenMs

    override fun computerMark(token: String, folderId: String): ComputerMark? {
        val r = call("GET", "$API/files/${enc(folderId)}?fields=appProperties", token)
        val props = json.parseToJsonElement(r.body).jsonObject["appProperties"] as? JsonObject
        val seen = ComputerSeen.parse(props) ?: return null
        return ComputerMark(seen, ComputerSeen.parse(props, ComputerSeen.AWAKE_KEY))
    }

    override fun folderUsable(token: String, folderId: String): Boolean {
        val r = http.send("GET", "$API/files/${enc(folderId)}?fields=id,trashed,mimeType,appProperties", auth(token), null)
        if (r.code == 404) return false
        if (r.code !in 200..299) throw DriveHttpException.of(r.code, r.body)
        val o = json.parseToJsonElement(r.body).jsonObject
        val trashed = o["trashed"]?.jsonPrimitive?.content == "true"
        val isFolder = o["mimeType"]?.jsonPrimitive?.content == FOLDER_MIME
        val marked = (o["appProperties"] as? JsonObject)?.get(MARK_KEY)?.jsonPrimitive?.content == MARK_VALUE
        return isFolder && !trashed && marked
    }

    override fun uploadSmall(token: String, folderId: String, name: String, mime: String, bytes: ByteArray, recordingId: String?): String {
        val boundary = "seogi-" + System.nanoTime()
        val meta = metadata(name, folderId, recordingId)
        val head = "--$boundary\r\nContent-Type: $JSON_UTF8\r\n\r\n$meta\r\n--$boundary\r\nContent-Type: $mime\r\n\r\n"
        val body = head.toByteArray() + bytes + "\r\n--$boundary--\r\n".toByteArray()
        val r = call(
            "POST", "$UPLOAD/files?uploadType=multipart&fields=id", token,
            mapOf("Content-Type" to "multipart/related; boundary=$boundary"), body,
        )
        return idOf(r.body)
    }

    override fun updateSmall(token: String, fileId: String, mime: String, bytes: ByteArray) {
        call("PATCH", "$UPLOAD/files/${enc(fileId)}?uploadType=media&fields=id", token, mapOf("Content-Type" to mime), bytes)
    }

    override fun findByName(token: String, folderId: String, names: List<String>): List<DriveFile> {
        if (names.isEmpty()) return emptyList()
        val q = "'${quote(folderId)}' in parents and trashed = false and (" +
            names.joinToString(" or ") { "name = '${quote(it)}'" } + ")"
        val r = call(
            "GET",
            "$API/files?spaces=drive&orderBy=createdTime&pageSize=100&fields=files(id,name,sha256Checksum,appProperties,createdTime)&q=${enc(q)}",
            token,
        )
        val files = json.parseToJsonElement(r.body).jsonObject["files"]?.jsonArray ?: return emptyList()
        return files.map { f ->
            val o = f.jsonObject
            DriveFile(
                id = o["id"]!!.jsonPrimitive.content,
                name = o["name"]?.jsonPrimitive?.content.orEmpty(),
                sha256 = o["sha256Checksum"]?.jsonPrimitive?.content,
                recordingId = (o["appProperties"] as? JsonObject)?.get(REC_KEY)?.jsonPrimitive?.content,
                createdMs = o["createdTime"]?.jsonPrimitive?.content?.let { runCatching { Instant.parse(it).toEpochMilli() }.getOrNull() },
            )
        }
    }

    override fun startSession(token: String, folderId: String, name: String, mime: String, size: Long, recordingId: String?): String {
        val r = call(
            "POST", "$UPLOAD/files?uploadType=resumable&fields=id", token,
            mapOf(
                "Content-Type" to JSON_UTF8,
                "X-Upload-Content-Type" to mime,
                "X-Upload-Content-Length" to size.toString(),
            ),
            metadata(name, folderId, recordingId).toByteArray(),
        )
        return r.headers["location"] ?: throw DriveHttpException(r.code, "no upload address")
    }

    override fun status(token: String, session: String, size: Long): UploadStatus =
        answer(http.send("PUT", session, auth(token) + ("Content-Range" to "bytes */$size"), ByteArray(0)))

    override fun putChunk(token: String, session: String, bytes: ByteArray, from: Long, size: Long): UploadStatus {
        val last = from + bytes.size - 1
        return answer(http.send("PUT", session, auth(token) + ("Content-Range" to "bytes $from-$last/$size"), bytes))
    }

    override fun trash(token: String, fileId: String): Boolean {
        val r = http.send(
            "PATCH", "$API/files/${enc(fileId)}?fields=id,trashed",
            auth(token) + ("Content-Type" to JSON_UTF8),
            """{"trashed":true}""".toByteArray(),
        )
        if (r.code == 404) return false
        if (r.code !in 200..299) throw DriveHttpException.of(r.code, r.body)
        return true
    }

    override fun cancelSession(session: String) {
        // Drive answers 499 to a cancelled session; any answer is fine here.
        http.send("DELETE", session, emptyMap(), null)
    }

    override fun folders(token: String, root: String): List<DriveFolder> {
        val q = "'${quote(root)}' in parents and mimeType = '$FOLDER_MIME' and trashed = false"
        return pages(token, q, "id,name,appProperties").map { o ->
            DriveFolder(
                id = o["id"]!!.jsonPrimitive.content,
                name = o["name"]?.jsonPrimitive?.content.orEmpty(),
                meetingId = (o["appProperties"] as? JsonObject)?.get(MEETING_KEY)?.jsonPrimitive?.content,
            )
        }
    }

    override fun filesIn(token: String, parents: List<String>): List<DriveItem> =
        parents.distinct().chunked(PARENTS_PER_QUERY).flatMap { some ->
            val q = "(" + some.joinToString(" or ") { "'${quote(it)}' in parents" } + ") and " +
                "mimeType != '$FOLDER_MIME' and trashed = false"
            pages(token, q, "id,name,parents,size,mimeType,version,appProperties").mapNotNull { o ->
                val parent = o["parents"]?.jsonArray?.map { it.jsonPrimitive.content }?.firstOrNull { it in some }
                    ?: return@mapNotNull null
                DriveItem(
                    id = o["id"]!!.jsonPrimitive.content,
                    name = o["name"]?.jsonPrimitive?.content.orEmpty(),
                    parent = parent,
                    size = o["size"]?.jsonPrimitive?.content?.toLongOrNull(),
                    mime = o["mimeType"]?.jsonPrimitive?.content,
                    version = o["version"]?.jsonPrimitive?.content?.toLongOrNull(),
                    recordingId = (o["appProperties"] as? JsonObject)?.get(REC_KEY)?.jsonPrimitive?.content,
                )
            }
        }

    override fun readText(token: String, fileId: String): String =
        call("GET", "$API/files/${enc(fileId)}?alt=media", token).body

    override fun stopDownload(thread: Thread) = http.cancelDownload(thread)

    override fun download(token: String, fileId: String, to: java.io.File, onProgress: (Long, Long) -> Unit) {
        val code = http.download("$API/files/${enc(fileId)}?alt=media", auth(token), to, onProgress)
        if (code !in 200..299) throw DriveHttpException(code, "download")
    }

    override fun writeJson(token: String, folderId: String, name: String, text: String): String =
        uploadSmall(token, folderId, name, JSON_UTF8, text.toByteArray())

    override fun rewriteJson(token: String, fileId: String, text: String) =
        updateSmall(token, fileId, JSON_UTF8, text.toByteArray())

    /** Every file a search finds, page after page. */
    private fun pages(token: String, q: String, fields: String): List<JsonObject> {
        val out = mutableListOf<JsonObject>()
        var page: String? = null
        do {
            val url = "$API/files?spaces=drive&pageSize=1000&fields=nextPageToken,files($fields)&q=${enc(q)}" +
                (page?.let { "&pageToken=${enc(it)}" } ?: "")
            val o = json.parseToJsonElement(call("GET", url, token).body).jsonObject
            o["files"]?.jsonArray?.forEach { out += it.jsonObject }
            page = o["nextPageToken"]?.jsonPrimitive?.content
        } while (page != null)
        return out
    }

    override fun email(token: String): String? {
        val r = call("GET", "$API/about?fields=user(emailAddress)", token)
        return (json.parseToJsonElement(r.body).jsonObject["user"] as? JsonObject)
            ?.get("emailAddress")?.jsonPrimitive?.content
    }

    private fun answer(r: HttpResponse): UploadStatus = when (r.code) {
        200, 201 -> UploadStatus.Complete(idOf(r.body))
        308 -> UploadStatus.Incomplete(nextFromRange(r.headers["range"]))
        404, 410 -> UploadStatus.Expired
        else -> throw DriveHttpException.of(r.code, r.body)
    }

    private fun call(method: String, url: String, token: String, extra: Map<String, String> = emptyMap(), body: ByteArray? = null): HttpResponse {
        val r = http.send(method, url, auth(token) + extra, body)
        if (r.code !in 200..299) throw DriveHttpException.of(r.code, r.body)
        return r
    }

    private fun auth(token: String) = mapOf("Authorization" to "Bearer $token")

    private fun metadata(name: String, folderId: String, recordingId: String?) = buildJsonObject {
        put("name", name)
        put("parents", JsonArray(listOf(JsonPrimitive(folderId))))
        if (recordingId != null) put("appProperties", buildJsonObject { put(REC_KEY, recordingId) })
    }.toString()

    private fun idOf(body: String) = json.parseToJsonElement(body).jsonObject["id"]!!.jsonPrimitive.content

    companion object {
        /** The shared folder's name (it was `서기 폰 녹음` while only the phone wrote to it). */
        const val FOLDER_NAME = "서기"
        const val FOLDER_MIME = "application/vnd.google-apps.folder"
        /** The marker every Seogi app looks for (Android, and the Mac and Windows app). */
        const val MARK_KEY = "seogi"
        const val MARK_VALUE = "recordings-root"
        /** On each uploaded file: the recording it belongs to. */
        const val REC_KEY = "seogi_rec"
        /** On each meeting's folder, made by the computer: the meeting's id. */
        const val MEETING_KEY = "seogi_meeting"
        /** Drive searches stay short: this many folders in one. */
        private const val PARENTS_PER_QUERY = 40
        const val SCOPE = "https://www.googleapis.com/auth/drive.file"
        private const val API = "https://www.googleapis.com/drive/v3"
        private const val UPLOAD = "https://www.googleapis.com/upload/drive/v3"
        private const val JSON_UTF8 = "application/json; charset=UTF-8"

        private fun enc(s: String) = URLEncoder.encode(s, "UTF-8").replace("+", "%20")

        /** A value inside single quotes in a Drive search. */
        internal fun quote(s: String) = s.replace("\\", "\\\\").replace("'", "\\'")

        /** `bytes=0-1023` → 1024; no header → 0. */
        fun nextFromRange(range: String?): Long =
            range?.substringAfterLast('-')?.trim()?.toLongOrNull()?.plus(1) ?: 0L
    }
}
