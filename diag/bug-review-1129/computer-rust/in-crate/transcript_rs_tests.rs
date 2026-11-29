// Target: src-tauri/src/seogi/transcript.rs, inside `mod tests` (the existing `segment` helper).
// Red at 43a9f95: one speaker talking through a microphone gap is one paragraph; the gap line lands after it (#68).
#[test]
fn the_gap_line_sits_between_the_words_on_either_side_of_it() {
    use super::super::store::Gap;
    let transcript = Transcript {
        segments: vec![
            segment(0, 5_000, 1, "계약은 그대로 하고"),
            segment(5_200, 9_000, 1, "다음 주에 취소합니다."),
        ],
        speakers: vec![Speaker { id: 1, name: "화자 1".into() }],
        ..Default::default()
    };
    let gaps = [Gap { at_ms: 5_100, gap_ms: 40_000 }];
    assert_eq!(
        transcript.to_text_with_gaps(&gaps),
        "[00:00:00] 계약은 그대로 하고\n[00:00:05] (40초 끊김)\n[00:00:05] 다음 주에 취소합니다.\n"
    );
}
