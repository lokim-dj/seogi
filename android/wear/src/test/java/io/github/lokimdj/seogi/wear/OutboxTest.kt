package io.github.lokimdj.seogi.wear

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class OutboxTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun outbox() = Outbox(tmp.newFolder("recordings"))

    @Test fun finishedRecordingWaitsUntilThePhoneSavedIt() {
        val box = outbox()
        box.recording(1000).writeBytes(ByteArray(10))
        box.finish(1000)
        assertEquals(listOf(1000L), box.waiting().map { it.first })
        box.sent(1000)
        assertTrue(box.waiting().isEmpty())
    }

    @Test fun emptyRecordingIsDropped() {
        val box = outbox()
        box.recording(1000).createNewFile()
        box.finish(1000)
        assertTrue(box.waiting().isEmpty())
        assertFalse(box.recording(1000).exists())
    }

    @Test fun leftoversExceptTheRunningOneBecomeReady() {
        val box = outbox()
        box.recording(1000).writeBytes(ByteArray(5))
        box.recording(2000).writeBytes(ByteArray(5))
        box.recoverLeftovers { 2000 }
        assertEquals(listOf(1000L), box.waiting().map { it.first })
        assertTrue(box.recording(2000).exists())
    }

    /** One that begins while leftovers are looked for is not one of them. */
    @Test fun aRecordingBeginningJustNowIsLeftAlone() {
        val box = outbox()
        var claimed: Long? = null
        val begin = { claimed = 2000; box.recording(2000).createNewFile() }
        box.recoverLeftovers { val running = claimed; begin(); running }
        assertTrue(box.recording(2000).exists())
    }

    @Test fun oldestGoesFirst() {
        val box = outbox()
        listOf(3000L, 1000L, 2000L).forEach { box.recording(it).writeBytes(ByteArray(1)); box.finish(it) }
        assertEquals(listOf(1000L, 2000L, 3000L), box.waiting().map { it.first })
    }

    /** One that never gets through takes turns with the others instead of blocking them. */
    @Test fun oneTriedGoesBehindTheOthers() {
        val box = outbox()
        listOf(1000L, 2000L, 3000L).forEach {
            box.recording(it).writeBytes(ByteArray(1))
            box.recording(it).setLastModified(it)
            box.finish(it)
        }
        assertEquals(1000L, box.next()?.first)
        box.tried(1000, now = 10_000)
        assertEquals(2000L, box.next()?.first)
        box.sent(2000)
        box.tried(3000, now = 20_000)
        assertEquals("its turn again", 1000L, box.next()?.first)
        assertEquals("nothing is dropped for failing", 2, box.waiting().size)
    }

    @Test fun aCutOneNeedsTheScreenUntilItIsSent() {
        val box = outbox()
        listOf(1000L, 2000L).forEach { box.recording(it).writeBytes(ByteArray(1)); box.finish(it) }
        assertFalse(box.needsScreen())
        assertTrue(box.cut(1000))
        assertFalse("said once", box.cut(1000))
        assertFalse("sent already", box.cut(9000))
        assertEquals(1, box.left())
        assertTrue("known after a restart too", Outbox(box.dir).needsScreen())
        assertEquals("the note is no recording", 2, box.waiting().size)
        assertEquals(1000L, box.next()?.first)
        assertEquals("left out of the background", 2000L, box.next(long = false)?.first)
        box.sent(2000)
        assertTrue("another one going across changes nothing", box.needsScreen())
        box.sent(1000)
        assertFalse(box.needsScreen())
    }

    @Test fun nothingWaitingIsNothingNext() = assertNull(outbox().next())

    @Test fun linkPathsMatchThePhone() {
        assertEquals("/seogi/recording/1000/42", Link.recording(1000, 42))
        assertEquals(1000L, Link.savedAt("/seogi/saved/1000"))
        assertNull(Link.savedAt("/seogi/other/1000"))
    }
}
