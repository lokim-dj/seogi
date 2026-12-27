package io.github.lokimdj.seogi.wear

import androidx.work.WorkInfo
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class SendRunTest {
    @get:Rule val tmp = TemporaryFolder()
    private lateinit var box: Outbox
    private var clock = 100_000L
    private val tried = mutableListOf<Long>()

    @Before fun outbox() {
        box = Outbox(tmp.newFolder("recordings"))
    }

    private fun recorded(vararg starts: Long) = starts.forEach {
        box.recording(it).writeBytes(ByteArray(1))
        box.recording(it).setLastModified(it)
        box.finish(it)
    }

    private fun run(
        held: Boolean = false, onScreen: Boolean = held, failedBefore: Set<Long> = emptySet(), round: Int = 0, phone: String? = "phone",
        broken: Set<Long> = emptySet(), whileSending: (Long) -> Unit = {},
    ) = runBlocking {
        SendRun(
            box, failedBefore, round, phone = { phone }, held = { held }, onScreen = { onScreen },
            send = { _, at, _ ->
                tried += at
                whileSending(at)
                (at !in broken).also { if (it) box.sent(at) }
            },
            now = { clock += 1000; clock },
        ).go()
    }

    /** The second long meeting goes in the same run: a new one could not be held with the screen off. */
    @Test fun aHeldRunSendsEverything() {
        recorded(1000, 2000)
        assertEquals(After.Nothing, run(held = true, whileSending = { if (it == 1000L) recorded(3000) }))
        assertEquals(listOf(1000L, 2000L, 3000L), tried)
    }

    @Test fun anOrdinaryRunSendsOneAndHandsOver() {
        recorded(1000, 2000)
        assertEquals(After.Again(emptySet(), 0), run())
        assertEquals(listOf(1000L), tried)
        assertEquals(After.Nothing, run())
    }

    @Test fun aHeldRunTriesAFailingOneOnce() {
        recorded(1000, 2000)
        assertEquals(After.Later(0), run(held = true, broken = setOf(1000)))
        assertEquals(listOf(1000L, 2000L), tried)
    }

    /** One just recorded does not wait out the pause an older one earned. */
    @Test fun aFailureLetsTheOthersGoAtOnce() {
        recorded(1000)
        val after = run(broken = setOf(1000), whileSending = { recorded(2000) })
        assertEquals(After.Again(setOf(1000), 0), after)
        assertEquals("only the failed one is left: now it waits", After.Later(0), run(failedBefore = setOf(1000)))
        assertEquals(listOf(1000L, 2000L), tried)
    }

    /** Every one failing: each is tried once, then there is a pause, never a circle. */
    @Test fun allFailingEndsInAPause() {
        recorded(1000, 2000, 3000)
        val all = setOf(1000L, 2000L, 3000L)
        var after: After = After.Again(emptySet(), 4)
        var runs = 0
        while (after is After.Again) {
            after = run(failedBefore = after.failed, round = after.round, broken = all)
            assertTrue("no pause after ${++runs} runs", runs <= 3)
            (after as? After.Again)?.let { assertEquals("the pause keeps growing", 4, it.round) }
        }
        assertEquals("the pause keeps growing", After.Later(4), after)
        assertEquals(listOf(1000L, 2000L, 3000L), tried)
    }

    @Test fun noPhoneWaitsWithoutTryingAny() {
        recorded(1000, 2000)
        assertEquals(After.Later(0), run(phone = null, held = true))
        assertTrue(tried.isEmpty())
        assertEquals("keeps its place", 1000L, box.next()?.first)
    }

    private fun cut(vararg starts: Long) = starts.forEach(box::cut)

    /** The long one would only begin from nothing again: the short ones do not wait behind it. */
    @Test fun theBackgroundLeavesALongOneOutAndSendsTheRest() {
        recorded(1000, 2000, 3000)
        cut(1000)
        assertEquals(After.Again(emptySet(), 0), run())
        assertEquals("no pause, no retry: opening the app starts a run", After.Nothing, run())
        assertEquals(listOf(2000L, 3000L), tried)
        assertTrue("the watch still says it", box.needsScreen())
    }

    @Test fun onlyLongOnesEndWithoutARetryEvenWithoutThePhone() {
        recorded(1000, 2000)
        cut(1000, 2000)
        assertEquals(After.Nothing, run())
        assertEquals(After.Nothing, run(phone = null))
        assertTrue(tried.isEmpty())
        assertEquals(2, box.waiting().size)
    }

    @Test fun aHeldRunTakesTheLongOnesToo() {
        recorded(1000, 2000, 3000)
        cut(1000, 3000)
        assertEquals(After.Nothing, run(held = true))
        assertEquals(listOf(1000L, 2000L, 3000L), tried)
        assertFalse(box.needsScreen())
    }

    /** Android refused to hold it: tried all the same while the app is open, so none is left out for good. */
    @Test fun anOpenAppThatCannotBeHeldStillTriesThem() {
        recorded(1000)
        cut(1000)
        assertEquals(After.Nothing, run(held = false, onScreen = true))
        assertEquals(listOf(1000L), tried)
    }

    /** The app is open and the phone does not take it: tried again after a pause, and still noted for the next opening. */
    @Test fun aLongOneThatFailsWhileHeldIsNotForgotten() {
        recorded(1000)
        cut(1000)
        assertEquals(After.Later(0), run(held = true, broken = setOf(1000)))
        assertEquals(After.Later(0), run(held = true, phone = null))
        assertTrue(box.needsScreen())
        assertEquals("closed meanwhile", After.Nothing, run(round = 1))
        assertEquals("opened again", After.Nothing, run(held = true))
        assertEquals(listOf(1000L, 1000L), tried)
    }

    @Test fun aFailingShortOneIsRetriedBesideALongOne() {
        recorded(1000, 2000)
        cut(1000)
        assertEquals(After.Later(2), run(round = 2, broken = setOf(2000)))
        assertEquals(listOf(2000L), tried)
    }

    @Test fun thePauseGrowsToAnHour() {
        assertEquals(listOf(1L, 2L, 11L, 60L, 60L), listOf(0, 1, 10, 59, 500).map(SendRun::pauseMinutes))
        recorded(1000, 2000)
        var round = 0
        repeat(70) {
            val first = run(failedBefore = emptySet(), round = round, broken = setOf(1000, 2000)) as After.Again
            round = (run(failedBefore = first.failed, round = first.round, broken = setOf(1000, 2000)) as After.Later).round + 1
        }
        assertEquals(60L, SendRun.pauseMinutes(round))
        assertEquals("one got through: from the start", After.Again(emptySet(), 0), run(round = round))
    }

    @Test fun nothingWaiting() = assertEquals(After.Nothing, run())

    @Test fun onlyAndroidsLimitAsksForTheScreen() {
        fun cut(why: Int, held: Boolean = false) = SendRun.cutByLimit(why, held, ranMs = 9 * 60_000)
        assertTrue(cut(WorkInfo.STOP_REASON_TIMEOUT))
        assertTrue("however little of it was the transfer", SendRun.cutByLimit(WorkInfo.STOP_REASON_TIMEOUT, false, 0))
        assertFalse(cut(WorkInfo.STOP_REASON_TIMEOUT, held = true))
        assertFalse(cut(WorkInfo.STOP_REASON_QUOTA, held = true))
        assertFalse(cut(WorkInfo.STOP_REASON_CANCELLED_BY_APP))
        assertFalse(cut(WorkInfo.STOP_REASON_NOT_STOPPED))
    }

    /** The day's share of background work can end any recording: only one that had gone on for long is too long. */
    @Test fun aUsedUpQuotaNotesALongTransferOnly() {
        assertTrue(SendRun.cutByLimit(WorkInfo.STOP_REASON_QUOTA, false, 8 * 60_000))
        assertFalse(SendRun.cutByLimit(WorkInfo.STOP_REASON_QUOTA, false, 8 * 60_000 - 1))
        assertFalse(SendRun.cutByLimit(WorkInfo.STOP_REASON_QUOTA, false, 0))
    }
}
