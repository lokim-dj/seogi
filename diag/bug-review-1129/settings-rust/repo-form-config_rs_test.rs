// Would go in src-tauri/src/seogi/config.rs, inside `mod tests`.
// seogi_set_config replaces the whole Config with the screen's copy, keeping
// only the dictation part (keep_dictation_of). The banner window's "mute"
// (app/tray.rs:63 -> schedule.rs:534 mute_event) writes muted_events without
// the main window's store ever reading them again, so the next settings save
// from that window drops the muted event. A fix keeps what the backend alone
// writes (muted_events) out of the screen's copy, or the screen re-reads.
#[test]
fn a_config_from_the_screen_keeps_the_events_muted_in_the_banner() {
    let mut current = Config::default();
    current.muted_events = vec!["weekly-standup".to_string()];
    // The screen's copy, read before the banner muted the event.
    let mut from_screen = Config::default();
    from_screen.record_shortcut = "Ctrl+Alt+Q".to_string();
    // What Secretary::set_config does before saving (app.rs:438).
    from_screen.keep_dictation_of(&current);
    assert_eq!(from_screen.muted_events, vec!["weekly-standup".to_string()]);
}
