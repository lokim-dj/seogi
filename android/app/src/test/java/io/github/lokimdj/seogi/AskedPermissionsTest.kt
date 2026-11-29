package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.data.AskedPermissions
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AskedPermissionsTest {
    /** Preferences in memory: what a restart reads back. */
    private class Kept {
        var set: Set<String> = emptySet()
        fun open() = AskedPermissions(load = { set }, save = { set = it })
    }

    private val calendar = "android.permission.READ_CALENDAR"

    /** #200: refused twice, then the app restarted: the first press opens the settings. */
    @Test fun refusedForGoodStillOpensTheSettingsAfterARestart() {
        val kept = Kept()
        kept.open().asked(calendar)
        kept.open().asked(calendar)
        // A new run of the app: Android shows no dialog and no rationale any more.
        assertTrue(kept.open().opensSettings(calendar, rationale = false))
    }

    @Test fun neverAskedShowsTheDialog() {
        assertFalse(Kept().open().opensSettings(calendar, rationale = false))
    }

    /** Refused once: Android may still ask, and says so with a rationale. */
    @Test fun refusedOnceAsksAgain() {
        val kept = Kept()
        kept.open().asked(calendar)
        assertFalse(kept.open().opensSettings(calendar, rationale = true))
    }

    /** Allowed, then taken back in the system settings: Android may ask again, so the dialog comes. */
    @Test fun aPermissionOnceAllowedIsForgotten() {
        val kept = Kept()
        kept.open().asked(calendar)
        kept.open().forgetGranted { it == calendar }
        assertFalse(kept.open().opensSettings(calendar, rationale = false))
    }
}
