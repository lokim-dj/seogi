package io.github.lokimdj.seogi.watch

import io.github.lokimdj.seogi.record.SessionDir
import io.github.lokimdj.seogi.record.SessionState
import java.io.File
import java.io.InputStream

/**
 * Takes a recording the watch sends and saves it exactly like one made on
 * the phone: the stream goes into the recording folder with its notes, and
 * the phone's own save lists it and queues the upload.
 *
 * The stream is written beside that folder first and moved in only when all
 * of it arrived, so a transfer cut off half way never becomes a short
 * recording; the watch keeps its copy and sends it again.
 */
class WatchIntake(
    private val inbox: File,
    private val sessions: SessionDir,
    /**
     * The watch recordings already taken, one id a line, kept apart from the
     * list: one the user deleted on the phone stays deleted when the watch,
     * which missed the answer, sends it again.
     */
    private val received: File,
    /** True once the recording with this id is saved and listed on the phone. */
    private val isSaved: (id: String) -> Boolean,
    /** The calendar event a recording started then is named after, if any. */
    private val eventTitle: (startedAt: Long) -> String?,
    private val save: suspend (SessionDir, String) -> Unit,
) {
    /** True when the recording is on the phone now, so the watch may delete its copy. */
    suspend fun take(incoming: WatchLink.Incoming, input: InputStream, zone: String): Boolean {
        val id = SessionDir.newId(incoming.startedAt)
        // Sent again after the phone's answer was lost: it is here already (or was, and the user deleted it).
        if (isSaved(id) || id in receivedIds()) return true
        inbox.mkdirs()
        val part = File(inbox, "$id.part")
        try {
            part.outputStream().use { input.copyTo(it) }
            if (part.length() != incoming.bytes) return false
            sessions.write(SessionState(id = id, startedAt = incoming.startedAt, zone = zone, eventTitle = eventTitle(incoming.startedAt)))
            if (!part.renameTo(sessions.audio(id))) return false
        } finally {
            part.delete()
        }
        save(sessions, id)
        if (!isSaved(id)) return false
        received.parentFile?.mkdirs()
        received.appendText("$id\n")
        return true
    }

    private fun receivedIds(): Set<String> =
        try { received.readLines().map { it.trim() }.filter { it.isNotEmpty() }.toSet() } catch (_: Exception) { emptySet() }
}
