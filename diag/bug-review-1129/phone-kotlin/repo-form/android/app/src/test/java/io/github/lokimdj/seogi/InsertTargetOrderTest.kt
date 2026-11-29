package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.dictation.InnerField
import io.github.lokimdj.seogi.dictation.InsertTarget
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * #92 follow-up: a note with a title field. The user types the title (its
 * focus event makes it the remembered field), then taps the body: the input
 * focus goes to the ScrollView around the body's EditText, which sends no
 * event of its own (#92), so `last` stays the title. Dictation then types into
 * the title (and moves the cursor there), not the body the user is in.
 */
class InsertTargetOrderTest {
    data class Node(val name: String, val editable: Boolean, val kids: List<Node> = emptyList(), val focused: Boolean = false, val cursor: Boolean = false)

    @Test fun theFieldInsideTheFrameTheUserJustTappedWinsOverAnOlderRememberedOne() {
        val title = Node("title EditText", editable = true, cursor = true)
        val body = Node("body EditText", editable = true, cursor = true)
        val scroll = Node("body ScrollView (input focus)", editable = false, kids = listOf(body))
        val inside = { n: Node -> InnerField.pick(n, { it.kids }, { it.editable }, { it.focused }, { it.cursor }) }

        val choice = InsertTarget.pick(
            focused = scroll, remembered = title,
            editable = { it.editable }, onScreen = { true }, inside = inside,
        )
        println("chosen: ${choice.field?.name} refocus=${choice.refocus} (${choice.why})")
        assertEquals(body, choice.field)
    }
}
