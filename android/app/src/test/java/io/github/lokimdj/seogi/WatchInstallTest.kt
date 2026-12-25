package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.watch.WatchInstall
import org.junit.Assert.assertEquals
import org.junit.Test

class WatchInstallTest {
    @Test
    fun `a watch is asked about once`() {
        assertEquals(setOf("a"), WatchInstall.toAsk(setOf("a"), emptySet(), atRest = true))
        assertEquals(emptySet<String>(), WatchInstall.toAsk(setOf("a"), setOf("a"), atRest = true))
    }

    @Test
    fun `only the new watch is asked about`() {
        assertEquals(setOf("b"), WatchInstall.toAsk(setOf("a", "b"), setOf("a"), atRest = true))
    }

    @Test
    fun `nothing is asked while recording or on another screen`() {
        assertEquals(emptySet<String>(), WatchInstall.toAsk(setOf("a"), emptySet(), atRest = false))
    }
}
