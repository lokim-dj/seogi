//! Lines, transcripts and entries the tests of the minutes build from.

use super::*;
use crate::seogi::templates::built_in;
use crate::seogi::transcript::{parse_clock, Speaker};

pub(super) fn task(
    text: &str,
    owner: &str,
    due: &str,
    ms: u64,
    reasons: Vec<CheckReason>,
) -> Entry {
    Entry {
        text: text.into(),
        owner: owner.into(),
        due: due.into(),
        sources: vec![Source {
            ms,
            quote: text.into(),
        }],
        reasons,
        done: false,
        faint: false,
        original: None,
        added: false,
        id: String::new(),
        settled: None,
    }
}

pub(super) fn consult() -> Template {
    built_in()
        .into_iter()
        .find(|template| template.id == "consult")
        .unwrap()
}

pub(super) fn line(start_ms: u64, speaker: u32, text: &str) -> Segment {
    Segment {
        start_ms,
        end_ms: start_ms + 4_000,
        speaker,
        text: text.to_string(),
        confidence: Some(0.9),
        unsure: false,
        overlap: false,
        edited: None,
        fixes: Vec::new(),
    }
}

pub(super) fn transcript() -> Transcript {
    Transcript {
        language: "ko".into(),
        model: "test".into(),
        segments: vec![
            line(1_000, 1, "안녕하세요 저는 디자인을 맡은 김서윤 실장입니다."),
            line(6_000, 2, "예산은 4,500만 원 안쪽으로 맞추고 싶어요."),
            line(
                11_000,
                1,
                "네, 중문은 신발장 도면을 다시 그려서 금요일까지 보내드리겠습니다.",
            ),
            line(
                16_000,
                2,
                "신발장이 줄어드는 건 조금 고민되네요. 일단 생각해 볼게요.",
            ),
        ],
        speakers: vec![
            Speaker {
                id: 1,
                name: "김서윤 실장".into(),
            },
            Speaker {
                id: 2,
                name: "화자 2".into(),
            },
        ],
        corrections: Vec::new(),
        missed: Vec::new(),
    }
}

pub(super) fn raw(
    section: &str,
    text: &str,
    owner: &str,
    due: &str,
    ts: &str,
    quote: &str,
) -> RawItem {
    RawItem {
        section: section.into(),
        text: text.into(),
        owner: owner.into(),
        due: due.into(),
        near_ms: parse_clock(ts),
        quote: quote.into(),
    }
}

pub(super) fn item(section: &str, text: &str, line: usize, ms: u64) -> Item {
    Item {
        section: section.into(),
        entry: Entry {
            text: text.into(),
            owner: String::new(),
            due: String::new(),
            sources: vec![Source {
                ms,
                quote: text.into(),
            }],
            reasons: Vec::new(),
            done: false,
            faint: false,
            original: None,
            added: false,
            id: String::new(),
            settled: None,
        },
        lines: line..=line,
    }
}

pub(super) fn meeting_of(lines: &[(u64, u32, &str)]) -> Transcript {
    let mut transcript = transcript();
    transcript.segments = lines
        .iter()
        .map(|&(ms, speaker, text)| line(ms, speaker, text))
        .collect();
    transcript
}

/// Minutes' input for `transcript`, written with a model elsewhere that is
/// never asked here.
pub(super) fn test_input<'a>(transcript: &'a Transcript, templates: &'a [Template]) -> Input<'a> {
    let provider: &'static Provider = Box::leak(Box::new(Provider::ClaudeCli {
        model: "test".into(),
    }));
    Input {
        transcript,
        gaps: &[],
        templates,
        template_id: None,
        marks_ms: &[],
        mark_notes: &[],
        people: &[],
        customer: "",
        recorded_on: "",
        context: "",
        feedback_rules: "",
        provider,
        secrets: &|_| None,
        pace: Pace::default(),
    }
}

/// A design consultation that compared options for two areas: the
/// guest rooms settled on 3번, the lobby left to the designer.
pub(super) fn compared() -> Transcript {
    meeting_of(&[
        (
            1_000,
            1,
            "객실 시안은 1번, 2번, 3번 세 가지를 준비했습니다.",
        ),
        (6_000, 2, "객실은 3번으로 할게요."),
        (11_000, 1, "1층 로비는 A안과 B안 두 가지입니다."),
        (
            16_000,
            2,
            "로비는 A안이 마음에 드는데 예산을 보고 실장님이 조합해서 골라 주세요.",
        ),
        (
            21_000,
            1,
            "네, 로비는 제가 예산 보고 다음 주까지 정리해 드릴게요.",
        ),
        (26_000, 2, "현관 중문은 꼭 달고 싶어요."),
    ])
}

/// The minutes of `entries`, as both ways of writing them end.
pub(super) fn minutes_of(template: &Template, entries: &[(String, Entry)]) -> Minutes {
    Minutes {
        template_id: template.id.clone(),
        template_name: template.name.clone(),
        title: "상담".into(),
        summary: String::new(),
        story: Vec::new(),
        feedback: None,
        sections: sections_of(template, entries),
        verified: 0,
        to_check: 0,
        dropped: 0,
        not_rechecked: false,
        written_by: "test".into(),
        draft: false,
        parts: Vec::new(),
    }
}
