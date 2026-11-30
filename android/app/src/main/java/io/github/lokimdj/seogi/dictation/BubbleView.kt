package io.github.lokimdj.seogi.dictation

import android.animation.TimeInterpolator
import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PorterDuff
import android.graphics.PorterDuffColorFilter
import android.graphics.RectF
import android.graphics.Region
import android.graphics.SweepGradient
import android.os.Build
import android.view.MotionEvent
import android.view.View
import android.view.animation.DecelerateInterpolator
import android.view.animation.LinearInterpolator
import android.view.animation.OvershootInterpolator
import io.github.lokimdj.seogi.R

/**
 * The round floating key, drawn by hand (no Compose in an overlay window):
 * warm ink with Seogi's own mark (the launcher icon's single-colour layer).
 *
 * How it moves:
 * - pressed, it gives a little under the finger, and springs back;
 * - listening, the mark turns and a red tail runs round the rim (the ink
 *   stays, so the key never turns into a red blob);
 * - while the speech becomes text, the mark fades and a light arc turns;
 * - once the user types by hand ([stepBack]), it shrinks and fades so it is
 *   out of the way, until it is touched. The window itself shrinks with it
 *   ([onSmall]): the face is drawn relative to the window. The window changes
 *   size in one frame, so the view's scale carries the face across smoothly
 *   ([KeyResize]): shrinking, the face shrinks in the full window first and
 *   the window follows; growing, the window grows first and the face, kept at
 *   its old size in that same frame, springs up from there.
 *
 * The face is drawn at [KeyFace.FACE] of the window, just leaving the spring
 * room to grow without being cut off. Only the face takes touches: the
 * window hugs it, and (Android 14 and later) its touchable part is the face.
 * The accessibility key lets a touch outside that through to the keyboard;
 * the copy-only key is an ordinary overlay, through which Android blocks a
 * touch to another app wherever the window lies, so the small window is
 * what keeps the keyboard free there. Touches go to [onTouch] as they are.
 */
@SuppressLint("ViewConstructor")
class BubbleView(
    context: Context,
    private val onTouch: (MotionEvent) -> Unit,
    /** The key stepped back (true) or came back (false): the window is made to fit the face. */
    private val onSmall: (Boolean) -> Unit,
) : View(context) {
    private val density = resources.displayMetrics.density
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = INK }
    private val ring = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1 * density
        color = LINE
    }
    private val arc = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 2.2f * density
        strokeCap = Paint.Cap.ROUND
        color = TEXT
    }
    private val tail = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 2.6f * density
        strokeCap = Paint.Cap.ROUND
    }
    private val mark = context.getDrawable(R.drawable.ic_launcher_monochrome)!!.mutate()
    private val oval = RectF()
    private var turn = 0f
    private val spinner = ValueAnimator.ofFloat(0f, 360f).apply {
        repeatCount = ValueAnimator.INFINITE
        interpolator = LinearInterpolator()
        addUpdateListener {
            turn = it.animatedValue as Float
            invalidate()
        }
    }

    /** True while the user types by hand: the key is (or is becoming) small and faint. */
    private var steppedBack = false
    private var pressed = false

    /** Whether the window was last asked ([onSmall]) to be the small one. */
    private var windowSmall = false

    /**
     * The window was just asked to change size: its next size keeps the face
     * as drawn ([onSizeChanged]). Left over when the ask came to nothing (small,
     * then full again before a frame), a later size change (the Fold opening)
     * just springs from the old face too.
     */
    private var resizing = false

    /** Counts [settle]s, so the end of a shrink that was overtaken does not shrink the window. */
    private var settled = 0

    var mode: BubbleGesture.Mode = BubbleGesture.Mode.IDLE
        set(v) {
            if (field == v) return
            field = v
            spinner.cancel()
            when (v) {
                BubbleGesture.Mode.LISTENING -> { spinner.duration = LISTEN_TURN_MS; spinner.start() }
                BubbleGesture.Mode.WORKING -> { spinner.duration = WORK_TURN_MS; spinner.start() }
                BubbleGesture.Mode.IDLE -> turn = 0f
            }
            if (v != BubbleGesture.Mode.IDLE) small(false)
            settle()
            contentDescription = context.getString(
                when (v) {
                    BubbleGesture.Mode.IDLE -> R.string.bubble_idle
                    BubbleGesture.Mode.LISTENING -> R.string.bubble_listening
                    BubbleGesture.Mode.WORKING -> R.string.bubble_working
                },
            )
            invalidate()
        }

    init {
        contentDescription = context.getString(R.string.bubble_idle)
    }

    /**
     * Whether a touch at window pixel ([x], [y]) is on the face as it is drawn
     * now, with a little room. The window's corners are outside the face; a
     * touch there is not meant for it. The key is the window's root view, so
     * touches arrive unscaled.
     */
    fun onFace(x: Float, y: Float): Boolean = KeyFace.contains(x, y, width, scaleX, SLACK_DP * density)

    /**
     * Tells Android (14 and later) that only the face takes touches: a touch
     * in the window's corners can then reach what is below where Android lets
     * it (its own windows, or a window it does not count as covered).
     */
    private fun touchFace() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE || width == 0) return
        val surface = rootSurfaceControl ?: return
        val c = width / 2f
        val r = KeyFace.radius(width, 1f, SLACK_DP * density)
        val circle = Path().apply { addCircle(c, c, r, Path.Direction.CW) }
        val area = Region().apply { setPath(circle, Region(0, 0, width, height)) }
        try { surface.setTouchableRegion(area) } catch (_: Exception) {}
    }

    /** The finger came down: the key gives a little. */
    fun press() {
        pressed = true
        small(false)
        settle()
    }

    /** The finger is gone: the key springs back to its size. */
    fun release() {
        pressed = false
        settle()
    }

    /** Step out of the way ([on]) or come back; [animate] false puts it there at once (a key just shown). */
    fun stepBack(on: Boolean, animate: Boolean = true) {
        if (pressed || mode != BubbleGesture.Mode.IDLE || steppedBack == on) return
        if (animate) {
            small(on)
            settle()
        } else {
            steppedBack = on
            settled++
            animate().cancel()
            window(on, keepFace = false)
            scaleX = 1f
            scaleY = 1f
            alpha = if (on) BACK_ALPHA else 1f
        }
    }

    /**
     * The smaller size comes from the window (the face is drawn relative to
     * it), not from scaling, so a touch beside the small face is not taken.
     * Growing, the window grows now; shrinking, it waits for the face
     * ([settle]), so the full face is never cut by a small window.
     */
    private fun small(on: Boolean) {
        if (steppedBack == on) return
        steppedBack = on
        if (!on) window(false)
    }

    /** Asks for the small or full window; with [keepFace] its next size draws the face as it was. */
    private fun window(small: Boolean, keepFace: Boolean = true) {
        if (windowSmall == small) return
        windowSmall = small
        resizing = keepFace
        onSmall(small)
    }

    /**
     * Animates to where the key belongs now, from wherever it is (an
     * animation it overtakes ends here): under the finger, small and faint,
     * or full. With the phone's animations off, it is there at once.
     */
    private fun settle() {
        val run = ++settled
        animate().cancel()
        val now = !ValueAnimator.areAnimatorsEnabled()
        when {
            pressed -> go(KeyResize.PRESSED, 1f, PRESS_MS, DecelerateInterpolator(), now)
            steppedBack && !windowSmall -> {
                // The face shrinks in the full window, then the window shrinks to it.
                val to = KeyResize.shrinkTo(width)
                go(to, BACK_ALPHA, KeyResize.SHRINK_MS, DecelerateInterpolator(), now) {
                    if (run == settled) window(true)
                }
            }
            steppedBack -> go(1f, BACK_ALPHA, KeyResize.SHRINK_MS, DecelerateInterpolator(), now)
            else -> go(1f, 1f, KeyResize.GROW_MS, OvershootInterpolator(KeyResize.springFrom(scaleX)), now)
        }
    }

    private fun go(scale: Float, fade: Float, ms: Long, ease: TimeInterpolator, now: Boolean, then: (() -> Unit)? = null) {
        if (now) {
            scaleX = scale
            scaleY = scale
            alpha = fade
            then?.invoke()
            return
        }
        val a = animate().scaleX(scale).scaleY(scale).alpha(fade).setDuration(ms).setInterpolator(ease)
        if (then != null) a.withEndAction(then)
        a.start()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        if (resizing && w != oldw) {
            resizing = false
            // This layout runs before this frame is drawn: the face is drawn
            // at its old size in the new window, then settles from there.
            if (oldw > 0 && ValueAnimator.areAnimatorsEnabled()) {
                animate().cancel()
                val s = KeyResize.keep(oldw, scaleX, w)
                scaleX = s
                scaleY = s
            }
            settle()
        }
        val c = w / 2f
        tail.shader = SweepGradient(c, c, intArrayOf(Color.TRANSPARENT, Color.TRANSPARENT, RED), floatArrayOf(0f, 0.35f, 1f))
        touchFace()
    }

    override fun onDraw(canvas: Canvas) {
        val w = width.toFloat()
        val c = w / 2
        val r = c * KeyFace.FACE
        canvas.drawCircle(c, c, r, fill)
        canvas.drawCircle(c, c, r, ring)

        val icon = (r * 2 * MARK_SCALE).toInt()
        val left = ((w - icon) / 2).toInt()
        mark.setBounds(left, left, left + icon, left + icon)
        mark.colorFilter = PorterDuffColorFilter(TEXT, PorterDuff.Mode.SRC_IN)
        val inset = 2.4f * density
        oval.set(c - r + inset, c - r + inset, c + r - inset, c + r - inset)
        when (mode) {
            BubbleGesture.Mode.LISTENING -> {
                // A red tail runs round the rim, fading behind its head.
                canvas.save()
                canvas.rotate(turn * 1.6f, c, c)
                canvas.drawArc(oval, 0f, 359f, false, tail)
                canvas.restore()
                // The mark turns slowly, so speaking feels alive.
                mark.alpha = 255
                canvas.save()
                canvas.rotate(turn, c, c)
                mark.draw(canvas)
                canvas.restore()
            }
            BubbleGesture.Mode.WORKING -> {
                mark.alpha = 90
                mark.draw(canvas)
                canvas.drawArc(oval, turn, 90f, false, arc)
            }
            BubbleGesture.Mode.IDLE -> {
                mark.alpha = 255
                mark.draw(canvas)
            }
        }
    }

    @SuppressLint("ClickableViewAccessibility") // the key is also announced and works by tap for TalkBack users
    override fun onTouchEvent(event: MotionEvent): Boolean {
        onTouch(event)
        return true
    }

    override fun onDetachedFromWindow() {
        spinner.cancel()
        settled++
        animate().cancel()
        resizing = false
        super.onDetachedFromWindow()
    }

    private companion object {
        val INK = Color.rgb(0x1E, 0x1B, 0x18)
        val LINE = Color.rgb(0x36, 0x32, 0x2F)
        val TEXT = Color.rgb(0xED, 0xEB, 0xE7)
        val RED = Color.rgb(0xE9, 0x48, 0x3A)

        /** Room around the face that still counts as touching it. */
        const val SLACK_DP = 4f

        /**
         * The launcher layer is a 108-unit canvas with the mark about 45 units
         * across in the middle; drawn at this share of the face, the mark
         * fills about half of it (the canvas edges fall outside, and are empty).
         */
        const val MARK_SCALE = 1.2f
        const val PRESS_MS = 90L
        const val BACK_ALPHA = 0.45f
        const val LISTEN_TURN_MS = 2400L
        const val WORK_TURN_MS = 900L
    }
}
