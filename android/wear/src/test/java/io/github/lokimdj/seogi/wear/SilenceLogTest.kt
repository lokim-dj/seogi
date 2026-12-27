package io.github.lokimdj.seogi.wear

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SilenceLogTest {
    @Test fun addsUpTheStretches() {
        val log = SilenceLog()
        assertNull("sound from the start is no news", log.hear(false, 0))
        assertEquals(true, log.hear(true, 60_000))
        assertNull(log.hear(true, 70_000))
        assertEquals(false, log.hear(false, 90_000))
        assertEquals(30_000, log.totalMs(200_000))
        log.hear(true, 300_000)
        assertEquals("stopped while silent", 40_000, log.totalMs(310_000))
    }

    @Test fun nudgesOnceInAWhile() {
        val log = SilenceLog()
        assertEquals(true, log.hear(true, 0))
        log.hear(false, 1_000)
        assertEquals(false, log.hear(true, 2_000))
        log.hear(false, 3_000)
        assertEquals(true, log.hear(true, SilenceLog.QUIET_MS))
    }
}
