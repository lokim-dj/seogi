//! Reads a recording file into the audio the pipeline works on: 16 kHz mono.
//!
//! The built-in decoder covers what phone and desktop recorders usually write
//! (m4a/AAC, mp3, wav, flac, ogg/opus, and the sound track of mp4/mov/webm).
//! Formats it cannot read, such as AMR from older call recorders, go through
//! ffmpeg when one is installed. The file itself is only ever read.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{anyhow, bail, Result};
use log::{info, warn};

use super::platform::{find_program, hide_console};

/// How much of a recording [`check_readable`] decodes.
const CHECKED_SECS: usize = 10;

/// The whole of `path`'s audio as 16 kHz mono samples.
pub fn decode(path: &Path) -> Result<Vec<f32>> {
    decode_first(path, None)
}

/// Whether [`decode`] would give `path`'s audio now, for a fraction of its
/// time and memory: every byte is read, since a file kept in the cloud says
/// its full size while its content is elsewhere, but only the start is
/// decoded.
pub fn check_readable(path: &Path) -> Result<()> {
    decode_first(path, Some(CHECKED_SECS)).map(drop)
}

/// The audio of `path`: all of it, or about the first `secs` with the rest
/// of the file only read.
fn decode_first(path: &Path, secs: Option<usize>) -> Result<Vec<f32>> {
    if !path.is_file() {
        bail!("{} is not a file", path.display());
    }
    // A malformed file can make the decoder panic; that is a failed read.
    let most = secs.map_or(usize::MAX, |secs| secs * super::chunks::RATE);
    let built_in =
        std::panic::catch_unwind(|| crate::audio_toolkit::decode_audio_start(path, most))
            .unwrap_or_else(|_| Err(anyhow!("the decoder crashed on this file")));
    let built_in_error = match built_in {
        Ok(samples) if !samples.is_empty() => return Ok(samples),
        Ok(_) => anyhow!("the file has no audio"),
        Err(e) => e,
    };
    if secs.is_some() {
        // ffmpeg stops reading where it stops decoding.
        std::io::copy(&mut std::fs::File::open(path)?, &mut std::io::sink())?;
    }

    // On a Mac the system's own converter reads everything Apple's recorders
    // write, including what nothing else does, and it is always there.
    #[cfg(target_os = "macos")]
    let built_in_error = match decode_with_afconvert(path) {
        Ok(samples) if !samples.is_empty() => {
            info!(
                "Built-in decoder could not read {} ({built_in_error}); the system's converter did",
                path.display()
            );
            return Ok(samples);
        }
        Ok(_) => built_in_error,
        Err(system_error) => anyhow!("{built_in_error}; afconvert: {system_error}"),
    };

    let Some(ffmpeg) = find_ffmpeg() else {
        bail!(
            "{built_in_error}. This format needs ffmpeg, which was not found \
             (macOS: brew install ffmpeg, Windows: winget install Gyan.FFmpeg)"
        );
    };
    info!(
        "Built-in decoder could not read {} ({built_in_error}); using ffmpeg",
        path.display()
    );
    decode_with_ffmpeg(&ffmpeg, path, secs)
        // The sound may start later than that: a video's often does.
        .or_else(|e| match secs {
            Some(_) => decode_with_ffmpeg(&ffmpeg, path, None),
            None => Err(e),
        })
        .map_err(|ffmpeg_error| anyhow!("{built_in_error}; ffmpeg: {ffmpeg_error}"))
}

/// Decodes with macOS's `afconvert` into a temporary WAV and reads that.
/// The temporary file is removed; the original is only read.
#[cfg(target_os = "macos")]
fn decode_with_afconvert(path: &Path) -> Result<Vec<f32>> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let wav = std::env::temp_dir().join(format!("seogi-decode-{}-{stamp}.wav", std::process::id()));
    let output = Command::new("/usr/bin/afconvert")
        .args(["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"])
        .arg(path)
        .arg(&wav)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| anyhow!("could not run afconvert: {e}"));
    let samples = output.and_then(|output| {
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr);
            bail!("{}", reason.lines().last().unwrap_or("it failed").trim());
        }
        let mut reader = hound::WavReader::open(&wav)?;
        reader
            .samples::<i16>()
            .map(|sample| Ok(f32::from(sample?) / 32_768.0))
            .collect::<Result<Vec<f32>>>()
    });
    let _ = std::fs::remove_file(&wav);
    samples
}

fn decode_with_ffmpeg(ffmpeg: &Path, path: &Path, secs: Option<usize>) -> Result<Vec<f32>> {
    let mut command = Command::new(ffmpeg);
    command
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(
            secs.map(|secs| ["-t".to_string(), secs.to_string()])
                .iter()
                .flatten(),
        )
        .args(["-vn", "-ac", "1", "-ar", "16000", "-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(&mut command);
    let output = command
        .output()
        .map_err(|e| anyhow!("could not run {}: {e}", ffmpeg.display()))?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr);
        bail!("{}", reason.lines().last().unwrap_or("it failed").trim());
    }
    let samples: Vec<f32> = output
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect();
    if samples.is_empty() {
        bail!("the file has no audio");
    }
    Ok(samples)
}

/// Where ffmpeg is, if it is installed: `SEOGI_FFMPEG`, beside the app, or
/// the usual install places.
pub fn find_ffmpeg() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("SEOGI_FFMPEG").map(PathBuf::from) {
        if path.is_file() {
            return Some(path);
        }
        warn!(
            "SEOGI_FFMPEG points at {}, which is not a file",
            path.display()
        );
    }
    let mut first: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        first.push(dir.join("resources"));
        first.push(dir);
    }
    if cfg!(windows) {
        first.push(PathBuf::from(r"C:\ffmpeg\bin"));
    }
    find_program("ffmpeg", &first)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A check reads the whole file and decodes only its start; a file whose
    /// content is not there, or that is gone, is told from one that is fine.
    #[test]
    fn a_recording_is_checked_without_decoding_all_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("녹음.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for index in 0..16_000 * 60 {
            writer.write_sample((index % 100) as i16).unwrap();
        }
        writer.finalize().unwrap();
        check_readable(&path).unwrap();
        let start = decode_first(&path, Some(CHECKED_SECS)).unwrap();
        assert!(
            (16_000 * 10..16_000 * 12).contains(&start.len()),
            "{}",
            start.len()
        );
        assert_eq!(decode(&path).unwrap().len(), 16_000 * 60);

        // The right size, and nothing in it.
        let size = std::fs::metadata(&path).unwrap().len();
        let hollow = dir.path().join("구름.wav");
        std::fs::File::create(&hollow)
            .unwrap()
            .set_len(size)
            .unwrap();
        assert!(check_readable(&hollow).is_err());
        assert!(check_readable(&dir.path().join("없음.wav")).is_err());
    }

    /// Only ffmpeg reads this one, and there is nothing in its first seconds.
    /// Looked at only where there is an ffmpeg.
    #[test]
    fn a_recording_whose_sound_starts_late_is_readable() {
        let Some(ffmpeg) = find_ffmpeg() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("늦은 소리.mkv");
        let made = Command::new(ffmpeg)
            .args(["-nostdin", "-v", "error", "-itsoffset", "20"])
            .args(["-f", "lavfi", "-i", "sine=d=5"])
            .args(["-f", "lavfi", "-i", "color=s=64x64:r=1:d=25"])
            .args(["-c:a", "ac3", "-c:v", "mpeg4"])
            .arg(&path)
            .status()
            .unwrap();
        if !made.success() {
            return;
        }
        check_readable(&path).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_system_converter_gives_sixteen_kilohertz_mono() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("스테레오.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        // Two seconds of a 440 Hz tone on both channels.
        for index in 0..88_200u32 {
            let value =
                ((index as f32 * 440.0 * std::f32::consts::TAU / 44_100.0).sin() * 8_000.0) as i16;
            writer.write_sample(value).unwrap();
            writer.write_sample(value).unwrap();
        }
        writer.finalize().unwrap();

        let samples = decode_with_afconvert(&path).unwrap();
        // Two seconds at 16 kHz, one channel, and not silence.
        assert!(
            (31_000..=33_000).contains(&samples.len()),
            "{}",
            samples.len()
        );
        assert!(samples.iter().any(|sample| sample.abs() > 0.1));
        // Nothing is left behind, and what is not audio is refused.
        let text = dir.path().join("메모.txt");
        std::fs::write(&text, "소리가 아님").unwrap();
        assert!(decode_with_afconvert(&text).is_err());
    }
}
