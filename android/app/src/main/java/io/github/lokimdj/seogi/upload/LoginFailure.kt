package io.github.lokimdj.seogi.upload

/**
 * What a failed Google sign-in tells the user, by Google's status code
 * (#188). Only the codes Google gives for a cancel, no internet or the app's
 * own setup say so; anything else is not guessed at (a workplace that blocks
 * the app comes back through the consent screen, which says that itself).
 */
enum class LoginFailure {
    NOT_FINISHED,
    OFFLINE,
    APP_SETUP,
    UNKNOWN,
    ;

    companion object {
        /** [code]: `CommonStatusCodes` (CANCELED 16, NETWORK_ERROR 7, DEVELOPER_ERROR 10); null when there is none. */
        fun of(code: Int?): LoginFailure = when (code) {
            16 -> NOT_FINISHED
            7 -> OFFLINE
            10 -> APP_SETUP
            else -> UNKNOWN
        }
    }
}
