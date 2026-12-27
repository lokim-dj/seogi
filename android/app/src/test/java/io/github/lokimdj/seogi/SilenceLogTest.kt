package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.record.SilenceLog
import io.github.lokimdj.seogi.record.SilentSpan
import io.github.lokimdj.seogi.record.silentNow
import io.github.lokimdj.seogi.record.totalMs
import io.github.lokimdj.seogi.record.within
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SilenceLogTest {
    @Test fun aCallIsOneStretch() {
        val log = SilenceLog()
        assertNull("sound from the start is no news", log.hear(false, 0))
        assertEquals(true, log.hear(true, 60_000)?.alert)
        assertTrue(log.spans.silentNow())
        assertNull("told again, nothing changed", log.hear(true, 70_000))
        assertEquals(false, log.hear(false, 90_000)?.alert)
        assertFalse(log.spans.silentNow())
        assertEquals(listOf(SilentSpan(60_000, 90_000)), log.spans)
    }

    @Test fun silentFromTheVeryStart() {
        val log = SilenceLog()
        assertEquals(true, log.hear(true, 0)?.alert)
        assertEquals(listOf(SilentSpan(0)), log.spans)
    }

    /** An app that keeps taking the microphone nudges once; a later call nudges again. */
    @Test fun alertsOnceInAWhile() {
        val log = SilenceLog()
        assertEquals(true, log.hear(true, 1_000)?.alert)
        log.hear(false, 2_000)
        assertEquals(false, log.hear(true, 3_000)?.alert)
        log.hear(false, 4_000)
        assertEquals(true, log.hear(true, 1_000 + SilenceLog.QUIET_MS)?.alert)
        assertEquals(3, log.spans.size)
    }

    /** Stopped or cut off while silent: the stretch ends with the recording; one after its end is dropped. */
    @Test fun endsWithTheRecording() {
        val spans = listOf(SilentSpan(10_000, 20_000), SilentSpan(50_000), SilentSpan(61_000))
        assertEquals(listOf(SilentSpan(10_000, 20_000), SilentSpan(50_000, 60_000)), spans.within(60_000))
        assertEquals(20_000, spans.within(60_000).totalMs())
    }
}
