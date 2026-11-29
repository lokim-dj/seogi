//! Copies from transcript.rs (764-766 consts, 778-789, 797-855, 913-921) and store.rs Gap (99-133) at 43a9f95.
//! STUBS: Segment trimmed to the fields paragraphs() touches; Transcript has only segments/speakers;
//! `super::store::Gap` paths rewritten to the local Gap. Function bodies otherwise verbatim.
#![allow(dead_code)]
pub mod store {
pub struct Gap {
    pub at_ms: u64,
    pub gap_ms: u64,
}

impl Gap {
    /// The note the transcript and the minutes put at the gap: `(12초 끊김)`,
    /// or `(끊김)` for one whose length is not known (the app stopped while
    /// the microphone was away; `gap_ms` is 0 then).
    pub fn note(&self) -> String {
        if self.gap_ms == 0 {
            "(끊김)".to_string()
        } else {
            format!("({} 끊김)", self.words())
        }
    }

    /// How long, as the transcript and the minutes say it: `12초`,
    /// `3분 5초`, `1시간 2분`.
    pub fn words(&self) -> String {
        let seconds = self.gap_ms.div_ceil(1_000).max(1);
        let (h, m, s) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
        let mut parts: Vec<String> = Vec::new();
        if h > 0 {
            parts.push(format!("{h}시간"));
        }
        if m > 0 {
            parts.push(format!("{m}분"));
        }
        if s > 0 && h == 0 {
            parts.push(format!("{s}초"));
        }
        parts.join(" ")
    }
}
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Segment { pub start_ms: u64, pub end_ms: u64, pub speaker: u32, pub text: String,
    pub confidence: Option<f32>, pub unsure: bool, pub overlap: bool }
#[derive(Debug, Clone)]
pub struct Speaker { pub id: u32, pub name: String }
#[derive(Debug, Clone, Default)]
pub struct Transcript { pub segments: Vec<Segment>, pub speakers: Vec<Speaker> }
impl Transcript {
    fn default_speaker_name(id: u32) -> String { format!("화자 {id}") }
    pub fn speaker_name(&self, id: u32) -> String {
        self.speakers
            .iter()
            .find(|speaker| speaker.id == id)
            .map(|speaker| speaker.name.clone())
            .unwrap_or_else(|| Self::default_speaker_name(id))
    }

    /// Whether more than one speaker was told apart.
    pub fn has_speakers(&self) -> bool {
        self.speakers.len() > 1
    }
    pub fn paragraphs(&self) -> Vec<Segment> {
        let mut paragraphs: Vec<Segment> = Vec::new();
        for segment in &self.segments {
            if let Some(last) = paragraphs.last_mut() {
                let joins = last.speaker == segment.speaker
                    && segment.start_ms.saturating_sub(last.end_ms) <= PARAGRAPH_GAP_MS
                    && last.text.chars().count() + segment.text.chars().count()
                        <= PARAGRAPH_MAX_CHARS;
                if joins {
                    last.text.push(' ');
                    last.text.push_str(&segment.text);
                    last.end_ms = segment.end_ms;
                    // A paragraph is as sure as its least sure line.
                    last.confidence = match (last.confidence, segment.confidence) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                    last.overlap |= segment.overlap;
                    last.unsure |= segment.unsure;
                    continue;
                }
            }
            paragraphs.push(segment.clone());
        }
        paragraphs
    }

    /// Plain text: one paragraph per line, with its time and speaker.
    pub fn to_text(&self) -> String {
        self.to_text_with_gaps(&[])
    }

    /// [`Transcript::to_text`], with a line `[time] (12초 끊김)` where the
    /// microphone was away while recording, so a reader knows the talk
    /// around it is not continuous.
    pub fn to_text_with_gaps(&self, gaps: &[store::Gap]) -> String {
        let mut out = String::new();
        let mut gaps: Vec<&store::Gap> = gaps.iter().collect();
        gaps.sort_by_key(|gap| gap.at_ms);
        let mut gaps = gaps.into_iter().peekable();
        let gap_line = |out: &mut String, gap: &store::Gap| {
            out.push_str(&format!("[{}] {}\n", clock(gap.at_ms), gap.note()));
        };
        for paragraph in self.paragraphs() {
            while let Some(gap) = gaps.next_if(|gap| gap.at_ms <= paragraph.start_ms) {
                gap_line(&mut out, gap);
            }
            out.push_str(&format!("[{}] ", clock(paragraph.start_ms)));
            if self.has_speakers() {
                out.push_str(&format!("{}: ", self.speaker_name(paragraph.speaker)));
            }
            out.push_str(&paragraph.text);
            out.push('\n');
        }
        for gap in gaps {
            gap_line(&mut out, gap);
        }
        out
    }
}
const PARAGRAPH_GAP_MS: u64 = 2_000;
/// A paragraph is cut once it is this long, so the timestamps stay useful.
const PARAGRAPH_MAX_CHARS: usize = 400;
pub fn clock(ms: u64) -> String {
    let total_secs = ms / 1000;
    format!(
        "{:02}:{:02}:{:02}",
        total_secs / 3600,
        total_secs / 60 % 60,
        total_secs % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::store::Gap;
    fn seg(s: u64, e: u64, sp: u32, t: &str) -> Segment {
        Segment { start_ms: s, end_ms: e, speaker: sp, text: t.into(), ..Default::default() }
    }

    /// One speaker talks through a lid close. The WAV holds no silence for
    /// the gap, so the line after the gap starts right where the one before
    /// ended (recorder.rs: Gap.at_ms = frames written when sound came back).
    #[test]
    fn the_gap_line_sits_between_the_words_on_either_side_of_it() {
        let transcript = Transcript {
            segments: vec![
                seg(0, 5_000, 1, "계약은 그대로 하고"),
                seg(5_200, 9_000, 1, "다음 주에 취소합니다."),
            ],
            speakers: vec![Speaker { id: 1, name: "화자 1".into() }],
        };
        let gaps = [Gap { at_ms: 5_100, gap_ms: 40_000 }];
        assert_eq!(
            transcript.to_text_with_gaps(&gaps),
            "[00:00:00] 계약은 그대로 하고\n[00:00:05] (40초 끊김)\n[00:00:05] 다음 주에 취소합니다.\n"
        );
    }
}
