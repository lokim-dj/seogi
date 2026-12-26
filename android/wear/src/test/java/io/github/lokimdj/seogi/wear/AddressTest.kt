package io.github.lokimdj.seogi.wear

import org.junit.Assert.assertEquals
import org.junit.Test

class AddressTest {
    @Test fun shortStaysWhole() = assertEquals("me@example.com", shortAddress("me@example.com"))

    @Test fun longBreaksAtTheSign() = assertEquals("someone.long\n@example.com", shortAddress("someone.long@example.com"))

    @Test fun bothEndsStay() {
        val (name, host) = shortAddress("a.very.very.long.person.name@subdomain.example.com").split("\n")
        assertEquals("a.very.v…on.name", name)
        assertEquals("@subdom…le.com", host)
    }

    @Test fun notAnAddress() = assertEquals("nobody", shortAddress("nobody"))
}
