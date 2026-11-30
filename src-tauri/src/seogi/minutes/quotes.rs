//! The transcript, indexed for looking quotes up, and read a window at a
//! time for the model.

use super::*;

// ---------------------------------------------------------------------------
// The transcript, indexed for looking quotes up
// ---------------------------------------------------------------------------

/// Letters and digits only, lowercased: how text is compared.
pub(super) fn bare(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Where in the transcript `quote` was said: the start of the lines it is
/// in, those lines' own words, and how closely it matches (1.0 for word
/// for word). `None` when nothing like it was said. Never word for word
/// across `gaps_ms`, where the microphone was away.
pub fn locate(transcript: &Transcript, gaps_ms: &[u64], quote: &str) -> Option<(u64, String, f32)> {
    let index = Index::new(transcript).cut_at(gaps_ms);
    let (lines, score) = index.find(quote, None)?;
    let start_ms = transcript.segments.get(*lines.start())?.start_ms;
    Some((start_ms, index.text_around(&lines, 0), score))
}

pub(super) struct Index<'a> {
    pub(super) segments: &'a [Segment],
    /// Every segment's bare text, joined.
    joined: Vec<char>,
    /// For each char of `joined`, the segment it belongs to.
    owner: Vec<usize>,
    /// `joined` as a string, for looking names up.
    pub(super) text: String,
    /// The confidence below which a line is among the least sure tenth.
    pub(super) unsure_below: f32,
    /// Where the talk is not continuous ([`Transcript::cuts_ms`]): a quote
    /// found word for word across one is not a quote of what was said.
    cuts: Vec<u64>,
}

impl<'a> Index<'a> {
    pub(super) fn new(transcript: &'a Transcript) -> Self {
        let mut joined = Vec::new();
        let mut owner = Vec::new();
        for (index, segment) in transcript.segments.iter().enumerate() {
            for c in bare(&segment.text).chars() {
                joined.push(c);
                owner.push(index);
            }
        }
        let mut confidences: Vec<f32> = transcript
            .segments
            .iter()
            .filter_map(|segment| segment.confidence)
            .collect();
        confidences.sort_by(f32::total_cmp);
        // Only a recording long enough to have a "least sure tenth" gets one,
        // and only lines that are also not sure in absolute terms count.
        let unsure_below = if confidences.len() >= 20 {
            confidences[confidences.len() / 10].min(0.75)
        } else {
            0.0
        };
        Self {
            segments: &transcript.segments,
            text: joined.iter().collect(),
            joined,
            owner,
            unsure_below,
            cuts: transcript.cuts_ms(&[]),
        }
    }

    /// The index, with `gaps_ms` (where the microphone was away) as cuts too.
    pub(super) fn cut_at(mut self, gaps_ms: &[u64]) -> Self {
        self.cuts.extend_from_slice(gaps_ms);
        self.cuts.sort_unstable();
        self
    }

    /// Whether segments `first` to `last` run across a cut.
    fn spans_a_cut(&self, first: usize, last: usize) -> bool {
        let (from, to) = (self.segments[first].start_ms, self.segments[last].start_ms);
        self.cuts.iter().any(|&at| from < at && at <= to)
    }

    /// The segments `quote` is in, and how well it matched (1 for exact).
    /// Looked for near `near_ms` first, then anywhere, then loosely.
    pub(super) fn find(
        &self,
        quote: &str,
        near_ms: Option<u64>,
    ) -> Option<(std::ops::RangeInclusive<usize>, f32)> {
        let needle: Vec<char> = bare(quote).chars().collect();
        if needle.len() < 2 {
            return None;
        }
        let mut hits: Vec<usize> = Vec::new();
        if needle.len() <= self.joined.len() {
            for start in 0..=self.joined.len() - needle.len() {
                if self.joined[start..start + needle.len()] == needle[..]
                    && !self.spans_a_cut(self.owner[start], self.owner[start + needle.len() - 1])
                {
                    hits.push(start);
                }
            }
        }
        if !hits.is_empty() {
            // The hit nearest the time the model gave; else the first.
            let best = match near_ms {
                Some(near) => hits
                    .iter()
                    .copied()
                    .min_by_key(|&start| self.segments[self.owner[start]].start_ms.abs_diff(near))
                    .unwrap_or(hits[0]),
                None => hits[0],
            };
            let first = self.owner[best];
            let last = self.owner[best + needle.len() - 1];
            return Some((first..=last, 1.0));
        }

        // Loosely: the line (near the given time if any) sharing the most of
        // the quote's four-character pieces.
        if needle.len() < 6 {
            return None;
        }
        let pieces: HashSet<&[char]> = needle.windows(4).collect();
        let mut best: Option<(usize, f32)> = None;
        for (index, segment) in self.segments.iter().enumerate() {
            let text: Vec<char> = bare(&segment.text).chars().collect();
            if text.len() < 4 {
                continue;
            }
            let have: HashSet<&[char]> = text.windows(4).collect();
            let shared = pieces.iter().filter(|piece| have.contains(*piece)).count();
            let mut score = shared as f32 / pieces.len() as f32;
            // Between equals, the line near the stated time.
            if near_ms.is_some_and(|near| segment.start_ms.abs_diff(near) <= NEAR_MS) {
                score += 0.05;
            }
            if best.is_none_or(|(_, top)| score > top) {
                best = Some((index, score));
            }
        }
        best.filter(|(_, score)| *score >= LOOSE_MATCH)
            .map(|(index, score)| (index..=index, score.min(0.99)))
    }

    /// The text of segments `range`, widened by `around` lines each side.
    pub(super) fn text_around(
        &self,
        range: &std::ops::RangeInclusive<usize>,
        around: usize,
    ) -> String {
        let first = range.start().saturating_sub(around);
        let last = (range.end() + around).min(self.segments.len() - 1);
        self.segments[first..=last]
            .iter()
            .map(|segment| segment.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

// ---------------------------------------------------------------------------
// Windows of transcript, as the model reads them
// ---------------------------------------------------------------------------

/// One line of a window as the model reads it.
#[derive(Debug, Clone)]
pub(super) struct Line {
    /// When the line starts; `None` for a "중요 표시" marker, which is not a
    /// line of speech and gets no number.
    pub(super) ms: Option<u64>,
    /// When the line ends, and who said it; for a marker, its time and
    /// no one.
    pub(super) end_ms: u64,
    pub(super) speaker: Option<u32>,
    pub(super) text: String,
}

/// The line put where the meeting ended, when the recording goes on after.
pub(super) const AFTER_THE_END: &str = "[회의 끝: 여기부터는 회의가 끝난 뒤의 말일 수 있습니다]";

/// The transcript as lines `[hh:mm:ss] name: text`, with the marks in place
/// and, at `end_ms`, the line saying the meeting is over; cut into windows.
pub(super) fn windows(
    transcript: &Transcript,
    marks_ms: &[u64],
    mark_notes: &[String],
    end_ms: Option<u64>,
    gaps: &[crate::seogi::store::Gap],
    window_chars: usize,
) -> Vec<Vec<Line>> {
    // A mark as the model reads it, with the note written beside it if any.
    let mut marks: Vec<(u64, String)> = marks_ms
        .iter()
        .enumerate()
        .map(|(index, &ms)| {
            let note = mark_notes.get(index).map_or("", |note| note.trim());
            let text = if note.is_empty() {
                format!("[중요 표시 {}]", clock(ms))
            } else {
                format!("[중요 표시 {} 메모: {note}]", clock(ms))
            };
            (ms, text)
        })
        .collect();
    // A stretch the speech model could not get through, where it starts:
    // the talk on either side of it is not continuous.
    marks.extend(transcript.missed.iter().map(|stretch| {
        (
            stretch.start_ms,
            format!(
                "[받아쓰지 못한 구간 {}–{}: 이 사이의 말은 전사에 없습니다]",
                clock(stretch.start_ms),
                clock(stretch.end_ms)
            ),
        )
    }));
    // Where the microphone was away: the talk on either side of it is not
    // continuous, and nothing was heard in between.
    marks.extend(
        gaps.iter()
            .map(|gap| (gap.at_ms, crate::seogi::claims::gap_line(gap))),
    );
    marks.sort_by_key(|(ms, _)| *ms);
    let mut marks = marks.into_iter().peekable();

    let mut lines: Vec<Line> = Vec::new();
    let mut ended = false;
    let gaps_ms: Vec<u64> = gaps.iter().map(|gap| gap.at_ms).collect();
    for paragraph in transcript.paragraphs_cut_at(&gaps_ms) {
        if !ended && end_ms.is_some_and(|end| paragraph.start_ms >= end) {
            ended = true;
            lines.push(Line {
                ms: None,
                end_ms: paragraph.start_ms,
                speaker: None,
                text: AFTER_THE_END.to_string(),
            });
        }
        while marks
            .peek()
            .is_some_and(|(mark, _)| *mark <= paragraph.start_ms)
        {
            if let Some((at, text)) = marks.next() {
                lines.push(Line {
                    ms: None,
                    end_ms: at,
                    speaker: None,
                    text,
                });
            }
        }
        lines.push(Line {
            ms: Some(paragraph.start_ms),
            end_ms: paragraph.end_ms,
            speaker: Some(paragraph.speaker),
            text: format!(
                "[{}] {}: {}",
                clock(paragraph.start_ms),
                transcript.speaker_name(paragraph.speaker),
                paragraph.text
            ),
        });
    }
    for (at, text) in marks {
        lines.push(Line {
            ms: None,
            end_ms: at,
            speaker: None,
            text,
        });
    }

    let mut windows: Vec<Vec<Line>> = Vec::new();
    let mut start = 0;
    while start < lines.len() {
        let mut end = start;
        let mut chars = 0;
        while end < lines.len()
            && (end == start || chars + lines[end].text.chars().count() <= window_chars)
        {
            chars += lines[end].text.chars().count() + 1;
            end += 1;
        }
        windows.push(lines[start..end].iter().map(Line::clone).collect());
        if end >= lines.len() {
            break;
        }
        start = end.saturating_sub(WINDOW_OVERLAP_LINES).max(start + 1);
    }
    windows
}

/// A window as text, each line of speech numbered from 1.
pub(super) fn numbered(window: &[Line]) -> (String, Vec<u64>) {
    let mut text = String::new();
    let mut starts: Vec<u64> = Vec::new();
    for line in window {
        match line.ms {
            Some(ms) => {
                starts.push(ms);
                text.push_str(&format!("{}. {}\n", starts.len(), line.text));
            }
            None => text.push_str(&format!("   {}\n", line.text)),
        }
    }
    (text, starts)
}

#[cfg(test)]
mod tests {
    use super::super::test_help::*;
    use super::*;

    #[test]
    fn a_retyped_quote_is_found_loosely_and_marked() {
        let transcript = transcript();
        let index = Index::new(&transcript);
        // Spacing and punctuation never matter.
        let (lines, score) = index
            .find("신발장도면을 다시그려서, 금요일까지", None)
            .unwrap();
        assert_eq!((*lines.start(), score), (2, 1.0));
        // A few changed characters still find the line, as a loose match.
        let (lines, score) = index
            .find(
                "중문은 신발장 도면을 새로 그려서 금요일까지 보내드리겠습니다",
                None,
            )
            .unwrap();
        assert_eq!(*lines.start(), 2);
        assert!(score < 1.0);
        assert!(index
            .find("전혀 다른 말을 하고 있습니다 여기서는", None)
            .is_none());
    }

    #[test]
    fn windows_keep_marks_in_place_and_overlap_by_two_lines() {
        let mut transcript = transcript();
        // Enough text for more than one window.
        for i in 0..40 {
            transcript.segments.push(line(
                30_000 + i * 10_000,
                (i % 2 + 1) as u32,
                &"자재와 일정에 대해서 계속 이야기를 이어 갑니다. ".repeat(6),
            ));
        }
        let windows = windows(&transcript, &[12_000], &[], None, &[], SMALL.window);
        assert!(windows.len() > 1);
        let (text, starts) = numbered(&windows[0]);
        // The mark sits between the lines it fell between, and has no number.
        let mark_at = text.find("   [중요 표시 00:00:12]").unwrap();
        assert!(text.find("3. [00:00:11]").unwrap() < mark_at);
        assert!(mark_at < text.find("4. [00:00:16]").unwrap());
        assert_eq!(starts[..4], [1_000, 6_000, 11_000, 16_000]);
        // The second window starts with the last two lines of the first.
        let first = &windows[0];
        assert_eq!(windows[1][0].text, first[first.len() - 2].text);
        assert!(windows.iter().all(|w| {
            w.iter().map(|l| l.text.chars().count()).sum::<usize>() <= SMALL.window + 400
        }));
    }

    /// #122: the model reads where a stretch was left out, between the lines
    /// on either side of it.
    #[test]
    fn a_stretch_left_out_is_a_line_the_model_reads() {
        let mut transcript = transcript();
        transcript.missed = vec![crate::seogi::transcript::Missed {
            start_ms: 12_000,
            end_ms: 15_000,
        }];
        let windows = windows(&transcript, &[], &[], None, &[], SMALL.window);
        let (text, _) = numbered(&windows[0]);
        let at = text
            .find("   [받아쓰지 못한 구간 00:00:12–00:00:15")
            .unwrap();
        assert!(text.find("3. [00:00:11]").unwrap() < at);
        assert!(at < text.find("4. [00:00:16]").unwrap());
    }

    /// #119: where the microphone was away the model reads a line, between
    /// the words on either side (which touch in the recording), and a quote
    /// that runs across it is not found word for word.
    #[test]
    fn a_microphone_gap_is_read_and_no_quote_runs_across_it() {
        use crate::seogi::store::Gap;
        let mut transcript = transcript();
        transcript.segments = vec![
            line(0, 1, "계약은 그대로 하고"),
            line(5_200, 1, "다음 주에 취소합니다"),
        ];
        let gaps = [Gap {
            at_ms: 5_100,
            gap_ms: 40_000,
        }];
        let windows = windows(&transcript, &[], &[], None, &gaps, SMALL.window);
        let (text, starts) = numbered(&windows[0]);
        assert_eq!(starts, [0, 5_200], "two paragraphs, not one");
        let at = text.find("   [마이크 끊김 00:00:05 (40초 끊김)").unwrap();
        assert!(text.find("1. [00:00:00]").unwrap() < at);
        assert!(at < text.find("2. [00:00:05]").unwrap());

        let quote = "그대로 하고 다음 주에 취소합니다";
        let index = Index::new(&transcript);
        assert_eq!(index.find(quote, None).map(|(_, s)| s), Some(1.0));
        let index = Index::new(&transcript).cut_at(&[5_100]);
        // Nothing the item could rest on: it is not taken as said.
        assert_eq!(
            index.find(quote, None),
            None,
            "a quote across the gap is not taken as said"
        );
        // Each side is still quoted as said.
        assert_eq!(
            index.find("다음 주에 취소합니다", None).map(|(_, s)| s),
            Some(1.0)
        );
    }
}
