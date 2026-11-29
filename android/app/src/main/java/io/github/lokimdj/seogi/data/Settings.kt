package io.github.lokimdj.seogi.data

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** The few things the user chooses, in the app's private preferences. */
class Settings(context: Context) {
    private val prefs = context.getSharedPreferences("seogi", Context.MODE_PRIVATE)

    private val _email = MutableStateFlow(prefs.getString(KEY_EMAIL, null))
    private val _wifiOnly = MutableStateFlow(prefs.getBoolean(KEY_WIFI_ONLY, false))

    /**
     * The Google account the recordings go to: null before the first login,
     * empty when signed in but the address could not be read.
     */
    val email: StateFlow<String?> = _email.asStateFlow()

    /** Upload only on an unmetered network. Off by default. */
    val wifiOnly: StateFlow<Boolean> = _wifiOnly.asStateFlow()

    var onboarded: Boolean
        get() = prefs.getBoolean(KEY_ONBOARDED, false)
        set(v) = prefs.edit().putBoolean(KEY_ONBOARDED, v).apply()

    /** The id of the app-made `서기 폰 녹음` folder in the signed-in Drive. */
    var driveFolderId: String?
        get() = prefs.getString(KEY_FOLDER, null)
        set(v) = prefs.edit().putString(KEY_FOLDER, v).apply()

    /**
     * Permissions asked for at least once on this install. Android stops
     * showing a permission's dialog after it was refused twice, so the
     * screens open the app's settings instead; kept here, not only on the
     * screen, so that holds after the app is opened again (#184).
     */
    val askedPermissions: Set<String>
        get() = prefs.getStringSet(KEY_ASKED, null).orEmpty().toSet()

    fun markAsked(permission: String) {
        val now = askedPermissions
        if (permission !in now) prefs.edit().putStringSet(KEY_ASKED, now + permission).apply()
    }

    fun setEmail(value: String?) {
        if (value != _email.value) driveFolderId = null
        prefs.edit().putString(KEY_EMAIL, value).apply()
        _email.value = value
    }

    fun setWifiOnly(value: Boolean) {
        prefs.edit().putBoolean(KEY_WIFI_ONLY, value).apply()
        _wifiOnly.value = value
    }

    private companion object {
        const val KEY_EMAIL = "google_email"
        const val KEY_WIFI_ONLY = "wifi_only"
        const val KEY_ONBOARDED = "onboarded"
        const val KEY_FOLDER = "drive_folder_id"
        const val KEY_ASKED = "asked_permissions"
    }
}
