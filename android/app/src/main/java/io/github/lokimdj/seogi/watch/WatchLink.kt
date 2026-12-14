package io.github.lokimdj.seogi.watch

/**
 * How the watch and the phone talk (issue #270). The watch keeps a copy of
 * these paths in `wear/.../Link.kt`; the two must agree.
 *
 * The watch opens a channel on `/seogi/recording/<start ms>/<bytes>` and
 * writes the whole ADTS stream into it. Once the phone has saved and listed
 * the recording it answers `/seogi/saved/<start ms>`, and only then does the
 * watch delete its copy.
 */
object WatchLink {
    const val RECORDING = "/seogi/recording/"
    const val SAVED = "/seogi/saved/"

    /** A recording the watch is sending: when it started and how long the file is. */
    data class Incoming(val startedAt: Long, val bytes: Long)

    fun parse(path: String): Incoming? {
        if (!path.startsWith(RECORDING)) return null
        val parts = path.removePrefix(RECORDING).split('/')
        if (parts.size != 2) return null
        val startedAt = parts[0].toLongOrNull()?.takeIf { it > 0 } ?: return null
        val bytes = parts[1].toLongOrNull()?.takeIf { it > 0 } ?: return null
        return Incoming(startedAt, bytes)
    }

    fun saved(startedAt: Long) = "$SAVED$startedAt"
}
