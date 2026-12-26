package io.github.lokimdj.seogi.wear

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat

/**
 * One quiet notification that recordings wait for the app to be open
 * ([Outbox.cut]), for someone who would not look into the app: a tap opens
 * it, which starts the sending. It comes when a recording is first left
 * behind, never again for the same one, and goes when none is left. Where
 * notifications are not allowed, only the app's own screen says it.
 */
object LeftNotice {
    enum class Step { SHOW, KEEP, REMOVE }

    /** [left] recordings wait for the app; [first]: one of them only just began to; [showing]: not swiped away. */
    fun step(left: Int, first: Boolean, showing: Boolean): Step = when {
        left == 0 -> Step.REMOVE
        // Only the number changes while it shows; one the user swiped away does not come back for that.
        first || showing -> Step.SHOW
        else -> Step.KEEP
    }

    fun update(context: Context, outbox: Outbox, first: Boolean = false) {
        val nm = context.getSystemService(NotificationManager::class.java)
        val left = outbox.left()
        when (step(left, first, showing = nm.activeNotifications.any { it.id == ID })) {
            Step.SHOW -> nm.notify(ID, notification(context, nm, left))
            Step.KEEP -> Unit
            Step.REMOVE -> nm.cancel(ID)
        }
    }

    private fun notification(context: Context, nm: NotificationManager, left: Int): Notification {
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL, context.getString(R.string.channel_left), NotificationManager.IMPORTANCE_LOW),
        )
        return NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_mark)
            .setColor(context.getColor(R.color.seal_red))
            .setContentTitle(context.getString(R.string.left_title, left))
            .setContentText(context.getString(R.string.left_text))
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setLocalOnly(true)
            .setContentIntent(
                PendingIntent.getActivity(
                    context, 0, Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                    PendingIntent.FLAG_IMMUTABLE,
                ),
            )
            .build()
    }

    private const val CHANNEL = "left"
    private const val ID = 3
}
