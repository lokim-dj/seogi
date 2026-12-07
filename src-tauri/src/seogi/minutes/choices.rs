//! 시안 결정 (#239): where the meeting compared two or more design options
//! for one area (시안 1번·2번, A안·B안), one row per area saying whether it
//! was settled and on which, or who is to settle it.
//!
//! The rows come from the same requests as every other section (the
//! template's `choices` section) and pass the same checks: the quote looked
//! up, the time the transcript's, the checker asked whether the lines say
//! it was decided. What is done here is by machine:
//!
//! - every row is written one way, `객실 — 정함: 3번` or `1층 로비 — 미정:
//!   상담 쪽이 예산을 보고 고르기로 함`, so the screen, 회의록.md and the
//!   report read the same row;
//! - a row that says 정함 but rests only on a liking ("3번이 마음에 들어
//!   요") is not settled: it becomes 미정 with the liking kept, and goes to
//!   "확인 필요";
//! - an area told more than once keeps what was said last, as the rest of
//!   the minutes do.

use super::*;

pub(super) use crate::seogi::templates::CHOICES_SECTION;

/// How a row's status is written.
const DECIDED: &str = "정함";
const OPEN: &str = "미정";
/// What an open row says when nobody was named to settle it.
const NOBODY: &str = "정하지 않음";

/// Words that give a row's status, settled or not, as a model may write
/// it: at the start of what follows the area, and at the end. The open ones
/// are tried first: "미결정" holds "결정".
const OPEN_FIRST: [&str; 5] = ["미정", "미결정", "보류", "정하지 않", "안 정"];
const DECIDED_FIRST: [&str; 4] = ["정함", "결정", "확정", "정했"];
const OPEN_LAST: [&str; 6] = [
    "미정",
    "미결정",
    "보류",
    "정하지 않음",
    "안 정함",
    "못 정함",
];
const DECIDED_LAST: [&str; 3] = ["정함", "결정", "확정"];

/// Words of a liking, not a choice (spaces left out).
const LEANING: [&str; 22] = [
    "선호",
    "좋네요",
    "좋아요",
    "좋겠",
    "좋은데",
    "낫네요",
    "나아요",
    "마음에들",
    "마음에드",
    "맘에들",
    "맘에드",
    "끌리",
    "끌려",
    "좋은것같",
    "좋을것같",
    "괜찮은것같",
    "괜찮을것같",
    "나을것같",
    "기울",
    "생각해볼",
    "고민해볼",
    "고민중",
];
/// Words that settle it (spaces left out).
const SETTLING: [&str; 20] = [
    "로할게",
    "로할께",
    "로하죠",
    "로하겠",
    "로하자",
    "로하시죠",
    "로해주",
    "로정했",
    "로정할",
    "로정하",
    "로결정",
    "결정했",
    "확정",
    "로갈게",
    "로가죠",
    "로가겠",
    "로가자",
    "로진행",
    "걸로할",
    "걸로하",
];

/// A row read from its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    pub(super) area: String,
    /// `None` when the text does not say.
    pub(super) decided: Option<bool>,
    /// The option chosen, or who settles it and by when, and any liking.
    pub(super) detail: String,
}

impl Choice {
    /// The row as the minutes write it.
    fn text(&self) -> String {
        let status = if self.decided == Some(true) {
            DECIDED
        } else {
            OPEN
        };
        format!("{} — {status}: {}", self.area, self.detail)
    }
}

fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// `text` without the status word it starts with, and which it was.
fn status_at_start(text: &str) -> (Option<bool>, &str) {
    for (words, decided) in [(&OPEN_FIRST[..], false), (&DECIDED_FIRST[..], true)] {
        for word in words {
            if let Some(rest) = text.strip_prefix(word) {
                // The rest of the word: "정하지 않음", "결정됨".
                let rest = rest.trim_start_matches(|c: char| {
                    !c.is_whitespace() && !matches!(c, ':' | ',' | '—' | '-' | '(')
                });
                return (Some(decided), rest);
            }
        }
    }
    (None, text)
}

/// `text` without the status word it ends with, and which it was.
fn status_at_end(text: &str) -> (Option<bool>, &str) {
    for (words, decided) in [(&OPEN_LAST[..], false), (&DECIDED_LAST[..], true)] {
        for word in words {
            if let Some(rest) = text.strip_suffix(word) {
                return (Some(decided), rest);
            }
        }
    }
    (None, text)
}

fn trim_marks(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '—' | '-' | ',' | '.'))
}

/// Reads a row: `객실 — 정함: 3번`, and the ways a model writes it
/// otherwise (`객실: 정함, 3번`, `객실 정함: 3번`, `객실: 3번으로 정함`).
pub(super) fn parse(text: &str) -> Choice {
    let text = text.trim();
    let cut = text
        .find('—')
        .map(|at| (at, '—'.len_utf8()))
        .or_else(|| text.find(" - ").map(|at| (at, 3)))
        .or_else(|| text.find(':').map(|at| (at, 1)));
    let (area, rest) = match cut {
        Some((at, len)) => (&text[..at], trim_marks(&text[at + len..])),
        None => (text, ""),
    };
    let mut area = trim_marks(area);
    let (mut decided, mut detail) = status_at_start(rest);
    if decided.is_none() {
        let (at_end, before) = status_at_end(rest);
        if at_end.is_some() {
            // "3번으로 정함": the option without its particle.
            let before = before.trim_end();
            let before = before
                .strip_suffix("으로")
                .or_else(|| before.strip_suffix("로"))
                .filter(|option| !option.trim().is_empty())
                .unwrap_or(before);
            (decided, detail) = (at_end, before);
        }
    }
    if decided.is_none() {
        let (at_end, before) = status_at_end(area);
        if at_end.is_some() {
            (decided, area) = (at_end, trim_marks(before));
        }
    }
    Choice {
        area: area.to_string(),
        decided,
        detail: trim_marks(detail).to_string(),
    }
}

/// The area as compared between rows: spaces and marks aside.
fn area_key(area: &str) -> String {
    bare(area)
}

/// Whether the words a decided row rests on only like an option: a liking
/// said, and nothing that settles it.
fn only_a_liking(entry: &Entry, detail: &str) -> bool {
    let said: Vec<String> = entry.sources.iter().map(|s| squeeze(&s.quote)).collect();
    let likes = LEANING.iter().any(|word| squeeze(detail).contains(word))
        || said
            .iter()
            .any(|quote| LEANING.iter().any(|word| quote.contains(word)));
    let settles = said
        .iter()
        .any(|quote| SETTLING.iter().any(|word| quote.contains(word)));
    likes && !settles
}

/// Puts the rows of the choices section in order: each written one way, a
/// liking never written as decided, one row per area (what was said last).
/// Other sections are left as they are.
pub(super) fn check_choices(entries: &mut Vec<(String, Entry)>) {
    for (key, entry) in entries.iter_mut() {
        if key != CHOICES_SECTION {
            continue;
        }
        let mut choice = parse(&entry.text);
        if choice.area.is_empty() {
            continue;
        }
        match choice.decided {
            Some(true) if choice.detail.is_empty() => {
                // Settled, but on what is not said.
                choice.decided = Some(false);
                choice.detail = NOBODY.to_string();
                push_reason(entry, CheckReason::NotSettled);
            }
            Some(true) if only_a_liking(entry, &choice.detail) => {
                let liked = choice.detail.clone();
                choice.decided = Some(false);
                choice.detail = if LEANING.iter().any(|w| squeeze(&liked).contains(w)) {
                    format!("{NOBODY}, {liked}")
                } else {
                    format!("{NOBODY}, 기운 쪽: {liked}")
                };
                push_reason(entry, CheckReason::NotSettled);
            }
            Some(true) => {
                // The words that settled it lead, before a liking said on
                // the way there.
                if let Some(at) = entry.sources.iter().position(|source| {
                    let quote = squeeze(&source.quote);
                    SETTLING.iter().any(|word| quote.contains(word))
                }) {
                    let settled = entry.sources.remove(at);
                    entry.sources.insert(0, settled);
                }
            }
            decided => {
                if decided.is_none() {
                    // Not said whether it was settled: not stated as fact.
                    push_reason(entry, CheckReason::NotSettled);
                }
                choice.decided = Some(false);
                if choice.detail.is_empty() {
                    let who: Vec<&str> = [entry.owner.trim(), entry.due.trim()]
                        .into_iter()
                        .filter(|word| !word.is_empty())
                        .collect();
                    choice.detail = if who.is_empty() {
                        NOBODY.to_string()
                    } else {
                        format!("{} 정하기로 함", who.join(" "))
                    };
                }
            }
        }
        entry.text = choice.text();
    }

    // One row per area: the one said last stands, with the earlier times
    // after its own.
    let last_ms = |entry: &Entry| entry.sources.iter().map(|s| s.ms).max().unwrap_or(0);
    let mut at = 0;
    while at < entries.len() {
        if entries[at].0 != CHOICES_SECTION {
            at += 1;
            continue;
        }
        let area = area_key(&parse(&entries[at].1.text).area);
        let same = (at + 1..entries.len()).find(|&other| {
            entries[other].0 == CHOICES_SECTION
                && area_key(&parse(&entries[other].1.text).area) == area
        });
        let Some(other) = same else {
            at += 1;
            continue;
        };
        let (keep, gone) = if last_ms(&entries[other].1) >= last_ms(&entries[at].1) {
            (other, at)
        } else {
            (at, other)
        };
        let earlier = entries[gone].1.sources.clone();
        let kept = &mut entries[keep].1;
        for source in earlier {
            if !kept.sources.iter().any(|s| s.ms == source.ms) {
                kept.sources.push(source);
            }
        }
        entries.remove(gone);
        // `at` now holds the next entry, or the one kept: look again.
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_help::*;
    use super::*;

    #[test]
    fn a_row_is_read_however_the_model_wrote_it() {
        for (text, area, decided, detail) in [
            ("객실 — 정함: 3번", "객실", Some(true), "3번"),
            ("객실: 정함, 3번", "객실", Some(true), "3번"),
            ("객실 정함: 3번", "객실", Some(true), "3번"),
            (
                "1층 로비 — 미정: 상담 쪽이 예산을 보고 고르기로 함",
                "1층 로비",
                Some(false),
                "상담 쪽이 예산을 보고 고르기로 함",
            ),
            ("지하 1층 - 미결정", "지하 1층", Some(false), ""),
            ("욕실 — 정하지 않음", "욕실", Some(false), ""),
            ("거실 — B안", "거실", None, "B안"),
        ] {
            let choice = parse(text);
            assert_eq!(choice.area, area, "{text}");
            assert_eq!(choice.decided, decided, "{text}");
            assert_eq!(choice.detail, detail, "{text}");
        }
    }

    fn row(text: &str, ms: u64, quote: &str) -> (String, Entry) {
        let mut entry = task(text, "", "", ms, Vec::new());
        entry.sources[0].quote = quote.into();
        (CHOICES_SECTION.to_string(), entry)
    }

    #[test]
    fn a_liking_is_never_written_as_decided() {
        let mut entries = vec![
            row("객실: 3번으로 정함", 1_000, "객실은 3번으로 할게요"),
            row("주방 — 정함: 1번", 2_000, "주방은 1번이 제일 마음에 드네요"),
            row("현관 — 정함: 2번", 2_500, "현관은 2번이 좋네요"),
            row("욕실 — 정함: 2번 (고객은 2번 선호)", 3_000, "2번이 좋네요"),
        ];
        check_choices(&mut entries);
        assert_eq!(entries[0].1.text, "객실 — 정함: 3번");
        assert!(entries[0].1.reasons.is_empty());
        // The settling words lead over a liking said first.
        let mut liked_then_settled = vec![row("객실 — 정함: 3번", 1_000, "3번이 제일 낫네요")];
        liked_then_settled[0].1.sources.push(Source {
            ms: 5_000,
            quote: "객실은 3번으로 할게요".into(),
        });
        check_choices(&mut liked_then_settled);
        assert_eq!(liked_then_settled[0].1.sources[0].ms, 5_000);
        assert_eq!(entries[1].1.text, "주방 — 미정: 정하지 않음, 기운 쪽: 1번");
        assert!(entries[1].1.reasons.contains(&CheckReason::NotSettled));
        assert_eq!(entries[2].1.text, "현관 — 미정: 정하지 않음, 기운 쪽: 2번");
        assert!(entries[3]
            .1
            .text
            .starts_with("욕실 — 미정: 정하지 않음, 2번"));
        assert!(entries[3].1.reasons.contains(&CheckReason::NotSettled));
    }

    #[test]
    fn an_open_row_says_who_settles_it_or_that_nobody_does() {
        let mut entries = vec![
            row("1층 — 미정", 1_000, "1층은 아직 못 정하겠어요"),
            row("2층 — 미정", 2_000, "2층은 실장님이 금요일까지 골라 주세요"),
        ];
        entries[1].1.owner = "실장님".into();
        entries[1].1.due = "금요일까지".into();
        check_choices(&mut entries);
        assert_eq!(entries[0].1.text, "1층 — 미정: 정하지 않음");
        assert_eq!(
            entries[1].1.text,
            "2층 — 미정: 실장님 금요일까지 정하기로 함"
        );
    }

    #[test]
    fn an_area_told_twice_keeps_what_was_said_last() {
        let mut entries = vec![
            row("객실 — 미정: 고객은 1번 선호", 1_000, "1번이 끌리긴 하네요"),
            (
                "decisions".to_string(),
                task("다른 것", "", "", 1_500, vec![]),
            ),
            row("객실 — 정함: 3번", 9_000, "객실은 결국 3번으로 할게요"),
            row("욕실 — 정함: 3번", 9_500, "욕실도 3번으로 하죠"),
        ];
        check_choices(&mut entries);
        let rows: Vec<&str> = entries
            .iter()
            .filter(|(key, _)| key == CHOICES_SECTION)
            .map(|(_, e)| e.text.as_str())
            .collect();
        assert_eq!(rows, vec!["객실 — 정함: 3번", "욕실 — 정함: 3번"]);
        let room = &entries
            .iter()
            .find(|(_, e)| e.text.starts_with("객실"))
            .unwrap()
            .1;
        assert_eq!(room.sources[0].ms, 9_000);
        assert!(room.sources.iter().any(|s| s.ms == 1_000));
    }

    /// Window by window (a model on this computer): the rows come from the
    /// extraction as any other item, and are put in order by machine.
    #[test]
    fn a_meeting_that_compared_options_has_a_row_for_each_area() {
        let transcript = compared();
        let index = Index::new(&transcript);
        let template = consult();
        let raws = vec![
            raw(
                "choices",
                "객실 — 정함: 3번",
                "",
                "",
                "00:00:06",
                "객실은 3번으로 할게요",
            ),
            // The model took a liking for a choice; the machine does not.
            raw(
                "choices",
                "1층 로비 — 정함: A안",
                "",
                "",
                "00:00:16",
                "로비는 A안이 마음에 드는데",
            ),
            raw(
                "choices",
                "1층 로비 — 미정: 실장님이 예산을 보고 조합해 고르기로 함, 고객은 A안 선호",
                "",
                "다음 주까지",
                "00:00:21",
                "로비는 제가 예산 보고 다음 주까지 정리해 드릴게요",
            ),
            raw(
                "decisions",
                "객실은 3번 시안으로 한다",
                "",
                "",
                "00:00:06",
                "객실은 3번으로 할게요",
            ),
            raw(
                "requests",
                "현관 중문을 꼭 달고 싶다",
                "",
                "",
                "00:00:26",
                "현관 중문은 꼭 달고 싶어요",
            ),
        ];
        let items: Vec<Item> = raws
            .into_iter()
            .filter_map(|raw| check_item(raw, &template, &index, &transcript))
            .collect();
        assert_eq!(items.len(), 5);
        let mut entries = compose(items).entries;
        check_choices(&mut entries);
        let minutes = minutes_of(&template, &entries);

        let choices = minutes
            .sections
            .iter()
            .find(|s| s.key == CHOICES_SECTION)
            .expect("a section of design choices");
        assert_eq!(choices.title, "시안 결정");
        let rows: Vec<&str> = choices.entries.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(
            rows,
            vec![
                "객실 — 정함: 3번",
                "1층 로비 — 미정: 실장님이 예산을 보고 조합해 고르기로 함, 고객은 A안 선호",
            ]
        );
        // Every row cites its words as transcribed, and its time is the
        // line's.
        let room = &choices.entries[0];
        assert_eq!(room.sources[0].ms, 6_000);
        assert!(transcript.segments[1].text.contains(&room.sources[0].quote));
        assert!(room.reasons.is_empty());
        let lobby = &choices.entries[1];
        assert_eq!(lobby.sources[0].ms, 21_000);
        assert!(lobby.sources.iter().any(|s| s.ms == 16_000));

        // The other sections stand as they were.
        let decisions = minutes
            .sections
            .iter()
            .find(|s| s.key == "decisions")
            .unwrap();
        assert_eq!(decisions.entries[0].text, "객실은 3번 시안으로 한다");
        assert!(minutes.sections.iter().any(|s| s.key == "requests"));

        // 회의록.md: the section with its rows, quotes and times.
        let markdown = crate::seogi::render::minutes_markdown(
            &minutes,
            &transcript,
            &crate::seogi::render::Header::default(),
            &[],
        );
        assert!(markdown.contains("## 시안 결정\n\n"));
        assert!(markdown.contains("- 객실 — 정함: 3번 「객실은 3번으로 할게요」 `00:00:06`\n"));
        assert!(markdown.contains(
            "- 1층 로비 — 미정: 실장님이 예산을 보고 조합해 고르기로 함, 고객은 A안 선호 「로비는 제가 예산 보고 다음 주까지 정리해 드릴게요」 `00:00:21` `00:00:16`\n"
        ));
    }

    /// Most meetings compare nothing: no section, no heading, no "없음".
    #[test]
    fn a_meeting_that_compared_nothing_has_no_such_section() {
        let transcript = transcript();
        let index = Index::new(&transcript);
        let template = consult();
        let items: Vec<Item> = vec![
            raw(
                "our_tasks",
                "신발장 도면을 다시 그려 보내기",
                "김서윤 실장",
                "금요일까지",
                "00:00:11",
                "신발장 도면을 다시 그려서 금요일까지",
            ),
            raw(
                "budget",
                "예산은 4,500만 원 안쪽",
                "",
                "",
                "00:00:06",
                "예산은 4,500만 원 안쪽으로",
            ),
        ]
        .into_iter()
        .filter_map(|raw| check_item(raw, &template, &index, &transcript))
        .collect();
        let mut entries = compose(items).entries;
        check_choices(&mut entries);
        let minutes = minutes_of(&template, &entries);
        assert!(minutes.sections.iter().all(|s| s.key != CHOICES_SECTION));
        assert_eq!(minutes.sections.len(), 2);
        let markdown = crate::seogi::render::minutes_markdown(
            &minutes,
            &transcript,
            &crate::seogi::render::Header::default(),
            &[],
        );
        assert!(!markdown.contains("시안"));
    }

    #[test]
    fn the_templates_for_meetings_with_others_have_the_section() {
        for template in crate::seogi::templates::built_in() {
            let has = template.section(CHOICES_SECTION).is_some();
            assert_eq!(has, template.id != "memo", "{}", template.id);
        }
    }
}
