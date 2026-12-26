package io.github.lokimdj.seogi.wear

import io.github.lokimdj.seogi.wear.LeftNotice.Step
import org.junit.Assert.assertEquals
import org.junit.Test

class LeftNoticeTest {
    private fun step(left: Int, sending: Boolean = false, due: Boolean = false, showing: Boolean = false) =
        LeftNotice.step(left, sending, due, showing)

    @Test fun comesWhenOneIsFirstLeftBehind() {
        assertEquals(Step.SHOW, step(1, due = true))
        assertEquals("one more", Step.SHOW, step(2, due = true, showing = true))
    }

    @Test fun countsDownWhileItShows() = assertEquals(Step.SHOW, step(1, showing = true))

    @Test fun staysAwayOnceSwipedAway() = assertEquals(Step.KEEP, step(1))

    @Test fun isDownWhileTheyAreBeingSent() {
        assertEquals(Step.REMOVE, step(2, sending = true, showing = true))
        assertEquals(Step.REMOVE, step(2, sending = true, due = true))
    }

    @Test fun goesWithTheLastOne() {
        assertEquals(Step.REMOVE, step(0, showing = true))
        assertEquals("arrived just as the run was cut", Step.REMOVE, step(0, due = true))
    }
}
