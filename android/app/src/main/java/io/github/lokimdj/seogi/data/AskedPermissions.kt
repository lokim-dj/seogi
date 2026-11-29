package io.github.lokimdj.seogi.data

/**
 * The permissions refused for good, kept across restarts (#200). Android
 * then shows its dialog no more, and gives no rationale either, the same as
 * for a permission never asked: only knowing it was refused for good tells
 * the two apart, so the key opens the app's settings instead of doing
 * nothing.
 *
 * Refused for good is read from an answer: Android could still ask before
 * it (a rationale) and cannot after it. A dialog closed without an answer
 * leaves the rationale as it was, so it is never taken for a refusal.
 */
class AskedPermissions(private val load: () -> Set<String>, private val save: (Set<String>) -> Unit) {
    /** Whether a press for [permission] should open the app's settings rather than ask. */
    fun opensSettings(permission: String, rationale: Boolean) = permission in load() && !rationale

    /**
     * The dialog for [permission] was answered (or closed): [granted] now, and
     * whether Android gave a rationale [rationaleBefore] the dialog and
     * [rationaleAfter] it.
     */
    fun answered(permission: String, granted: Boolean, rationaleBefore: Boolean, rationaleAfter: Boolean) {
        val now = load()
        val next = when {
            granted -> now - permission
            rationaleBefore && !rationaleAfter -> now + permission
            else -> now
        }
        if (next != now) save(next)
    }

    /**
     * Forgets the ones allowed now: taken back later in the system settings,
     * Android may ask for them again.
     */
    fun forgetGranted(granted: (String) -> Boolean) {
        val now = load()
        val left = now.filterNot(granted).toSet()
        if (left != now) save(left)
    }
}
