package io.github.lokimdj.seogi.dictation

import kotlin.math.hypot

/**
 * Where the floating key sits, as fractions of the room it can move in, so it
 * keeps its place when the Fold opens or closes or the phone turns.
 * [x] is 0 for the far left and 1 for the far right; [y] runs top to bottom.
 * The room leaves [margin] pixels free at the left and right, where Android's
 * back gesture starts: a key there would be hard to touch, and a touch could
 * go back instead.
 */
data class BubblePlace(val x: Float, val y: Float) {
    /**
     * Top-left pixel of a [size] key on a [w]×[h] screen, kept fully on it and
     * off the side margins, and above [floor] (the keyboard's top edge, when
     * it is up: the key would otherwise cover keys).
     */
    fun toPixels(w: Int, h: Int, size: Int, margin: Int = 0, floor: Int? = null): Pair<Int, Int> {
        val m = sideMargin(w, size, margin)
        val spanX = (w - size - 2 * m).coerceAtLeast(0)
        val maxY = (h - size).coerceAtLeast(0)
        val y = (y.coerceIn(0f, 1f) * maxY).toInt()
        return Pair(m + (x.coerceIn(0f, 1f) * spanX).toInt(), above(y, size, floor))
    }

    fun encode() = "$x,$y"

    companion object {
        /** Near the right side, a little below the middle: out of the way of most fields and keys. */
        val Default = BubblePlace(1f, 0.62f)

        /** After a drag the key stays where it was let go. */
        fun afterDrag(px: Int, py: Int, w: Int, h: Int, size: Int, margin: Int = 0): BubblePlace {
            val m = sideMargin(w, size, margin)
            val spanX = (w - size - 2 * m).coerceAtLeast(1)
            val maxY = (h - size).coerceAtLeast(1)
            return BubblePlace(((px - m).toFloat() / spanX).coerceIn(0f, 1f), (py.toFloat() / maxY).coerceIn(0f, 1f))
        }

        /** [y] moved up, if need be, so a [size] key ends above [floor]; never off the top. */
        fun above(y: Int, size: Int, floor: Int?): Int =
            if (floor == null) y else y.coerceAtMost((floor - size).coerceAtLeast(0))

        /** The side margin, made smaller on a screen too narrow to keep it. */
        private fun sideMargin(w: Int, size: Int, margin: Int): Int =
            margin.coerceIn(0, ((w - size) / 2).coerceAtLeast(0))

        fun decode(s: String?): BubblePlace {
            val parts = s?.trim()?.split(',') ?: return Default
            val x = parts.getOrNull(0)?.toFloatOrNull()
            val y = parts.getOrNull(1)?.toFloatOrNull()
            if (parts.size != 2 || x == null || y == null || x.isNaN() || y.isNaN()) return Default
            return BubblePlace(x.coerceIn(0f, 1f), y.coerceIn(0f, 1f))
        }
    }
}

/**
 * The part of the key's window that takes a touch: the face as it is drawn,
 * with a little room around it. A touch outside it is for the app or
 * keyboard below.
 */
object KeyFace {
    /**
     * The face's radius as a share of the window's half. The spring back
     * from a press overshoots to about 1.04 of the face (OvershootInterpolator
     * at 3.2 from 0.86), which with the rim's line still fits in the window;
     * any more room is window over the keyboard for nothing.
     */
    const val FACE = 0.94f

    /** The window's share of its full size while the user types by hand: small, out of the way. */
    const val BACK = 0.55f

    /** Radius in pixels, from the window's centre, for a [window]-pixel window drawn at [scale]. */
    fun radius(window: Int, scale: Float, slack: Float): Float = window / 2f * FACE * scale + slack

    /** Whether window pixel ([x], [y]) is on the face. */
    fun contains(x: Float, y: Float, window: Int, scale: Float, slack: Float): Boolean {
        val c = window / 2f
        val r = radius(window, scale, slack)
        val dx = x - c
        val dy = y - c
        return dx * dx + dy * dy <= r * r
    }
}

/**
 * The numbers behind the key growing and shrinking smoothly (#223). The small
 * key is a smaller window (so a touch beside it reaches what is below), and a
 * window changes size in one frame; the face is drawn relative to the window,
 * so the view's scale carries the face from one size to the other:
 * - shrinking, the face is scaled down first, in the full window, to the small
 *   window's size ([shrinkTo]); then the window shrinks and the scale, now 1,
 *   draws the same face ([keep]);
 * - growing, the window grows first and, in the same frame, the scale keeps
 *   the face as small as it was ([keep]); then it springs to 1 ([springFrom]).
 */
object KeyResize {
    /** Shrinking: short and calm. */
    const val SHRINK_MS = 200L

    /** Growing (and every spring back to full size): the key's own spring. */
    const val GROW_MS = 380L

    /** The scale of a key under the finger. */
    const val PRESSED = 0.86f

    /** The spring the key comes back with after a press (OvershootInterpolator's tension). */
    const val SPRING = 3.2f

    /**
     * The small window for a [full]-pixel one: [KeyFace.BACK] of it, made a
     * pixel larger where need be so the two differ by an even number of
     * pixels and the centre stays on the same pixel.
     */
    fun backSize(full: Int): Int {
        val n = (full * KeyFace.BACK).toInt()
        return if ((full - n) % 2 == 0) n else n + 1
    }

    /** The scale that draws a [full]-pixel window's face as large as the small window's. */
    fun shrinkTo(full: Int): Float = if (full <= 0) 1f else backSize(full).toFloat() / full

    /**
     * The scale that keeps the face as it was drawn, [oldScale] in an
     * [oldPx]-pixel window, now that the window is [newPx] pixels.
     */
    fun keep(oldPx: Int, oldScale: Float, newPx: Int): Float =
        if (oldPx <= 0 || newPx <= 0) oldScale else oldPx * oldScale / newPx

    /**
     * How far past the end OvershootInterpolator([tension]) goes, as a share
     * of the way: its value is (t-1)²((T+1)(t-1)+T)+1, which peaks at
     * t-1 = -2T/(3(T+1)), at 4T³/(27(T+1)²) past 1.
     */
    fun overshoot(tension: Float): Float {
        if (tension <= 0f) return 0f
        val t = tension.toDouble()
        return (4 * t * t * t / (27 * (t + 1) * (t + 1))).toFloat()
    }

    /** The scale a spring from [from] to 1 with [tension] reaches at its peak. */
    fun peak(from: Float, tension: Float): Float = 1f + (1f - from) * overshoot(tension)

    /**
     * The tension for a spring from [from] to 1 that peaks where the key's own
     * spring back from [PRESSED] does: the same little bounce, never larger,
     * so a long way (from the small key) does not overshoot out of the window.
     * Never more than [SPRING]; a key already at (or past) full size just settles.
     */
    fun springFrom(from: Float): Float {
        val room = peak(PRESSED, SPRING) - 1f
        val way = 1f - from
        if (way <= 0f) return 0f
        val wanted = room / way
        // (A hair of room for rounding: the key's own way, from PRESSED, keeps its own spring.)
        if (overshoot(SPRING) <= wanted * 1.0001f) return SPRING
        // overshoot() grows with the tension: halve the bracket until it fits.
        var lo = 0f
        var hi = SPRING
        repeat(40) {
            val mid = (lo + hi) / 2
            if (overshoot(mid) > wanted) hi = mid else lo = mid
        }
        return lo
    }
}

/**
 * What a touch on the floating key means. Speaking starts the moment the key
 * is touched (no words lost while deciding); then
 * - let go after holding at least [holdMs]: stop and write (hold to talk);
 * - let go sooner: keep listening, and the next touch stops (tap, tap);
 * - move further than [slop] before letting go: it was a drag, the listening
 *   that just began is thrown away and the key follows the finger.
 * While the text is being made a touch drags, or, let go where it began,
 * stops waiting for the text ([Act.LetGo]): a key that seems stuck can
 * always be put to rest.
 */
class BubbleGesture(private val holdMs: Long = 400, private val slop: Float = 24f) {
    sealed interface Act {
        data object Start : Act
        data object Stop : Act
        data object Cancel : Act
        data class Move(val dx: Float, val dy: Float) : Act
        data object DragEnd : Act

        /** Stop waiting for the text being made: the key rests, the words are copied when they come. */
        data object LetGo : Act
    }

    enum class Mode { IDLE, LISTENING, WORKING }

    private var downAt = 0L
    private var downX = 0f
    private var downY = 0f
    private var startedHere = false
    private var stopOnUp = false
    private var letGoOnUp = false
    private var dragging = false

    fun down(t: Long, x: Float, y: Float, mode: Mode): List<Act> {
        downAt = t; downX = x; downY = y
        dragging = false
        startedHere = mode == Mode.IDLE
        stopOnUp = mode == Mode.LISTENING
        letGoOnUp = mode == Mode.WORKING
        return if (startedHere) listOf(Act.Start) else emptyList()
    }

    fun move(x: Float, y: Float): List<Act> {
        val dx = x - downX
        val dy = y - downY
        if (!dragging) {
            // A key that is listening from an earlier tap does not move: the touch is meant to stop it.
            if (stopOnUp || hypot(dx, dy) <= slop) return emptyList()
            dragging = true
            return if (startedHere) listOf(Act.Cancel, Act.Move(dx, dy)) else listOf(Act.Move(dx, dy))
        }
        return listOf(Act.Move(dx, dy))
    }

    fun up(t: Long): List<Act> = when {
        dragging -> listOf(Act.DragEnd)
        startedHere && t - downAt >= holdMs -> listOf(Act.Stop)
        startedHere -> emptyList()
        stopOnUp -> listOf(Act.Stop)
        letGoOnUp -> listOf(Act.LetGo)
        else -> emptyList()
    }

    /** The touch was taken away (the system cancelled it): a listening it began is thrown away. */
    fun cancel(): List<Act> = when {
        dragging -> listOf(Act.DragEnd)
        startedHere -> listOf(Act.Cancel)
        else -> emptyList()
    }
}

/**
 * Whether the user is typing somewhere, from what the accessibility service
 * can see: the on-screen keyboard is up, or (with a keyboard plugged in, or
 * when Android does not list its windows) a text field has the cursor.
 * Never on the lock screen: the key is an accessibility overlay, which shows
 * above it, and typing a password there is not for dictation.
 */
object Typing {
    /**
     * [keyboardShowing] is null when the window list could not be read.
     * [editableFocused]: the field with the input focus takes text.
     * [hardKeyboard]: a physical keyboard is in use, so no on-screen one comes up.
     * [locked]: the lock screen is up.
     */
    fun from(keyboardShowing: Boolean?, editableFocused: Boolean, hardKeyboard: Boolean, locked: Boolean = false): Boolean = when {
        locked -> false
        keyboardShowing == true -> true
        keyboardShowing == null || hardKeyboard -> editableFocused
        else -> false
    }
}

/**
 * Whether the floating key should be on the screen right now.
 * - Hidden from the notification: hidden.
 * - With the accessibility service ([followsTyping]) and the user not typing
 *   (the home screen, the lock screen): hidden, whatever the key is doing.
 *   A key that listens or makes text must never be left on a screen with no
 *   field (#96); listening that is hidden this way stops and writes, and
 *   text made meanwhile still arrives.
 * - Listening or making the text: shown, also while a meeting records.
 * - Seogi is recording a meeting: hidden (dictation cannot listen then).
 * - Without the accessibility service there is no way to tell when the user
 *   types: always shown, as before.
 * - Otherwise: only while the user is typing.
 */
object KeyRule {
    fun wanted(
        mode: BubbleGesture.Mode,
        userHidden: Boolean,
        meeting: Boolean,
        followsTyping: Boolean,
        typing: Boolean,
    ): Boolean = when {
        userHidden -> false
        followsTyping && !typing -> false
        mode != BubbleGesture.Mode.IDLE -> true
        meeting -> false
        !followsTyping -> true
        else -> typing
    }
}

/**
 * Whether the floating key stands stepped back (small and faint), one
 * keyboard at a time (#218).
 * - The user types by hand while the key is idle: it steps back, and stays so
 *   while that keyboard is up, so it never grows in the middle of typing.
 * - A touch on the key: full size again.
 * - Listening or making the text: the size is left as it is.
 * - The key went with the keyboard ([shown] false): the step-back is
 *   forgotten, so the next keyboard brings the key up at full size. The key
 *   goes only once the keyboard has stayed away a moment ([KeyPresence]), so
 *   moving from one field to the next does not count as closing it.
 */
class KeyStepBack {
    /** Whether the key is stepped back now. */
    var on = false
        private set

    /**
     * The user typed by hand; true when the key should stand back now (also
     * on later keystrokes, so a key that grew while listening goes back).
     */
    fun typed(mode: BubbleGesture.Mode): Boolean {
        if (mode != BubbleGesture.Mode.IDLE) return false
        on = true
        return true
    }

    /** The user touched the key. */
    fun touched() {
        on = false
    }

    /** Whether the key is on the screen, after [KeyPresence]. */
    fun shown(shown: Boolean) {
        if (!shown) on = false
    }
}

/**
 * Whether a change in a text field is the user typing by hand: changes
 * within [withinMs] of Seogi writing ([wroteAt]) are Seogi's own.
 */
object OwnWrite {
    fun isTyping(now: Long, wroteAt: Long, withinMs: Long = 1_500): Boolean = now - wroteAt > withinMs
}

/**
 * Keeps the key from flickering: it comes up once the wish to show it has held
 * for [showAfterMs] and goes once the wish to hide it has held for
 * [hideAfterMs], so moving the cursor from one field to the next, or the
 * keyboard closing and opening again, leaves it where it is.
 */
class KeyPresence(private val showAfterMs: Long = 120, private val hideAfterMs: Long = 300) {
    /** Whether the key is (to be) on screen. */
    var shown = false
        private set
    private var want = false
    private var since = 0L

    /**
     * Feed what is wanted at [now]. Returns 0 when [shown] just changed (apply
     * it), the milliseconds to wait before calling again, or null when
     * nothing is pending. [atOnce] skips the wait (a choice from the user).
     * [hideAfter] replaces the usual wait before hiding (longer while listening).
     */
    fun update(wanted: Boolean, now: Long, atOnce: Boolean = false, hideAfter: Long = hideAfterMs): Long? {
        if (wanted != want) {
            want = wanted
            since = now
        }
        if (want == shown) return null
        val wait = (if (want) showAfterMs else hideAfter) - (now - since)
        if (atOnce || wait <= 0) {
            shown = want
            return 0
        }
        return wait
    }
}

/**
 * How the floating key's service stays alive, and so when Android needs a
 * notification for it.
 * - [Way.ACCESSIBILITY]: the accessibility service is on and holds the key's
 *   service bound, so Android keeps both; the key is the accessibility
 *   service's overlay. Only listening runs as a microphone foreground service.
 * - [Way.FOREGROUND]: without accessibility nothing else keeps it, so it is a
 *   microphone foreground service all along, with its notification.
 */
object KeyKeeper {
    enum class Way { ACCESSIBILITY, FOREGROUND }

    fun way(boundByAccessibility: Boolean): Way = if (boundByAccessibility) Way.ACCESSIBILITY else Way.FOREGROUND

    /** Whether the service must be in the foreground now: the microphone is open, or nothing else keeps it. */
    fun foreground(way: Way, micOpen: Boolean): Boolean = way == Way.FOREGROUND || micOpen

    /** Whether the key may be on screen: the user left it on and the service is kept one way or the other. */
    fun alive(way: Way, foreground: Boolean, on: Boolean): Boolean = on && (way == Way.ACCESSIBILITY || foreground)
}
