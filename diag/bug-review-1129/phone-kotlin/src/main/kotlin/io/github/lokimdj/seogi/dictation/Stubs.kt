package io.github.lokimdj.seogi.dictation

// STUBS (not verbatim): the native engine and the model's file, which EngineService.kt
// names but which the RemoteEngine path under test never reaches.
class SpeechEngine private constructor() : AutoCloseable {
    fun transcribe(pcm: FloatArray): String = error("stub")
    override fun close() {}
    companion object {
        const val RATE = 16_000
        fun open(model: java.io.File): SpeechEngine = error("stub: no native engine on the JVM")
    }
}

object DictationModel {
    fun file(context: android.content.Context) = java.io.File(context.filesDir, "model.gguf")
}
