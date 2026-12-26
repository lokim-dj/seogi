//! Asking a recording a question.
//!
//! The answer is written by the summary model from the transcript alone,
//! and every fact in it must come with the words it rests on. Those words
//! are then looked up in the transcript: a quote that is not there, or
//! whose numbers, dates or negations are not the line's, is dropped, and
//! the line found is shown in the quote's place. An answer left with no
//! line, or with a number or a day none of its lines says, or without a
//! "not" its lines say, is marked as unsupported, so the screen can say
//! so instead of presenting a guess as an answer.

use std::sync::LazyLock;

use anyhow::{anyhow, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use specta::Type;

use super::llm::{self, Provider, Secrets};
use super::minutes::{self, Source};
use super::refusal::Refusal;
use super::transcript::{clock, Transcript};
use super::{amounts, polish};

/// The most transcript sent with a question. A longer recording is searched
/// for the parts that bear on the question first. A model on this computer
/// reads less at once than one elsewhere.
const BUDGET_CHARS: usize = 40_000;
const LOCAL_BUDGET_CHARS: usize = 14_000;
/// Lines kept on each side of a line that bears on the question.
const AROUND: usize = 2;
/// How closely a quote must match the transcript to count as found.
const FOUND: f32 = 0.6;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct Answer {
    pub text: String,
    /// Whether the recording has the answer at all.
    pub found: bool,
    /// The lines the answer rests on, in their own words, and when they
    /// were said.
    pub sources: Vec<Source>,
    /// The model answered but none of the words it gave are in the
    /// transcript, or the answer gives a number or a day none of those
    /// lines says, or leaves out a "not" they say: not to be trusted as it
    /// stands.
    pub unsupported: bool,
}

/// Answers `question` from `transcript` with the chosen way, then with
/// the model on this computer ([`llm::Ways::to_ask`]).
pub fn answer_with_first(
    transcript: &Transcript,
    gaps_ms: &[u64],
    question: &str,
    asking: &llm::Asking,
    secrets: Secrets<'_>,
) -> Result<Answer> {
    ready_to_ask(transcript, question)?;
    first_that_works(asking, |provider| {
        answer(transcript, gaps_ms, question, provider, secrets)
    })
}

/// What `try_one` gives with the first way of `asking` that works, with
/// what each failed one said in the log. Otherwise why, for the screen:
/// nothing to try is [`Refusal::NoWay`]; the chosen way tried and failing
/// is [`Refusal::NoAnswer`]; only the model here tried and failing is
/// [`Refusal::HereNoAnswer`]; a Codex too old to be asked is
/// [`Refusal::CodexOld`].
fn first_that_works<T>(
    asking: &llm::Asking,
    mut try_one: impl FnMut(&Provider) -> Result<T>,
) -> Result<T> {
    let ways = asking.ways();
    if ways.is_empty() {
        return Err(Refusal::NoWay.into());
    }
    let mut codex_old = false;
    for provider in &ways {
        match try_one(provider) {
            Ok(found) => return Ok(found),
            Err(e) => {
                codex_old |= llm::codex_too_old(&format!("{e:#}"));
                log::warn!("Asking with {} did not work: {e:#}", provider.label());
            }
        }
    }
    Err(if codex_old {
        Refusal::CodexOld
    } else if asking.chosen.is_some() {
        Refusal::NoAnswer
    } else {
        Refusal::HereNoAnswer
    }
    .into())
}

/// Whether there is a question and a transcript to ask it of.
fn ready_to_ask(transcript: &Transcript, question: &str) -> Result<()> {
    if question.trim().is_empty() {
        return Err(anyhow!("the question is empty"));
    }
    if transcript.segments.is_empty() {
        return Err(Refusal::NotTranscribed.into());
    }
    Ok(())
}

/// Answers `question` from `transcript`. `gaps_ms`: where the microphone
/// was away, which no line the model reads and no quote runs across.
pub fn answer(
    transcript: &Transcript,
    gaps_ms: &[u64],
    question: &str,
    provider: &Provider,
    secrets: Secrets<'_>,
) -> Result<Answer> {
    ready_to_ask(transcript, question)?;
    let question = question.trim();
    let system = "당신은 녹음을 받아 적은 글만 보고 질문에 답하는 서기입니다.\n\
        - 받아쓴 글에 있는 내용만으로 답합니다. 글에 없으면 found를 false로 하고 answer에 \"녹음에서 찾지 못했습니다.\"라고 씁니다.\n\
        - 답은 두세 문장으로 짧게 씁니다. 짐작이나 일반 상식을 보태지 않습니다.\n\
        - 답에 쓴 사실마다 근거가 된 말을 받아쓴 글에서 그대로(8~40자) quotes에 옮깁니다. 한 글자도 바꾸지 않습니다.\n\
        - 숫자, 날짜, 금액, 이름은 글에 나온 그대로 씁니다.";
    let user = format!(
        "받아쓴 글:\n{}\n\n질문: {question}",
        lines_for(
            transcript,
            gaps_ms,
            question,
            if provider.is_local() {
                LOCAL_BUDGET_CHARS
            } else {
                BUDGET_CHARS
            }
        )
    );
    let schema = json!({
        "type": "object",
        "properties": {
            "answer": { "type": "string" },
            "found": { "type": "boolean" },
            "quotes": { "type": "array", "items": { "type": "string" } }
        },
        "required": ["answer", "found", "quotes"],
        "additionalProperties": false
    });
    let reply = llm::complete(
        provider,
        &llm::Request {
            system,
            user: &user,
            schema: &schema,
        },
        secrets,
    )?;
    Ok(checked(transcript, gaps_ms, &reply))
}

/// The model's reply with its quotes looked up in the transcript.
fn checked(transcript: &Transcript, gaps_ms: &[u64], reply: &Value) -> Answer {
    let text = reply
        .get("answer")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let found = reply.get("found").and_then(Value::as_bool).unwrap_or(false) && !text.is_empty();
    let mut sources: Vec<Source> = Vec::new();
    for quote in reply
        .get("quotes")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(Value::as_str)
    {
        if let Some((ms, line, score)) = minutes::locate(transcript, gaps_ms, quote) {
            // Word for word it is the line's; retyped, its numbers, dates
            // and negations must still be the line's.
            let own = score >= 1.0 || polish::quoted_from(quote, &line);
            if score >= FOUND && own && !sources.iter().any(|source| source.ms == ms) {
                sources.push(Source {
                    ms,
                    quote: line.trim().to_string(),
                });
            }
        }
    }
    sources.sort_by_key(|source| source.ms);
    let lines: Vec<&str> = sources.iter().map(|source| source.quote.as_str()).collect();
    let stated = without_speakers_and_times(transcript, &text);
    let said = without_speakers_and_times(transcript, &lines.join(" "));
    Answer {
        unsupported: found && (sources.is_empty() || !told_by(&stated, &said)),
        text,
        found,
        sources,
    }
}

/// Whether what the answer `stated` says of numbers, days and negations is
/// what its lines `said`: every number in them, every word of time and date
/// in them, and when the lines say something is not so, the answer says it
/// too. The last is kept simple on purpose: an answer resting on a line
/// with a "not" that has none of its own is doubted, even when it tells
/// another part of that line, for a dropped "not" turns a decision around.
fn told_by(stated: &str, said: &str) -> bool {
    amounts::backed(stated, said)
        && polish::dates_said(stated, said)
        && (polish::negations(said) == 0 || polish::negations(stated) > 0)
}

/// Speakers named as the model read them ("화자 2", the names given) and
/// times of lines ("00:05:12"), taken out of `text`: the answer may repeat
/// them, and their digits are no number the lines must say.
fn without_speakers_and_times(transcript: &Transcript, text: &str) -> String {
    static NUMBERED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"화자\s*\d+").expect("a valid pattern"));
    static TIME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\d{1,2}:\d{2}:\d{2}").expect("a valid pattern"));
    let mut names: Vec<&str> = transcript
        .speakers
        .iter()
        .map(|speaker| speaker.name.trim())
        .filter(|name| !name.is_empty())
        .collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.chars().count()));
    let mut out = text.to_string();
    for name in names {
        out = out.replace(name, " ");
    }
    let out = NUMBERED.replace_all(&out, " ");
    TIME.replace_all(&out, " ").into_owned()
}

/// The transcript as lines for the model: all of it when it is short, else
/// the lines that share words with the question and those around them.
fn lines_for(transcript: &Transcript, gaps_ms: &[u64], question: &str, budget: usize) -> String {
    let lines: Vec<String> = transcript
        .paragraphs_cut_at(gaps_ms)
        .iter()
        .map(|paragraph| {
            format!(
                "[{}] {}: {}",
                clock(paragraph.start_ms),
                transcript.speaker_name(paragraph.speaker),
                paragraph.text
            )
        })
        .collect();
    let total: usize = lines.iter().map(|line| line.chars().count() + 1).sum();
    if total <= budget {
        return lines.join("\n");
    }

    // Two letters at a time is how Korean words are best compared without
    // knowing where they end.
    let pieces = |text: &str| -> std::collections::HashSet<(char, char)> {
        let letters: Vec<char> = text
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        letters.windows(2).map(|pair| (pair[0], pair[1])).collect()
    };
    let wanted = pieces(question);
    let mut ranked: Vec<(usize, usize)> = lines
        .iter()
        .enumerate()
        .map(|(index, line)| (pieces(line).intersection(&wanted).count(), index))
        .filter(|(shared, _)| *shared > 0)
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

    let mut keep = vec![false; lines.len()];
    let mut used = 0;
    for (_, index) in ranked {
        let from = index.saturating_sub(AROUND);
        let to = (index + AROUND).min(lines.len() - 1);
        let cost: usize = (from..=to)
            .filter(|&i| !keep[i])
            .map(|i| lines[i].chars().count() + 1)
            .sum();
        if used + cost > budget {
            break;
        }
        used += cost;
        keep[from..=to].iter_mut().for_each(|kept| *kept = true);
    }
    let mut out = String::new();
    let mut gap = false;
    for (line, kept) in lines.iter().zip(&keep) {
        if *kept {
            // Whatever was left out, before, between or after, is marked.
            if gap {
                out.push_str("…\n");
            }
            out.push_str(line);
            out.push('\n');
            gap = false;
        } else {
            gap = true;
        }
    }
    if gap {
        out.push_str("…\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seogi::transcript::{Segment, Speaker};

    fn transcript(lines: &[(u64, &str)]) -> Transcript {
        Transcript {
            language: "ko".into(),
            model: "test".into(),
            segments: lines
                .iter()
                .map(|(ms, text)| Segment {
                    start_ms: *ms,
                    end_ms: ms + 4_000,
                    speaker: 1,
                    text: (*text).to_string(),
                    confidence: None,
                    unsure: false,
                    overlap: false,
                    edited: None,
                    fixes: Vec::new(),
                })
                .collect(),
            speakers: vec![Speaker {
                id: 1,
                name: "김서윤 실장".into(),
            }],
            corrections: Vec::new(),
            missed: Vec::new(),
        }
    }

    #[test]
    fn a_quote_that_is_in_the_recording_becomes_a_source_with_its_time() {
        let transcript = transcript(&[
            (1_000, "예산은 4500만 원 안쪽으로 맞추고 싶어요."),
            (9_000, "착공은 12월 8일로 생각하고 있습니다."),
        ]);
        let reply = json!({
            "answer": "착공은 12월 8일로 생각하고 있다.",
            "found": true,
            "quotes": ["착공은 12월 8일로 생각하고", "입주는 2월 말입니다"]
        });
        let answer = checked(&transcript, &[], &reply);
        assert!(answer.found && !answer.unsupported);
        // The quote that was never said is dropped.
        assert_eq!(answer.sources.len(), 1);
        assert_eq!(answer.sources[0].ms, 9_000);
        // The words shown are the line's own, not the model's.
        assert_eq!(
            answer.sources[0].quote,
            "착공은 12월 8일로 생각하고 있습니다."
        );
    }

    #[test]
    fn a_quote_whose_amount_is_not_the_lines_is_not_taken_as_support() {
        let transcript = transcript(&[(1_000, "계약금은 450만 원으로 하기로 했습니다.")]);
        let retyped = json!({
            "answer": "계약금은 950만 원으로 하기로 했다.",
            "found": true,
            "quotes": ["계약금은 950만 원으로 하기로 했습니다"]
        });
        let answer = checked(&transcript, &[], &retyped);
        assert!(answer.unsupported);
        assert!(answer
            .sources
            .iter()
            .all(|source| !source.quote.contains("950")));

        // The quote is the line's, but the answer's amount is not.
        let misread = json!({
            "answer": "계약금은 950만 원으로 하기로 했다.",
            "found": true,
            "quotes": ["계약금은 450만 원으로 하기로 했습니다"]
        });
        let answer = checked(&transcript, &[], &misread);
        assert!(answer.unsupported);
        // The line is still shown, so the right amount can be read.
        assert_eq!(
            answer.sources[0].quote,
            "계약금은 450만 원으로 하기로 했습니다."
        );

        let right = json!({
            "answer": "계약금은 450만 원으로 하기로 했다.",
            "found": true,
            "quotes": ["계약금은 450만원으로 하기로"]
        });
        let answer = checked(&transcript, &[], &right);
        assert!(!answer.unsupported);
        assert_eq!(
            answer.sources[0].quote,
            "계약금은 450만 원으로 하기로 했습니다."
        );
    }

    #[test]
    fn a_quote_that_drops_a_negation_or_changes_a_date_is_not_taken_as_support() {
        let transcript = transcript(&[
            (1_000, "계약은 이번 주에 하지 않기로 했습니다."),
            (9_000, "현장 점검은 다음 주 화요일에 다시 합니다."),
        ]);
        let dropped = json!({
            "answer": "계약은 이번 주에 하기로 했다.",
            "found": true,
            "quotes": ["계약은 이번 주에 하기로 했습니다"]
        });
        assert!(checked(&transcript, &[], &dropped).unsupported);

        let moved = json!({
            "answer": "현장 점검은 다음 주 수요일에 다시 한다.",
            "found": true,
            "quotes": ["현장 점검은 다음 주 수요일에 다시 합니다"]
        });
        assert!(checked(&transcript, &[], &moved).unsupported);
    }

    #[test]
    fn a_retyped_quote_with_another_amount_is_dropped_even_when_the_answer_is_right() {
        let transcript = transcript(&[(1_000, "계약금은 450만 원으로 하기로 했습니다.")]);
        let reply = json!({
            "answer": "계약금은 450만 원으로 하기로 했다.",
            "found": true,
            "quotes": ["계약금은 950만 원으로 하기로 했습니다"]
        });
        let answer = checked(&transcript, &[], &reply);
        assert!(answer.sources.is_empty());
        assert!(answer.unsupported);
    }

    #[test]
    fn a_speaker_or_a_time_named_in_the_answer_is_not_a_number_to_back() {
        let mut transcript = transcript(&[
            (1_000, "예산은 4500만 원 안쪽으로 맞추고 싶어요."),
            (312_000, "도면을 12월 8일까지 보내드리겠습니다."),
        ]);
        transcript.speakers.push(Speaker {
            id: 2,
            name: "화자 2".into(),
        });
        transcript.segments[1].speaker = 2;
        let named = json!({
            "answer": "화자 2가 12월 8일까지 도면을 보내기로 했습니다.",
            "found": true,
            "quotes": ["도면을 12월 8일까지 보내드리겠습니다"]
        });
        assert!(!checked(&transcript, &[], &named).unsupported);

        let timed = json!({
            "answer": "00:05:12에 12월 8일까지 도면을 보내겠다고 했습니다.",
            "found": true,
            "quotes": ["도면을 12월 8일까지 보내드리겠습니다"]
        });
        assert!(!checked(&transcript, &[], &timed).unsupported);

        // A speaker not in the list is named by number too.
        let unnamed = json!({
            "answer": "화자 3이 12월 8일까지 도면을 보내기로 했습니다.",
            "found": true,
            "quotes": ["도면을 12월 8일까지 보내드리겠습니다"]
        });
        assert!(!checked(&transcript, &[], &unnamed).unsupported);

        // A number that is no speaker's and no time still has to be said.
        let wrong = json!({
            "answer": "화자 2가 12월 9일까지 도면을 보내기로 했습니다.",
            "found": true,
            "quotes": ["도면을 12월 8일까지 보내드리겠습니다"]
        });
        assert!(checked(&transcript, &[], &wrong).unsupported);
    }

    #[test]
    fn an_answer_that_changes_its_lines_date_word_or_drops_their_negation_is_unsupported() {
        let transcript = transcript(&[
            (1_000, "계약은 이번 주에 하지 않기로 했습니다."),
            (9_000, "현장 점검은 다음 주 화요일에 다시 합니다."),
            (17_000, "제안서는 금요일까지 보내 주세요."),
        ]);
        // Word for word, but the answer says another day.
        let moved = json!({
            "answer": "현장 점검은 다음 주 수요일에 다시 한다.",
            "found": true,
            "quotes": ["현장 점검은 다음 주 화요일에 다시 합니다."]
        });
        let answer = checked(&transcript, &[], &moved);
        assert_eq!(answer.sources.len(), 1);
        assert!(answer.unsupported);

        // Word for word, but the answer drops the line's "not".
        let dropped = json!({
            "answer": "계약은 이번 주에 하기로 했다.",
            "found": true,
            "quotes": ["계약은 이번 주에 하지 않기로 했습니다."]
        });
        let answer = checked(&transcript, &[], &dropped);
        assert_eq!(answer.sources.len(), 1);
        assert!(answer.unsupported);

        // Said as it was: trusted.
        let kept = json!({
            "answer": "계약은 이번 주에 하지 않기로 했다.",
            "found": true,
            "quotes": ["계약은 이번 주에 하지 않기로 했습니다."]
        });
        assert!(!checked(&transcript, &[], &kept).unsupported);
        let same_day = json!({
            "answer": "현장 점검은 다음 주 화요일에 다시 한다.",
            "found": true,
            "quotes": ["현장 점검은 다음 주 화요일에 다시 합니다."]
        });
        assert!(!checked(&transcript, &[], &same_day).unsupported);
        // 제안 is no "not": the answer need not have one.
        let proposal = json!({
            "answer": "제안서는 금요일까지 보내야 한다.",
            "found": true,
            "quotes": ["제안서는 금요일까지 보내 주세요."]
        });
        assert!(!checked(&transcript, &[], &proposal).unsupported);
    }

    #[test]
    fn an_answer_with_no_quote_in_the_recording_is_marked_unsupported() {
        let transcript = transcript(&[(1_000, "예산은 4500만 원 안쪽으로 맞추고 싶어요.")]);
        let made_up = json!({
            "answer": "계약금은 500만 원이다.",
            "found": true,
            "quotes": ["계약금은 500만 원으로 하겠습니다"]
        });
        let answer = checked(&transcript, &[], &made_up);
        assert!(answer.unsupported && answer.sources.is_empty());

        let not_there =
            json!({ "answer": "녹음에서 찾지 못했습니다.", "found": false, "quotes": [] });
        let answer = checked(&transcript, &[], &not_there);
        assert!(!answer.found && !answer.unsupported);
    }

    #[test]
    fn a_quote_that_runs_across_a_microphone_gap_is_not_a_source() {
        let transcript = transcript(&[
            (1_000, "계약은 그대로 하고"),
            (60_000, "다음 주에 취소합니다."),
        ]);
        let joined = json!({
            "answer": "계약은 그대로 하고 다음 주에 취소한다.",
            "found": true,
            "quotes": ["계약은 그대로 하고 다음 주에 취소합니다"]
        });
        // Without a gap the two lines are one stretch of talk.
        let answer = checked(&transcript, &[], &joined);
        assert_eq!(answer.sources.len(), 1);
        assert_eq!(answer.sources[0].ms, 1_000);
        // The microphone was away between them: nothing heard joins them,
        // so the answer has nothing to rest on.
        let answer = checked(&transcript, &[30_000], &joined);
        assert!(
            answer.sources.iter().all(|source| source.ms != 1_000),
            "a quote across the gap is not taken as said"
        );
        assert!(answer.unsupported);
    }

    #[test]
    fn a_long_recording_is_cut_down_to_what_bears_on_the_question() {
        let filler = "날씨 이야기를 한참 동안 나누었습니다. ".repeat(12);
        let mut lines: Vec<(u64, String)> =
            (0..120u64).map(|i| (i * 10_000, filler.clone())).collect();
        lines[77].1 = "욕실 타일은 무광 600각으로 정했습니다.".to_string();
        let borrowed: Vec<(u64, &str)> = lines
            .iter()
            .map(|(ms, text)| (*ms, text.as_str()))
            .collect();
        // Each line a turn of its own: far enough apart not to be joined.
        let mut transcript = self::transcript(&borrowed);
        for (index, segment) in transcript.segments.iter_mut().enumerate() {
            segment.speaker = (index % 2) as u32 + 1;
        }
        transcript.speakers.push(Speaker {
            id: 2,
            name: "박도현 소장".into(),
        });

        let sent = lines_for(
            &transcript,
            &[],
            "욕실 타일은 무엇으로 정했나요?",
            LOCAL_BUDGET_CHARS,
        );
        assert!(sent.chars().count() <= LOCAL_BUDGET_CHARS + 400);
        assert!(sent.contains("무광 600각"));
        // Parts left out are shown as left out.
        assert!(sent.contains("…\n"));

        // A short recording is sent whole.
        let whole = lines_for(
            &self::transcript(&[(0, "짧은 녹음입니다.")]),
            &[],
            "무엇",
            BUDGET_CHARS,
        );
        assert_eq!(whole, "[00:00:00] 김서윤 실장: 짧은 녹음입니다.");
    }

    fn claude() -> Provider {
        Provider::ClaudeCli {
            model: "claude-opus-5-5".into(),
        }
    }

    #[test]
    fn asks_the_model_here_when_the_chosen_way_fails() {
        let asking = llm::Asking {
            chosen: Some(claude()),
            here: Some(Provider::default_ollama()),
        };
        let mut tried = Vec::new();
        let answer = first_that_works(&asking, |provider| {
            tried.push(provider.clone());
            match provider {
                Provider::ClaudeCli { .. } => Err(anyhow!("You've hit your limit")),
                _ => Ok("답"),
            }
        })
        .unwrap();
        assert_eq!(answer, "답");
        assert_eq!(tried, asking.ways());
    }

    #[test]
    fn says_why_in_a_code_when_nothing_answers() {
        let none = first_that_works::<()>(&llm::Asking::default(), |_| Ok(())).unwrap_err();
        assert!(none.to_string().starts_with("[seogi:no_way]"));

        let chosen_failed = llm::Asking {
            chosen: Some(claude()),
            here: Some(Provider::default_ollama()),
        };
        let failed = first_that_works::<()>(&chosen_failed, |_| Err(anyhow!("down"))).unwrap_err();
        assert!(failed.to_string().starts_with("[seogi:no_answer]"));

        let only_here = llm::Asking {
            chosen: None,
            here: Some(Provider::default_ollama()),
        };
        let failed = first_that_works::<()>(&only_here, |_| Err(anyhow!("down"))).unwrap_err();
        assert!(failed.to_string().starts_with("[seogi:here_no_answer]"));
    }

    #[test]
    fn an_empty_question_is_not_sent_to_any_way() {
        let lines = transcript(&[(0, "짧은 녹음입니다.")]);
        let asking = llm::Asking {
            chosen: Some(claude()),
            here: None,
        };
        let error = answer_with_first(&lines, &[], "  ", &asking, &|_| None).unwrap_err();
        assert!(error.to_string().contains("empty"));
    }
}
