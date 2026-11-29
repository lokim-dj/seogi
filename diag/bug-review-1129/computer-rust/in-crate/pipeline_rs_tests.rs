// Target: src-tauri/src/seogi/pipeline.rs. decode_chunk needs a TranscriptionManager, so in the real
// crate the counting is best tested after pulling the tolerance into a pure fn. Until then this pins the
// arithmetic the loop performs: one plan chunk that fails at every depth (0 -> 2 halves -> 4 quarters)
// adds 4 to failed_chunks, against a tolerance counted in plan chunks.
#[test]
fn one_failed_plan_chunk_is_not_four_failures() {
    // Leaves of the halving tree for a 28 s chunk: depth < 2 && len > 4 s halves.
    fn leaves(len: usize, depth: u32) -> u32 {
        if depth < 2 && len > 4 * RATE { leaves(len / 2, depth + 1) + leaves(len - len / 2, depth + 1) } else { 1 }
    }
    let chunks: u32 = 30;
    let tolerated = (chunks / 10).max(2); // as in decode_chunks
    assert!(leaves(28 * RATE, 0) <= tolerated, "one bad chunk of {chunks} fails the whole transcript");
}
