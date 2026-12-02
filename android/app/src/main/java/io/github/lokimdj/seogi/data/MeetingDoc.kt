package io.github.lokimdj.seogi.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/**
 * `회의.json`, written by the computer in each meeting's Drive folder: what
 * the phone reads of a meeting (format in `docs/drive-folder.md`). Fields are
 * only ever added there, so unknown ones are ignored here and every field
 * has a default.
 */
@Serializable
data class MeetingDoc(
    val format: Int = 1,
    val id: String = "",
    val title: String = "",
    @SerialName("started_at_ms") val startedAtMs: Long = 0,
    @SerialName("duration_ms") val durationMs: Long = 0,
    val origin: String = "",
    val audio: Audio = Audio(),
    val kind: String = "",
    val summary: String = "",
    val tasks: List<Entry> = emptyList(),
    val story: List<StoryPart> = emptyList(),
    val sections: List<Section> = emptyList(),
    @SerialName("marks_ms") val marksMs: List<Long> = emptyList(),
    /** Changes made before this (ms since 1970) were for a transcript or minutes since replaced. */
    @SerialName("edits_since") val editsSince: Long = 0,
    /** False for words brought in without times (#216): the lines' times only keep them in order. */
    val timed: Boolean = true,
    val speakers: List<Speaker> = emptyList(),
    val lines: List<Line> = emptyList(),
) {
    @Serializable
    data class Audio(val file: String = "", val sha256: String = "", @SerialName("in_folder") val inFolder: Boolean = false)

    @Serializable
    data class Source(val ms: Long = 0, val quote: String = "")

    /** A task, or a line of another section. */
    @Serializable
    data class Entry(
        val id: String = "",
        val text: String = "",
        val owner: String = "",
        val due: String = "",
        val done: Boolean = false,
        @SerialName("needs_check") val needsCheck: Boolean = false,
        val added: Boolean = false,
        val sources: List<Source> = emptyList(),
    )

    @Serializable
    data class StoryPart(val title: String = "", val text: String = "", val sources: List<Source> = emptyList())

    /** `kind`: `tasks`, `items` or `quotes`. */
    @Serializable
    data class Section(
        val key: String = "",
        val title: String = "",
        val kind: String = "",
        val entries: List<Entry> = emptyList(),
    )

    @Serializable
    data class Speaker(val id: Int = 0, val name: String = "")

    @Serializable
    data class Line(@SerialName("start_ms") val startMs: Long = 0, @SerialName("end_ms") val endMs: Long = 0, val speaker: Int? = null, val text: String = "")

    /** A group of tasks as shown: its title, or null when the heading "할 일" says it all. */
    data class TaskGroup(val title: String?, val entries: List<Entry>)

    /**
     * The tasks in the groups the minutes wrote them in, in their order
     * ("우리 할 일", then "상대 할 일"), as the computer shows them (issue
     * #170). A group's title is shown when there is more than one, or when
     * the only one says whose tasks they are ("우리 할 일"), the same rule as
     * `titleNeeded` in the computer's `src/seogi/lib/tasks.ts`. Without
     * sections (an older `회의.json`), all tasks in one group.
     */
    val taskGroups: List<TaskGroup>
        get() {
            val groups = sections.filter { it.kind == "tasks" }
            if (groups.isEmpty()) return listOf(TaskGroup(null, tasks))
            return groups.map { s ->
                val shown = groups.size > 1 || namesASide(s.title)
                TaskGroup(if (shown) s.title.ifBlank { null } else null, s.entries)
            }
        }

    /** The sections that are not tasks: they go under "자세히". */
    val otherSections: List<Section> get() = sections.filter { it.kind != "tasks" && it.entries.isNotEmpty() }

    /** A speaker's name as the computer last wrote it; null when it has none. */
    fun speakerName(id: Int?): String? =
        id?.let { n -> speakers.firstOrNull { it.id == n }?.name?.takeIf { it.isNotBlank() } }

    companion object {
        /** A title that says whose tasks they are, as `sideOf` in the computer's `src/seogi/lib/tasks.ts`. */
        private val SIDE_TITLE = Regex("^(?:우리|저희|고객|상대\\s*업체|상대방|상대|업체)(?:\\s*(?:쪽|측))?\\s*(?:숙제|할\\s*일)$")

        fun namesASide(title: String): Boolean = SIDE_TITLE.matches(title.trim())

        private val json = Json { ignoreUnknownKeys = true; coerceInputValues = true; isLenient = true }

        private val UNNAMED = Regex("""^화자 (\d+)$""")

        /**
         * The number of a speaker the computer could not name: it stores the
         * name "화자 N" (#197), which the screens show as "말한 사람 N", as
         * the computer does. Null for a name the user gave.
         */
        fun unnamedNumber(name: String): Int? = UNNAMED.find(name)?.groupValues?.get(1)?.toIntOrNull()

        /** Null when the text is not a meeting the phone can read. */
        fun parse(text: String): MeetingDoc? =
            runCatching { json.decodeFromString(serializer(), text) }.getOrNull()?.takeIf { it.id.isNotEmpty() }
    }
}
