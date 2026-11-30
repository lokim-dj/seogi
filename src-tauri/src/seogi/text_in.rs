//! A transcript another app already wrote, brought in instead of a recording
//! (#216): its words become the meeting's transcript and the minutes are
//! written from them, with no speech model in between.
//!
//! Two shapes are understood. Naver Clova Note's text export puts a header
//! (the title, the date and length, the attendees) above blocks that each
//! start with a speaker's label and a time, the words on the lines after:
//!
//! ```text
//! 주간 회의
//! 2026.03.05 목 오후 2:00 ・ 12분 40초
//! 참석자 1 참석자 2
//!
//! 참석자 1 00:00
//! 안녕하세요, 시작하겠습니다.
//!
//! 참석자 2 00:07
//! 네, 지난주 이야기부터 하죠.
//! ```
//!
//! Its speakers and times are kept, so every line still says who and when.
//! Any other text is one stream of words without speakers or times, cut into
//! paragraphs where the text leaves a blank line.

use std::path::Path;

use regex::Regex;
use std::sync::LazyLock;

use super::refusal::Refusal;
use super::transcript::{self, Corrected, Segment, Speaker, Transcript, WordFix};
use super::vocab::Vocabulary;

/// The file ending of a transcript brought in.
pub const EXTENSION: &str = "txt";

/// What `Transcript::model` says for words that came with speakers and
/// times from another app.
pub const MODEL_TIMED: &str = "text:timed";

/// What `Transcript::model` says for words that came without times: the
/// times on their lines only keep them in order and are never shown.
pub const MODEL_PLAIN: &str = "text:plain";

/// The most characters a paragraph of plain text is kept to; a longer one is
/// cut where a sentence ends, so a quote can still point at its own line.
const PARAGRAPH_MAX_CHARS: usize = 400;

/// The most bytes of text read: far more than a whole day of talk.
const MAX_BYTES: u64 = 20 * 1024 * 1024;

/// Whether `path` names a transcript to bring in rather than a recording.
pub fn is_text(path: &Path) -> bool {
    path.extension()
        .and_then(|ending| ending.to_str())
        .is_some_and(|ending| ending.eq_ignore_ascii_case(EXTENSION))
}

/// Whether a transcript's `model` says it came from another app's text.
pub fn is_text_model(model: &str) -> bool {
    model.starts_with("text:")
}

/// What was read from a transcript file.
#[derive(Debug, Clone, PartialEq)]
pub struct TextIn {
    pub transcript: Transcript,
    /// The title the other app wrote above the words; empty when none.
    pub title: String,
    /// When the meeting started, if the other app wrote it.
    pub started_at_ms: Option<i64>,
    /// How long the meeting was, as written or as far as the last time.
    pub duration_ms: u64,
}

/// Reads a transcript file whole. A file that is not text in UTF-8 (with or
/// without its mark) or in CP949/EUC-KR, or that has no words, is refused
/// with a code the screen has its own words for.
pub fn read(path: &Path) -> anyhow::Result<TextIn> {
    let size = std::fs::metadata(path)?.len();
    if size > MAX_BYTES {
        return Err(Refusal::TextUnreadable.into());
    }
    let bytes = std::fs::read(path)?;
    let text = decode(&bytes)?;
    parse(&text).ok_or_else(|| Refusal::TextEmpty.into())
}

/// The text in `bytes`: UTF-8 with or without its byte order mark, UTF-16
/// with its mark (Windows Notepad's "Unicode"), or CP949/EUC-KR, the Korean
/// Windows default. Anything else is refused rather than read as garbage.
pub fn decode(bytes: &[u8]) -> Result<String, Refusal> {
    use encoding_rs::{EUC_KR, UTF_16BE, UTF_16LE, UTF_8};
    let (text, malformed) = if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        let (text, malformed) = UTF_8.decode_without_bom_handling(rest);
        (text.into_owned(), malformed)
    } else if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        let (text, malformed) = UTF_16LE.decode_without_bom_handling(rest);
        (text.into_owned(), malformed)
    } else if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        let (text, malformed) = UTF_16BE.decode_without_bom_handling(rest);
        (text.into_owned(), malformed)
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        (text.to_string(), false)
    } else {
        // encoding_rs's EUC-KR is the whole of CP949 (Windows' code page 949).
        let (text, malformed) = EUC_KR.decode_without_bom_handling(bytes);
        (text.into_owned(), malformed)
    };
    // A NUL is not in any text a person wrote: this is some other file.
    if malformed || text.contains('\0') {
        return Err(Refusal::TextUnreadable);
    }
    Ok(text)
}

/// The transcript in `text`; `None` when it has no words.
pub fn parse(text: &str) -> Option<TextIn> {
    use unicode_normalization::UnicodeNormalization;
    // Korean letters put together (a Mac may write them apart), one kind of
    // line end, no stray marks.
    let text: String = text.nfc().collect::<String>().replace('\u{feff}', "");
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    if lines.iter().all(|line| line.is_empty()) {
        return None;
    }
    timed(&lines).or_else(|| Some(plain(&lines)))
}

/// A block of the timed shape: who, when, and what they said.
struct Block {
    name: String,
    ms: u64,
    words: String,
}

/// A line that starts a block: a speaker's label and a time (`참석자 1 01:23`,
/// `박서기 1:02:03`), or a time alone when the other app did not tell the
/// speakers apart.
fn block_start(line: &str) -> Option<(String, u64)> {
    static START: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:(.{1,40}?)\s+)?(\d{1,2}:\d{2}(?::\d{2})?)$").expect("a valid pattern")
    });
    let captures = START.captures(line)?;
    let name = captures.get(1).map_or("", |name| name.as_str().trim());
    // A label has letters in it; "12 00:30" is not a speaker.
    if !name.is_empty() && !name.chars().any(char::is_alphabetic) {
        return None;
    }
    let ms = transcript::parse_clock(captures.get(2)?.as_str())?;
    Some((name.to_string(), ms))
}

/// The address Clova Note writes on a line of its own under its export.
const CLOVA_SIGNATURE: &str = "clovanote.naver.com";

/// `lines` without the address Clova Note signs its export with: when the
/// last line that is not blank is that address alone, it and the blank lines
/// around it are not talk.
fn without_signature<'a>(lines: &'a [&'a str]) -> &'a [&'a str] {
    let Some(last) = lines.iter().rposition(|line| !line.is_empty()) else {
        return lines;
    };
    if !lines[last].eq_ignore_ascii_case(CLOVA_SIGNATURE) {
        return lines;
    }
    let end = lines[..last]
        .iter()
        .rposition(|line| !line.is_empty())
        .map_or(0, |kept| kept + 1);
    &lines[..end]
}

/// The timed shape, when `lines` are in it: a short header, then at least
/// two blocks, each after a blank line, whose times run forward.
fn timed(lines: &[&str]) -> Option<TextIn> {
    let lines = without_signature(lines);
    let mut header: Vec<&str> = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut after_blank = true;
    for &line in lines {
        if line.is_empty() {
            after_blank = true;
            continue;
        }
        // The header's date line (`2026.03.05 목 오후 2:00`) ends in a time
        // too: it is not a speaker's block.
        let start = if blocks.is_empty() && date_line(line).is_some() {
            None
        } else if after_blank || blocks.is_empty() {
            block_start(line)
        } else {
            None
        };
        after_blank = false;
        match (start, blocks.last_mut()) {
            (Some((name, ms)), _) => blocks.push(Block {
                name,
                ms,
                words: String::new(),
            }),
            (None, Some(block)) => {
                if !block.words.is_empty() {
                    block.words.push(' ');
                }
                block.words.push_str(line);
            }
            (None, None) => header.push(line),
        }
    }
    blocks.retain(|block| !block.words.is_empty());
    if blocks.len() < 2 || header.len() > 6 {
        return None;
    }
    // Times that go back are not times: some other text that only looks so.
    let backward = blocks.windows(2).filter(|w| w[1].ms < w[0].ms).count();
    if backward * 10 > blocks.len() {
        return None;
    }

    let (title, started_at_ms, written_ms) = header_of(&header);
    let mut names: Vec<String> = Vec::new();
    let mut segments: Vec<Segment> = Vec::with_capacity(blocks.len());
    let mut last_start: Option<u64> = None;
    for block in &blocks {
        let speaker = if block.name.is_empty() {
            0
        } else {
            match names.iter().position(|name| *name == block.name) {
                Some(index) => index as u32 + 1,
                None => {
                    names.push(block.name.clone());
                    names.len() as u32
                }
            }
        };
        // Every line has its own start: lines are found again by it.
        let start_ms = match last_start {
            Some(last) if block.ms <= last => last + 1,
            _ => block.ms,
        };
        last_start = Some(start_ms);
        segments.push(line(start_ms, speaker, &block.words));
    }
    // A line lasts until the next begins; the last for as long as it would
    // take to say, within the length the header gave.
    for index in 0..segments.len() {
        let start = segments[index].start_ms;
        segments[index].end_ms = match segments.get(index + 1) {
            Some(next) => next.start_ms.max(start + 1),
            None => {
                let said = start + speaking_ms(&segments[index].text);
                match written_ms {
                    Some(length) if length > start => said.min(length),
                    _ => said,
                }
            }
        };
    }
    let duration_ms = written_ms
        .unwrap_or(0)
        .max(segments.last().map_or(0, |last| last.end_ms));
    let speakers = names
        .into_iter()
        .enumerate()
        .map(|(index, name)| Speaker {
            id: index as u32 + 1,
            name,
        })
        .collect();
    Some(TextIn {
        transcript: Transcript {
            language: "ko".to_string(),
            model: MODEL_TIMED.to_string(),
            segments,
            speakers,
            corrections: Vec::new(),
            missed: Vec::new(),
        },
        title,
        started_at_ms,
        duration_ms,
    })
}

/// Any other text: paragraphs where it leaves a blank line, a long one cut
/// where a sentence ends. No speakers; the lines are a second apart only to
/// keep them in order, and no time is shown for them.
fn plain(lines: &[&str]) -> TextIn {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut current = String::new();
    for &line in lines {
        if line.is_empty() {
            if !current.is_empty() {
                paragraphs.push(std::mem::take(&mut current));
            }
            continue;
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(line);
    }
    if !current.is_empty() {
        paragraphs.push(current);
    }
    let segments: Vec<Segment> = paragraphs
        .iter()
        .flat_map(|paragraph| cut(paragraph, PARAGRAPH_MAX_CHARS))
        .enumerate()
        .map(|(index, words)| {
            let mut segment = line(index as u64 * 1_000, 0, &words);
            segment.end_ms = segment.start_ms + 1_000;
            segment
        })
        .collect();
    TextIn {
        transcript: Transcript {
            language: "ko".to_string(),
            model: MODEL_PLAIN.to_string(),
            segments,
            speakers: Vec::new(),
            corrections: Vec::new(),
            missed: Vec::new(),
        },
        title: String::new(),
        started_at_ms: None,
        duration_ms: 0,
    }
}

fn line(start_ms: u64, speaker: u32, words: &str) -> Segment {
    Segment {
        start_ms,
        end_ms: start_ms,
        speaker,
        text: words.to_string(),
        ..Segment::default()
    }
}

/// About how long `words` take to say: Korean is spoken at some six or seven
/// letters a second. At least a second.
fn speaking_ms(words: &str) -> u64 {
    (words.chars().filter(|c| !c.is_whitespace()).count() as u64 * 150).max(1_000)
}

/// `text` in pieces of at most about `max` characters, each ending where a
/// sentence ends when one does; a piece with no sentence end in it is cut at
/// a space.
fn cut(text: &str, max: usize) -> Vec<String> {
    let mut pieces: Vec<String> = Vec::new();
    let mut rest = text.trim();
    while rest.chars().count() > max {
        let limit = rest
            .char_indices()
            .nth(max)
            .map_or(rest.len(), |(at, _)| at);
        let head = &rest[..limit];
        let end = head
            .char_indices()
            .rev()
            .find(|&(at, c)| {
                matches!(c, '.' | '?' | '!' | '。')
                    && head[at + c.len_utf8()..].starts_with(char::is_whitespace)
            })
            .map(|(at, c)| at + c.len_utf8())
            .or_else(|| head.rfind(char::is_whitespace))
            .filter(|&end| end > 0)
            .unwrap_or(limit);
        pieces.push(rest[..end].trim().to_string());
        rest = rest[end..].trim_start();
    }
    if !rest.is_empty() {
        pieces.push(rest.to_string());
    }
    pieces
}

/// What the header above the blocks says: the title, when the meeting
/// started, and how long it was (`2026.03.05 목 오후 2:00 ・ 12분 40초`).
fn header_of(header: &[&str]) -> (String, Option<i64>, Option<u64>) {
    let mut title = String::new();
    let mut started_at_ms = None;
    let mut length_ms = None;
    let mut dated = false;
    for &line in header {
        if let Some((at, length)) = date_line(line) {
            started_at_ms = started_at_ms.or(at);
            length_ms = length_ms.or(length);
            dated = true;
        } else if title.is_empty() && !dated {
            // The line after the date lists the attendees; the title is above.
            title = line.chars().take(80).collect();
        }
    }
    (title, started_at_ms, length_ms)
}

/// A header line that gives the date: when the meeting started (if the
/// date is a real one, not in the future) and its length, if written.
fn date_line(line: &str) -> Option<(Option<i64>, Option<u64>)> {
    use chrono::{Local, TimeZone};
    static DATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(20\d{2})[.\-/]\s*(\d{1,2})[.\-/]\s*(\d{1,2})\.?(?:\s*\(?[월화수목금토일](?:요일)?\)?)?(?:\s*(오전|오후|AM|PM|am|pm)?\s*(\d{1,2}):(\d{2})(?::(\d{2}))?)?",
        )
        .expect("a valid pattern")
    });
    static LENGTH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:(\d+)\s*시간)?\s*(?:(\d+)\s*분)?\s*(?:(\d+)\s*초)?\s*$")
            .expect("a valid pattern")
    });
    let captures = DATE.captures(line)?;
    let number = |index: usize| -> Option<u32> { captures.get(index)?.as_str().parse().ok() };
    let (year, month, day) = (number(1)? as i32, number(2)?, number(3)?);
    let at = match (number(5), number(6)) {
        (Some(hour), Some(minute)) => {
            let hour = match captures.get(4).map(|m| m.as_str()) {
                Some("오후" | "PM" | "pm") if hour < 12 => hour + 12,
                Some("오전" | "AM" | "am") if hour == 12 => 0,
                _ => hour,
            };
            Local
                .with_ymd_and_hms(year, month, day, hour, minute, number(7).unwrap_or(0))
                .single()
        }
        _ => Local.with_ymd_and_hms(year, month, day, 0, 0, 0).single(),
    }
    .filter(|time| *time <= Local::now() + chrono::Duration::days(1))
    .map(|time| time.timestamp_millis());
    let rest = &line[captures.get(0)?.end()..];
    let length = LENGTH.captures(rest).and_then(|length| {
        let part = |index: usize| -> u64 {
            length
                .get(index)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0)
        };
        let ms = (part(1) * 3_600 + part(2) * 60 + part(3)) * 1_000;
        (ms > 0).then_some(ms)
    });
    Some((at, length))
}

/// Makes `meeting` one whose transcript is `text`: nothing to transcribe,
/// its minutes next, as for a recording whose transcript is done.
pub fn fill(meeting: &mut super::store::Meeting, text: TextIn) {
    meeting.duration_ms = text.duration_ms;
    meeting.transcript = Some(text.transcript);
    meeting.status = super::store::Status::Transcribed;
}

/// Puts the user's vocabulary into the words, as a recording's transcript
/// has it: the right words in `text`, each place kept as a fix that
/// remembers what was written, and the list of what was changed where.
pub fn apply_vocabulary(transcript: &mut Transcript, vocabulary: &Vocabulary) {
    let mut corrections: Vec<Corrected> = Vec::new();
    for segment in &mut transcript.segments {
        let written = segment.text.clone();
        let spans = vocabulary.spans(&written);
        if spans.is_empty() {
            continue;
        }
        let mut text = String::with_capacity(written.len());
        let mut fixes: Vec<WordFix> = Vec::new();
        let mut from = 0;
        let mut shift: i64 = 0;
        for span in &spans {
            text.push_str(&written[from..span.start]);
            let at = written[..span.start].chars().count() as i64 + shift;
            shift += span.to.chars().count() as i64 - span.from.chars().count() as i64;
            fixes.push(WordFix {
                at: at as u32,
                from: span.from.clone(),
                to: span.to.clone(),
                auto: true,
            });
            text.push_str(&span.to);
            from = span.end;
            match corrections
                .iter_mut()
                .find(|c| c.from == span.from && c.to == span.to)
            {
                Some(logged) => {
                    if !logged.at_ms.contains(&segment.start_ms) {
                        logged.at_ms.push(segment.start_ms);
                    }
                }
                None => corrections.push(Corrected {
                    from: span.from.clone(),
                    to: span.to.clone(),
                    at_ms: vec![segment.start_ms],
                }),
            }
        }
        text.push_str(&written[from..]);
        segment.text = text;
        segment.fixes = fixes;
    }
    transcript.corrections = corrections;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up meeting in the shape of Clova Note's text export.
    const CLOVA: &str = "주간 회의\n\
2026.03.05 목 오후 2:00 ・ 1시간 2분 40초\n\
참석자 1 참석자 2\n\
\n\
참석자 1 00:00\n\
안녕하세요, 시작하겠습니다.\n\
\n\
참석자 2 00:07\n\
네, 지난주 견적 이야기부터 하죠.\n\
금요일까지 보내 드릴게요.\n\
\n\
참석자 1 1:01:30\n\
좋습니다. 그럼 마치겠습니다.\n";

    #[test]
    fn clova_note_s_export_keeps_speakers_and_times() {
        let read = parse(CLOVA).unwrap();
        let t = &read.transcript;
        assert_eq!(t.model, MODEL_TIMED);
        assert_eq!(t.segments.len(), 3);
        assert_eq!(t.speakers.len(), 2);
        assert_eq!(t.speaker_name(1), "참석자 1");
        assert_eq!(t.speaker_name(2), "참석자 2");
        assert_eq!(t.segments[0].speaker, 1);
        assert_eq!(t.segments[1].speaker, 2);
        assert_eq!(t.segments[2].speaker, 1);
        assert_eq!(t.segments[1].start_ms, 7_000);
        assert_eq!(t.segments[2].start_ms, 3_690_000);
        assert_eq!(t.segments[0].end_ms, 7_000);
        // The lines under one label are one line of talk.
        assert_eq!(
            t.segments[1].text,
            "네, 지난주 견적 이야기부터 하죠. 금요일까지 보내 드릴게요."
        );
        assert_eq!(read.title, "주간 회의");
        assert_eq!(read.duration_ms, 3_760_000);
        assert!(t.segments[2].end_ms <= 3_760_000);
        let start = chrono::Local
            .with_ymd_and_hms(2026, 3, 5, 14, 0, 0)
            .single()
            .map(|at| at.timestamp_millis());
        assert_eq!(read.started_at_ms, start);
    }

    #[test]
    fn clova_note_s_address_under_the_export_is_not_talk() {
        let text = format!("{CLOVA}\nclovanote.naver.com\n\n");
        let t = parse(&text).unwrap().transcript;
        assert_eq!(t.segments.len(), 3);
        assert_eq!(t.segments[2].text, "좋습니다. 그럼 마치겠습니다.");
        // Glued under the last words, with no blank line, it goes too.
        let glued = "참석자 1 00:00\n시작합니다.\n\n참석자 2 00:05\n네.\nclovanote.naver.com";
        let t = parse(glued).unwrap().transcript;
        assert_eq!(t.segments[1].text, "네.");
    }

    #[test]
    fn the_address_said_inside_talk_stays() {
        let text = "참석자 1 00:00\nclovanote.naver.com 에서 받았어요.\n\n참석자 2 00:05\n네.\n";
        let t = parse(text).unwrap().transcript;
        assert_eq!(t.segments[0].text, "clovanote.naver.com 에서 받았어요.");
        assert_eq!(t.segments[1].text, "네.");
    }

    use chrono::TimeZone;

    #[test]
    fn a_date_line_without_a_length_is_not_a_speaker() {
        let text = "주간 회의\n2026.03.05 목 오후 2:00\n참석자 1 참석자 2\n\n\
                    참석자 1 00:00\n시작하겠습니다.\n\n참석자 2 00:05\n네.\n";
        let read = parse(text).unwrap();
        let t = &read.transcript;
        assert_eq!(t.model, MODEL_TIMED);
        assert_eq!(t.speakers.len(), 2);
        assert_eq!(t.speaker_name(1), "참석자 1");
        assert_eq!(t.segments[0].start_ms, 0);
        assert_eq!(read.title, "주간 회의");
        assert!(read.started_at_ms.is_some());
    }

    #[test]
    fn a_file_that_is_not_text_is_refused_in_words_the_screen_knows() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("녹음.txt");
        std::fs::write(&file, b"RIFF\x00\x00\x00\x00WAVE").unwrap();
        let said = format!("{:#}", read(&file).unwrap_err());
        assert!(said.contains("[seogi:text_unreadable]"), "{said}");
        std::fs::write(&file, "\n \n").unwrap();
        let said = format!("{:#}", read(&file).unwrap_err());
        assert!(said.contains("[seogi:text_empty]"), "{said}");
    }

    #[test]
    fn names_the_user_gave_in_clova_note_are_the_speakers() {
        let text = "박서기 00:01\n오늘 안건은 두 가지입니다.\n\n이서기 00:15\n네, 알겠습니다.\n";
        let t = parse(text).unwrap().transcript;
        assert_eq!(t.speaker_name(1), "박서기");
        assert_eq!(t.speaker_name(2), "이서기");
        assert_eq!(t.segments[0].start_ms, 1_000);
    }

    #[test]
    fn times_alone_without_speakers_are_kept() {
        let text = "00:00\n첫 번째 말입니다.\n\n00:12\n두 번째 말입니다.\n";
        let t = parse(text).unwrap().transcript;
        assert_eq!(t.model, MODEL_TIMED);
        assert!(t.speakers.is_empty());
        assert_eq!(t.segments[1].speaker, 0);
        assert_eq!(t.segments[1].start_ms, 12_000);
    }

    #[test]
    fn two_lines_in_the_same_second_each_keep_their_own_start() {
        let text = "가 00:05\n하나.\n\n나 00:05\n둘.\n";
        let t = parse(text).unwrap().transcript;
        assert_eq!(t.segments[0].start_ms, 5_000);
        assert_eq!(t.segments[1].start_ms, 5_001);
        assert!(t.segments[0].end_ms > t.segments[0].start_ms);
    }

    #[test]
    fn plain_text_is_one_stream_without_speakers() {
        let text = "오늘 회의에서는 일정을 정했다.\n다음 주 화요일에 다시 모인다.\n\n견적은 김 대리가 보내기로 했다.\n";
        let read = parse(text).unwrap();
        let t = &read.transcript;
        assert_eq!(t.model, MODEL_PLAIN);
        assert!(t.speakers.is_empty());
        assert_eq!(t.segments.len(), 2);
        assert!(t.segments.iter().all(|s| s.speaker == 0));
        assert_eq!(
            t.segments[0].text,
            "오늘 회의에서는 일정을 정했다. 다음 주 화요일에 다시 모인다."
        );
        assert!(t.segments[0].start_ms < t.segments[1].start_ms);
        assert_eq!(read.title, "");
        assert_eq!(read.started_at_ms, None);
    }

    #[test]
    fn a_line_that_only_looks_like_a_label_inside_talk_is_words() {
        // No blank line before it: it is part of what was said.
        let text = "참석자 1 00:00\n다음 회의는\n오후 3:30\n\n참석자 2 00:09\n네.\n";
        let t = parse(text).unwrap().transcript;
        assert_eq!(t.segments.len(), 2);
        assert_eq!(t.segments[0].text, "다음 회의는 오후 3:30");
    }

    #[test]
    fn a_single_time_in_ordinary_text_does_not_make_it_timed() {
        let text = "회의 시작 10:00\n\n모두 모였다.\n";
        assert_eq!(parse(text).unwrap().transcript.model, MODEL_PLAIN);
    }

    #[test]
    fn a_long_paragraph_is_cut_where_sentences_end() {
        let sentence = "이것은 회의에서 나온 긴 문장 가운데 하나입니다. ";
        let text = sentence.repeat(40);
        let t = parse(&text).unwrap().transcript;
        assert!(t.segments.len() > 1);
        assert!(t
            .segments
            .iter()
            .all(|s| s.text.chars().count() <= PARAGRAPH_MAX_CHARS));
        assert!(t.segments[0].text.ends_with('.'));
        let joined: Vec<&str> = t.segments.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined.join(" "), text.trim());
    }

    #[test]
    fn empty_text_has_no_transcript() {
        assert!(parse("\n  \n\u{feff}").is_none());
    }

    #[test]
    fn reads_utf8_with_and_without_its_mark() {
        let words = "참석자 1 00:00\n안녕하세요";
        assert_eq!(decode(words.as_bytes()).unwrap(), words);
        let mut marked = b"\xEF\xBB\xBF".to_vec();
        marked.extend_from_slice(words.as_bytes());
        assert_eq!(decode(&marked).unwrap(), words);
    }

    #[test]
    fn reads_cp949_and_utf16() {
        let words = "참석자 1 00:00\n견적은 똠방각하가 보냅니다";
        let (korean, _, bad) = encoding_rs::EUC_KR.encode(words);
        assert!(!bad);
        assert_eq!(decode(&korean).unwrap(), words);
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in words.encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode(&utf16).unwrap(), words);
    }

    #[test]
    fn refuses_what_is_not_text() {
        assert_eq!(
            decode(b"RIFF\x00\x00\x00\x00WAVEfmt ").unwrap_err(),
            Refusal::TextUnreadable
        );
        // Bytes no Korean code page has.
        assert_eq!(
            decode(&[0xC8, 0xFF, 0x80, 0xFF]).unwrap_err(),
            Refusal::TextUnreadable
        );
    }

    #[test]
    fn the_vocabulary_fixes_the_words_and_remembers_what_was_written() {
        let mut t = parse("가 00:00\n클로버 노트로 받아썼다.\n\n나 00:04\n클로버 노트 좋네요.\n")
            .unwrap()
            .transcript;
        let vocabulary =
            Vocabulary::one_correction("클로버 노트", "클로바노트", &Vocabulary::default());
        apply_vocabulary(&mut t, &vocabulary);
        assert_eq!(t.segments[0].text, "클로바노트로 받아썼다.");
        assert_eq!(t.segments[0].fixes[0].from, "클로버 노트");
        assert!(t.segments[0].fixes[0].auto);
        assert_eq!(t.corrections.len(), 1);
        assert_eq!(t.corrections[0].at_ms, vec![0, 4_000]);
    }

    #[test]
    fn only_txt_files_are_transcripts() {
        assert!(is_text(Path::new("/a/회의.txt")));
        assert!(is_text(Path::new("/a/회의.TXT")));
        assert!(!is_text(Path::new("/a/회의.m4a")));
        assert!(is_text_model(MODEL_PLAIN));
        assert!(!is_text_model("whisper-large-v3-turbo"));
    }
}

/// From a `.txt` to minutes on disk, as a meeting brought in goes: read,
/// the minutes written from its lines (by a made-up model on this computer
/// that answers every question), and the meeting saved with its documents.
#[cfg(test)]
mod end_to_end {
    use super::*;
    use crate::seogi::llm::Provider;
    use crate::seogi::minutes::{self, Input};
    use crate::seogi::store::{self, Library, Meeting, Origin, Status};
    use crate::seogi::templates::built_in;
    use serde_json::{json, Value};
    use std::io::{Read, Write};
    use std::sync::atomic::AtomicBool;

    const CLOVA: &str = include_str!("../../../eval/synthetic/texts/clova_note.txt");
    const PLAIN: &str = include_str!("../../../eval/synthetic/texts/plain.txt");
    /// Words both practice texts have, on the line the task rests on.
    const QUOTE: &str = "신발장 도면을 다시 그려서 금요일까지";

    /// The least answer `schema` allows: the first of a choice, empty text
    /// and lists, zero.
    fn least(schema: &Value) -> Value {
        if let Some(first) = schema.get("enum").and_then(|e| e.get(0)) {
            return first.clone();
        }
        let kind = match schema.get("type") {
            Some(Value::Array(kinds)) => kinds
                .iter()
                .filter_map(Value::as_str)
                .find(|kind| *kind != "null")
                .unwrap_or("null"),
            Some(Value::String(kind)) => kind.as_str(),
            _ => "null",
        };
        match kind {
            "object" => {
                let mut out = serde_json::Map::new();
                if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
                    for (name, property) in properties {
                        out.insert(name.clone(), least(property));
                    }
                }
                Value::Object(out)
            }
            "array" => json!([]),
            "string" => json!(""),
            "integer" | "number" => json!(0),
            "boolean" => json!(false),
            _ => Value::Null,
        }
    }

    /// What the made-up model says: one task where the lines ask for one,
    /// the least answer to anything else.
    fn answer(user: &str, schema: &Value) -> Value {
        let extracting = schema
            .pointer("/properties/lines/items/properties/items/items/properties/quote")
            .is_some();
        if !extracting {
            return least(schema);
        }
        let Some(line) = user.lines().find_map(|line| {
            let (number, rest) = line.trim().split_once(". ")?;
            rest.contains(QUOTE).then(|| number.parse::<u64>().ok())?
        }) else {
            return json!({ "lines": [] });
        };
        json!({ "lines": [{ "line": line, "items": [{
            "section": "actions",
            "text": "신발장 도면을 다시 그려 보내기",
            "owner": "",
            "due": "금요일까지",
            "quote": QUOTE,
        }]}]})
    }

    /// A model on this computer, answering as Ollama does.
    fn model_here() -> Provider {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut got = Vec::new();
                let mut buf = [0u8; 16384];
                let body = loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    got.extend_from_slice(&buf[..n]);
                    if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
                        let length = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if got.len() >= end + 4 + length || n == 0 {
                            break got[end + 4..].to_vec();
                        }
                    } else if n == 0 {
                        break Vec::new();
                    }
                };
                let asked: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let user = asked["messages"]
                    .as_array()
                    .and_then(|messages| messages.iter().rev().find(|m| m["role"] == "user"))
                    .and_then(|m| m["content"].as_str())
                    .unwrap_or_default()
                    .to_string();
                let schema = asked
                    .get("format")
                    .cloned()
                    .unwrap_or(json!({ "type": "object" }));
                let content = answer(&user, &schema).to_string();
                let reply = json!({
                    "model": "test-model",
                    "message": { "role": "assistant", "content": content },
                    "done": true,
                    "done_reason": "stop"
                })
                .to_string();
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                        reply.len()
                    )
                    .as_bytes(),
                );
            }
        });
        Provider::Ollama {
            base_url,
            model: "test-model".into(),
        }
    }

    /// Brings `text` in as a file named `name` and writes its minutes, as
    /// the app does; the meeting and its folder.
    fn minutes_from(name: &str, text: &str) -> (Meeting, tempfile::TempDir) {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(name);
        std::fs::write(&file, text).unwrap();
        let read = read(&file).unwrap();

        let mut meeting = Meeting::new(
            read.started_at_ms.unwrap_or(1_772_000_000_000),
            Origin::Imported,
            name,
        );
        meeting.title = read.title.clone();
        fill(&mut meeting, read);
        assert_eq!(meeting.status, Status::Transcribed);
        meeting.template_id = "meeting".into();
        assert!(!meeting.has_recording());

        let provider = model_here();
        let templates = built_in();
        let transcript = meeting.transcript.as_ref().unwrap().as_read();
        let input = Input {
            transcript: &transcript,
            gaps: &[],
            templates: &templates,
            template_id: Some("meeting"),
            marks_ms: &[],
            mark_notes: &[],
            people: &[],
            customer: "",
            recorded_on: "",
            context: "",
            feedback_rules: "",
            provider: &provider,
            secrets: &|_| None,
            pace: minutes::Pace::default(),
        };
        let output = minutes::write(&input, &|_| {}, &AtomicBool::new(false), None)
            .unwrap()
            .unwrap();
        let mut written = output.minutes;
        written.give_ids();
        meeting.take_minutes(written);
        meeting.status = Status::Done;
        Library::save(&meeting, folder.path()).unwrap();
        (meeting, folder)
    }

    fn the_task(meeting: &Meeting) -> &minutes::Entry {
        meeting.minutes[0]
            .sections
            .iter()
            .flat_map(|section| section.entries.iter())
            .find(|entry| entry.text.contains("신발장 도면"))
            .expect("the task the lines ask for")
    }

    #[test]
    fn the_practice_export_s_address_is_not_the_last_speaker_s_words() {
        let t = parse(CLOVA).unwrap().transcript;
        let last = t.segments.last().unwrap();
        assert!(!last.text.contains("clovanote"), "{}", last.text);
        assert!(
            last.text.ends_with("화요일까지 드리겠습니다."),
            "{}",
            last.text
        );
    }

    #[test]
    fn clova_note_text_becomes_minutes_that_point_at_its_times() {
        let (meeting, folder) = minutes_from("한빛아파트 상담.txt", CLOVA);
        let transcript = meeting.transcript.as_ref().unwrap();
        assert_eq!(transcript.speaker_name(1), "참석자 1");
        let said = transcript
            .segments
            .iter()
            .find(|segment| segment.text.contains(QUOTE))
            .unwrap();
        let task = the_task(&meeting);
        assert_eq!(task.sources[0].ms, said.start_ms);
        assert_eq!(task.due, "금요일까지");

        let document = std::fs::read_to_string(folder.path().join(store::MINUTES_NAME)).unwrap();
        assert!(
            document.contains("신발장 도면을 다시 그려 보내기"),
            "{document}"
        );
        assert!(document.contains(&format!("`{}`", transcript::clock(said.start_ms))));
        assert!(document.contains("받아쓰기: 가져온 글"), "{document}");
        let lines = std::fs::read_to_string(folder.path().join(store::TRANSCRIPT_NAME)).unwrap();
        assert!(lines.contains("[00:00:00] 참석자 1: "), "{lines}");
    }

    #[test]
    fn plain_text_becomes_minutes_without_made_up_times() {
        let (meeting, folder) = minutes_from("상담 메모.txt", PLAIN);
        let transcript = meeting.transcript.as_ref().unwrap();
        assert!(!transcript.timed());
        assert!(transcript.speakers.is_empty());
        let task = the_task(&meeting);
        assert_eq!(task.due, "금요일까지");

        let document = std::fs::read_to_string(folder.path().join(store::MINUTES_NAME)).unwrap();
        assert!(
            document.contains("신발장 도면을 다시 그려 보내기"),
            "{document}"
        );
        let clock = regex::Regex::new(r"`\d{2}:\d{2}:\d{2}`").unwrap();
        assert!(!clock.is_match(&document), "{document}");
        let lines = std::fs::read_to_string(folder.path().join(store::TRANSCRIPT_NAME)).unwrap();
        assert!(!lines.contains("[00:"), "{lines}");
        assert!(lines.contains("김서윤 실장이 신발장 도면을"), "{lines}");
    }
}
