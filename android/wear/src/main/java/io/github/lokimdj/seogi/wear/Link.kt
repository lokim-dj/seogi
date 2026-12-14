package io.github.lokimdj.seogi.wear

/**
 * How the watch and the phone talk; the phone has the same paths in
 * `app/.../watch/WatchLink.kt`, and the two must agree (issue #270).
 */
object Link {
    /** The capability the phone app declares, so the watch knows where Seogi is. */
    const val PHONE = "seogi_phone"
    const val SAVED = "/seogi/saved/"

    fun recording(startedAt: Long, bytes: Long) = "/seogi/recording/$startedAt/$bytes"

    /** The recording the phone says it saved, from its answer's path. */
    fun savedAt(path: String): Long? = path.takeIf { it.startsWith(SAVED) }?.removePrefix(SAVED)?.toLongOrNull()
}
