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

        /**
         * Whether a tap on [r] tries it again. Not one that goes nowhere
         * before the first login, nor one whose file is gone: there is
         * nothing left to send.
         */
        fun triesAgain(r: Recording, account: String?): Boolean =
            r.upload == UploadState.FAILED && r.error != UploadError.MISSING_ON_PHONE &&
                of(r, account, wifiOnly = false, net = Net.UNMETERED) != ON_PHONE

        /**
         * Google was out of reach and the queue sits out the wait after that,
         * though by now it could go: worth trying at once while the user looks.
         */
        fun couldGoNow(all: List<Recording>, account: String?, wifiOnly: Boolean, net: Net): Boolean =
            account != null && net != Net.NONE && !(wifiOnly && net == Net.METERED) &&
                all.any { it.upload == UploadState.FAILED && it.error == UploadError.OFFLINE }
    }
}
