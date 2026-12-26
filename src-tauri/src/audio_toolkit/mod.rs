// Derived from Handy (https://github.com/cjpais/Handy), Copyright (c) 2025 CJ Pais, MIT License. See THIRD_PARTY_NOTICES.md.

pub mod audio;
pub mod chunking;
pub mod constants;
pub(crate) mod cpu_engine;
pub mod lang_id;
pub mod text;
pub mod utils;
pub mod vad;

pub use audio::{
    decode_audio_file, decode_audio_start, list_output_devices, read_wav_samples, save_wav_file,
    verify_wav_file, CaptureSink, CaptureVad, VadPolicy,
};
pub use lang_id::detect_output_language;
pub use text::{
    apply_custom_words, normalize_transcription_output, remove_filler_words, OutputLanguageEvidence,
};
pub use utils::get_cpal_host;
pub use vad::{EarshotVad, SileroVad, SpeechScorer, VoiceActivityDetector};
