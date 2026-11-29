package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.upload.LoginFailure
import org.junit.Assert.assertEquals
import org.junit.Test

class LoginFailureTest {
    /** #188: only the codes Google gives for them are cancelled, offline or a setup problem; the rest is not guessed at. */
    @Test fun eachCodeSaysWhatHappened() {
        assertEquals(LoginFailure.NOT_FINISHED, LoginFailure.of(16)) // CANCELED
        assertEquals(LoginFailure.OFFLINE, LoginFailure.of(7)) // NETWORK_ERROR
        assertEquals(LoginFailure.APP_SETUP, LoginFailure.of(10)) // DEVELOPER_ERROR
        assertEquals(LoginFailure.UNKNOWN, LoginFailure.of(8)) // INTERNAL_ERROR
        assertEquals(LoginFailure.UNKNOWN, LoginFailure.of(null))
    }
}
