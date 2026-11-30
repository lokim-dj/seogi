package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.dictation.KeyFace
import io.github.lokimdj.seogi.dictation.KeyResize
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The numbers behind the floating key growing and shrinking smoothly (#223). */
class KeyResizeTest {
    @Test fun theSmallWindowKeepsTheCentreOnAPixel() {
        for (full in 100..260) {
            val small = KeyResize.backSize(full)
            assertEquals("full $full", 0, (full - small) % 2)
            assertTrue("full $full", small >= (full * KeyFace.BACK).toInt())
            assertTrue("full $full", small <= (full * KeyFace.BACK).toInt() + 1)
        }
        assertEquals(92, KeyResize.backSize(168))
    }

    @Test fun shrinkingTheFaceFirstEndsAtTheSmallWindowsFace() {
        val full = 168
        val to = KeyResize.shrinkTo(full)
        // The face drawn at that scale in the full window is the small window's face.
        assertEquals(KeyResize.backSize(full) * KeyFace.FACE, full * to * KeyFace.FACE, 0.001f)
        // When the window then shrinks, the scale that keeps it is 1: no jump.
        assertEquals(1f, KeyResize.keep(full, to, KeyResize.backSize(full)), 0.0001f)
        assertEquals(1f, KeyResize.shrinkTo(0), 0f)
    }

    @Test fun growingTheWindowKeepsTheFaceAsItWas() {
        val full = 168
        val small = KeyResize.backSize(full)
        // The small key at rest, now in the full window: drawn small, then springs to 1.
        assertEquals(small.toFloat() / full, KeyResize.keep(small, 1f, full), 0.0001f)
        // Halfway through shrinking (the window still full): nothing to make up.
        assertEquals(0.8f, KeyResize.keep(full, 0.8f, full), 0.0001f)
        // Same size on screen either side of the change.
        val before = small * 1f
        val after = full * KeyResize.keep(small, 1f, full)
        assertEquals(before, after, 0.001f)
        // A window with no size yet changes nothing.
        assertEquals(0.7f, KeyResize.keep(0, 0.7f, full), 0f)
        assertEquals(0.7f, KeyResize.keep(small, 0.7f, 0), 0f)
    }

    @Test fun overshootMatchesTheInterpolatorsPeak() {
        // OvershootInterpolator: (t-1)²((T+1)(t-1)+T)+1, sampled finely.
        for (tension in listOf(0.5f, 1f, 2f, 3.2f)) {
            var most = 0.0
            for (i in 0..100_000) {
                val u = i / 100_000.0 - 1
                most = maxOf(most, u * u * ((tension + 1) * u + tension) + 1)
            }
            assertEquals("tension $tension", most - 1, KeyResize.overshoot(tension).toDouble(), 1e-5)
        }
        assertEquals(0f, KeyResize.overshoot(0f), 0f)
        // The key's own spring back from a press: about 1.0385.
        assertEquals(1.0385f, KeyResize.peak(KeyResize.PRESSED, KeyResize.SPRING), 0.001f)
    }

    @Test fun growingFromSmallBouncesAsMuchAsARelease() {
        val release = KeyResize.peak(KeyResize.PRESSED, KeyResize.SPRING)
        val from = KeyResize.shrinkTo(168)
        val tension = KeyResize.springFrom(from)
        assertTrue(tension > 0f && tension < KeyResize.SPRING)
        // The same little bounce, not the far larger one the long way would give at 3.2.
        assertEquals(release, KeyResize.peak(from, tension), 0.001f)
        assertTrue(KeyFace.FACE * KeyResize.peak(from, KeyResize.SPRING) > 0.99f)
        // And the face stays inside the window at its peak.
        assertTrue(KeyFace.FACE * KeyResize.peak(from, tension) < 0.99f)
    }

    @Test fun aShortWayKeepsTheKeysOwnSpring() {
        assertEquals(KeyResize.SPRING, KeyResize.springFrom(KeyResize.PRESSED), 0f)
        assertEquals(KeyResize.SPRING, KeyResize.springFrom(0.95f), 0f)
        // Already full (or past it, mid-bounce): no spring, it just settles.
        assertEquals(0f, KeyResize.springFrom(1f), 0f)
        assertEquals(0f, KeyResize.springFrom(1.03f), 0f)
    }
}
