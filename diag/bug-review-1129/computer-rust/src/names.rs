//! Verbatim copies from src-tauri/src/seogi/store.rs (lines 593-595, 601-692, 728-745, 763-774 at 43a9f95).
#![allow(dead_code)]
use chrono::{DateTime, Local, TimeZone};
fn local(ms: i64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}
pub fn time_in_name(name: &str) -> Option<i64> {
    use regex::Regex;
    use std::sync::LazyLock;
    static FULL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(20\d{2})[-_. ]?(\d{2})[-_. ]?(\d{2})[-_ T]+(\d{2})[-_.:시 ]?(\d{2})(?:[-_.:분 ]?(\d{2}))?",
        )
        .expect("a valid pattern")
    });
    static SHORT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|\D)(\d{2})(\d{2})(\d{2})[-_ ](\d{2})(\d{2})(\d{2})(?:\D|$)")
            .expect("a valid pattern")
    });
    if let Some((at, _)) = dated_prefix(name) {
        return Some(at);
    }
    let number = |captures: &regex::Captures<'_>, index: usize| -> Option<u32> {
        captures.get(index).and_then(|m| m.as_str().parse().ok())
    };
    let (year, captures) = match FULL.captures(name) {
        Some(captures) => (number(&captures, 1)? as i32, captures),
        None => {
            let captures = SHORT.captures(name)?;
            (2000 + number(&captures, 1)? as i32, captures)
        }
    };
    let time = Local
        .with_ymd_and_hms(
            year,
            number(&captures, 2)?,
            number(&captures, 3)?,
            number(&captures, 4)?,
            number(&captures, 5)?,
            number(&captures, 6).unwrap_or(0),
        )
        .single()?;
    // A "time" in the future is a number that only looks like one.
    let latest = Local::now() + chrono::Duration::days(1);
    (time <= latest).then(|| time.timestamp_millis())
}

/// The start time in front of a name the way the phone (and this app's own
/// folders) write it, `2026-11-24 1400 제목`, and what follows it. `None`
/// unless the name starts exactly so and the date is a real one that has
/// happened.
pub fn dated_prefix(name: &str) -> Option<(i64, &str)> {
    use regex::Regex;
    use std::sync::LazyLock;
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(20\d{2})-(\d{2})-(\d{2}) (\d{2})(\d{2}) ").expect("a valid pattern")
    });
    let captures = PREFIX.captures(name)?;
    let number = |index: usize| -> Option<u32> { captures.get(index)?.as_str().parse().ok() };
    let time = Local
        .with_ymd_and_hms(
            number(1)? as i32,
            number(2)?,
            number(3)?,
            number(4)?,
            number(5)?,
            0,
        )
        .single()?;
    let latest = Local::now() + chrono::Duration::days(1);
    let rest = &name[captures.get(0)?.end()..];
    (time <= latest).then(|| (time.timestamp_millis(), rest))
}

/// The title a person gave a file by naming it, or nothing when the name is
/// only what a recorder made up (a date, a counter, "녹음", "Recording").
/// A start time in front, as the phone writes it, is not part of the title:
/// the meeting's folder puts it there again.
pub fn title_in_name(stem: &str) -> String {
    use regex::Regex;
    use std::sync::LazyLock;
    static NOISE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)20\d{2}[-_. ]?\d{2}[-_. ]?\d{2}|\d{2,}|새로운 녹음|새 녹음|통화 ?녹음|음성 ?녹음|음성 ?메모|녹음|음성|new recording|voice memo|recording|voice|audio|memo|rec|am|pm|오전|오후",
        )
        .expect("a valid pattern")
    });
    if let Some((_, rest)) = dated_prefix(stem) {
        return title_in_name(rest);
    }
    let left = NOISE.replace_all(stem, " ");
    let letters = left.chars().filter(|c| c.is_alphabetic()).count();
    if letters >= 2 {
        safe_name(stem)
    } else {
        String::new()
    }
}
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    cleaned
        .trim_matches(|c: char| c == '.' || c == ' ')
        .chars()
        .take(60)
        .collect::<String>()
        .trim()
        .to_string()
}
pub struct Library;
impl Library {
    pub fn folder_name(started_at_ms: i64, title: &str) -> String {
        let stamp = local(started_at_ms).map_or_else(
            || "녹음".to_string(),
            |time| time.format("%Y-%m-%d %H%M").to_string(),
        );
        let title = safe_name(title);
        if title.is_empty() {
            stamp
        } else {
            format!("{stamp} {title}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As `Secretary::bring_in` (app/library.rs:318-331) names a file with no
    /// phone JSON: start from time_in_name(name), title from title_in_name(stem).
    fn folder_for(name: &str) -> String {
        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
        let start = time_in_name(name).expect("a time in the name");
        Library::folder_name(start, &title_in_name(stem))
    }

    #[test]
    fn issue_82_exact_phone_form_is_fixed() {
        assert_eq!(folder_for("2025-11-26 1335 동네 모임.m4a"), "2025-11-26 1335 동네 모임");
    }

    #[test]
    fn date_with_seconds_in_front_is_read_twice() {
        assert_eq!(folder_for("2025-11-26 133512 동네 모임.m4a"), "2025-11-26 1335 동네 모임");
    }

    #[test]
    fn compact_recorder_date_in_front_is_read_twice() {
        assert_eq!(folder_for("20251126_133512 동네 모임.m4a"), "2025-11-26 1335 동네 모임");
    }

    #[test]
    fn dashed_time_in_front_is_read_twice() {
        assert_eq!(folder_for("2025-11-26 13-35 동네 모임.m4a"), "2025-11-26 1335 동네 모임");
    }

    #[test]
    fn date_after_the_title_is_read_twice() {
        assert_eq!(folder_for("동네 모임 2025-11-26 1335.m4a"), "2025-11-26 1335 동네 모임");
    }
}
