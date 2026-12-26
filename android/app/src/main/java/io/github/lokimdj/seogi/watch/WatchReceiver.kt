package io.github.lokimdj.seogi.watch

import android.os.PowerManager
import com.google.android.gms.wearable.ChannelClient
import com.google.android.gms.wearable.Wearable
import com.google.android.gms.wearable.WearableListenerService
import io.github.lokimdj.seogi.SeogiApp
import io.github.lokimdj.seogi.record.CalendarPick
import io.github.lokimdj.seogi.record.CalendarReader
import io.github.lokimdj.seogi.record.RecorderService
import io.github.lokimdj.seogi.record.SessionDir
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.tasks.await
import java.io.File
import java.time.ZoneId

/**
 * Receives the recordings the watch made (issue #270). Google Play services
 * starts it when the watch opens a channel, even with Seogi closed.
 */
class WatchReceiver : WearableListenerService() {
    override fun onChannelOpened(channel: ChannelClient.Channel) {
        val incoming = WatchLink.parse(channel.path) ?: return
        val app = application as SeogiApp
        val channels = Wearable.getChannelClient(this)
        val messages = Wearable.getMessageClient(this)
        val intake = WatchIntake(
            inbox = File(filesDir, "watch-in"),
            received = File(filesDir, "watch-in/received.txt"),
            sessions = SessionDir(RecorderService.sessionDir(this)),
            isSaved = { id -> app.store.get(id)?.mediaUri != null },
            eventTitle = { at -> CalendarPick.current(CalendarReader.today(this, at), at)?.title },
            save = { sessions, id -> app.saveSession(sessions, id, recovered = false) },
        )
        // A long meeting takes minutes over Bluetooth; the phone may be asleep in a pocket.
        val wake = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "seogi:watch")
            .apply { acquire(WAKE_MS) }
        // Done here, not handed off: this runs on the listener's own thread,
        // and while it runs Play services keeps the service, and so the app,
        // alive; work left after it returns could be frozen with the app.
        runBlocking {
            try {
                val saved = channels.getInputStream(channel).await().use { intake.take(incoming, it, ZoneId.systemDefault().id) }
                if (saved) messages.sendMessage(channel.nodeId, WatchLink.saved(incoming.startedAt), null).await()
            } catch (_: Exception) {
                // The watch keeps its copy and tries again.
            } finally {
                try { channels.close(channel).await() } catch (_: Exception) {}
                wake.takeIf { it.isHeld }?.release()
            }
        }
    }

    companion object {
        /** Let go when the channel ends; this only bounds it. A whole day's meeting may take over an hour. */
        private const val WAKE_MS = 2 * 60 * 60 * 1000L
    }
}
