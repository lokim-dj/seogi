package io.github.lokimdj.seogi.wear

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.util.concurrent.atomic.AtomicLong

/**
 * Whether a transfer has stopped moving: fed with the bytes gone so far at
 * every look, it is stalled once [looks] of them in a row brought nothing
 * new. Counted in looks, not by the clock: while the watch sleeps nothing
 * looks, and waking up must not read as a long standstill.
 */
class Stall(private val looks: Int) {
    private var last = -1L
    private var still = 0

    fun look(sent: Long): Boolean {
        still = if (sent == last) still + 1 else 0
        last = sent
        return still >= looks
    }
}

/**
 * Writes the whole of [file] into what [open] gives, however long it takes,
 * and throws when nothing moved for [looks] looks, [everyMs] apart. A write
 * the other side does not take hangs, and stopping the coroutine does not
 * end it: [cut] does, by closing what it writes into. It is called when the
 * transfer stalls and when the run itself is stopped, never after the last
 * byte. [atLook] runs at each look.
 */
internal suspend fun writeWhileMoving(
    file: File,
    looks: Int,
    everyMs: Long,
    open: suspend () -> OutputStream,
    cut: suspend () -> Unit,
    atLook: suspend () -> Unit = {},
) = coroutineScope {
    val sent = AtomicLong()
    var written = false
    val watchdog = launch {
        val stall = Stall(looks)
        try {
            while (!stall.look(sent.get())) {
                delay(everyMs)
                atLook()
            }
            throw IOException("nothing moved")
        } finally {
            if (!written) withContext(NonCancellable) { cut() }
        }
    }
    try {
        withContext(Dispatchers.IO) {
            open().use { out ->
                file.inputStream().use { input ->
                    val buf = ByteArray(8 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        sent.addAndGet(n.toLong())
                    }
                }
            }
        }
        written = true
    } finally {
        watchdog.cancel()
    }
}
