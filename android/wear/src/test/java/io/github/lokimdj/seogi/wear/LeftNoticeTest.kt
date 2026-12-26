package io.github.lokimdj.seogi.wear

import io.github.lokimdj.seogi.wear.LeftNotice.Step
import org.junit.Assert.assertEquals
import org.junit.Test

class LeftNoticeTest {
    @Test fun comesWhenOneIsFirstLeftBehind() {
        assertEquals(Step.SHOW, LeftNotice.step(1, first = true, showing = false))
        assertEquals("one more", Step.SHOW, LeftNotice.step(2, first = true, showing = true))
    }

    @Test fun countsDownWhileItShows() = assertEquals(Step.SHOW, LeftNotice.step(1, first = false, showing = true))

    @Test fun staysAwayOnceSwipedAway() = assertEquals(Step.KEEP, LeftNotice.step(1, first = false, showing = false))

    @Test fun goesWithTheLastOne() {
        assertEquals(Step.REMOVE, LeftNotice.step(0, first = false, showing = true))
        assertEquals("arrived just as the run was cut", Step.REMOVE, LeftNotice.step(0, first = true, showing = false))
    }
}
