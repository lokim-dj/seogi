package io.github.lokimdj.seogi.wear

import androidx.work.WorkInfo.State
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FollowTest {
    /** The unique queue as WorkManager keeps it: (state, sits out a pause). */
    private class Queue {
        val runs = mutableListOf<Pair<State, Boolean>>()
        val waiting get() = runs.filter { Follow.waits(it.first) }

        fun ask(atOnce: Boolean, paused: Boolean = false): Follow = Follow.of(atOnce, runs.map { it.first }).also { step ->
            val running = runs.any { it.first == State.RUNNING }
            when (step) {
                Follow.LEAVE -> Unit
                Follow.APPEND -> runs += (if (running) State.BLOCKED else State.ENQUEUED) to paused
                Follow.HURRY -> runs.replaceAll { if (Follow.waits(it.first)) it.first to false else it }
                Follow.REPLACE -> { runs.clear(); runs += State.ENQUEUED to paused }
            }
            assertTrue("never empty", runs.any { !it.first.isFinished })
            assertTrue("one follow-up at most", waiting.size <= 1)
        }

        fun begins() { runs[runs.indexOfFirst { it.first == State.ENQUEUED }] = State.RUNNING to false }

        fun ends() = runs.replaceAll {
            when (it.first) {
                State.RUNNING -> State.SUCCEEDED to false
                State.BLOCKED -> State.ENQUEUED to it.second
                else -> it
            }
        }
    }

    @Test fun aNewRecordingWhileIdleGoesAtOnce() {
        val q = Queue()
        assertEquals(Follow.REPLACE, q.ask(atOnce = true))
        assertEquals("a pause is not waited out", Follow.REPLACE, Follow.of(true, listOf(State.SUCCEEDED, State.ENQUEUED)))
        assertEquals("nor one behind a run Android stopped", Follow.REPLACE, Follow.of(true, listOf(State.ENQUEUED, State.BLOCKED)))
    }

    @Test fun manyRecordingsDuringOneRunAreOneFollowUp() {
        val q = Queue()
        q.ask(atOnce = true); q.begins()
        assertEquals(Follow.APPEND, q.ask(atOnce = true))
        assertEquals(Follow.HURRY, q.ask(atOnce = true))
        assertEquals("the run ends in vain: the follow-up is not put off", Follow.LEAVE, q.ask(atOnce = false, paused = true))
        assertFalse(q.waiting.single().second)
    }

    /** The run has asked for a pause and has not ended yet when a recording comes. */
    @Test fun aRecordingHurriesAPauseThatStandsBeforeIt() {
        val q = Queue()
        q.ask(atOnce = true); q.begins()
        assertEquals(Follow.APPEND, q.ask(atOnce = false, paused = true))
        assertTrue(q.waiting.single().second)
        assertEquals(Follow.HURRY, q.ask(atOnce = true))
        assertFalse(q.waiting.single().second)
    }

    /** Every order of recordings, starts and ends: one waits at most, and none behind a pause once something happened. */
    @Test fun noOrderLeavesTwoOrAWaitBehindAPause() {
        for (order in 0 until 4096) {
            val q = Queue()
            q.ask(atOnce = true)
            var bits = order
            repeat(6) {
                when (bits and 3) {
                    0 -> { q.ask(atOnce = true); assertTrue(q.waiting.none { it.second }) }
                    1 -> if (q.runs.any { it.first == State.ENQUEUED } && q.runs.none { it.first == State.RUNNING }) q.begins()
                    2 -> if (q.runs.any { it.first == State.RUNNING }) { q.ask(atOnce = false, paused = true); q.ends() }
                    3 -> q.ends()
                }
                bits = bits shr 2
            }
        }
    }
}
