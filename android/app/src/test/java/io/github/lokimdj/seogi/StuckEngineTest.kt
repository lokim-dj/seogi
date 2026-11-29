package io.github.lokimdj.seogi

import android.content.ComponentName
import android.content.ServiceConnection
import android.os.Binder
import android.os.IBinder
import androidx.test.core.app.ApplicationProvider
import io.github.lokimdj.seogi.dictation.EngineGone
import io.github.lokimdj.seogi.dictation.EngineService
import io.github.lokimdj.seogi.dictation.Loaded
import io.github.lokimdj.seogi.dictation.RemoteEngine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.lang.reflect.InvocationTargetException
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

/**
 * #121 (#96 follow-up): an engine call that never returns. Binder.transact
 * waits without end, on the key's one engine thread and inside Loaded's turn,
 * so before the fix every later sentence queued behind it for good (each try
 * said "queued") until the :dictation process was restarted. Each call now has
 * a time limit, past which the engine is ended and the next sentence goes to
 * a new one.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class, sdk = [34])
class StuckEngineTest {
    private val context = ApplicationProvider.getApplicationContext<android.app.Application>()
    private val component = ComponentName(context, EngineService::class.java)
    private val never = CountDownLatch(1)

    @After fun letTheStuckCallGo() = never.countDown()

    /** A RemoteEngine connected to [binder], whose calls may take [limitMs] (scaled down from minutes). */
    private fun connected(binder: IBinder, limitMs: Long = 300): RemoteEngine {
        val r = RemoteEngine(context) { limitMs }
        val conn = RemoteEngine::class.java.getDeclaredField("connection")
            .apply { isAccessible = true }.get(r) as ServiceConnection
        conn.onServiceConnected(component, binder)
        return r
    }

    /** RemoteEngine.call through its private warm() (transcribe goes through the same call). */
    private fun callEngine(r: RemoteEngine) {
        val m = RemoteEngine::class.java.getDeclaredMethod("warm").apply { isAccessible = true }
        try { m.invoke(r) } catch (e: InvocationTargetException) { throw e.targetException }
    }

    private fun answering(afterMs: Long = 0) = object : Binder() {
        override fun onTransact(code: Int, data: android.os.Parcel, reply: android.os.Parcel?, flags: Int): Boolean {
            Thread.sleep(afterMs)
            reply?.writeInt(1); reply?.writeString(""); return true
        }
    }

    /** A binder call that never answers. */
    private fun hanging() = object : Binder() {
        override fun onTransact(code: Int, data: android.os.Parcel, reply: android.os.Parcel?, flags: Int): Boolean {
            never.await()
            reply?.writeInt(1); reply?.writeString(""); return true
        }
    }

    @Test fun aSentenceAfterAStuckOneIsStillWritten() = runBlocking {
        // DictationService's set-up: one engine thread, Loaded on it.
        val thread = Executors.newSingleThreadExecutor { r -> Thread(r, "seogi-asr").apply { isDaemon = true } }
        val ctx = thread.asCoroutineDispatcher()
        val scope = CoroutineScope(SupervisorJob() + ctx)
        var opens = 0
        val engine = Loaded(scope, 3 * 60_000L) { if (opens++ == 0) connected(hanging()) else connected(answering()) }
        val again = { t: Throwable -> EngineGone.worthAnotherTry(t) }

        // First sentence: the engine never answers.
        val first = scope.async { runCatching { engine.use(again) { callEngine(it); "첫째" } } }
        Thread.sleep(100)

        // Second sentence, said while the first is stuck: it must still be written.
        val done = CompletableFuture<String>()
        scope.launch { done.complete(engine.use(again) { callEngine(it); "둘째" }) }
        val second = try { done.get(3, TimeUnit.SECONDS) } catch (_: TimeoutException) { null }

        assertEquals("the second sentence never got the engine: it waits behind a call that never returns", "둘째", second)
        assertTrue("the stuck call ends as the engine gone", first.await().exceptionOrNull() is EngineGone)
        assertEquals("the second sentence went to a newly opened engine", 2, opens)
        scope.cancel()
        thread.shutdown()
    }

    @Test fun aSlowCallWithinItsLimitIsNotCut() {
        callEngine(connected(answering(afterMs = 100), limitMs = 2_000))
    }
}
