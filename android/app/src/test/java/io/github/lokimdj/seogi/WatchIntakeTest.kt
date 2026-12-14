package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.record.SessionDir
import io.github.lokimdj.seogi.watch.WatchIntake
import io.github.lokimdj.seogi.watch.WatchLink
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class WatchIntakeTest {
    @get:Rule val tmp = TemporaryFolder()

    @Test fun parsesTheWatchPath() {
        assertEquals(WatchLink.Incoming(1000, 42), WatchLink.parse("/seogi/recording/1000/42"))
        assertNull(WatchLink.parse("/seogi/recording/1000"))
        assertNull(WatchLink.parse("/seogi/recording/x/42"))
        assertNull(WatchLink.parse("/seogi/recording/1000/0"))
        assertNull(WatchLink.parse("/other/1000/42"))
        assertEquals("/seogi/saved/1000", WatchLink.saved(1000))
    }

    private class Phone(val sessions: SessionDir) {
        val saved = mutableSetOf<String>()
        val saveCalls = mutableListOf<String>()
        val streams = mutableMapOf<String, ByteArray>()
    }

    private fun intake(phone: Phone, title: String? = "현장 회의") = WatchIntake(
        inbox = tmp.root.resolve("watch-in"),
        received = tmp.root.resolve("watch-in/received.txt"),
        sessions = phone.sessions,
        isSaved = { it in phone.saved },
        eventTitle = { title },
        save = { sessions, id ->
            phone.saveCalls += id
            phone.streams[id] = sessions.audio(id).readBytes()
            phone.saved += id
            sessions.clear(id)
        },
    )

    @Test fun wholeRecordingIsSavedLikeThePhonesOwn() = runTest {
        val phone = Phone(SessionDir(tmp.newFolder("recording")))
        val bytes = ByteArray(1000) { it.toByte() }
        var state: io.github.lokimdj.seogi.record.SessionState? = null
        val intake = WatchIntake(
            inbox = tmp.root.resolve("watch-in"),
            received = tmp.root.resolve("watch-in/received.txt"),
            sessions = phone.sessions,
            isSaved = { it in phone.saved },
            eventTitle = { "현장 회의" },
            save = { sessions, id ->
                state = sessions.read(id)
                phone.streams[id] = sessions.audio(id).readBytes()
                phone.saved += id
            },
        )
        assertTrue(intake.take(WatchLink.Incoming(5000, 1000), bytes.inputStream(), "Asia/Seoul"))
        assertTrue(phone.streams["rec-5000"]!!.contentEquals(bytes))
        assertEquals(5000L, state!!.startedAt)
        assertEquals("현장 회의", state!!.eventTitle)
        assertEquals("Asia/Seoul", state!!.zone)
    }

    @Test fun cutOffTransferIsNotSaved() = runTest {
        val phone = Phone(SessionDir(tmp.newFolder("recording")))
        assertFalse(intake(phone).take(WatchLink.Incoming(5000, 1000), ByteArray(400).inputStream(), "Asia/Seoul"))
        assertTrue(phone.saveCalls.isEmpty())
        assertFalse(phone.sessions.audio("rec-5000").exists())
        assertTrue(tmp.root.resolve("watch-in").listFiles().orEmpty().isEmpty())
    }

    @Test fun sentTwiceIsSavedOnce() = runTest {
        val phone = Phone(SessionDir(tmp.newFolder("recording")))
        val intake = intake(phone)
        assertTrue(intake.take(WatchLink.Incoming(5000, 10), ByteArray(10).inputStream(), "Asia/Seoul"))
        assertTrue(intake.take(WatchLink.Incoming(5000, 10), ByteArray(10).inputStream(), "Asia/Seoul"))
        assertEquals(listOf("rec-5000"), phone.saveCalls)
    }

    @Test fun saveThatFailsIsNotAnswered() = runTest {
        val phone = Phone(SessionDir(tmp.newFolder("recording")))
        val intake = WatchIntake(
            inbox = tmp.root.resolve("watch-in"),
            received = tmp.root.resolve("watch-in/received.txt"),
            sessions = phone.sessions,
            isSaved = { false },
            eventTitle = { null },
            save = { _, _ -> },
        )
        assertFalse(intake.take(WatchLink.Incoming(5000, 10), ByteArray(10).inputStream(), "Asia/Seoul"))
        // The stream stays with its notes, for the phone's own recovery to save later.
        assertTrue(phone.sessions.audio("rec-5000").exists())
    }

    @Test fun deletedOnThePhoneStaysDeletedWhenSentAgain() = runTest {
        val phone = Phone(SessionDir(tmp.newFolder("recording")))
        val intake = intake(phone)
        assertTrue(intake.take(WatchLink.Incoming(5000, 10), ByteArray(10).inputStream(), "Asia/Seoul"))
        // The user deletes it; the watch never heard the answer and sends it again.
        phone.saved -= "rec-5000"
        assertTrue(intake.take(WatchLink.Incoming(5000, 10), ByteArray(10).inputStream(), "Asia/Seoul"))
        assertEquals(listOf("rec-5000"), phone.saveCalls)
    }
}
