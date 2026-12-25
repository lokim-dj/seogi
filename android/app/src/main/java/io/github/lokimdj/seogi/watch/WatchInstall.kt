package io.github.lokimdj.seogi.watch

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.wear.remote.interactions.RemoteActivityHelper
import com.google.android.gms.wearable.CapabilityClient
import com.google.android.gms.wearable.Wearable
import kotlin.coroutines.resume
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.tasks.await
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Seogi on the watch, offered from the phone: which connected watches do not
 * have it, and opening its Play page on them. The watch app says it is there
 * with the `seogi_watch` capability (`wear/.../res/values/wear.xml`).
 */
object WatchInstall {
    private const val WATCH = "seogi_watch"
    private const val OPEN_MS = 15_000L

    /** The connected watches without Seogi; none when it cannot be told, so nobody is asked for nothing. */
    suspend fun missing(context: Context): Set<String> = try {
        val connected = Wearable.getNodeClient(context).connectedNodes.await().map { it.id }.toSet()
        if (connected.isEmpty()) {
            emptySet()
        } else {
            val have = Wearable.getCapabilityClient(context)
                .getCapability(WATCH, CapabilityClient.FILTER_ALL).await().nodes.map { it.id }.toSet()
            connected - have
        }
    } catch (e: CancellationException) {
        throw e
    } catch (_: Exception) {
        // No Play services, or no watch was ever paired.
        emptySet()
    }

    /** Which of the watches [missing] Seogi to ask about now: each once, and only [atRest] on the home. */
    fun toAsk(missing: Set<String>, asked: Set<String>, atRest: Boolean): Set<String> =
        if (atRest) missing - asked else emptySet()

    /** Opens Seogi's Play page on [watches]; true when at least one took it. */
    suspend fun open(context: Context, watches: Set<String>): Boolean {
        val page = Intent(Intent.ACTION_VIEW)
            .addCategory(Intent.CATEGORY_BROWSABLE)
            .setData(Uri.parse("market://details?id=${context.packageName}"))
        val helper = RemoteActivityHelper(context)
        return watches.map { openOn(helper, page, it) }.any { it }
    }

    private suspend fun openOn(helper: RemoteActivityHelper, page: Intent, watch: String): Boolean =
        withTimeoutOrNull(OPEN_MS) {
            suspendCancellableCoroutine { waiting ->
                val sent = helper.startRemoteActivity(page, watch)
                sent.addListener({ waiting.resume(runCatching { sent.get() }.isSuccess) }, Runnable::run)
            }
        } ?: false
}
