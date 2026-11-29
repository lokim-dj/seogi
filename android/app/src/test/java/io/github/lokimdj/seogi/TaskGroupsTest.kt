package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.data.Edit
import io.github.lokimdj.seogi.data.Edits
import io.github.lokimdj.seogi.data.MeetingDoc
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Issue #170: the tasks in the groups the minutes wrote them in, as the computer shows them. */
class TaskGroupsTest {
    private val vendor = MeetingDoc.parse(
        """{"id":"m",
           "tasks":[{"id":"a","text":"견적 보내기"},{"id":"b","text":"자료 주기"}],
           "sections":[
             {"key":"ours","title":"우리 할 일","kind":"tasks","entries":[{"id":"a","text":"견적 보내기"}]},
             {"key":"theirs","title":"상대 할 일","kind":"tasks","entries":[{"id":"b","text":"자료 주기"}]},
             {"key":"agreed","title":"합의한 것","kind":"items","entries":[{"id":"c","text":"다음 주 화요일"}]},
             {"key":"later","title":"나중 할 일","kind":"tasks","entries":[]}
           ]}""",
    )!!

    @Test fun eachGroupHasItsTitleAndOnlyItsTasksInOrder() {
        val groups = vendor.taskGroups
        assertEquals(listOf("우리 할 일", "상대 할 일", "나중 할 일"), groups.map { it.title })
        assertEquals(listOf("a"), groups[0].entries.map { it.id })
        assertEquals(listOf("b"), groups[1].entries.map { it.id })
        // An empty group is still shown, as empty.
        assertTrue(groups[2].entries.isEmpty())
        // The other sections stay under "자세히".
        assertEquals(listOf("합의한 것"), vendor.otherSections.map { it.title })
    }

    @Test fun aTickShowsInItsGroup() {
        val shown = Edits.overlay(vendor, mapOf("done:b" to Edit("done:b", JsonPrimitive(true), 1)))
        assertTrue(shown.taskGroups[1].entries.single().done)
    }

    /** One group called plainly "할 일" needs no title under the heading of the same words. */
    @Test fun aSinglePlainGroupHasNoTitle() {
        val doc = MeetingDoc.parse(
            """{"id":"m","tasks":[{"id":"a","text":"보내기"}],
               "sections":[{"key":"actions","title":"할 일","kind":"tasks","entries":[{"id":"a","text":"보내기"}]}]}""",
        )!!
        assertNull(doc.taskGroups.single().title)
        assertEquals(listOf("a"), doc.taskGroups.single().entries.map { it.id })
    }

    /** A single group that says whose tasks they are keeps its title. */
    @Test fun aSingleSideGroupKeepsItsTitle() {
        val doc = MeetingDoc.parse(
            """{"id":"m","tasks":[{"id":"a","text":"보내기"}],
               "sections":[{"key":"ours","title":"우리 할 일","kind":"tasks","entries":[{"id":"a","text":"보내기"}]}]}""",
        )!!
        assertEquals("우리 할 일", doc.taskGroups.single().title)
    }

    /** A single group named by the template ("액션 아이템") gets no second heading, as on the computer. */
    @Test fun aSingleTemplateGroupHasNoTitle() {
        val doc = MeetingDoc.parse(
            """{"id":"m","tasks":[{"id":"a","text":"보내기"}],
               "sections":[{"key":"actions","title":"액션 아이템","kind":"tasks","entries":[{"id":"a","text":"보내기"}]}]}""",
        )!!
        assertNull(doc.taskGroups.single().title)
    }

    /** An older 회의.json without sections: every task in one untitled group, as before. */
    @Test fun withoutSectionsAllTasksInOneGroup() {
        val doc = MeetingDoc.parse("""{"id":"m","tasks":[{"id":"a","text":"보내기"},{"id":"b","text":"받기"}]}""")!!
        val group = doc.taskGroups.single()
        assertNull(group.title)
        assertEquals(listOf("a", "b"), group.entries.map { it.id })
    }
}
