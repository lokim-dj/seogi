package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.data.Held
import io.github.lokimdj.seogi.data.Net
import io.github.lokimdj.seogi.data.UploadError
import io.github.lokimdj.seogi.data.UploadState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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

    @Test fun realFailuresStayFailures() {
        listOf(UploadError.SERVER, UploadError.DRIVE_FULL, UploadError.MISSING_ON_PHONE).forEach { assertNull(held(failed(it))) }
        assertNull(held(recording("a", upload = UploadState.UPLOADING)))
    }
}
