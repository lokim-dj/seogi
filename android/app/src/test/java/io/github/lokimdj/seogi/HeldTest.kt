package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.data.Held
import io.github.lokimdj.seogi.data.Net
import io.github.lokimdj.seogi.data.UploadError
import io.github.lokimdj.seogi.data.UploadState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HeldTest {
    private val waiting = recording("a")
    private fun failed(e: UploadError) = recording("a", upload = UploadState.FAILED, error = e)
    private fun held(r: io.github.lokimdj.seogi.data.Recording, account: String? = "me@example.com", wifiOnly: Boolean = false, net: Net = Net.UNMETERED) =
        Held.of(r, account, wifiOnly, net)

    @Test fun neverSignedInIsCalm() {
        assertEquals(Held.ON_PHONE, held(failed(UploadError.NEED_LOGIN), account = null))
        assertEquals(Held.ON_PHONE, held(waiting, account = null, net = Net.NONE))
        assertNull("its file is gone: that needs a look", held(failed(UploadError.MISSING_ON_PHONE), account = null))
        assertNull(held(recording("a", upload = UploadState.UPLOADED), account = null))
    }

    @Test fun aLoginThatRanOutNeedsALook() {
        assertNull(held(failed(UploadError.NEED_LOGIN)))
        assertNull("signed in, address unknown", held(failed(UploadError.NEED_LOGIN), account = ""))
    }

    @Test fun saysWhatItWaitsFor() {
        assertEquals(Held.INTERNET, held(waiting, net = Net.NONE))
        assertEquals(Held.INTERNET, held(waiting, wifiOnly = true, net = Net.NONE))
        assertEquals(Held.WIFI, held(waiting, wifiOnly = true, net = Net.METERED))
        assertEquals(Held.QUEUE, held(waiting, net = Net.METERED))
        assertEquals(Held.QUEUE, held(waiting, wifiOnly = true))
        assertEquals("cut off half way, tried again by itself", Held.INTERNET, held(failed(UploadError.OFFLINE)))
        assertEquals(Held.WIFI, held(failed(UploadError.OFFLINE), wifiOnly = true, net = Net.METERED))
    }

    @Test fun aTapTriesAgainOnlyWhatCanStillGo() {
        val me = "me@example.com"
        listOf(UploadError.SERVER, UploadError.DRIVE_FULL, UploadError.OFFLINE, UploadError.NEED_LOGIN).forEach {
            assertTrue("$it", Held.triesAgain(failed(it), me))
        }
        assertTrue("a red line without a login leads to the login", Held.triesAgain(failed(UploadError.SERVER), null))
        assertFalse("never signed in: calm, the login line is above", Held.triesAgain(failed(UploadError.NEED_LOGIN), null))
        listOf(me, null).forEach { assertFalse("the file is gone", Held.triesAgain(failed(UploadError.MISSING_ON_PHONE), it)) }
        assertFalse(Held.triesAgain(waiting, me))
    }

    @Test fun goesAtOnceWhenTheInternetIsBack() {
        fun now(vararg r: io.github.lokimdj.seogi.data.Recording, account: String? = "", wifiOnly: Boolean = false, net: Net = Net.METERED) =
            Held.couldGoNow(r.toList(), account, wifiOnly, net)
        val offline = failed(UploadError.OFFLINE)
        assertTrue(now(waiting, offline))
        assertTrue(now(offline, wifiOnly = true, net = Net.UNMETERED))
        assertFalse(now(offline, net = Net.NONE))
        assertFalse("its rule holds it, not the wait", now(offline, wifiOnly = true))
        assertFalse(now(offline, account = null))
        assertFalse(now(waiting, failed(UploadError.SERVER), failed(UploadError.DRIVE_FULL)))
    }

    @Test fun realFailuresStayFailures() {
        listOf(UploadError.SERVER, UploadError.DRIVE_FULL, UploadError.MISSING_ON_PHONE).forEach { assertNull(held(failed(it))) }
        assertNull(held(recording("a", upload = UploadState.UPLOADING)))
    }
}
