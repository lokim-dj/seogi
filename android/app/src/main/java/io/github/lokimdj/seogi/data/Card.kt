package io.github.lokimdj.seogi.data

/**
 * The one-page summary ("한 장 요약", issue #240): what the card shows, the
 * same as the computer's 4:5 picture (`src/seogi/lib/card.ts`), taken from
 * the minutes on the phone as they stand with every change made on either
 * side. Nothing is made up: a part the minutes have nothing for is left
 * out, a line the checks doubt is not set down as a fact but goes to
 * "확인 필요", and every line keeps the moment of the recording it rests on.
 *
 * `회의.json` carries a little less than the computer has: no customer and
 * no reason a line is doubted, so the card has no sub-title and its
 * "확인 필요" lines no reason; who talked how much is measured from the
 * lines, as the computer's `talk.rs` does.
 */
data class Card(
    val title: String,
    /** The kind of minutes (the template's name). */
    val kind: String?,
    val startedAtMs: Long,
    val durationMs: Long,
    val people: List<Person>,
    /** Every line to be checked, shown or not. */
    val checkCount: Int,
    val checks: Part?,
    val decisions: Part?,
    val numbers: Numbers?,
    /** At most two groups of tasks: ours, then theirs. */
    val tasks: List<Part>,
    val flow: Flow?,
    /** Who talked how much; empty when fewer than two talked. */
    val share: List<Share>,
) {
    data class Line(
        val text: String,
        /** Where in the recording it was said; null when the minutes cite none. */
        val ms: Long?,
        /** Who and by when, for a task. */
        val note: String,
        /** Its time is drawn in red. */
        val doubted: Boolean,
        /** A task the card cannot vouch for: marked "확인 필요" where it stands. */
        val flagged: Boolean = false,
        /** A task ticked done, on either side. */
        val done: Boolean = false,
    )

    data class Part(val title: String, val lines: List<Line>, val more: Int)

    data class Lead(val value: String, val unit: String, val line: Line)

    data class Numbers(val lead: Lead?, val lines: List<Line>, val more: Int)

    data class FlowPart(val title: String, val startMs: Long, val endMs: Long)

    data class Tick(val ms: Long, val red: Boolean)

    data class Flow(val parts: List<FlowPart>, val totalMs: Long, val ticks: List<Tick>)

    /** A speaker, with their tone (1 … 4). */
    data class Person(val name: String, val tone: Int?)

    data class Share(val name: String, val tone: Int, val percent: Int)

    /** How many lines each part may take at most. */
    data class Room(val decisions: Int, val numbers: Int, val tasks: Int, val checks: Int)

    /** What the card needs from the app's words. */
    data class Words(
        val untitled: String,
        /** "할 일", for a group of tasks without a title. */
        val tasks: String,
        /** A speaker's name as shown ("화자 2" → "말한 사람 2"). */
        val speaker: (String) -> String,
    )

    companion object {
        private val ROOM = Room(decisions = 4, numbers = 3, tasks = 3, checks = 3)

        /**
         * The room after `fit` steps down, for when long lines do not fit:
         * each step takes a line from the part that has the most, never
         * below one; at the same count tasks give first, then decisions,
         * numbers, checks.
         */
        fun roomAt(fit: Int): Room {
            val r = intArrayOf(ROOM.tasks, ROOM.decisions, ROOM.numbers, ROOM.checks)
            repeat(fit.coerceAtLeast(0)) {
                var most = 0
                for (i in 1 until r.size) if (r[i] > r[most]) most = i
                if (r[most] <= 1) return@repeat
                r[most] -= 1
            }
            return Room(tasks = r[0], decisions = r[1], numbers = r[2], checks = r[3])
        }

        /** How many steps down there are: `fit` runs from 0 to this less one. */
        val FIT_STEPS: Int = (ROOM.decisions - 1) + (ROOM.numbers - 1) + (ROOM.tasks - 1) + (ROOM.checks - 1) + 1

        const val TITLE_MAX = 34
        const val LINE_MAX = 64

        /** `text` cut to `max` letters with "…", on a word's end when one is near. */
        fun shorten(text: String, max: Int): String {
            val letters = text.trim().codePoints().toArray()
            if (letters.size <= max) return String(letters, 0, letters.size)
            val cut = String(letters, 0, max - 1)
            val space = cut.lastIndexOf(' ')
            val kept = if (space >= max * 0.6) cut.substring(0, space) else cut
            return kept.replace(Regex("""[\s,.·:;-]+$"""), "") + "…"
        }

        private fun tidy(text: String) = shorten(text.replace(Regex("""\.\s*$"""), ""), LINE_MAX)

        private fun firstMs(e: MeetingDoc.Entry): Long? = e.sources.minOfOrNull { it.ms }

        private val MONEY = Regex("""(?=\d)(?:\d[\d,]*(?:\.\d+)?\s*(?:억|천만|만|천)\s*)*(?:\d[\d,]*(?:\.\d+)?\s*)?원""")
        private const val MONEY_SPAN = 500
        private val PER = Regex("""(?:평|㎡|m²|제곱미터|미터|m|개|장|대|명|시간|일|롤|박스)\s*당|단가""")
        private val RANGE = Regex("""\d\s*(?:(?:억|천만|만|천)\s*)?(?:~|∼|〜|–|—|-|부터)\s*\d""")
        private val TOTAL = Regex("""예산|총액|총\s*공사비|전체\s*(?:금액|공사비)|합계""")
        private val AMOUNT = Regex("""\d[\d,]*(?:\.\d+)?\s*(?:억|천만|만\s*원|만원|천\s*원|원|mm|밀리|cm|센티|미터|m²|㎡|평|%|퍼센트)""")
        private val NOT_FIGURES = Regex("우려|걱정|요청|바람|희망|리스크|위험|논의|용건|이야기")
        private val FIGURES = Regex("예산|금액|비용|견적|자재|사양|치수|규격|현장|일정")
        private val BUDGET = Regex("예산|금액|비용")

        /**
         * The one amount of money a line says, split for drawing large:
         * "1억 2천만 원" → "1억 2천" + "만 원". None for no amount, more
         * than one, or a range.
         */
        fun moneyOf(said: String): Pair<String, String>? {
            val text = said.take(MONEY_SPAN)
            if (RANGE.containsMatchIn(text)) return null
            val found = MONEY.findAll(text).toList()
            if (found.size != 1) return null
            val parts = Regex("""(\d[\d,]*(?:\.\d+)?)\s*(억|천만|만|천)?""").findAll(found[0].value)
                .map { grouped(it.groupValues[1]) to it.groupValues[2] }.toList()
            val (lastDigits, lastUnit) = parts.last()
            val (inValue, unit) = when (lastUnit) {
                "천만" -> "천" to "만 원"
                "천" -> "천" to "원"
                "" -> "" to "원"
                else -> "" to "$lastUnit 원"
            }
            val value = (parts.dropLast(1).map { (d, u) -> "$d$u" } + "$lastDigits$inValue").joinToString(" ")
            return value to unit
        }

        /** "4500" → "4,500". */
        private fun grouped(digits: String): String {
            val plain = digits.replace(",", "")
            val whole = plain.substringBefore('.')
            val part = plain.substringAfter('.', "")
            val withCommas = whole.reversed().chunked(3).joinToString(",").reversed()
            return if (part.isNotEmpty()) "$withCommas.$part" else withCommas
        }

        private fun isFigures(s: MeetingDoc.Section) =
            s.kind == "items" && !Headings.isOpen(s) && !Headings.isDecisions(s) &&
                !NOT_FIGURES.containsMatchIn(s.title) &&
                (s.key in setOf("budget", "materials", "site", "schedule") || FIGURES.containsMatchIn(s.title))

        private fun isBudget(s: MeetingDoc.Section) = s.key == "budget" || BUDGET.containsMatchIn(s.title)

        private val SIDE_US = Regex("""^(?:우리|저희)(?:\s*(?:쪽|측))?\s*(?:숙제|할\s*일)$""")
        private val SIDE_THEM = Regex("""^(?:고객|상대\s*업체|상대방|상대|업체)(?:\s*(?:쪽|측))?\s*(?:숙제|할\s*일)$""")

        /** 0 for our tasks, 1 for the other side's, 2 for a group that says neither. */
        private fun sideRank(title: String) = when {
            SIDE_US.matches(title.trim()) -> 0
            SIDE_THEM.matches(title.trim()) -> 1
            else -> 2
        }

        /** A speaker's id → tone (1 … 4), as `speakerTones` in the computer's `speakers.ts`. */
        fun tones(ids: List<Int>, order: List<Int>): Map<Int, Int> {
            val meets = HashMap<Pair<Int, Int>, Int>()
            for (i in 1 until order.size) {
                val a = order[i - 1]
                val b = order[i]
                if (a == b) continue
                val key = minOf(a, b) to maxOf(a, b)
                meets[key] = (meets[key] ?: 0) + 1
            }
            fun met(a: Int, b: Int) = meets[minOf(a, b) to maxOf(a, b)] ?: 0
            val tones = LinkedHashMap<Int, Int>()
            ids.distinct().sorted().forEachIndexed { rank, id ->
                if (rank < 4) {
                    tones[id] = rank + 1
                    return@forEachIndexed
                }
                var best = rank % 4 + 1
                var fewest = Int.MAX_VALUE
                for (tone in 1..4) {
                    val count = tones.entries.filter { it.value == tone }.sumOf { met(id, it.key) }
                    if (count < fewest) {
                        fewest = count
                        best = tone
                    }
                }
                tones[id] = best
            }
            return tones
        }

        /**
         * Each speaker's share of the talking in whole percents that add up
         * to 100, the largest remainders rounded up, most talk first, as
         * `shareBar` in the computer's `speakers.ts`.
         */
        fun shareOf(talk: List<Pair<Int, Long>>): List<Pair<Int, Int>> {
            val spoke = talk.filter { it.second > 0 }
            val total = spoke.sumOf { it.second }
            if (total == 0L) return emptyList()
            val exact = spoke.map { it.second * 100.0 / total }
            val percent = exact.map { kotlin.math.floor(it).toInt() }.toMutableList()
            var left = 100 - percent.sum()
            for (i in exact.indices.sortedByDescending { exact[it] - kotlin.math.floor(exact[it]) }) {
                if (left <= 0) break
                percent[i] += 1
                left -= 1
            }
            return spoke.indices.sortedByDescending { spoke[it].second }.map { spoke[it].first to percent[it] }
        }

        /** What the card shows for `doc`, titled `title`; `fit` steps down how many lines each part takes. */
        fun of(title: String, doc: MeetingDoc, words: Words, fit: Int = 0): Card {
            val room = roomAt(fit)
            val timed = doc.timed
            fun at(e: MeetingDoc.Entry) = if (timed) firstMs(e) else null
            val sections = doc.sections.ifEmpty {
                listOf(MeetingDoc.Section(key = "actions", title = "", kind = "tasks", entries = doc.tasks))
            }

            // People: the speakers who spoke, in their tones.
            val order = doc.lines.mapNotNull { it.speaker }.filter { it != 0 }
            val toneOf = tones(doc.speakers.map { it.id } + order, order)
            val spoke = order.toSet()
            fun nameOf(id: Int) = words.speaker(doc.speakerName(id) ?: "화자 $id")
            val people = doc.speakers.filter { it.id in spoke }.map { Person(nameOf(it.id), toneOf[it.id]) }

            // What the checks doubt, in the order of the recording.
            val toCheck = sections.flatMap { s -> s.entries.filter { it.needsCheck } }.sortedBy { firstMs(it) ?: 0 }
            fun part(title: String, items: List<MeetingDoc.Entry>, room: Int, line: (MeetingDoc.Entry) -> Line) =
                if (items.isEmpty()) null else Part(title, items.take(room).map(line), (items.size - room).coerceAtLeast(0))
            val checks = part("", toCheck, room.checks) { Line(tidy(it.text), at(it), "", doubted = true) }

            // Decisions: only the ones the checks did not doubt.
            val decisionSection = sections.firstOrNull { it.kind == "items" && Headings.isDecisions(it) }
            val decided = decisionSection?.entries.orEmpty().filter { !it.needsCheck }
            val decisions = decisionSection?.let { s ->
                part(s.title, decided, room.decisions) { Line(tidy(it.text), at(it), "", doubted = false) }
            }

            // Numbers: lines that carry an amount, from the parts that hold figures.
            val numberSections = sections.filter(::isFigures)
            val budget = numberSections.firstOrNull(::isBudget)
            val leadEntry = budget?.entries?.firstOrNull {
                !it.needsCheck && TOTAL.containsMatchIn(it.text) && !PER.containsMatchIn(it.text) && moneyOf(it.text) != null
            }
            val lead = leadEntry?.let { e ->
                moneyOf(e.text)?.let { (value, unit) -> Lead(value, unit, Line(tidy(e.text), at(e), "", doubted = false)) }
            }
            val amounts = numberSections.flatMap { it.entries }
                .filter { it !== leadEntry && !it.needsCheck && AMOUNT.containsMatchIn(it.text) }
                .distinctBy { it.text }
                .sortedBy { firstMs(it) ?: 0 }
            val numberRoom = if (lead != null) room.numbers - 1 else room.numbers
            val numbers = if (lead != null || amounts.isNotEmpty()) {
                Numbers(
                    lead,
                    amounts.take(numberRoom).map { Line(tidy(it.text), at(it), "", doubted = false) },
                    (amounts.size - numberRoom).coerceAtLeast(0),
                )
            } else {
                null
            }

            // Tasks: ours first, then the other side's; at most two groups.
            val groups = sections.withIndex()
                .filter { it.value.kind == "tasks" && it.value.entries.isNotEmpty() }
                .sortedWith(compareBy<IndexedValue<MeetingDoc.Section>>({ sideRank(it.value.title) }, { it.index }))
                .map { it.value }
                .take(2)
            val tasks = groups.mapNotNull { s ->
                part(s.title.trim().ifEmpty { words.tasks }, s.entries.filter { !it.needsCheck }, room.tasks) { e ->
                    val flagged = firstMs(e) == null
                    val owner = e.owner.trim().takeIf { it.isNotEmpty() && !it.startsWith("화자") }
                    Line(
                        tidy(e.text), at(e), listOfNotNull(owner, e.due.trim().ifEmpty { null }).joinToString(" · "),
                        doubted = flagged, flagged = flagged, done = e.done,
                    )
                }
            }
            val flaggedTasks = groups.flatMap { it.entries }.count { !it.needsCheck && firstMs(it) == null }

            // The flow: the story parts with a title and a moment; fewer than two say nothing.
            val total = doc.durationMs.coerceAtLeast(1)
            val starts = doc.story
                .filter { it.title.isNotBlank() && it.sources.isNotEmpty() }
                .map { FlowPart(it.title.trim(), it.sources.minOf { s -> s.ms }, 0) }
                .filter { it.startMs < total }
                .sortedBy { it.startMs }
                .fold(mutableListOf<FlowPart>()) { acc, p -> if (acc.isEmpty() || p.startMs > acc.last().startMs) acc += p; acc }
            val flow = if (timed && starts.size >= 2) {
                Flow(
                    starts.mapIndexed { i, p -> p.copy(endMs = starts.getOrNull(i + 1)?.startMs ?: total) },
                    total,
                    (decided.map { Tick(at(it) ?: -1, false) } + toCheck.map { Tick(at(it) ?: -1, true) })
                        .filter { it.ms in 0..total }
                        .sortedBy { it.ms },
                )
            } else {
                null
            }

            // Who talked how much, measured from the lines.
            val talk = LinkedHashMap<Int, Long>()
            doc.lines.forEach { l ->
                val id = l.speaker ?: 0
                if (id != 0 && l.endMs > l.startMs) talk[id] = (talk[id] ?: 0L) + (l.endMs - l.startMs)
            }
            val pieces = if (timed) shareOf(talk.toList()) else emptyList()
            val share = if (pieces.size >= 2) pieces.map { (id, pct) -> Share(nameOf(id), toneOf[id] ?: 1, pct) } else emptyList()

            return Card(
                title = shorten(title.trim().ifEmpty { words.untitled }, TITLE_MAX),
                kind = doc.kind.trim().ifEmpty { null },
                startedAtMs = doc.startedAtMs,
                durationMs = doc.durationMs,
                people = people,
                checkCount = toCheck.size + flaggedTasks,
                checks = checks,
                decisions = decisions,
                numbers = numbers,
                tasks = tasks,
                flow = flow,
                share = share,
            )
        }
    }
}

/**
 * Whether a picture already drawn may be sent (issue #240): only when it was
 * drawn from the card the minutes make now. Minutes written again, a task
 * ticked or a speaker named on either side make another card, and the old
 * picture is not sent: it is drawn again, and until it is (or when it cannot
 * be) only the text can be chosen. The computer's `한 장 요약.png` is never
 * taken from Drive: it is made only when someone saves it there and may be
 * older than the minutes.
 */
object SharePicture {
    fun fresh(drawnFrom: Card?, now: Card?): Boolean = drawnFrom != null && now != null && drawnFrom == now
}
