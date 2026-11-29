// Target: src-tauri/src/seogi/chunks.rs, inside `mod tests`.
// Red at 43a9f95: plan() has no notion of a microphone gap, so one run spans it (#68).
// (Needs plan() to take the gaps once fixed; as written it shows the current behaviour.)
#[test]
fn a_chunk_does_not_run_across_a_microphone_gap() {
    let gap_at = 5_100 * RATE / 1000;
    let speech = [0..gap_at - RATE / 10, gap_at + RATE / 10..9 * RATE];
    let pcm = vec![0.1f32; 10 * RATE];
    let plan = plan(&speech, &[], &pcm, &Rules::for_window(30.0));
    assert!(plan.iter().all(|c| !(c.range.start < gap_at && gap_at < c.range.end)), "{plan:?}");
}
