package io.github.lokimdj.seogi

import androidx.test.core.app.ApplicationProvider
import io.github.lokimdj.seogi.data.Settings
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class, sdk = [34])
class AskedPermissionsTest {
    private val context = ApplicationProvider.getApplicationContext<android.app.Application>()

    /** #184: a permission asked for once is remembered after the app is opened again. */
    @Test fun anAskedPermissionIsRememberedAcrossStarts() {
        assertTrue(Settings(context).askedPermissions.isEmpty())
        Settings(context).markAsked("android.permission.READ_CALENDAR")
        Settings(context).markAsked("android.permission.RECORD_AUDIO")
        Settings(context).markAsked("android.permission.READ_CALENDAR")
        assertEquals(
            setOf("android.permission.READ_CALENDAR", "android.permission.RECORD_AUDIO"),
            Settings(context).askedPermissions,
        )
    }
}
