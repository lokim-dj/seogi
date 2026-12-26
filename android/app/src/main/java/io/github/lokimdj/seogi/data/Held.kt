package io.github.lokimdj.seogi.data

/** What the phone is connected to, as far as uploading goes. */
enum class Net { NONE, METERED, UNMETERED }

/** Why a recording is still only on the phone with nothing wrong: calm, unlike a failure. */
enum class Held {
    /** Nobody ever signed in here, so it goes nowhere; the one login line says how it would. */
    ON_PHONE,
    INTERNET,
    WIFI,
    /** Its turn comes by itself. */
    QUEUE,
    ;

    companion object {
        /**
         * Null when [r] is not held: uploading, uploaded, or failed in a way
         * that needs a look. That includes a login that was there and ran
         * out: [account] is then still known, and null only before the first
         * one.
         */
        fun of(r: Recording, account: String?, wifiOnly: Boolean, net: Net): Held? {
            val offline = r.upload == UploadState.FAILED && r.error == UploadError.OFFLINE
            val noLogin = r.upload == UploadState.FAILED && r.error == UploadError.NEED_LOGIN
            return when {
                account == null && (r.upload == UploadState.WAITING || offline || noLogin) -> ON_PHONE
                r.upload != UploadState.WAITING && !offline -> null
                net == Net.NONE -> INTERNET
                wifiOnly && net == Net.METERED -> WIFI
                // Connected as far as Android says, but Google was out of reach: the queue tries again.
                offline -> INTERNET
                else -> QUEUE
            }
        }
    }
}
