package io.github.lokimdj.seogi.wear

import androidx.work.WorkInfo

/**
 * What to do with the queue of [SendWorker] so that one run at most waits
 * behind the one going on, and none of the steps leaves it empty.
 */
enum class Follow {
    /** One waits already and looks at everything itself. */
    LEAVE,

    /** Behind the run going on. */
    APPEND,

    /** The one waiting may be sitting out a pause: it goes as soon as the run going on ends. */
    HURRY,

    /** Nothing runs: at once, in place of whatever sits out a pause. */
    REPLACE,
    ;

    companion object {
        /**
         * [atOnce]: something happened (a recording ended, the app opened, the
         * phone came back), which must not wait behind a pause. Otherwise a
         * run is ending and asks for the next one; what waits by then came
         * from such a moment and is not put off.
         */
        fun of(atOnce: Boolean, queue: List<WorkInfo.State>): Follow {
            val waits = queue.any(::waits)
            return when {
                !atOnce -> if (waits) LEAVE else APPEND
                WorkInfo.State.RUNNING !in queue -> REPLACE
                waits -> HURRY
                else -> APPEND
            }
        }

        fun waits(state: WorkInfo.State) = state == WorkInfo.State.ENQUEUED || state == WorkInfo.State.BLOCKED
    }
}
