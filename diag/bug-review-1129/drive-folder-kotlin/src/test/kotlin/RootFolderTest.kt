import org.junit.Assert.assertEquals
import org.junit.Test
import java.net.URLDecoder

/**
 * A Drive in memory that answers the two calls the phone makes for the
 * shared folder, the way Drive does: a marker search ordered by createdTime
 * (non-trashed only), a GET of one file, and a POST that makes a folder.
 */
class FakeDrive : Http {
    data class F(val id: String, val created: Long, var trashed: Boolean = false)
    val folders = mutableListOf<F>()
    private var clock = 0L
    override fun send(method: String, url: String, headers: Map<String, String>, body: ByteArray?): HttpResponse {
        val u = URLDecoder.decode(url, "UTF-8")
        return when {
            method == "POST" -> { val f = F("F${folders.size + 1}", ++clock); folders += f; HttpResponse(200, emptyMap(), """{"id":"${f.id}"}""") }
            u.contains("q=appProperties has") -> {
                val live = folders.filter { !it.trashed }.sortedBy { it.created }
                HttpResponse(200, emptyMap(), """{"files":[${live.joinToString(",") { """{"id":"${it.id}"}""" }}]}""")
            }
            else -> {
                val id = u.substringAfter("/files/").substringBefore("?")
                val f = folders.firstOrNull { it.id == id } ?: return HttpResponse(404, emptyMap(), "")
                HttpResponse(200, emptyMap(), """{"id":"$id","trashed":${f.trashed},"mimeType":"application/vnd.google-apps.folder","appProperties":{"seogi":"recordings-root"}}""")
            }
        }
    }
    fun create(): String { val f = F("F${folders.size + 1}", ++clock); folders += f; return f.id }
    /** The computer's rule, google.rs find_or_make_folder: always the oldest marked folder, no cache. */
    fun computerRoot(): String = folders.filter { !it.trashed }.minByOrNull { it.created }!!.id
}

class RootFolderTest {
    @Test fun phoneAndComputerUseTheSameSharedFolderAfterTheOldOneIsRestored() {
        val drive = FakeDrive()
        val api = DriveApi(drive)
        val cache = object : FolderCache { override var folderId: String? = null }

        val a = drive.create()                       // the shared 서기 folder
        assertEquals(a, phoneRootFolder(api, cache, "t"))
        drive.folders.first { it.id == a }.trashed = true   // user puts it in Drive's trash by mistake
        val b = phoneRootFolder(api, cache, "t")     // phone makes a new marked folder and caches it
        drive.folders.first { it.id == a }.trashed = false  // user restores it from the trash

        val phone = phoneRootFolder(api, cache, "t")
        val computer = drive.computerRoot()
        println("phone root=$phone (made while A was trashed: $b), computer root=$computer")
        assertEquals("phone and computer must share one folder (docs/drive-folder.md: the oldest marked one)", computer, phone)
    }
}
