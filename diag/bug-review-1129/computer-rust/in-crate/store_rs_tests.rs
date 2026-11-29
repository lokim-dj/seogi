// Target: src-tauri/src/seogi/store.rs, inside `mod tests` (uses Local, TimeZone, Library already in scope there).
// Red at 43a9f95: a date in the name in any form other than exactly "YYYY-MM-DD HHMM " stays in the title,
// and the folder puts the start in front again (follow-up to #82).
#[test]
fn a_recorder_s_date_in_any_form_is_in_the_folder_once() {
    let folder = |name: &str| {
        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
        Library::folder_name(time_in_name(name).unwrap(), &title_in_name(stem))
    };
    for name in [
        "2025-11-26 133512 동네 모임.m4a",
        "20251126_133512 동네 모임.m4a",
        "2025-11-26 13-35 동네 모임.m4a",
        "동네 모임 2025-11-26 1335.m4a",
    ] {
        assert_eq!(folder(name), "2025-11-26 1335 동네 모임", "{name}");
    }
}
