package io.github.lokimdj.seogi

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** The phone's own words (#197): plain Korean, particles set as Korean sets them. */
class PhoneWordsTest {
    private val strings = File("src/main/res/values/strings.xml").readText()

    private fun value(name: String) =
        Regex("""<string name="$name">(.*?)</string>""").find(strings)?.groupValues?.get(1) ?: error("no string $name")

    @Test fun aParticleSticksToTheUnitBeforeIt() {
        val loose = Regex("""(MB|GB|KB|%\d\${'$'}d) (을|를|이|가|은|는|도|로|으로)(?=[ .,)]|$)""")
        val found = Regex("""<string name="[^"]+">(.*?)</string>""").findAll(strings).map { it.groupValues[1] }.filter { loose.containsMatchIn(it) }.toList()
        assertTrue("loose particles: $found", found.isEmpty())
    }

    @Test fun noWordsTheUserDoesNotKnow() {
        val found = listOf("이슈", "kbps", "AAC", "모노").filter { strings.contains(it) }
        assertTrue("words: $found", found.isEmpty())
    }

    @Test fun aNamelessSpeakerIsCalledAsOnTheComputer() {
        assertTrue(value("m_speaker_n").startsWith("말한 사람"))
    }

    /** #197 review: the computer stores an unnamed speaker as "화자 N"; the phone shows it as the computer does. */
    @Test fun theComputersDefaultNameIsReadAsUnnamed() {
        assertEquals(3, io.github.lokimdj.seogi.data.MeetingDoc.unnamedNumber("화자 3"))
        assertEquals(null, io.github.lokimdj.seogi.data.MeetingDoc.unnamedNumber("가"))
        assertEquals(null, io.github.lokimdj.seogi.data.MeetingDoc.unnamedNumber("화자 3님"))
    }
}
