package io.github.lokimdj.seogi.data

/**
 * The permissions the app has asked for, kept across restarts (#200).
 * Android shows its dialog no more once a permission is refused for good,
 * and then gives no rationale either, the same as for one never asked:
 * only knowing it was asked before tells the two apart, so the key opens
 * the app's settings instead of doing nothing.
 */
class AskedPermissions(private val load: () -> Set<String>, private val save: (Set<String>) -> Unit) {
    /** Whether a press for [permission] should open the app's settings rather than ask. */
    fun opensSettings(permission: String, rationale: Boolean) = permission in load() && !rationale

    /** [permission] was just asked for. */
    fun asked(permission: String) = save(load() + permission)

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
