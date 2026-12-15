package io.github.lokimdj.seogi.wear

import android.content.Context
import android.net.Uri
import com.google.android.gms.wearable.DataItem
import com.google.android.gms.wearable.DataMapItem
import com.google.android.gms.wearable.Wearable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.tasks.await

/**
 * The Google account the paired phone's Seogi sends recordings to, as the
 * phone tells it (`app/.../watch/AccountShare.kt`, same path and keys): the one thing the watch
 * says besides its record key.
 */
object Account {
    const val PATH = "/seogi/account"
    const val KEY_SIGNED_IN = "signed_in"
    const val KEY_EMAIL = "email"

    sealed interface Known {
        /** The phone has not told this watch anything yet. */
        data object Unknown : Known
        /** The phone's Seogi has no Google account: recordings would wait there. */
        data object SignedOut : Known
        data class SignedIn(val email: String) : Known
    }

    private val _state = MutableStateFlow<Known>(Known.Unknown)
    val state: StateFlow<Known> = _state.asStateFlow()

    fun take(item: DataItem) {
        if (item.uri.path != PATH) return
        val map = DataMapItem.fromDataItem(item).dataMap
        _state.value = if (map.getBoolean(KEY_SIGNED_IN)) Known.SignedIn(map.getString(KEY_EMAIL).orEmpty()) else Known.SignedOut
    }

    /** Reads what the phone last said; Play services keeps it on the watch. */
    suspend fun load(context: Context) {
        try {
            val items = Wearable.getDataClient(context).getDataItems(Uri.parse("wear://*$PATH")).await()
            try { items.forEach(::take) } finally { items.release() }
        } catch (_: Exception) {}
    }
}
