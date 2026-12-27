package io.github.lokimdj.seogi.wear

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.provider.Settings
import androidx.core.app.NotificationCompat

/**
 * One quiet notification that recordings wait for the app to be open
 * ([Outbox.cut]), for someone who would not look into the app: a tap opens
 * it, which starts the sending. It comes when a recording is first left
 * behind, and not again after a swipe, except once after the watch restarted
 * or when a send that was held ended with one still there. It is down while
 * such a send goes on, and goes when none is left. Where notifications are
 * not allowed, only the app's own screen says it.
 */
object LeftNotice {
    enum class Step { SHOW, KEEP, REMOVE }

    /**
     * [left] recordings wait for the app; [sending]: a held run is at them;
     * [due]: not said yet; [showing]: not swiped away.
     */
    fun step(left: Int, sending: Boolean, due: Boolean, showing: Boolean): Step = when {
        left == 0 || sending -> Step.REMOVE
        // Only the number changes while it shows; one the user swiped away does not come back for that.
        due || showing -> Step.SHOW
        else -> Step.KEEP
    }

    /** Counts and shows in one step: the sender and the phone's answer come from different threads. */
    @Synchronized
    fun update(context: Context, outbox: Outbox, first: Boolean = false) {
        val nm = context.getSystemService(NotificationManager::class.java)
        // Said in which start of the watch: a restart takes every notification down.
        val said = context.getSharedPreferences("left", Context.MODE_PRIVATE)
        val start = Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, 0)
        val left = outbox.left()
        val due = first || said.getInt(KEY_START, UNSAID) != start
        when (step(left, SendWorker.holding, due, showing = nm.activeNotifications.any { it.id == ID })) {
            Step.SHOW -> {
                nm.notify(ID, notification(context, nm, left))
                said.edit().putInt(KEY_START, start).apply()
            }
            Step.KEEP -> Unit
            Step.REMOVE -> {
                nm.cancel(ID)
                said.edit().remove(KEY_START).apply()
            }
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
    private const val KEY_START = "said_in_start"
    private const val UNSAID = -1
}
