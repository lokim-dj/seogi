package io.github.lokimdj.seogi.ui

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.text.LineBreakConfig
import android.text.Layout
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import android.text.style.ForegroundColorSpan
import io.github.lokimdj.seogi.R
import io.github.lokimdj.seogi.data.Card
import java.time.Instant
import java.time.ZoneId
import java.time.format.TextStyle
import java.util.Locale

/**
 * The one-page summary drawn as the computer draws it for a chat (issue
 * #240): 4:5, 1080×1350, design A "신문 1면" (`SummaryCard.tsx` and the
 * `.scard` rules in `src/seogi/seogi.css`). Every size is in the card's
 * units, 540 across, drawn twice as large. Long lines that do not fit make
 * each part take fewer lines, a step at a time, as on the computer.
 */
object CardPicture {
    private const val UNITS = 540f
    private const val HEIGHT = UNITS * 5 / 4
    private const val SCALE = 2f
    private const val PAD_TOP = 28f
    private const val PAD_SIDE = 30f
    private const val PAD_BOTTOM = 20f
    private const val HAIR = 0.75f

    /** The card's colours (`.scard`, `.scard.sc-light`), in sRGB. */
    private class Ink(
        val bg: Int, val s2: Int, val line: Int, val t1: Int, val t2: Int, val t3: Int, val red: Int, val rt: Int,
        val tones: IntArray,
    )

    private val DARK = Ink(
        bg = 0xFF161311.toInt(), s2 = 0xFF2A2622.toInt(), line = 0xFF36322F.toInt(), t1 = 0xFFEDEBE7.toInt(),
        t2 = 0xFFD1CDC8.toInt(), t3 = 0xFFA8A49F.toInt(), red = 0xFFE9483A.toInt(), rt = 0xFFF87868.toInt(),
        tones = intArrayOf(0xFFCC9F8C.toInt(), 0xFF94AEC6.toInt(), 0xFFAFB68B.toInt(), 0xFFCDBC9A.toInt()),
    )
    private val LIGHT = Ink(
        bg = 0xFFF2F0ED.toInt(), s2 = 0xFFD7D4D0.toInt(), line = 0xFFCDCAC6.toInt(), t1 = 0xFF1E1A16.toInt(),
        t2 = 0xFF3C3733.toInt(), t3 = 0xFF5F5A55.toInt(), red = 0xFFD02D27.toInt(), rt = 0xFFBE241F.toInt(),
        tones = intArrayOf(0xFF855641.toInt(), 0xFF466178.toInt(), 0xFF626838.toInt(), 0xFF7E6843.toInt()),
    )

    /**
     * The picture of the meeting's card, made from `card(fit)` at the first
     * step at which it fits.
     */
    fun draw(context: Context, dark: Boolean, card: (fit: Int) -> Card): Bitmap {
        val pen = Pen(context, if (dark) DARK else LIGHT)
        var fit = 0
        var shown = card(0)
        while (fit < Card.FIT_STEPS - 1 && pen.body(null, shown) > pen.room()) {
            fit += 1
            shown = card(fit)
        }
        val bitmap = Bitmap.createBitmap((UNITS * SCALE).toInt(), (HEIGHT * SCALE).toInt(), Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        canvas.scale(SCALE, SCALE)
        canvas.drawColor(pen.ink.bg)
        canvas.save()
        canvas.clipRect(0f, 0f, UNITS, pen.room())
        pen.body(canvas, shown)
        canvas.restore()
        pen.foot(canvas)
        return bitmap
    }

    private class Pen(val context: Context, val ink: Ink) {
        private val regular: Typeface = context.resources.getFont(R.font.pretendard_regular)
        private val medium: Typeface = context.resources.getFont(R.font.pretendard_medium)
        private val bold: Typeface = context.resources.getFont(R.font.pretendard_bold)
        private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
        private val width = UNITS - 2 * PAD_SIDE
        private val footHeight = 10f + 13f

        fun s(id: Int, vararg args: Any): String = context.getString(id, *args)

        /** How far down the parts may go: the footer keeps the bottom. */
        fun room() = HEIGHT - PAD_BOTTOM - footHeight

        fun paint(size: Float, face: Typeface, color: Int, tabular: Boolean = false, spacing: Float = -0.01f) =
            TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
                typeface = face
                textSize = size
                this.color = color
                letterSpacing = spacing
                isSubpixelText = true
                if (tabular) fontFeatureSettings = "tnum"
            }

        fun layout(text: CharSequence, p: TextPaint, w: Float, maxLines: Int, lineHeight: Float = 1.42f): StaticLayout =
            StaticLayout.Builder.obtain(text, 0, text.length, p, w.toInt().coerceAtLeast(1))
                .setMaxLines(maxLines)
                .setEllipsize(TextUtils.TruncateAt.END)
                .setIncludePad(false)
                .setLineSpacing(p.textSize * (lineHeight - 1f), 1f)
                .setAlignment(Layout.Alignment.ALIGN_NORMAL)
                // Korean breaks between words, not inside them (`word-break: keep-all`).
                .setLineBreakConfig(
                    LineBreakConfig.Builder().setLineBreakWordStyle(LineBreakConfig.LINE_BREAK_WORD_STYLE_PHRASE).build(),
                )
                .build()

        private fun at(c: Canvas?, l: StaticLayout, x: Float, y: Float) {
            if (c == null) return
            c.save()
            c.translate(x, y)
            l.draw(c)
            c.restore()
        }

        private fun rect(c: Canvas?, l: Float, t: Float, r: Float, b: Float, color: Int) {
            if (c == null || r <= l) return
            fill.color = color
            c.drawRect(l, t, r, b, fill)
        }

        private fun text(c: Canvas?, s: String, p: TextPaint, x: Float, baseline: Float) {
            c?.drawText(s, x, baseline, p)
        }

        private fun mark(c: Canvas?, x: Float, y: Float, size: Float, color: Int) {
            if (c == null) return
            val d = context.getDrawable(R.drawable.ic_mark)?.mutate() ?: return
            d.setTint(color)
            c.save()
            c.translate(x, y)
            c.scale(size / 100f, size / 100f)
            d.setBounds(0, 0, 100, 100)
            d.draw(c)
            c.restore()
        }

        /** Everything above the footer; returns where it ends. */
        fun body(c: Canvas?, card: Card): Float {
            var y = PAD_TOP
            y = mast(c, card, y)
            if (card.decisions != null || card.numbers != null) {
                val both = card.decisions != null && card.numbers != null
                val left = card.decisions?.let { d -> Column { cc, x, yy, w -> list(cc, x, yy, w, d) } }
                val right = card.numbers?.let { n -> Column { cc, x, yy, w -> numbers(cc, x, yy, w, n) } }
                y = row(c, y, if (both) 1.25f else null, left, right, last = false)
            }
            if (card.tasks.isNotEmpty()) {
                val ours = card.tasks[0]
                val theirs = card.tasks.getOrNull(1)
                y = row(
                    c, y, if (theirs != null) 1f else null,
                    Column { cc, x, yy, w -> list(cc, x, yy, w, ours) },
                    theirs?.let { g -> Column { cc, x, yy, w -> list(cc, x, yy, w, g) } },
                    last = false,
                )
            }
            val last = card.share.isNotEmpty() || card.checks != null
            card.flow?.let { y = flow(c, y, it, last) }
            if (last) {
                val both = card.share.isNotEmpty() && card.checks != null
                val talk = if (card.share.isNotEmpty()) Column { cc, x, yy, w -> share(cc, x, yy, w, card) } else null
                val doubts = card.checks?.let { k -> Column { cc, x, yy, w -> list(cc, x, yy, w, k, checks = true) } }
                y = row(c, y, if (both) 0.8f else null, talk, doubts, last = true)
            }
            return y
        }

        private fun day(ms: Long): String {
            val t = Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault())
            val weekday = t.dayOfWeek.getDisplayName(TextStyle.SHORT, Locale.KOREAN)
            return s(R.string.card_day, t.monthValue, t.dayOfMonth, weekday) + " " + "%d:%02d".format(t.hour, t.minute)
        }

        private fun mast(c: Canvas?, card: Card, top: Float): Float {
            var y = top
            val meta = listOfNotNull(
                // An old 회의.json may have no start; no 1970 date then, like the text (Summary.text).
                card.startedAtMs.takeIf { it > 0 }?.let { day(it) },
                card.durationMs.takeIf { it > 0 }?.let { Format.length(it) },
                card.kind,
            ).joinToString(" · ")
            val metaL = layout(meta, paint(10f, regular, ink.t3), width, 1)
            at(c, metaL, PAD_SIDE, y)
            y += metaL.height + 8f

            // The flag on the right: how many lines are to be checked.
            val flagColor = if (card.checkCount == 0) ink.t3 else ink.rt
            val big = paint(26f, bold, flagColor, spacing = -0.03f)
            val small = paint(10.5f, medium, flagColor)
            val toCheck = s(R.string.m_needs_check)
            val flagW = maxOf(big.measureText(card.checkCount.toString()), small.measureText(toCheck))
            val leftW = width - flagW - 14f

            val head = layout(card.title, paint(23f, bold, ink.t1, spacing = -0.03f), leftW, 2, 1.15f)
            at(c, head, PAD_SIDE, y)
            var left = head.height.toFloat()
            if (card.people.isNotEmpty()) {
                left += 7f
                left += people(c, PAD_SIDE, y + left, leftW, card.people)
            }
            val flagH = 26f + 10.5f * 1.3f
            val bottom = y + maxOf(left, flagH)
            text(c, card.checkCount.toString(), big, PAD_SIDE + width - big.measureText(card.checkCount.toString()), bottom - 10.5f * 1.3f - 4f)
            text(c, toCheck, small, PAD_SIDE + width - small.measureText(toCheck), bottom - 3f)
            y = bottom + 12f
            rect(c, PAD_SIDE, y, PAD_SIDE + width, y + 1.6f, ink.t1)
            return y + 1.6f
        }

        /** The speakers in a wrapping row, each with their mark in their tone. */
        private fun people(c: Canvas?, x0: Float, top: Float, w: Float, people: List<Card.Person>): Float {
            val p = paint(10.5f, medium, ink.t2)
            val lineH = 10.5f * 1.42f
            val glyph = 10.5f * 1.05f
            var x = x0
            var y = top
            people.forEach { person ->
                val nameW = p.measureText(person.name)
                val itemW = (if (person.tone != null) glyph + 3f else 0f) + nameW
                if (x > x0 && x + itemW > x0 + w) {
                    x = x0
                    y += lineH
                }
                person.tone?.let { tone ->
                    mark(c, x, y + (lineH - glyph) / 2, glyph, ink.tones[(tone - 1).coerceIn(0, 3)])
                    x += glyph + 3f
                }
                text(c, person.name, p, x, y + lineH - 10.5f * 0.38f)
                x += nameW + 11f
            }
            return y + lineH - top
        }

        private fun interface Column {
            /** Draws a column at `x`, `y`, `w` wide; returns its height. */
            fun draw(c: Canvas?, x: Float, y: Float, w: Float): Float
        }

        /**
         * A row of one or two columns with a line under it; `ratio` is the
         * left column's width over the right's, null for one column.
         */
        private fun row(c: Canvas?, top: Float, ratio: Float?, a: Column?, b: Column?, last: Boolean): Float {
            val pad = 11f
            val cols = listOfNotNull(a, b)
            if (cols.isEmpty()) return top
            val heights: List<Float>
            if (cols.size == 1 || ratio == null) {
                heights = listOf(cols[0].draw(c, PAD_SIDE, top + pad, width))
            } else {
                val leftW = (width - 26f) * ratio / (ratio + 1f)
                val rightX = PAD_SIDE + leftW + 26f
                heights = listOf(cols[0].draw(c, PAD_SIDE, top + pad, leftW), cols[1].draw(c, rightX, top + pad, width - leftW - 26f))
                val h = heights.max() + 2 * pad
                rect(c, PAD_SIDE + leftW + 13f, top, PAD_SIDE + leftW + 13f + HAIR, top + h, ink.line)
            }
            val bottom = top + heights.max() + 2 * pad
            if (!last) rect(c, PAD_SIDE, bottom, PAD_SIDE + width, bottom + HAIR, ink.line)
            return bottom + if (last) 0f else HAIR
        }

        /** A part's heading, with the count (or the lead's time) on the right. */
        private fun label(c: Canvas?, x: Float, y: Float, w: Float, title: String, right: String?, red: Boolean = false, rightRed: Boolean = false): Float {
            val p = paint(10f, bold, if (red) ink.rt else ink.t3, spacing = 0.01f)
            val lineH = 10f * 1.42f
            val base = y + lineH - 10f * 0.38f
            var rightW = 0f
            if (right != null) {
                val rp = paint(if (rightRed) 9.5f else 10f, regular, if (rightRed) ink.rt else ink.t3, tabular = true)
                rightW = rp.measureText(right)
                text(c, right, rp, x + w - rightW, base)
            }
            val t = TextUtils.ellipsize(title, p, (w - rightW - 8f).coerceAtLeast(1f), TextUtils.TruncateAt.END).toString()
            text(c, t, p, x, base)
            return lineH + 7f
        }

        private fun list(c: Canvas?, x: Float, y: Float, w: Float, part: Card.Part, checks: Boolean = false): Float {
            var h = label(c, x, y, w, if (checks) s(R.string.m_needs_check) else part.title, (part.lines.size + part.more).toString(), red = checks)
            h += lines(c, x, y + h, w, part.lines, part.more, if (checks) 11f else 12.5f, quietText = false, dot = checks)
            return h
        }

        private fun lines(
            c: Canvas?, x: Float, top: Float, w: Float, lines: List<Card.Line>, more: Int, size: Float, quietText: Boolean, dot: Boolean,
        ): Float {
            var y = top
            val timeP = paint(9.5f, regular, ink.t3, tabular = true, spacing = 0f)
            val timeRed = paint(9.5f, regular, ink.rt, tabular = true, spacing = 0f)
            lines.forEachIndexed { i, line ->
                if (i > 0) y += 5.5f
                val time = line.ms?.let { Format.clock(it) }
                val tp = if (line.doubted) timeRed else timeP
                val timeW = time?.let { tp.measureText(it) + 6f } ?: 0f
                val dotW = if (dot) 5f + 6f else 0f
                val textW = w - timeW - dotW
                val color = when {
                    line.done -> ink.t3
                    quietText -> ink.t2
                    else -> ink.t1
                }
                val textL = layout(line.text, paint(size, if (quietText || line.done) regular else medium, color), textW, 2)
                at(c, textL, x + dotW, y)
                val base = y + textL.getLineBaseline(0)
                if (dot) {
                    fill.color = ink.red
                    c?.drawOval(RectF(x, base - size * 0.35f - 2.5f, x + 5f, base - size * 0.35f + 2.5f), fill)
                }
                if (time != null) text(c, time, tp, x + w - tp.measureText(time), base)
                var h = textL.height.toFloat()
                val note = SpannableStringBuilder()
                if (line.flagged) {
                    note.append(s(R.string.m_needs_check), ForegroundColorSpan(ink.rt), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                }
                if (line.done) {
                    if (note.isNotEmpty()) note.append(" · ")
                    note.append(s(R.string.card_done))
                }
                if (line.note.isNotEmpty()) {
                    if (note.isNotEmpty()) note.append(" · ")
                    note.append(line.note)
                }
                if (note.isNotEmpty()) {
                    val noteL = layout(note, paint(10f, regular, ink.t3), textW, 1)
                    at(c, noteL, x + dotW, y + h)
                    h += noteL.height
                }
                y += h
            }
            if (more > 0) {
                if (lines.isNotEmpty()) y += 5.5f
                val moreL = layout(s(R.string.card_more, more), paint(10f, regular, ink.t3), w, 1)
                at(c, moreL, x, y)
                y += moreL.height
            }
            return y - top
        }

        private fun numbers(c: Canvas?, x: Float, y: Float, w: Float, n: Card.Numbers): Float {
            val lead = n.lead
            var h = label(c, x, y, w, s(R.string.card_numbers), lead?.line?.ms?.let { Format.clock(it) }, rightRed = false)
            if (lead != null) {
                val big = paint(27f, bold, ink.t1, spacing = -0.035f)
                val unit = paint(12f, bold, ink.t1, spacing = 0f)
                val valueW = big.measureText(lead.value)
                text(c, lead.value, big, x, y + h + 27f * 0.8f)
                text(c, lead.unit, unit, x + valueW + 6f, y + h + 27f * 0.8f)
                h += 27f + 5f
                val delta = layout(lead.line.text, paint(10.5f, regular, ink.t2), w, 2)
                at(c, delta, x, y + h)
                h += delta.height + 8f
            }
            if (n.lines.isNotEmpty() || n.more > 0) h += lines(c, x, y + h, w, n.lines, n.more, 11f, quietText = true, dot = false)
            return h
        }

        private fun flow(c: Canvas?, top: Float, flow: Card.Flow, last: Boolean): Float {
            var y = top + 11f
            y += label(c, PAD_SIDE, y, width, s(R.string.card_flow), Format.length(flow.totalMs))
            val total = flow.totalMs.toFloat()
            fun xOf(ms: Long) = PAD_SIDE + width * (ms / total)
            flow.ticks.forEach { t ->
                rect(c, xOf(t.ms), y, xOf(t.ms) + 1.6f, y + 9f, if (t.red) ink.rt else ink.t1)
            }
            val first = flow.parts.first()
            if (first.startMs > 0) rect(c, PAD_SIDE, y + 12f, xOf(first.startMs) - 2f, y + 18f, ink.s2)
            val titleP = paint(10.5f, medium, ink.t1)
            val clockP = paint(9.5f, regular, ink.t3, tabular = true)
            flow.parts.forEachIndexed { i, part ->
                val l = xOf(part.startMs)
                val r = xOf(part.endMs)
                rect(c, l, y + 12f, r - 2f, y + 18f, if (i % 2 == 0) ink.t2 else ink.t3)
                val room = (r - l - 4f).coerceAtLeast(1f)
                val t = TextUtils.ellipsize(part.title, titleP, room, TextUtils.TruncateAt.END).toString()
                val k = TextUtils.ellipsize(Format.clock(part.startMs), clockP, room, TextUtils.TruncateAt.END).toString()
                text(c, t, titleP, l, y + 21f + 10.5f * 0.95f)
                text(c, k, clockP, l, y + 21f + 10.5f * 1.15f + 9.5f * 0.95f)
            }
            y += 46f + 12f
            if (!last) {
                rect(c, PAD_SIDE, y, PAD_SIDE + width, y + HAIR, ink.line)
                y += HAIR
            }
            return y
        }

        private fun share(c: Canvas?, x: Float, y: Float, w: Float, card: Card): Float {
            var h = label(c, x, y, w, s(R.string.card_share), null)
            val gap = 1.5f
            val total = card.share.sumOf { maxOf(1, it.percent) }.toFloat()
            val room = w - gap * (card.share.size - 1)
            var at = x
            card.share.forEach { piece ->
                val pw = room * maxOf(1, piece.percent) / total
                rect(c, at, y + h, at + pw, y + h + 4f, ink.tones[(piece.tone - 1).coerceIn(0, 3)])
                at += pw + gap
            }
            h += 4f + 8f
            val colW = (w - 8f) / 2
            val lineH = 11f * 1.42f
            val nameP = paint(11f, regular, ink.t2)
            val pctP = paint(11f, medium, ink.t1, tabular = true)
            card.share.forEachIndexed { i, piece ->
                val cx = x + (i % 2) * (colW + 8f)
                val cy = y + h + (i / 2) * (lineH + 2f)
                val glyph = 11f * 1.05f
                mark(c, cx, cy + (lineH - glyph) / 2, glyph, ink.tones[(piece.tone - 1).coerceIn(0, 3)])
                val pct = " ${piece.percent}"
                val nameRoom = colW - glyph - 3f - pctP.measureText(pct)
                val name = TextUtils.ellipsize(piece.name, nameP, nameRoom.coerceAtLeast(1f), TextUtils.TruncateAt.END).toString()
                text(c, name, nameP, cx + glyph + 3f, cy + lineH - 11f * 0.38f)
                text(c, pct, pctP, cx + glyph + 3f + nameP.measureText(name), cy + lineH - 11f * 0.38f)
            }
            val rows = (card.share.size + 1) / 2
            h += rows * lineH + (rows - 1) * 2f
            return h
        }

        /** "회의록에 있는 것만 · 작은 숫자는 녹음 위치" and the brand, at the bottom. */
        fun foot(c: Canvas) {
            val base = HEIGHT - PAD_BOTTOM - 4f
            val p = paint(9f, regular, ink.t3)
            text(c, s(R.string.card_foot), p, PAD_SIDE, base)
            val brand = paint(10f, bold, ink.t2)
            val name = s(R.string.app_name)
            val nameW = brand.measureText(name)
            text(c, name, brand, PAD_SIDE + width - nameW, base)
            mark(c, PAD_SIDE + width - nameW - 5f - 13f, base - 10.5f, 13f, ink.t2)
        }
    }
}
