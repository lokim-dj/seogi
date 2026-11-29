// Copied verbatim (trimmed to what is exercised) from
// android/app/src/main/java/io/github/lokimdj/seogi/upload/{DriveApi.kt,Http.kt}
// and data/MeetingLibrary.kt (rootFolder), upload/Uploader.kt (usableFolder).
import kotlinx.serialization.json.*
import java.net.URLEncoder

class DriveHttpException(val code: Int, message: String) : Exception("Drive $code: $message")
data class HttpResponse(val code: Int, val headers: Map<String, String>, val body: String)
fun interface Http { fun send(method: String, url: String, headers: Map<String, String>, body: ByteArray?): HttpResponse }

interface FolderCache { var folderId: String? }

class DriveApi(private val http: Http) {
    private val json = Json { ignoreUnknownKeys = true }

    // DriveApi.kt:145-158 (verbatim)
    fun ensureFolder(token: String): String {
        val q = "appProperties has { key='$MARK_KEY' and value='$MARK_VALUE' } and " +
            "mimeType = '$FOLDER_MIME' and trashed = false"
        val found = call("GET", "$API/files?spaces=drive&orderBy=createdTime&fields=files(id,createdTime)&q=${enc(q)}", token)
        val files = json.parseToJsonElement(found.body).jsonObject["files"]?.jsonArray ?: JsonArray(emptyList())
        files.firstOrNull()?.let { return it.jsonObject["id"]!!.jsonPrimitive.content }
        val body = buildJsonObject {
            put("name", FOLDER_NAME)
            put("mimeType", FOLDER_MIME)
            put("appProperties", buildJsonObject { put(MARK_KEY, MARK_VALUE) })
        }.toString().toByteArray()
        val made = call("POST", "$API/files?fields=id", token, mapOf("Content-Type" to JSON_UTF8), body)
        return idOf(made.body)
    }

    // DriveApi.kt:160-169 (verbatim)
    fun folderUsable(token: String, folderId: String): Boolean {
        val r = http.send("GET", "$API/files/${enc(folderId)}?fields=id,trashed,mimeType,appProperties", auth(token), null)
        if (r.code == 404) return false
        if (r.code !in 200..299) throw DriveHttpException(r.code, r.body.take(200))
        val o = json.parseToJsonElement(r.body).jsonObject
        val trashed = o["trashed"]?.jsonPrimitive?.content == "true"
        val isFolder = o["mimeType"]?.jsonPrimitive?.content == FOLDER_MIME
        val marked = (o["appProperties"] as? JsonObject)?.get(MARK_KEY)?.jsonPrimitive?.content == MARK_VALUE
        return isFolder && !trashed && marked
    }

    private fun call(method: String, url: String, token: String, extra: Map<String, String> = emptyMap(), body: ByteArray? = null): HttpResponse {
        val r = http.send(method, url, auth(token) + extra, body)
        if (r.code !in 200..299) throw DriveHttpException(r.code, r.body.take(200))
        return r
    }
    private fun auth(token: String) = mapOf("Authorization" to "Bearer $token")
    private fun idOf(body: String) = json.parseToJsonElement(body).jsonObject["id"]!!.jsonPrimitive.content

    companion object {
        const val FOLDER_NAME = "서기"
        const val FOLDER_MIME = "application/vnd.google-apps.folder"
        const val MARK_KEY = "seogi"
        const val MARK_VALUE = "recordings-root"
        private const val API = "https://www.googleapis.com/drive/v3"
        private const val JSON_UTF8 = "application/json; charset=UTF-8"
        private fun enc(s: String) = URLEncoder.encode(s, "UTF-8").replace("+", "%20")
    }
}

/** MeetingLibrary.kt:330-334 rootFolder (verbatim body). */
fun phoneRootFolder(reader: DriveApi, folder: FolderCache, token: String): String {
    folder.folderId?.let { if (reader.folderUsable(token, it)) return it }
    return reader.ensureFolder(token).also { folder.folderId = it }
}
