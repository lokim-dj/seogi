package io.github.lokimdj.seogi.wear

import com.google.android.gms.wearable.CapabilityInfo
import com.google.android.gms.wearable.MessageEvent
import com.google.android.gms.wearable.WearableListenerService

/** The phone's answers, and the phone coming back in reach. */
class LinkListener : WearableListenerService() {
    override fun onMessageReceived(event: MessageEvent) {
        val startedAt = Link.savedAt(event.path) ?: return
        WatchRecorder.outbox(this).sent(startedAt)
    }

    override fun onCapabilityChanged(info: CapabilityInfo) {
        if (info.name == Link.PHONE && info.nodes.isNotEmpty()) SendWorker.nudge(this)
    }
}
