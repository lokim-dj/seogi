package diag

import android.content.ComponentName
import android.content.ContextWrapper
import android.content.ServiceConnection
import android.os.IBinder
import io.github.lokimdj.seogi.dictation.EngineGone
import io.github.lokimdj.seogi.dictation.KeyWork
import io.github.lokimdj.seogi.dictation.Loaded
import io.github.lokimdj.seogi.dictation.RemoteEngine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test
import java.lang.reflect.InvocationTargetException
import java.lang.reflect.Proxy

/**
 * The speech engine's process ends while the key holds it open (Android needed
 * the memory, within the 3 minutes Loaded keeps it), and Android restarts the
 * bound EngineService and connects it again. The next sentence should reach the
 * live engine. It does not: RemoteEngine.gone is set by onServiceDisconnected
 * and never cleared, and Loaded keeps handing out that RemoteEngine, so the
 * call throws EngineGone, DictationService says "failed" and drops the sound.
 *
 * RemoteEngine.kt is verbatim. Its constructor, its `connection` and its
 * private `warm()` (which goes through the same `call()` as `transcribe`) are
 * reached by reflection: `transcribe` itself first copies the sound into
 * SharedMemory, native code that does not run on the JVM.
 */
class EngineAfterDeathTest {
    private val component = ComponentName("io.github.lokimdj.seogi", "io.github.lokimdj.seogi.dictation.EngineService")

    /** A live engine's binder, as Android hands it over (never called: the check fails before). */
    private fun liveBinder(): IBinder = Proxy.newProxyInstance(IBinder::class.java.classLoader, arrayOf(IBinder::class.java)) { _, m, _ ->
        when (m.returnType) { java.lang.Boolean.TYPE -> true; else -> null }
    } as IBinder

    private fun newRemote(): RemoteEngine {
        val c = RemoteEngine::class.java.getDeclaredConstructor(android.content.Context::class.java)
        c.isAccessible = true
        return c.newInstance(ContextWrapper(null))
    }

    private fun connection(r: RemoteEngine): ServiceConnection =
        RemoteEngine::class.java.getDeclaredField("connection").apply { isAccessible = true }.get(r) as ServiceConnection

    /** RemoteEngine.call through its private warm(); Kotlin's exception unwrapped. */
    private fun callEngine(r: RemoteEngine) {
        val m = RemoteEngine::class.java.getDeclaredMethod("warm").apply { isAccessible = true }
        try { m.invoke(r) } catch (e: InvocationTargetException) { throw e.targetException }
    }

    @Test fun afterAndroidRestartsTheEngineTheHeldConnectionReachesIt() {
        val remote = newRemote()
        val conn = connection(remote)
        conn.onServiceConnected(component, liveBinder())          // opened for an earlier sentence
        // Loaded holds it for 3 minutes (DictationService.kt:74, IDLE_MS).
        val engine = Loaded(CoroutineScope(SupervisorJob() + Dispatchers.Default), 3 * 60_000L) { remote }

        conn.onServiceDisconnected(component)                     // :engine killed for memory
        conn.onServiceConnected(component, liveBinder())          // Android restarts the bound service

        val binderField = RemoteEngine::class.java.getDeclaredField("binder").apply { isAccessible = true }
        assertNotNull("Android has connected a live engine again", binderField.get(remote))

        // The next sentence, as DictationService.stopAndWrite runs it (engine.use, then the catch at :599-604).
        val text: String? = try {
            runBlocking { engine.use { callEngine(it); "둘째 문장" } }
        } catch (e: EngineGone) {
            println("next sentence failed: EngineGone: ${e.message}")
            null
        }
        // null -> KeyWork.End.FAILED: the "받아쓰지 못했어요" toast; the sound is not kept.
        assertEquals(KeyWork.End.TYPE, KeyWork.end(text, waited = true))
    }
}
