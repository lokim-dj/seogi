// Target: src-tauri/src/seogi/mac_calendar.rs, inside `mod tests` (helpers `calendar`, `chosen` exist there).
// Red at 43a9f95: stale partial answers and no fresh look -> Missing, which raises no notice (#69 nearby).
#[test]
fn a_stale_partial_answer_without_a_fresh_look_is_not_called_missing() {
    let stale = Look { calendars: vec![calendar("local")], sources: 2, events: vec![] };
    let v = verdict(&[stale.clone(), stale], &chosen(&["work"]), false);
    assert_eq!(v, Verdict::Unread(Unread::Empty));
}
