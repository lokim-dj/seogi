package io.github.lokimdj.seogi.data

import java.time.Instant
import java.time.ZoneId
import java.time.format.TextStyle
import java.util.Locale

/**
 * What the phone sends of a meeting (issue #240): a plain text to paste into
 * a chat. Taken from the minutes on the phone as they stand with every
 * change made on either side ([Edits.overlay]), so it needs no network.
 * No timestamps and no quotes: those are for checking, not for the reader of
 * a chat. A line the checks doubt says "확인 필요" beside it, never as fact.
 */
object Summary {
    /** The words of the text, from the app's strings. */
    data class Words(
        /** "할 일", for tasks whose group has no title. */
        val tasks: String,
        /** "끝남", beside a ticked task. */
        val done: String,
        /** "확인 필요", beside a line the checks doubt. */
        val check: String,
        /** "%d분" … the length as the screens say it. */
        val length: (Long) -> String,
    )

    /**
     * Whether the meeting has minutes to send: `회의.json` came, and it holds
     * something more than a transcript. Without minutes there is no
     * "보내기".
     */
    fun hasMinutes(doc: MeetingDoc?): Boolean =
        doc != null && (
            doc.summary.isNotBlank() || doc.tasks.isNotEmpty() || doc.story.isNotEmpty() ||
                doc.sections.any { it.entries.isNotEmpty() }
            )

    /** "2026년 11월 27일 (금) 10:00". */
    fun day(epochMs: Long, zone: ZoneId): String {
        val t = Instant.ofEpochMilli(epochMs).atZone(zone)
        val weekday = t.dayOfWeek.getDisplayName(TextStyle.SHORT, Locale.KOREAN)
        return "%d년 %d월 %d일 (%s) %d:%02d".format(t.year, t.monthValue, t.dayOfMonth, weekday, t.hour, t.minute)
    }

    /**
     * The text: the title, the day and length, the one-line summary, the
     * tasks by group (ours, then theirs, as the minutes wrote them), what was
     * decided, and what is still open. A part the minutes have nothing for is
     * left out.
     */
    fun text(title: String, startedAtMs: Long, durationMs: Long, doc: MeetingDoc, zone: ZoneId, words: Words): String {
        val out = StringBuilder()
        out.append(title.trim()).append('\n')
        val meta = listOfNotNull(
            startedAtMs.takeIf { it > 0 }?.let { day(it, zone) },
            durationMs.takeIf { it > 0 }?.let(words.length),
        )
        if (meta.isNotEmpty()) out.append(meta.joinToString(" · ")).append('\n')
        if (doc.summary.isNotBlank()) out.append('\n').append(doc.summary.trim()).append('\n')

        doc.taskGroups.filter { it.entries.isNotEmpty() }.forEach { group ->
            out.append('\n').append(group.title ?: words.tasks).append('\n')
            group.entries.forEach { e ->
                val notes = listOfNotNull(
                    e.owner.trim().takeIf { it.isNotEmpty() && !it.startsWith("화자") },
                    e.due.trim().takeIf { it.isNotEmpty() },
                    words.done.takeIf { e.done },
                    words.check.takeIf { e.needsCheck },
                )
                out.append(line(e.text, notes))
            }
        }
        val items = doc.sections.filter { it.kind == "items" && it.entries.isNotEmpty() }
        (items.filter(Headings::isDecisions) + items.filter(Headings::isOpen)).forEach { s ->
            out.append('\n').append(s.title.trim()).append('\n')
            s.entries.forEach { e -> out.append(line(e.text, listOfNotNull(words.check.takeIf { e.needsCheck }))) }
        }
        return out.toString().trimEnd() + "\n"
    }

    private fun line(text: String, notes: List<String>): String {
        val said = text.trim()
        return if (notes.isEmpty()) "- $said\n" else "- $said (${notes.joinToString(" · ")})\n"
    }
}

/**
 * What a section's heading says it holds, the same rules as `isDecisions`
 * and `isOpen` in the computer's `src/seogi/lib/card.ts`.
 */
object Headings {
    /**
     * A heading that says its lines are not settled: "아직 안 정한 것",
     * "결정 보류", "결정할 것", "합의 안 된 것", "결정 전", "미정". "안"
     * counts only as its own word: "제안한 것", "안내한 것" are settled.
     */
    private val NOT_SETTLED =
        Regex("""보류|할\s*것|(?:^|\s)(?:안|못)\s*(?:된|한|정한|정해진)(?:\s|$)|않은|정하지|미정|아직|(?:결정|합의|확정)\s*전""")
    private val SETTLED = Regex("결정|정한|합의|약속한|확정")

    fun isOpen(s: MeetingDoc.Section): Boolean = s.key == "open" || NOT_SETTLED.containsMatchIn(s.title)

    fun isDecisions(s: MeetingDoc.Section): Boolean =
        !isOpen(s) && (s.key == "decisions" || SETTLED.containsMatchIn(s.title))
}
