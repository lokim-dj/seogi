package io.github.lokimdj.seogi

import android.content.ComponentName
import android.content.ServiceConnection
import android.os.Binder
import androidx.test.core.app.ApplicationProvider
import io.github.lokimdj.seogi.dictation.EngineGone
import io.github.lokimdj.seogi.dictation.EngineService
import io.github.lokimdj.seogi.dictation.KeyWork
import io.github.lokimdj.seogi.dictation.Loaded
import io.github.lokimdj.seogi.dictation.RemoteEngine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.lang.reflect.InvocationTargetException

/**
 * Diag (#98 follow-up): the engine's process ends while the key holds it
 * (Loaded keeps it 3 minutes), Android restarts the bound EngineService and
 * connects it again. The next sentence must reach it; today RemoteEngine.gone
 * stays true, the call throws EngineGone, the key says "failed" and the sound
 * is dropped. Red until RemoteEngine (or the caller) recovers.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class, sdk = [34])
class EngineAfterDeathTest {
    private val context = ApplicationProvider.getApplicationContext<android.app.Application>()
    private val component = ComponentName(context, EngineService::class.java)

    private fun newRemote(): RemoteEngine =
        RemoteEngine::class.java.getDeclaredConstructor(android.content.Context::class.java)
            .apply { isAccessible = true }.newInstance(context)

    private fun connection(r: RemoteEngine) =
        RemoteEngine::class.java.getDeclaredField("connection").apply { isAccessible = true }.get(r) as ServiceConnection

    /** RemoteEngine.call through its private warm() (transcribe goes through the same call). */
    private fun callEngine(r: RemoteEngine) {
        val m = RemoteEngine::class.java.getDeclaredMethod("warm").apply { isAccessible = true }
        try { m.invoke(r) } catch (e: InvocationTargetException) { throw e.targetException }
    }

    private fun answering() = object : Binder() {
        override fun onTransact(code: Int, data: android.os.Parcel, reply: android.os.Parcel?, flags: Int): Boolean {
            reply?.writeInt(1); reply?.writeString(""); return true
        }
    }

    @Test fun afterAndroidRestartsTheEngineTheNextSentenceReachesIt() {
        val remote = newRemote()
        val conn = connection(remote)
        conn.onServiceConnected(component, answering())
        val engine = Loaded(CoroutineScope(SupervisorJob() + Dispatchers.Default), 3 * 60_000L) { remote }

        conn.onServiceDisconnected(component)          // :engine killed for memory
        conn.onServiceConnected(component, answering()) // Android restarts the bound service

        val text: String? = try {
            runBlocking { engine.use { callEngine(it); "둘째 문장" } }
        } catch (e: EngineGone) {
            null
        }
        assertEquals(KeyWork.End.TYPE, KeyWork.end(text, waited = true))
    }
}
