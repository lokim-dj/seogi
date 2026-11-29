package io.github.lokimdj.seogi

import android.app.NotificationManager
import androidx.test.core.app.ApplicationProvider
import io.github.lokimdj.seogi.record.Notifications
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class, sdk = [34])
class NoticeChannelTest {
    private val context = ApplicationProvider.getApplicationContext<android.app.Application>()
    private val nm = context.getSystemService(NotificationManager::class.java)

    /** #203: a recording that stopped or could not be saved is told on its own channel, not the uploads'. */
    @Test fun aStoppedRecordingIsToldOnItsOwnChannel() {
        shadowOf(context).grantPermissions(android.Manifest.permission.POST_NOTIFICATIONS)
        Notifications.createChannels(context)
        assertNotNull(nm.getNotificationChannel(Notifications.CH_NOTICE))
        Notifications.recordingStopped(context, R.string.stopped_no_space)
        assertEquals(Notifications.CH_NOTICE, shadowOf(nm).allNotifications.single().channelId)
        nm.cancelAll()
        Notifications.saveFailed(context)
        assertEquals(Notifications.CH_NOTICE, shadowOf(nm).allNotifications.single().channelId)
    }
}
