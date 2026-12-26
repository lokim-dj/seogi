//! Why something the user asked for could not be done, as a code the screen
//! turns into its own words.
//!
//! An error that reaches the screen is text. One the user is meant to read
//! carries `[seogi:<code>]`, and the screen shows its sentence for that code
//! (`src/seogi/lib/trouble.ts`); the English after it is for the log only.
//! The screen never shows an error's English.

use std::fmt;

/// A refusal the user is told about in their own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A question was not asked: the chosen way to write minutes cannot be
    /// used now and no model runs on this computer.
    NoWay,
    /// The chosen way was asked and did not answer (nor did the model on
    /// this computer, when there is one).
    NoAnswer,
    /// The chosen way cannot be used now, and the model on this computer
    /// that was asked instead did not answer.
    HereNoAnswer,
    /// The chosen way is Codex, and the one here is of a version that cannot
    /// be asked safely, nearly always one too old (`codex::ask`).
    CodexOld,
    /// The meeting is being transcribed or written right now.
    Busy,
    /// The meeting changed in the meantime, so the change was not made.
    Changed,
    /// The meeting has no transcript yet.
    NotTranscribed,
    /// A recording is already under way.
    Recording,
    /// A transcript file brought in is not text this app can read: not
    /// UTF-8, UTF-16 or CP949/EUC-KR, or not text at all.
    TextUnreadable,
    /// A transcript file brought in has no words in it.
    TextEmpty,
    /// The meeting came from another app's text: it has no recording to
    /// play or to transcribe again.
    NoRecording,
    /// Transcribing again would take away the transcript and minutes there
    /// are, and nothing on this computer could make them again now: no
    /// speech model, or no way to write minutes.
    CannotRedo,
    /// Transcribing again would take them away too, and the recording cannot
    /// be read now: not downloaded, locked, or its disk gone.
    RecordingUnreadable,
}

impl Refusal {
    /// The code the screen looks for.
    pub fn code(self) -> &'static str {
        match self {
            Refusal::NoWay => "no_way",
            Refusal::NoAnswer => "no_answer",
            Refusal::HereNoAnswer => "here_no_answer",
            Refusal::CodexOld => "codex_old",
            Refusal::Busy => "busy",
            Refusal::Changed => "changed",
            Refusal::NotTranscribed => "not_transcribed",
            Refusal::Recording => "recording",
            Refusal::TextUnreadable => "text_unreadable",
            Refusal::TextEmpty => "text_empty",
            Refusal::NoRecording => "no_recording",
            Refusal::CannotRedo => "cannot_redo",
            Refusal::RecordingUnreadable => "recording_unreadable",
        }
    }

    fn log_words(self) -> &'static str {
        match self {
            Refusal::NoWay => "the chosen way cannot be used and no model runs here",
            Refusal::NoAnswer => "the chosen way did not answer",
            Refusal::HereNoAnswer => {
                "the chosen way cannot be used and the model here did not answer"
            }
            Refusal::CodexOld => "the Codex here cannot be asked safely",
            Refusal::Busy => "it is being worked on right now",
            Refusal::Changed => "it has changed since",
            Refusal::NotTranscribed => "it has not been transcribed yet",
            Refusal::Recording => "a recording is already in progress",
            Refusal::TextUnreadable => "the file is not text in UTF-8 or CP949",
            Refusal::TextEmpty => "the file has no words in it",
            Refusal::NoRecording => "the meeting came from text and has no recording",
            Refusal::CannotRedo => "nothing here could make it again now, so it was kept",
            Refusal::RecordingUnreadable => "its recording cannot be read now, so it was kept",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[seogi:{}] {}", self.code(), self.log_words())
    }
}

impl std::error::Error for Refusal {}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn carries_its_code_for_the_screen() {
        assert_eq!(
            Refusal::Busy.to_string(),
            "[seogi:busy] it is being worked on right now"
        );
        assert!(Refusal::NoWay.to_string().starts_with("[seogi:no_way] "));
    }

    #[test]
    fn the_code_survives_added_context() {
        let error = Err::<(), _>(Refusal::Changed)
            .context("naming")
            .unwrap_err();
        assert!(format!("{error:#}").contains("[seogi:changed]"));
    }
}
