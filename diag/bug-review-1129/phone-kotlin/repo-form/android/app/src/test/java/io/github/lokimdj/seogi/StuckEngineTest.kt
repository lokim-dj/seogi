package io.github.lokimdj.seogi

import io.github.lokimdj.seogi.dictation.KeyWork
import io.github.lokimdj.seogi.dictation.Loaded
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.Assert.assertNotNull
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors

/**
 * #96 follow-up: an engine call that never returns (RemoteEngine.call's
 * Binder.transact has no timeout). After the key's time cap lets go, nothing
 * abandons the stuck call: every later sentence queues behind it on the one
 * engine thread, inside Loaded's mutex, for good. Dictation stays dead (each
 * try says "queued") until the :dictation process is restarted.
 */
class StuckEngineTest {
    private class Hanging : AutoCloseable {
        val never = CountDownLatch(1)
        fun transcribe(pcm: FloatArray): String { never.await(); return "late" } // a binder call that never answers
        override fun close() {}
    }

    @Test fun aSentenceAfterTheCapHasLetGoOfAStuckRunIsStillWritten() = runBlocking {
        // DictationService's set-up: one engine thread, Loaded on it (DictationService.kt:71-74).
        val thread = Executors.newSingleThreadExecutor { r -> Thread(r, "seogi-asr").apply { isDaemon = true } }
        val ctx = thread.asCoroutineDispatcher()
        val scope = CoroutineScope(SupervisorJob() + ctx)
        val engine = Loaded(scope, 3 * 60_000L) { Hanging() }

        // First sentence: the engine hangs (DictationService.kt:592-596).
        scope.launch { withContext(ctx) { engine.use { it.transcribe(FloatArray(16_000)) } } }
        Thread.sleep(200)

        // The cap is 20 s + speech; the key lets go (letGo) but the run is not abandoned.
        // Second sentence, well after the cap (scaled down here): it should be written.
        val done = java.util.concurrent.CompletableFuture<String>()
        scope.launch { done.complete(engine.use { "둘째" }) }
        val second = try { done.get(3, java.util.concurrent.TimeUnit.SECONDS) } catch (_: java.util.concurrent.TimeoutException) { null }
        // The key's bookkeeping meanwhile: inFlight is still 1, so the run "waits its turn" without end.
        println("KeyWork.turns(inFlight = 1) = ${KeyWork.turns(1)}; second sentence = $second")
        assertNotNull("the second sentence never got the engine: it waits behind a call that never returns", second)
    }
}
