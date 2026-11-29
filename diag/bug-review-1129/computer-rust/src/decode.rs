//! decode_chunk (pipeline.rs:379-449) and halve (451-477) verbatim at 43a9f95,
//! and the per-chunk tolerance check of decode_chunks (pipeline.rs:362-371)
//! verbatim inside a driver loop. STUBS: Job/Request/RunOptions/Monitor/
//! engine/lines_of are minimal stand-ins so the copied bodies compile
//! unchanged; the engine fails on any run that touches one hard stretch.
#![allow(dead_code)]
use std::ops::Range;
use anyhow::{anyhow, Result};
use crate::chunks::{Chunk, RATE};
macro_rules! warn { ($($t:tt)*) => { let _ = format!($($t)*); } }
const MAX_CHUNK_ATTEMPTS: usize = 3;
#[derive(Debug)] pub enum EngineError { Cancelled, Failed(String) }
impl std::fmt::Display for EngineError { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{self:?}") } }
pub struct RunOutput;
pub struct RunOptions;
pub struct Model;
#[derive(Default, Debug)] pub struct Stats { pub chunks: u32, pub failed_chunks: u32 }
pub struct Segment;
pub struct Tm { pub bad: Range<usize>, pub runs: std::cell::Cell<u32> }
impl Tm {
    // The stub engine: the pcm handed in is checked by its length/offset via a
    // marker sample (index into the recording) written by the test.
    fn run_recording_chunk(&self, pcm: Vec<f32>, _o: &RunOptions, _m: &Model) -> std::result::Result<RunOutput, EngineError> {
        self.runs.set(self.runs.get() + 1);
        let start = pcm[0] as usize; let end = pcm[pcm.len() - 1] as usize + 1;
        if start < self.bad.end && self.bad.start < end { Err(EngineError::Failed("output loops".into())) } else { Ok(RunOutput) }
    }
}
pub struct Job<'a> { pub tm: &'a Tm, pub model: &'a Model }
pub struct Request<'a> { pub pcm: &'a [f32], pub vocabulary: &'a () }
pub trait Monitor { fn wait_for_engine(&self) {} fn cancelled(&self) -> bool { false } }
struct M; impl Monitor for M {}
pub struct Corrected;
#[derive(Clone, Copy)]
struct Decoding<'a> { job: &'a Job<'a>, request: &'a Request<'a>, options: &'a RunOptions, monitor: &'a dyn Monitor }
fn lines_of(_c: &Chunk, _o: &RunOutput, _v: &(), _s: &mut Stats, _k: &mut Vec<Corrected>) -> Vec<Segment> { vec![Segment] }
/// One chunk's lines. A chunk the model cannot get through (it stops when
/// its output starts looping) is cut in two and tried again: the halves give
/// the model a different run to decode. `None` if cancelled.
fn decode_chunk(
    with: &Decoding<'_>,
    chunk: &Chunk,
    stats: &mut Stats,
    corrections: &mut Vec<Corrected>,
    depth: u32,
) -> Result<Option<Vec<Segment>>> {
    let Decoding {
        job,
        request,
        options,
        monitor,
    } = *with;
    let mut attempts = 0;
    let result = loop {
        monitor.wait_for_engine();
        if monitor.cancelled() {
            return Ok(None);
        }
        attempts += 1;
        let pcm = request.pcm[chunk.range.clone()].to_vec();
        match job.tm.run_recording_chunk(pcm, options, job.model) {
            // A dictation's cancel caught this chunk: it is not our cancel.
            Err(EngineError::Cancelled) if attempts < MAX_CHUNK_ATTEMPTS => {
                warn!("A chunk was interrupted; trying it again");
            }
            other => break other,
        }
    };

    match result {
        Ok(output) => Ok(Some(lines_of(
            chunk,
            &output,
            request.vocabulary,
            stats,
            corrections,
        ))),
        Err(error) => {
            let halves =
                (depth < 2 && chunk.range.len() > 4 * RATE).then(|| halve(chunk, request.pcm));
            match halves {
                Some((first, second)) => {
                    warn!(
                        "Chunk {:.1}-{:.1}s failed ({error}); trying it in two halves",
                        first.range.start as f64 / RATE as f64,
                        second.range.end as f64 / RATE as f64
                    );
                    let mut lines = Vec::new();
                    for half in [first, second] {
                        match decode_chunk(with, &half, stats, corrections, depth + 1)? {
                            Some(more) => lines.extend(more),
                            None => return Ok(None),
                        }
                    }
                    Ok(Some(lines))
                }
                None => {
                    warn!(
                        "Leaving out {:.1}-{:.1}s: {error}",
                        chunk.range.start as f64 / RATE as f64,
                        chunk.range.end as f64 / RATE as f64
                    );
                    stats.failed_chunks += 1;
                    Ok(Some(Vec::new()))
                }
            }
        }
    }
}

/// `chunk` cut at the quietest point of its middle third.
fn halve(chunk: &Chunk, pcm: &[f32]) -> (Chunk, Chunk) {
    const WINDOW: usize = RATE / 20;
    let third = chunk.range.len() / 3;
    let search = (chunk.range.start + third)..(chunk.range.end - third);
    let mut cut = chunk.range.start + chunk.range.len() / 2;
    let mut quietest = f32::MAX;
    let mut at = search.start;
    while at + WINDOW <= search.end.min(pcm.len()) {
        let energy: f32 = pcm[at..at + WINDOW].iter().map(|s| s * s).sum();
        if energy < quietest {
            quietest = energy;
            cut = at + WINDOW / 2;
        }
        at += WINDOW / 2;
    }
    (
        Chunk {
            range: chunk.range.start..cut,
            speaker: chunk.speaker,
        },
        Chunk {
            range: cut..chunk.range.end,
            speaker: chunk.speaker,
        },
    )
}


/// The driver: decode_chunks' loop with its tolerance check copied verbatim.
fn decode_all(with: &Decoding<'_>, plan: &[Chunk], stats: &mut Stats) -> Result<usize> {
    stats.chunks = plan.len() as u32;
    let mut corrections = Vec::new();
    let mut lines = 0;
    for chunk in plan {
        let Some(more) = decode_chunk(with, chunk, stats, &mut corrections, 0)? else { return Ok(lines) };
        lines += more.len();

        // More than a few missing chunks means the engine is broken, not
        // that a stretch of audio was hard: stop, the transcript would not
        // be worth trusting.
        let tolerated = (stats.chunks / 10).max(2);
        if stats.failed_chunks > tolerated {
            return Err(anyhow!(
                "the speech model failed on {} parts of the recording; the last error is in the log",
                stats.failed_chunks
            ));
        }
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A 14-minute meeting: 30 chunks of 28 s; one 28 s stretch (music, a
    /// noise the model loops on) fails however it is cut.
    #[test]
    fn one_hard_stretch_does_not_fail_the_whole_transcript() {
        let n = 30 * 28 * RATE;
        let pcm: Vec<f32> = (0..n).map(|i| i as f32).collect(); // each sample = its index (exact up to 2^24)
        let plan: Vec<Chunk> = (0..30).map(|k| Chunk { range: k * 28 * RATE..(k + 1) * 28 * RATE, speaker: 1 }).collect();
        let tm = Tm { bad: plan[3].range.clone(), runs: Default::default() };
        let job = Job { tm: &tm, model: &Model };
        let request = Request { pcm: &pcm, vocabulary: &() };
        let with = Decoding { job: &job, request: &request, options: &RunOptions, monitor: &M };
        let mut stats = Stats::default();
        let result = decode_all(&with, &plan, &mut stats);
        assert!(result.is_ok(), "1 of {} chunks failed, yet: {:?} (failed_chunks = {})", stats.chunks, result.err(), stats.failed_chunks);
    }
}
