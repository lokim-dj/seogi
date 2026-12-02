package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.data.Card
import io.github.lokimdj.seogi.data.Edit
import io.github.lokimdj.seogi.data.Edits
import io.github.lokimdj.seogi.data.MeetingDoc
import io.github.lokimdj.seogi.data.SharePicture
import io.github.lokimdj.seogi.data.Summary
import io.github.lokimdj.seogi.ui.Format
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.ZoneId

/** Issue #240: what "보내기" sends of a meeting. */
class SummaryTest {
    private val seoul = ZoneId.of("Asia/Seoul")

    // 2026-11-27 (금) 10:00 in Seoul, 59 minutes.
    private val doc = MeetingDoc.parse(
        """{"id":"m","title":"견적 회의","started_at_ms":1795741200000,"duration_ms":3540000,"kind":"상담",
           "summary":"욕실 견적과 일정을 정했다.",
           "tasks":[{"id":"a","text":"견적서 보내기","owner":"가","due":"금요일","sources":[{"ms":61000,"quote":"견적서는 금요일까지"}]},
                    {"id":"b","text":"샘플 고르기","done":true,"sources":[{"ms":90000,"quote":"샘플"}]}],
           "story":[{"title":"인사","text":"…","sources":[{"ms":0,"quote":"안녕하세요"}]},
                    {"title":"견적","text":"…","sources":[{"ms":600000,"quote":"견적"}]}],
           "sections":[
             {"key":"ours","title":"우리 할 일","kind":"tasks","entries":[{"id":"a","text":"견적서 보내기","owner":"가","due":"금요일","sources":[{"ms":61000,"quote":"견적서는 금요일까지"}]}]},
             {"key":"theirs","title":"고객 할 일","kind":"tasks","entries":[{"id":"b","text":"샘플 고르기","done":true,"sources":[{"ms":90000,"quote":"샘플"}]}]},
             {"key":"decisions","title":"결정한 것","kind":"items","entries":[
               {"id":"c","text":"타일은 무광으로","sources":[{"ms":700000,"quote":"무광"}]},
               {"id":"d","text":"공사는 12월 첫 주","needs_check":true,"sources":[{"ms":800000,"quote":"첫 주"}]}]},
             {"key":"budget","title":"예산","kind":"items","entries":[{"id":"e","text":"전체 예산 4500만 원","sources":[{"ms":300000,"quote":"4500"}]}]},
             {"key":"open","title":"아직 안 정한 것","kind":"items","entries":[{"id":"f","text":"조명 위치","sources":[]}]},
             {"key":"quotes","title":"남길 말","kind":"quotes","entries":[{"id":"g","text":"꼭 무광","sources":[{"ms":710000,"quote":"꼭 무광"}]}]}
           ],
           "speakers":[{"id":1,"name":"화자 1"},{"id":2,"name":"화자 2"}],
           "lines":[{"start_ms":0,"end_ms":60000,"speaker":1,"text":"안녕하세요"},
                    {"start_ms":60000,"end_ms":80000,"speaker":2,"text":"네"}]}""",
    )!!

    private val words = Summary.Words(tasks = "할 일", done = "끝남", check = "확인 필요", length = Format::length)
    private val cardWords = Card.Words(untitled = "제목 없는 녹음", tasks = "할 일") { name ->
        MeetingDoc.unnamedNumber(name)?.let { "말한 사람 $it" } ?: name
    }

    @Test fun theTextReadsTitleDaySummaryTasksDecisionsAndOpen() {
        val text = Summary.text("견적 회의", doc.startedAtMs, doc.durationMs, doc, seoul, words)
        assertEquals(
            """
            견적 회의
            2026년 11월 27일 (금) 10:00 · 59분

            욕실 견적과 일정을 정했다.

            우리 할 일
            - 견적서 보내기 (가 · 금요일)

            고객 할 일
            - 샘플 고르기 (끝남)

            결정한 것
            - 타일은 무광으로
            - 공사는 12월 첫 주 (확인 필요)

            아직 안 정한 것
            - 조명 위치

            """.trimIndent(),
            text,
        )
    }

    @Test fun theTextHasNoTimesNorQuotes() {
        val text = Summary.text("견적 회의", doc.startedAtMs, doc.durationMs, doc, seoul, words)
        assertFalse(text.contains("0:01:01"))
        assertFalse(text.contains("「"))
        assertFalse(text.contains("견적서는 금요일까지"))
        // Neither a budget line nor quotes kept for the record: only what the issue lists.
        assertFalse(text.contains("4500"))
        assertFalse(text.contains("꼭 무광"))
    }

    @Test fun changesOnThePhoneShowInTheText() {
        val ticked = Edits.overlay(doc, mapOf("done:a" to Edit("done:a", JsonPrimitive(true), 1)))
        val text = Summary.text("견적 회의", doc.startedAtMs, doc.durationMs, ticked, seoul, words)
        assertTrue(text.contains("- 견적서 보내기 (가 · 금요일 · 끝남)"))
    }

    @Test fun onlyMinutesCanBeSent() {
        assertFalse(Summary.hasMinutes(null))
        // A meeting with a transcript and no minutes yet.
        val bare = MeetingDoc.parse("""{"id":"m","lines":[{"start_ms":0,"end_ms":1000,"speaker":1,"text":"네"}]}""")
        assertFalse(Summary.hasMinutes(bare))
        assertTrue(Summary.hasMinutes(doc))
    }

    @Test fun aGroupWithoutTitleIsUnderTasks() {
        val one = MeetingDoc.parse("""{"id":"m","summary":"짧게","tasks":[{"id":"a","text":"전화하기"}]}""")!!
        val text = Summary.text("통화", 0, 0, one, seoul, words)
        assertEquals("통화\n\n짧게\n\n할 일\n- 전화하기\n", text)
    }

    @Test fun theCardTakesWhatTheComputersCardTakes() {
        val card = Card.of("견적 회의", doc, cardWords)
        assertEquals("상담", card.kind)
        assertEquals(listOf("말한 사람 1", "말한 사람 2"), card.people.map { it.name })
        // Ours first, then the customer's.
        assertEquals(listOf("우리 할 일", "고객 할 일"), card.tasks.map { it.title })
        // A doubted decision is not set down as decided: it goes to 확인 필요.
        assertEquals(listOf("타일은 무광으로"), card.decisions!!.lines.map { it.text })
        assertEquals(listOf("공사는 12월 첫 주"), card.checks!!.lines.map { it.text })
        assertEquals(1, card.checkCount)
        // The budget drawn large.
        assertEquals("4,500" to "만 원", card.numbers!!.lead!!.let { it.value to it.unit })
        assertNotNull(card.flow)
        assertEquals(listOf(75, 25), card.share.map { it.percent })
    }

    @Test fun moneyIsReadOnlyWhenItIsOneAmount() {
        assertEquals("1억 2천" to "만 원", Card.moneyOf("총액 1억 2천만 원"))
        assertEquals("280" to "만 원", Card.moneyOf("280만 원"))
        assertNull(Card.moneyOf("4500~5000만원"))
        assertNull(Card.moneyOf("5000만 원에서 4500만 원으로"))
    }

    @Test fun anOldPictureIsNeverSent() {
        val drawn = Card.of("견적 회의", doc, cardWords)
        // The same minutes: the picture drawn from them stands.
        assertTrue(SharePicture.fresh(drawn, Card.of("견적 회의", doc, cardWords)))
        // A task ticked, on this phone or the computer.
        val ticked = Edits.overlay(doc, mapOf("done:a" to Edit("done:a", JsonPrimitive(true), 1)))
        assertFalse(SharePicture.fresh(drawn, Card.of("견적 회의", ticked, cardWords)))
        // A speaker named.
        val named = Edits.overlay(doc, mapOf("speaker:1" to Edit("speaker:1", JsonPrimitive("가"), 1)))
        assertFalse(SharePicture.fresh(drawn, Card.of("견적 회의", named, cardWords)))
        // The minutes written again.
        val rewritten = doc.copy(sections = doc.sections.map { s ->
            if (s.key == "decisions") s.copy(entries = s.entries.take(1).map { it.copy(text = "타일은 유광으로") }) else s
        })
        assertFalse(SharePicture.fresh(drawn, Card.of("견적 회의", rewritten, cardWords)))
        // The meeting renamed.
        assertFalse(SharePicture.fresh(drawn, Card.of("견적 2차 회의", doc, cardWords)))
        // Nothing drawn yet, or no minutes.
        assertFalse(SharePicture.fresh(null, drawn))
        assertFalse(SharePicture.fresh(drawn, null))
    }

    @Test fun aFixedLineDoesNotChangeThePicture() {
        // The card shows no transcript line, so fixing one leaves the picture as it is.
        val drawn = Card.of("견적 회의", doc, cardWords)
        val fixed = Edits.overlay(doc, mapOf("line:0" to Edit("line:0", JsonPrimitive("안녕하십니까"), 1)))
        assertTrue(SharePicture.fresh(drawn, Card.of("견적 회의", fixed, cardWords)))
    }

    @Test fun eachStepDownTakesALine() {
        assertEquals(Card.Room(decisions = 4, numbers = 3, tasks = 3, checks = 3), Card.roomAt(0))
        assertEquals(Card.Room(decisions = 3, numbers = 3, tasks = 3, checks = 3), Card.roomAt(1))
        assertEquals(Card.Room(decisions = 3, numbers = 3, tasks = 2, checks = 3), Card.roomAt(2))
        assertEquals(Card.Room(decisions = 1, numbers = 1, tasks = 1, checks = 1), Card.roomAt(Card.FIT_STEPS + 3))
    }
}
