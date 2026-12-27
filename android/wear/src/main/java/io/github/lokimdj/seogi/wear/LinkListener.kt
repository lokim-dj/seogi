package io.github.lokimdj.seogi.wear

import android.util.Log
import com.google.android.gms.wearable.CapabilityInfo
import com.google.android.gms.wearable.DataEvent
import com.google.android.gms.wearable.DataEventBuffer
import com.google.android.gms.wearable.MessageEvent
import com.google.android.gms.wearable.WearableListenerService

/** The phone's answers, its account, and the phone coming back in reach. */
class LinkListener : WearableListenerService() {
    override fun onMessageReceived(event: MessageEvent) {
        val startedAt = Link.savedAt(event.path) ?: return
        val outbox = WatchRecorder.outbox(this)
        outbox.sent(startedAt)
        LeftNotice.update(this, outbox)
    }

    override fun onDataChanged(events: DataEventBuffer) {
        events.filter { it.type == DataEvent.TYPE_CHANGED }.forEach { Account.take(it.dataItem) }
    }

    override fun onCapabilityChanged(info: CapabilityInfo) {
        if (info.name != Link.PHONE || info.nodes.isEmpty()) return
        try {
            SendWorker.now(this).get()
        } catch (e: Exception) {
            // Thrown on, it would end the process; the next recording or opening asks again.
            Log.w("Seogi", "the phone is back, but no run could be queued", e)
        }
    }
}
