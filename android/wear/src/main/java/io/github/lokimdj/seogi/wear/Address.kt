package io.github.lokimdj.seogi.wear

/**
 * An e-mail address for a small round screen: whole on one line when short,
 * else the name and the `@` part on a line each, a long one with its middle
 * left out, so both ends that tell two accounts apart stay.
 */
fun shortAddress(email: String): String {
    val at = email.lastIndexOf('@')
    if (email.length <= ONE_LINE || at <= 0) return middleOut(email, ONE_LINE)
    return middleOut(email.substring(0, at), ONE_LINE) + "\n" + middleOut(email.substring(at), LOWER_LINE)
}

private fun middleOut(s: String, max: Int): String {
    if (s.length <= max) return s
    val end = (max - 1) / 2
    return s.take(max - 1 - end) + "…" + s.takeLast(end)
}

/** Characters that fit the 192 dp screen at the largest text; the lower line has less room. */
private const val ONE_LINE = 16
private const val LOWER_LINE = 14
