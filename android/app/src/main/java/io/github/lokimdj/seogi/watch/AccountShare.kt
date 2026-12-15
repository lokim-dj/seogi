package io.github.lokimdj.seogi.watch

import android.content.Context
import com.google.android.gms.wearable.PutDataMapRequest
import com.google.android.gms.wearable.Wearable
import kotlinx.coroutines.tasks.await

/**
 * Tells the watch which Google account its recordings go to, so its screen
 * can say so (the watch keeps only the record key). A data item, kept by
 * Google Play services and read by the watch whenever it looks; the watch
 * reads the same path and keys in `wear/.../Account.kt`.
 */
object AccountShare {
    const val PATH = "/seogi/account"
    const val KEY_SIGNED_IN = "signed_in"
    const val KEY_EMAIL = "email"

    /** [email] as Settings keeps it: null before any login, empty when the address is unknown. */
    suspend fun publish(context: Context, email: String?) {
        try {
            val request = PutDataMapRequest.create(PATH).apply {
                dataMap.putBoolean(KEY_SIGNED_IN, email != null)
                dataMap.putString(KEY_EMAIL, email.orEmpty())
            }.asPutDataRequest().setUrgent()
            Wearable.getDataClient(context).putDataItem(request).await()
        } catch (_: Exception) {
            // No watch, or no Play services: nothing to tell.
        }
    }
}
