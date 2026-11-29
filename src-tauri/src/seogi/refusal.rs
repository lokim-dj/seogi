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
    /// The meeting is being transcribed or written right now.
    Busy,
    /// The meeting changed in the meantime, so the change was not made.
    Changed,
    /// The meeting has no transcript yet.
    NotTranscribed,
    /// A recording is already under way.
    Recording,
}

impl Refusal {
    /// The code the screen looks for.
    pub fn code(self) -> &'static str {
        match self {
            Refusal::NoWay => "no_way",
            Refusal::NoAnswer => "no_answer",
            Refusal::HereNoAnswer => "here_no_answer",
            Refusal::Busy => "busy",
            Refusal::Changed => "changed",
            Refusal::NotTranscribed => "not_transcribed",
            Refusal::Recording => "recording",
        }
    }

    fn log_words(self) -> &'static str {
        match self {
            Refusal::NoWay => "the chosen way cannot be used and no model runs here",
            Refusal::NoAnswer => "the chosen way did not answer",
            Refusal::HereNoAnswer => {
                "the chosen way cannot be used and the model here did not answer"
            }
            Refusal::Busy => "it is being worked on right now",
            Refusal::Changed => "it has changed since",
            Refusal::NotTranscribed => "it has not been transcribed yet",
            Refusal::Recording => "a recording is already in progress",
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
