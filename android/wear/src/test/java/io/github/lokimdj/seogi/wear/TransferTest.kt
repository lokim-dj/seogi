package io.github.lokimdj.seogi.wear

import com.google.android.gms.tasks.TaskCompletionSource
import com.google.android.gms.tasks.Tasks
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.OutputStream
import java.util.concurrent.CountDownLatch

class TransferTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun file(bytes: Int) = tmp.newFile().apply { writeBytes(ByteArray(bytes) { it.toByte() }) }

    /** Takes [slowMs] for each write, or blocks at [stuckAt] bytes until it is cut. */
    private class Phone(private val slowMs: Long = 0, private val stuckAt: Int = Int.MAX_VALUE) : OutputStream() {
        val got = ByteArrayOutputStream()
        val cut = CountDownLatch(1)
        override fun write(b: Int) = error("written in pieces")
        override fun write(b: ByteArray, off: Int, len: Int) {
            Thread.sleep(slowMs)
            if (got.size() >= stuckAt) {
                cut.await()
                throw IOException("channel closed")
            }
            got.write(b, off, len)
        }
    }

    /** Far longer in all than the wait for a standstill: every byte still arrives, and nothing cuts it. */
    @Test fun slowButMovingArrivesWhole() = runBlocking {
        val file = file(200_000)
        val phone = Phone(slowMs = 20)
        writeWhileMoving(file, looks = 4, everyMs = 40, open = { phone }, cut = { phone.cut.countDown() })
        assertArrayEquals(file.readBytes(), phone.got.toByteArray())
        assertEquals("not cut after the last byte", 1, phone.cut.count)
    }

    @Test fun aPhoneThatStopsReadingIsCut() = runBlocking {
        val phone = Phone(stuckAt = 16 * 1024)
        val failed = withTimeout(5_000) {
            runCatching { writeWhileMoving(file(200_000), looks = 3, everyMs = 20, open = { phone }, cut = { phone.cut.countDown() }) }
        }
        assertTrue(failed.exceptionOrNull() is IOException)
        assertEquals(0, phone.cut.count)
    }

    /** Android ends the run: the hanging write must end with it, or the next run would find it still there. */
    @Test fun aStoppedRunCutsTheHangingWrite() = runBlocking {
        val phone = Phone(stuckAt = 0)
        val run = launch(Dispatchers.Default) {
            runCatching { writeWhileMoving(file(100), looks = 1000, everyMs = 1000, open = { phone }, cut = { phone.cut.countDown() }) }
        }
        delay(100)
        withTimeout(5_000) { run.cancelAndJoin() }
        assertEquals(0, phone.cut.count)
    }

    @Test fun anAnswerInTimeIsKept() = runBlocking {
        val late = mutableListOf<String>()
        assertEquals("channel", Tasks.forResult("channel").awaitWithin(1_000) { late += it })
        assertTrue(late.isEmpty())
    }

    /** Opened after the wait was over: closed, or the phone would go on reading from it. */
    @Test fun aChannelThatOpensLateIsLetGo() = runBlocking {
        val late = mutableListOf<String>()
        val opening = TaskCompletionSource<String>()
        assertNull(opening.task.awaitWithin(20) { late += it })
        opening.setResult("channel")
        assertEquals(listOf("channel"), late)
    }

    @Test fun soIsOneThatOpensAfterTheRunWasStopped() = runBlocking {
        val late = mutableListOf<String>()
        val opening = TaskCompletionSource<String>()
        val run = launch(Dispatchers.Default) { opening.task.awaitWithin(60_000) { late += it } }
        delay(50)
        run.cancelAndJoin()
        opening.setResult("channel")
        assertEquals(listOf("channel"), late)
    }

    /** However long it takes, a transfer that still moves is never cut. */
    @Test fun slowIsNotStalled() {
        val stall = Stall(looks = 3)
        repeat(1000) { i -> assertFalse(stall.look(i / 2L)) }
    }

    @Test fun noProgressForAWhileIsStalled() {
        val stall = Stall(looks = 3)
        assertFalse(stall.look(100))
        assertFalse(stall.look(100))
        assertFalse(stall.look(100))
        assertTrue(stall.look(100))
    }

    @Test fun movingAgainStartsOver() {
        val stall = Stall(looks = 2)
        stall.look(0)
        stall.look(0)
        assertFalse(stall.look(1))
        assertFalse(stall.look(1))
        assertTrue(stall.look(1))
    }

    @Test fun aPhoneThatNeverStartsReadingIsStalled() {
        val stall = Stall(looks = 1)
        assertFalse(stall.look(0))
        assertTrue(stall.look(0))
    }
}
