package io.github.lokimdj.seogi.wear

import java.io.File

/**
 * The watch's recordings, in its own storage. `<start ms>.rec` is being
 * recorded; `<start ms>.aac` is finished and waits for the phone. A file is
 * deleted only when the phone says it saved it. ADTS is readable up to its
 * last whole frame, so a `.rec` left by a crash is finished as it is.
 */
class Outbox(val dir: File) {
    fun recording(startedAt: Long) = File(dir, "$startedAt.rec")

    private fun ready(startedAt: Long) = File(dir, "$startedAt.aac")

    /** The recording is over: it waits for the phone now. */
    fun finish(startedAt: Long) {
        val f = recording(startedAt)
        if (!f.exists()) return
        if (f.length() == 0L) f.delete() else f.renameTo(ready(startedAt))
    }

    /**
     * Recordings cut off by a crash, except [active], become ready to send.
     * [active] is asked for after the folder is read: a recording has its
     * number before its file, so one that begins just now is never taken
     * for a leftover.
     */
    fun recoverLeftovers(active: () -> Long?) {
        val files = dir.listFiles() ?: return
        val now = active()
        files.filter { it.name.endsWith(".rec") }
            .mapNotNull { it.name.removeSuffix(".rec").toLongOrNull() }
            .filter { it != now }
            .forEach(::finish)
    }

    /** Finished recordings, oldest first, as (start, file). */
    fun waiting(): List<Pair<Long, File>> =
        (dir.listFiles() ?: emptyArray())
            .filter { it.isFile && it.name.endsWith(".aac") }
            .mapNotNull { f -> f.name.removeSuffix(".aac").toLongOrNull()?.let { it to f } }
            .sortedBy { it.first }

    /**
     * The one to send now: the oldest, but one tried before goes behind the
     * others ([tried]), so a recording that never gets through does not hold
     * them up for ever. Those in [except] are left out, and without
     * [long] those that need the app on the screen.
     */
    fun next(except: Set<Long> = emptySet(), long: Boolean = true): Pair<Long, File>? =
        waiting().filter { it.first !in except && (long || !cutNote(it.first).exists()) }.minWithOrNull(compareBy({ it.second.lastModified() }, { it.first }))

    /** Sending it begins: to the back of the line, noted in the file's time so a restart keeps it. */
    fun tried(startedAt: Long, now: Long) {
        ready(startedAt).setLastModified(now)
    }

    private fun cutNote(startedAt: Long) = File(dir, "$startedAt.cut")

    /** Android ended the run sending it for taking too long: it needs the app on the screen. Kept until it is sent. True the first time. */
    fun cut(startedAt: Long): Boolean = ready(startedAt).exists() && cutNote(startedAt).createNewFile()

    /** How many of those that wait need the app on the screen to go across. */
    fun left(): Int = waiting().count { cutNote(it.first).exists() }

    fun needsScreen(): Boolean = left() > 0

    /** The phone saved it: the watch's copy goes. */
    fun sent(startedAt: Long) {
        ready(startedAt).delete()
        cutNote(startedAt).delete()
    }
}
