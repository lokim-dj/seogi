//! Minutes from a transcript.
//!
//! Nobody listens to a two-hour recording again to check its minutes, so the
//! minutes have to be trusted as they come out. The language model is not
//! trusted to that degree, and everything here is arranged around that:
//!
//! 1. **Overview.** The model names the kind of recording, a title, and the
//!    speakers whose names are said aloud.
//! 2. **Extract.** The transcript is read a window at a time, and the model
//!    answers for every line of it in turn, so that no part is skipped.
//!    Every item it takes out must come with the words it rests on, quoted.
//! 3. **Check by machine.** The quote is looked up in the transcript. An item
//!    whose quote is not there is dropped; the time of an item is the time of
//!    the line its quote was found in, never the model's word. Numbers in an
//!    item must be in the lines it cites, and lines the speech model was
//!    unsure of mark the item for a look.
//! 4. **Compose.** Items that say the same thing are merged by comparing
//!    their text, not by asking the model, which merges too freely. The
//!    model writes only the one-line summary, from the checked items.
//! 5. **Verify.** The model is shown each task and decision beside the lines
//!    it cites and asked whether those lines say it.
//!
//! 5b. **Reconcile.** Entries that may say different things about the same
//!    matter (a size said twice, a choice changed, something settled and
//!    then called open) are put to the model together with what was said
//!    around them: the later word stands, a question asked about something
//!    settled does not unsettle it, and what cannot be told goes to "확인
//!    필요" as said both ways. What comes after the meeting ended (chat
//!    once the customer left) and a fact that rests on someone else's story
//!    (another site, the speaker's own home) are marked for a look by
//!    machine before that, in [`super::facts`].
//!
//! 5c. **Design choices.** Where options were compared for one area (시안
//!    1번·2번, A안·B안), the template's `choices` section has one row per
//!    area, written one way by machine; a liking is never written as
//!    decided (`minutes/choices.rs`, #239). The rows come from the same
//!    requests as everything else.
//!
//! 6. **Tasks.** The tasks are read together once more: what is no promise
//!    (something done already, or said in passing) goes, the same promise
//!    told twice becomes one with every time it was said, and each gets who
//!    does it from the people in the meeting or the side that promised.
//!
//! That is the way of a model on this computer, which reads little at a
//! time. A model elsewhere (a signed-in tool, a key) reads the meeting in a
//! few large parts, answering with line numbers that the machine turns into
//! quotes and times, shows the minutes as a draft as the parts come, runs
//! the same machine checks, and does steps 5 to 7 in one finishing request
//! ([`read`], [`finish`]; #227): a meeting of three hours in four requests.
//!
//! What cannot be verified goes to "확인 필요" with its time, so a person
//! checks a few short stretches of audio instead of the whole recording:
//! at most [`MOST_CHECKS`] of them, money, dates and promises first. The
//! rest are shown faintly, or left out when the checker found no support.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

use anyhow::{anyhow, bail, Result};
use log::{info, warn};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use specta::Type;

use super::llm::{self, Provider, Secrets};
use super::refusal::Refusal;
use super::templates::{SectionKind, Template, DEFAULT_TEMPLATE, OPEN_SECTION, SOLO_TEMPLATE};
use super::transcript::{clock, Segment, Transcript};
// The parts below reach these as `super::amounts` and so on, as they did
// when they were in this file.
use super::{amounts, claims, facts, feedback, numbers};

mod checks;
mod choices;
mod extract;
mod finish;
mod pace;
mod quotes;
mod read;
mod story;
mod task_amounts;
mod tasks;
#[cfg(test)]
mod test_help;
mod verify;

use checks::*;
use choices::*;
use extract::*;
pub use pace::Pace;
use pace::*;
pub use quotes::locate;
use quotes::*;
use story::*;
use task_amounts::another_amount;
use tasks::*;
use verify::*;

/// How much the model is given at a time, window by window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Sizes {
    /// Characters of transcript in one window.
    pub(super) window: usize,
    /// Tasks and decisions the checker is asked about in one request, at
    /// most, and how much text. A long meeting has hundreds; asked about
    /// all of them at once, the question outgrows what a model reads and
    /// the answer what it may write, and then nothing is checked at all.
    pub(super) verify_entries: usize,
    pub(super) verify_chars: usize,
}

/// For a model on this computer, the only one that writes window by
/// window (#227): small enough to read with care, large enough to hold a
/// topic. Its context holds about 32,000 tokens.
pub(super) const SMALL: Sizes = Sizes {
    window: 3_500,
    verify_entries: 20,
    verify_chars: 5_000,
};
/// Lines repeated at the start of the next window, so an exchange cut by the
/// boundary is still read whole once.
const WINDOW_OVERLAP_LINES: usize = 2;
/// A quote is looked for near the time the model gave before anywhere else.
const NEAR_MS: u64 = 120_000;
/// How much of a quote must be found in a line for a loose match.
const LOOSE_MATCH: f32 = 0.6;
/// At or above this a loose match is as good as an exact one.
const CLOSE_MATCH: f32 = 0.85;
/// The most entries put to the person to listen to. More is a list nobody
/// goes through.
pub const MOST_CHECKS: usize = 10;
/// The most tasks a meeting's minutes keep, and how many are kept before
/// light ones (a tip, a suggestion) are left to the story.
pub const MOST_TASKS: usize = 10;
const ENOUGH_TASKS: usize = 8;
/// How alike a task of the draft and one of the minutes that rest on the
/// same line must be worded to be taken for the same task.
const DRAFT_ALIKE: f32 = 0.35;
/// Tries for a request whose answer could not be read.
const ATTEMPTS: usize = 2;
/// The places an entry was said that the checker is shown. One told many
/// times over is checked against the first few.
const VERIFY_SOURCES: usize = 4;
/// The most of the items that the one-line summary is written from.
const SUMMARY_CHARS: usize = 4_000;
/// How long to wait before making a failed request again, and so how many
/// times. A long meeting takes dozens of requests; one that fails in passing
/// should not throw the answers to the others away.
const PATIENCE: [std::time::Duration; 2] = [
    std::time::Duration::from_secs(5),
    std::time::Duration::from_secs(20),
];
/// Failures that waiting does not help: too much asked at once, a model too
/// slow to answer in time, an answer already asked for twice, a provider
/// that is not set up.
const NOT_WORTH_WAITING: [&str; 8] = [
    llm::CUT_OFF,
    pace::OUT_OF_BUDGET,
    llm::CUT_SLOW,
    "did not answer within",
    "timed out",
    "JSON",
    "is not installed",
    "no API key",
];

/// Where in the recording an entry comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Source {
    /// Milliseconds into the original recording.
    pub ms: u64,
    /// The words it rests on, as transcribed.
    pub quote: String,
}

/// Why an entry should be listened to before it is relied on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CheckReason {
    /// The speech model was unsure of the words it rests on.
    UnsureSpeech,
    /// Two people were talking at once there.
    OverlappingSpeech,
    /// A number in it is not in the lines it cites.
    NumberNotInSource,
    /// Its quote was found only roughly.
    LooseQuote,
    /// The lines it cites do not clearly say it.
    WeakSupport,
    /// The lines do not say who does it.
    OwnerUnclear,
    /// The lines do not give the date it carries.
    DueUnclear,
    /// It may only have been talked about, not settled.
    NotSettled,
    /// What was said differs a little from how it is written.
    SaidDifferently,
    /// Different amounts or numbers were said for it.
    NumbersDiffer,
    /// The checker could not be asked about it.
    Unchecked,
    /// Something else said about the same matter disagrees with it, and
    /// which stands could not be told.
    Conflicting,
    /// The words it rests on may be about another site or person (a past
    /// case, the speaker's own home), not this meeting's.
    OtherSubject,
    /// An amount in it, or in the words it rests on, is written in a way no
    /// one says it: a big unit twice ("1억 5천억"), five digits before 만.
    UnitOdd,
    /// A change it states does not add up with the amounts said for it.
    SumsDisagree,
    /// It was said after the meeting seems to have ended (after the
    /// farewells, once someone had left): it may be chat, or another call.
    AfterTheEnd,
}

impl CheckReason {
    /// The reason as the minutes show it.
    pub fn korean(self) -> &'static str {
        match self {
            CheckReason::UnsureSpeech => "받아쓰기가 불확실한 구간",
            CheckReason::OverlappingSpeech => "말이 겹친 구간",
            CheckReason::NumberNotInSource => "숫자가 근거 문장에 없음",
            CheckReason::LooseQuote => "근거 문장이 정확히 일치하지 않음",
            CheckReason::WeakSupport => "근거 문장만으로는 분명하지 않음",
            CheckReason::OwnerUnclear => "누가 할지 말이 없음",
            CheckReason::DueUnclear => "기한이 말에 없음",
            CheckReason::NotSettled => "정했는지 분명하지 않음",
            CheckReason::SaidDifferently => "말한 내용과 조금 다름",
            CheckReason::NumbersDiffer => "금액이나 숫자가 다르게 나옴",
            CheckReason::Unchecked => "기계가 맞춰 보지 못함",
            CheckReason::Conflicting => "앞뒤에 다른 말이 있음",
            CheckReason::OtherSubject => "이 회의 이야기인지 분명하지 않음",
            CheckReason::UnitOdd => "금액 단위가 이상함",
            CheckReason::SumsDisagree => "금액 계산이 맞지 않음",
            CheckReason::AfterTheEnd => "회의가 끝난 뒤의 말일 수 있음",
        }
    }
}

/// One line of the minutes: a task, a decision, a fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Entry {
    pub text: String,
    /// Who does it, when the recording says; empty otherwise.
    pub owner: String,
    /// By when, in the words of the recording; empty when not said.
    pub due: String,
    pub sources: Vec<Source>,
    /// Empty when the checks found nothing to doubt.
    pub reasons: Vec<CheckReason>,
    /// A task the user has ticked off. Theirs to set; the minutes never do.
    #[serde(default)]
    pub done: bool,
    /// The checks had a small doubt about it, not worth a listen beside the
    /// few that are: it is shown faintly instead of being put to the person
    /// first. It keeps its `reasons`, so it still needs a check.
    #[serde(default)]
    pub faint: bool,
    /// The minutes' own words, when the user changed `text` on the screen;
    /// `None` while it stands as written. Absent in meetings saved before
    /// tasks could be changed.
    #[serde(default)]
    pub original: Option<String>,
    /// A task the user added: no line of the recording is behind it.
    #[serde(default)]
    pub added: bool,
    /// Names this entry for as long as it lives, whatever the user changes
    /// in it, so the phone and this computer can speak of the same task.
    /// Given when the minutes are written (and to a task the user adds);
    /// empty in meetings saved before entries had ids, which get theirs
    /// when they are first put in Drive.
    #[serde(default)]
    pub id: String,
    /// Set once the user answered its `reasons`: said it is right, or gave
    /// it their words. Holds the words it had when it was put to them, to go
    /// back to. The reasons stay beside it as the record of what was
    /// doubted. Not written while nobody answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled: Option<String>,
}

/// A text as it is worded, for telling whether an answer given to one line
/// holds for another: only the width of its spaces and a last full stop are
/// set aside. Any other mark may be part of an amount ("1.5%", "2~3일").
fn wording(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let words = words.join(" ");
    words.strip_suffix('.').unwrap_or(&words).to_string()
}

/// A task's words for a tick: its letters and digits ([`bare`]), and beside
/// them its [`figures`], so "1.5%" is not "15%".
fn told(text: &str) -> (String, Vec<String>) {
    let text = plainly_figured(text);
    (bare(&text), figures(&text))
}

/// `text` with its figures written one way: number words as digits ("두 장"
/// is "2장"), a unit joined to the figure before it ("10 %" is "10%"), and a
/// hyphen that only ties a word to a figure left out ("도면-3장" is "도면
/// 3장"; the one of "-5도" is part of the figure). For ticks only: an answer
/// holds for the same [`wording`].
fn plainly_figured(text: &str) -> String {
    static APART: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\d)\s+([%‰°℃㎡])").expect("a valid pattern"));
    static TIED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\p{Alphabetic})[-–—](\d)").expect("a valid pattern"));
    let text = numbers::spoken_to_digits(text);
    let text = APART.replace_all(&text, "$1$2");
    TIED.replace_all(&text, "$1 $2").into_owned()
}

/// The amounts in a text with the marks that are part of them ("1.5%",
/// "2~3", "-5"), in order. Brackets, quotes and commas between thousands are
/// not, nor is any mark away from a digit.
fn figures(text: &str) -> Vec<String> {
    figures_at(text)
        .into_iter()
        .map(|(figure, _)| figure)
        .collect()
}

/// The [`figures`] of a text, each with where it ends in it.
fn figures_at(text: &str) -> Vec<(String, usize)> {
    const UNITS: [char; 5] = ['%', '‰', '°', '℃', '㎡'];
    const AROUND: &str = "()[]{}<>〈〉《》「」『』【】\"'“”‘’/·:;";
    let apart = |c: char| c.is_alphabetic() || c.is_whitespace();
    let mut start = 0;
    text.split_inclusive(apart)
        .map(|piece| {
            let figure = piece.trim_end_matches(apart);
            let end = start + figure.len();
            start += piece.len();
            (figure, end)
        })
        .filter(|(piece, _)| piece.contains(|c: char| c.is_numeric() || UNITS.contains(&c)))
        .map(|(piece, end)| {
            let piece = piece
                .trim_start_matches(|c| AROUND.contains(c))
                .trim_end_matches(|c| AROUND.contains(c) || ".,!?…".contains(c));
            let chars: Vec<char> = piece.chars().collect();
            let digit = |at: usize| chars.get(at).is_some_and(char::is_ascii_digit);
            let between_thousands = |at: usize| {
                at > 0 && digit(at - 1) && (1..=3).all(|n| digit(at + n)) && !digit(at + 4)
            };
            let figure = chars
                .iter()
                .enumerate()
                .filter(|&(at, &c)| c != ',' || !between_thousands(at))
                .map(|(_, c)| c)
                .collect();
            (figure, end)
        })
        .collect()
}

/// A new entry id: 12 hex characters from the system's randomness (the
/// time, should there be none), unique enough within one meeting.
pub fn new_entry_id() -> String {
    let mut bytes = [0u8; 6];
    if getrandom::fill(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        bytes.copy_from_slice(&nanos.to_le_bytes()[..6]);
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Entry {
    /// The checks doubt it, and the user has not answered yet.
    pub fn needs_check(&self) -> bool {
        !self.reasons.is_empty() && self.settled.is_none()
    }

    /// Takes the user's word on the entry: right as it stands, or right in
    /// the words they give it (`text`). A doubt is settled by it; the words
    /// it had are kept to go back to.
    pub fn settle(&mut self, text: Option<&str>) {
        let before = self.text.clone();
        if let Some(text) = text {
            self.rewrite(text);
        }
        if self.needs_check() {
            self.settled = Some(before);
        }
    }

    /// Takes the answer back: the entry is doubted again, in the words it
    /// had when it was put to the user.
    fn reopen(&mut self) {
        if let Some(before) = self.settled.take() {
            self.rewrite(&before);
        }
    }

    /// Whether this is what the screen showed as `shown`: the words, who and
    /// by when, why it is doubted and where it was said.
    fn reads_as(&self, shown: &Entry) -> bool {
        self.text == shown.text
            && self.owner == shown.owner
            && self.due == shown.due
            && self.reasons == shown.reasons
            && self.sources == shown.sources
    }

    /// How much of the recording this rests on is also behind `other`: 1
    /// for the same moments, 0 for none in common.
    fn moments_shared(&self, other: &Entry) -> f32 {
        let moments = |entry: &Entry| -> HashSet<u64> {
            entry.sources.iter().map(|source| source.ms).collect()
        };
        let (mine, theirs) = (moments(self), moments(other));
        let all = mine.union(&theirs).count();
        if all == 0 {
            return 0.0;
        }
        mine.intersection(&theirs).count() as f32 / all as f32
    }

    /// Whether the answer the user gave to `old` holds for this entry too,
    /// its words aside: nothing is doubted here that they were not shown,
    /// for the same person and time, on a moment both rest on.
    fn answered_with(&self, old: &Entry) -> bool {
        old.settled.is_some()
            && self
                .reasons
                .iter()
                .all(|reason| old.reasons.contains(reason))
            && wording(&self.owner) == wording(&old.owner)
            && wording(&self.due) == wording(&old.due)
            && self.moments_shared(old) > 0.0
    }

    /// A task the user writes in themselves.
    pub fn added(text: &str) -> Self {
        Self {
            text: text.trim().to_string(),
            owner: String::new(),
            due: String::new(),
            sources: Vec::new(),
            reasons: Vec::new(),
            done: false,
            faint: false,
            original: None,
            added: true,
            id: new_entry_id(),
            settled: None,
        }
    }

    /// Gives the entry the user's words, keeping the minutes' own beside
    /// them; words put back as written are no longer a change.
    pub fn rewrite(&mut self, text: &str) {
        let text = text.trim().to_string();
        if text == self.text {
            return;
        }
        let written = self.original.take().unwrap_or_else(|| self.text.clone());
        self.original = (written != text && !self.added).then_some(written);
        // Changed again after it was settled: taking the answer back only
        // doubts it again, and does not take these later words away.
        if self.settled.is_some() {
            self.settled = Some(text.clone());
        }
        self.text = text;
    }
}

/// An entry the user took out of the minutes, kept so it can be put back
/// where it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Removed {
    /// Its place among the section's entries when it was taken out.
    pub index: u32,
    pub entry: Entry,
}

/// A part of the meeting told as a story: a short heading and a paragraph,
/// with the times in the recording its sentences rest on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct StoryPart {
    pub title: String,
    pub text: String,
    pub sources: Vec<Source>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MinutesSection {
    pub key: String,
    pub title: String,
    pub kind: SectionKind,
    pub entries: Vec<Entry>,
    /// Entries the user took out, newest last. Kept apart from `entries`
    /// so that everything that reads the minutes (and an older version of
    /// the app) leaves them out. Absent in meetings saved before tasks
    /// could be taken out.
    #[serde(default)]
    pub removed: Vec<Removed>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Minutes {
    pub template_id: String,
    pub template_name: String,
    /// A title from what was said, for a recording with no calendar event.
    pub title: String,
    /// One line: what this recording was about and what came of it.
    pub summary: String,
    /// How the meeting went, in a few parts: what was talked about, where
    /// views differed, how it was settled. Every sentence rests on checked
    /// items; one that does not is left out.
    #[serde(default)]
    pub story: Vec<StoryPart>,
    /// Feedback on the conversation, when the template asks for it.
    #[serde(default)]
    pub feedback: Option<super::feedback::Feedback>,
    /// The template's sections that have entries, in its order.
    pub sections: Vec<MinutesSection>,
    /// Entries the checks found nothing to doubt in, or whose doubt the user
    /// settled.
    pub verified: u32,
    /// Entries marked for a look.
    pub to_check: u32,
    /// Items left out because the recording does not back them.
    pub dropped: u32,
    /// Entries that may say different things could not be asked about
    /// again (the request failed): they stand as written, unsettled.
    #[serde(default)]
    pub not_rechecked: bool,
    /// The model that wrote it: `ollama gemma3:12b`.
    pub written_by: String,
    /// A draft, shown while the meeting is still being read: its entries
    /// rest on lines of the transcript and passed the machine's checks, but
    /// were not put to the checker (#227). Not written while unset.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    /// The parts of the meeting as a server model read them, one request
    /// each (#227): which were read, which are still to come (on a draft),
    /// which could not be read. Empty for minutes written window by window.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<ReadPart>,
}

/// A part of the meeting, read in one request (#227).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ReadPart {
    /// Where it starts and ends in the recording.
    pub from_ms: u64,
    pub to_ms: u64,
    pub state: PartState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum PartState {
    /// Not read yet: the draft grows as the parts come.
    Waiting,
    Read,
    /// Read, but the model gave as many items as it may: some may be
    /// missing.
    Full,
    /// The request failed twice: nothing of this part is in the minutes.
    Unread,
}

impl Minutes {
    /// Gives every entry that has none an id, those taken out included.
    /// Returns whether any was given.
    pub fn give_ids(&mut self) -> bool {
        let mut taken: std::collections::HashSet<String> = self
            .sections
            .iter()
            .flat_map(|s| s.entries.iter().chain(s.removed.iter().map(|r| &r.entry)))
            .map(|e| e.id.clone())
            .filter(|id| !id.is_empty())
            .collect();
        let mut given = false;
        for section in &mut self.sections {
            let entries = section
                .entries
                .iter_mut()
                .chain(section.removed.iter_mut().map(|r| &mut r.entry));
            for entry in entries.filter(|e| e.id.is_empty()) {
                let mut id = new_entry_id();
                while taken.contains(&id) {
                    id = new_entry_id();
                }
                taken.insert(id.clone());
                entry.id = id;
                given = true;
            }
        }
        given
    }

    /// Ticks off the tasks that the user ticked off in `old`, minutes of the
    /// same meeting written before. Only the same task is ticked: one with
    /// the same words (the minutes' own, or the user's) and the same owner,
    /// spaces, marks and letter case aside but for a figure's own marks,
    /// each old tick used once. A task
    /// told in other words stays unticked: a task that looks done but is
    /// not is worse than a tick to give again. A source time alone is not
    /// enough either, since one line can hold more than one task.
    pub fn carry_done(&mut self, old: &Minutes) {
        let mut ticked: Vec<(Vec<_>, String)> = old
            .sections
            .iter()
            .filter(|section| section.kind == SectionKind::Actions)
            .flat_map(|section| &section.entries)
            .filter(|entry| entry.done && !entry.added)
            .map(|entry| {
                let mut words = vec![told(&entry.text)];
                if let Some(original) = &entry.original {
                    words.push(told(original));
                }
                (words, bare(&entry.owner))
            })
            .collect();
        let tasks = self
            .sections
            .iter_mut()
            .filter(|section| section.kind == SectionKind::Actions)
            .flat_map(|section| section.entries.iter_mut());
        for entry in tasks {
            let (text, owner) = (told(&entry.text), bare(&entry.owner));
            if text.0.is_empty() {
                continue;
            }
            if let Some(at) = ticked
                .iter()
                .position(|(words, by)| *by == owner && words.contains(&text))
            {
                ticked.remove(at);
                entry.done = true;
            }
        }
    }

    /// Settles the doubts that the user settled in `old`, minutes of the same
    /// meeting written before, where the answer surely holds: the line of
    /// the same section in the same words, for the same person and time, on
    /// a moment of the recording both rest on, doubted for nothing the user
    /// was not shown. Lines told alike are told apart by those moments, and
    /// each answer is used once. Any other line is put to the user again:
    /// nobody has said it is right.
    pub fn carry_settled(&mut self, old: &Minutes) {
        for section in &mut self.sections {
            let Some(before) = old.sections.iter().find(|s| s.key == section.key) else {
                continue;
            };
            // Every line that may be one of the old ones, the unanswered
            // too: a line that is one of those is not another's to settle.
            let mut pairs: Vec<(f32, bool, usize, usize)> = Vec::new();
            for (at, new) in section.entries.iter().enumerate() {
                for (index, old) in before.entries.iter().enumerate() {
                    let shared = new.moments_shared(old);
                    if new.needs_check() && shared > 0.0 && wording(&new.text) == wording(&old.text)
                    {
                        pairs.push((shared, old.settled.is_some(), at, index));
                    }
                }
            }
            pairs.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            let (mut paired, mut used) = (HashSet::new(), HashSet::new());
            for (_, _, at, index) in pairs {
                if paired.contains(&at) || used.contains(&index) {
                    continue;
                }
                paired.insert(at);
                used.insert(index);
                let new = &mut section.entries[at];
                if new.answered_with(&before.entries[index]) {
                    new.settle(None);
                }
            }
        }
        self.recount();
    }

    /// Takes the user's word on the doubted entry at `index` of a section:
    /// right as it stands, or in the words `text` gives it
    /// ([`Entry::settle`]). `shown` is the entry as the screen showed it:
    /// when another is there by now, or it is doubted for something else or
    /// rests on another moment (the draft moved on), nothing is settled.
    pub fn settle_check(
        &mut self,
        section: &str,
        index: usize,
        shown: &Entry,
        text: Option<&str>,
    ) -> Result<()> {
        if text.is_some_and(|text| text.trim().is_empty()) {
            bail!("a line needs words");
        }
        let entry = self.shown_entry(section, index, shown)?;
        if entry.reasons.is_empty() {
            bail!(Refusal::Changed);
        }
        entry.settle(text);
        self.recount();
        Ok(())
    }

    /// Takes back [`settle_check`](Self::settle_check): the entry is to be
    /// checked again, in the words it had.
    pub fn reopen_check(&mut self, section: &str, index: usize, shown: &Entry) -> Result<()> {
        self.shown_entry(section, index, shown)?.reopen();
        self.recount();
        Ok(())
    }

    /// The entry at `index` of a section, if it still reads as `shown`
    /// ([`Entry::reads_as`]).
    fn shown_entry(&mut self, section: &str, index: usize, shown: &Entry) -> Result<&mut Entry> {
        self.sections
            .iter_mut()
            .find(|s| s.key == section)
            .and_then(|s| s.entries.get_mut(index))
            .filter(|entry| entry.reads_as(shown))
            .ok_or_else(|| Refusal::Changed.into())
    }

    /// Keeps in these minutes what the user did to `draft`, the draft they
    /// replace (#227). The draft was there to read and tick while these were
    /// written, so nothing done to it is lost:
    ///
    /// - a task ticked off, changed or taken out is found here by the same
    ///   words and owner, or else by a line both rest on, words alike (the
    ///   draft and the minutes word the same task differently) and no figure
    ///   changed ([`another_amount`]), and is ticked, given the user's words, or taken out here;
    /// - a doubt settled, in any section, is found the same way and settled
    ///   here only where the answer surely holds, as in
    ///   [`carry_settled`](Self::carry_settled); told otherwise, it is put
    ///   to the user again (in their own words, where they gave some);
    /// - a line put right outside the tasks is found by the same words only:
    ///   two decisions of one moment read alike, and the user's words must
    ///   not be written over the other. The line here most like one kept so
    ///   is put to the user, for the two may say different things;
    /// - one that is not found here is kept as the user left it, with the
    ///   lines it rests on and its marks (taken out stays taken out);
    /// - a task the user added is added here too.
    ///
    /// The tasks the user left alone are the ones these minutes checked.
    pub fn carry_from_draft(&mut self, draft: &Minutes) {
        // Each task of the draft the user did something to, and each line of
        // any section they settled, and whether it was taken out.
        let touched: Vec<(&MinutesSection, &Entry, bool)> = draft
            .sections
            .iter()
            .flat_map(|section| {
                let kept = section.entries.iter().map(move |e| (section, e, false));
                let gone = section
                    .removed
                    .iter()
                    .map(move |r| (section, &r.entry, true));
                kept.chain(gone)
            })
            .filter(|(section, entry, gone)| {
                entry.settled.is_some()
                    || section.kind == SectionKind::Actions
                        && (*gone || entry.added || entry.done || entry.original.is_some())
            })
            .collect();
        // The lines nobody did anything to: told in the same words here, a
        // line is that one and no other alike it.
        let untouched: Vec<&Entry> = draft
            .sections
            .iter()
            .flat_map(|section| &section.entries)
            .filter(|entry| !touched.iter().any(|(_, old, _)| std::ptr::eq(*old, *entry)))
            .collect();
        // Which line here each may be: the same words before words alike,
        // the likest first.
        let mut pairs: Vec<(f32, usize, (usize, usize))> = Vec::new();
        // The line here most like one that may not be paired with it.
        let mut near: HashMap<usize, (f32, (usize, usize))> = HashMap::new();
        for (which, (section, old, gone)) in touched.iter().enumerate() {
            if old.added {
                continue;
            }
            let worded: Vec<&str> = [Some(&old.text), old.original.as_ref()]
                .into_iter()
                .flatten()
                .map(String::as_str)
                .collect();
            let words: Vec<_> = worded.iter().map(|text| told(text)).collect();
            // Only an answer: nothing of it moves to words merely alike, and
            // the line is put to the user again as it is told here.
            let only_answered = !(*gone || old.done || old.original.is_some());
            for (at, new_section) in self.sections.iter().enumerate() {
                // A task may have moved to another list of tasks; any other
                // line is looked for under its own heading.
                let fits = if section.kind == SectionKind::Actions {
                    new_section.kind == SectionKind::Actions
                } else {
                    new_section.key == section.key
                };
                if !fits {
                    continue;
                }
                for (index, new) in new_section.entries.iter().enumerate() {
                    let shared = new.moments_shared(old);
                    let same =
                        bare(&new.owner) == bare(&old.owner) && words.contains(&told(&new.text));
                    let alike = worded
                        .iter()
                        .map(|text| checks::likeness(text, &new.text))
                        .fold(0.0, f32::max);
                    let is_alike = shared > 0.0 && alike >= DRAFT_ALIKE;
                    // The line nobody touched that this one is.
                    let own = untouched.iter().find(|other| {
                        new.moments_shared(other) > 0.0 && told(&other.text) == told(&new.text)
                    });
                    let task = section.kind == SectionKind::Actions;
                    let score = if same {
                        // Told alike more than once: the one on its moments.
                        2.0 + shared
                    } else if is_alike
                        && own.is_none()
                        && (only_answered || task)
                        && !another_amount(&worded, &new.text)
                    {
                        alike
                    } else {
                        // One the user saw beside theirs is asked about only
                        // where the draft asked already.
                        if is_alike
                            && !task
                            && own.is_none_or(|own| own.reasons.contains(&CheckReason::Conflicting))
                            && near.get(&which).is_none_or(|(best, _)| alike > *best)
                        {
                            near.insert(which, (alike, (at, index)));
                        }
                        continue;
                    };
                    pairs.push((score, which, (at, index)));
                }
            }
        }
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut taken: HashSet<(usize, usize)> = HashSet::new();
        let mut found: HashMap<usize, (usize, usize)> = HashMap::new();
        for (_, which, at) in pairs {
            if !found.contains_key(&which) && taken.insert(at) {
                found.insert(which, at);
            }
        }
        let mut take_out: Vec<(usize, usize)> = Vec::new();
        let mut keep: Vec<(&MinutesSection, Entry, bool)> = Vec::new();
        for (which, (section, old, gone)) in touched.into_iter().enumerate() {
            match found.get(&which).copied() {
                Some(at) => {
                    let new = &mut self.sections[at.0].entries[at.1];
                    new.done |= old.done;
                    // Whether the minutes tell it in words the user was shown.
                    let seen = [Some(&old.text), old.original.as_ref(), old.settled.as_ref()]
                        .into_iter()
                        .flatten()
                        .any(|text| wording(text) == wording(&new.text));
                    // One told alike that nobody answered rests on these
                    // moments no less: which of the two this is, is a guess.
                    let doubtful = section.entries.iter().any(|other| {
                        other.settled.is_none()
                            && wording(&other.text) == wording(&new.text)
                            && new.moments_shared(other) >= new.moments_shared(old)
                    });
                    let theirs = old.original.is_some().then_some(old.text.as_str());
                    let holds = seen && !doubtful && new.answered_with(old);
                    if holds && old.settled.as_ref() != Some(&old.text) {
                        // Put right in answering: taken back, it reads as
                        // the minutes have it.
                        new.settle(theirs);
                    } else {
                        // Their words came before the answer, if they gave any.
                        if let Some(theirs) = theirs {
                            new.rewrite(theirs);
                        }
                        if holds {
                            new.settle(None);
                        }
                    }
                    if gone {
                        take_out.push(at);
                    }
                }
                None => {
                    if let Some((_, at)) = near
                        .get(&which)
                        .filter(|(_, at)| !gone && !taken.contains(at))
                    {
                        let new = &mut self.sections[at.0].entries[at.1];
                        tasks::push_reason(new, CheckReason::Conflicting);
                        new.faint = false;
                    }
                    keep.push((section, old.clone(), gone));
                }
            }
        }
        // Taken out from the last, so the places before stay right.
        take_out.sort_unstable_by(|a, b| b.cmp(a));
        for (at, index) in take_out {
            let section = &mut self.sections[at];
            let entry = section.entries.remove(index);
            section.removed.push(Removed {
                index: index as u32,
                entry,
            });
        }
        for (old_section, entry, gone) in keep {
            let at = match self.sections.iter().position(|s| s.key == old_section.key) {
                Some(at) => at,
                None => {
                    // Tasks before the first section that is not a list of
                    // them, where the screen looks for tasks; other lines
                    // after the rest.
                    let at = self
                        .sections
                        .iter()
                        .position(|s| {
                            old_section.kind == SectionKind::Actions
                                && s.kind != SectionKind::Actions
                        })
                        .unwrap_or(self.sections.len());
                    self.sections.insert(
                        at,
                        MinutesSection {
                            key: old_section.key.clone(),
                            title: old_section.title.clone(),
                            kind: old_section.kind,
                            entries: Vec::new(),
                            removed: Vec::new(),
                        },
                    );
                    at
                }
            };
            // The checker never saw it: not counted as checked, unless the
            // user answered for it. Theirs stays with the reasons they saw.
            let mut entry = entry;
            if !entry.added
                && entry.settled.is_none()
                && !entry.reasons.contains(&CheckReason::Unchecked)
            {
                entry.reasons.push(CheckReason::Unchecked);
            }
            let section = &mut self.sections[at];
            if gone {
                section.removed.push(Removed {
                    index: section.entries.len() as u32,
                    entry,
                });
            } else {
                section.entries.push(entry);
            }
        }
        self.recount();
    }

    /// Counts again what was checked and what is to be checked, after the
    /// user took an entry out, put it back, added one or settled a doubt (the
    /// user is the one who checked it). An entry the user
    /// added was not checked against the recording, so it is neither.
    pub fn recount(&mut self) {
        let entries = || self.sections.iter().flat_map(|s| &s.entries);
        let to_check = entries().filter(|e| e.needs_check()).count() as u32;
        let checked = entries().filter(|e| !e.added).count() as u32;
        self.to_check = to_check;
        // Nothing in a draft was put to the checker (#227).
        self.verified = if self.draft {
            0
        } else {
            checked.saturating_sub(to_check)
        };
    }
}

/// What the minutes are made from.
pub struct Input<'a> {
    pub transcript: &'a Transcript,
    /// Where the microphone was away while recording: the model reads a
    /// line there, and no quote runs across one.
    pub gaps: &'a [super::store::Gap],
    pub templates: &'a [Template],
    /// The template to use (from a calendar rule or the user); `None` lets
    /// the content decide.
    pub template_id: Option<&'a str>,
    /// Times the person recording pressed "중요 표시".
    pub marks_ms: &'a [u64],
    /// What the person wrote beside each mark, in the order of `marks_ms`;
    /// shorter or empty when they wrote nothing.
    pub mark_notes: &'a [String],
    /// Attendees or other names known beforehand.
    pub people: &'a [String],
    /// The customer the meeting is about, when known; empty otherwise.
    pub customer: &'a str,
    /// When the recording was made, for the model to read dates against:
    /// `2026-11-24 화요일`. Empty when unknown.
    pub recorded_on: &'a str,
    /// What the user told about this meeting (place, note, its own words),
    /// as lines to read the transcript with. Empty when nothing.
    pub context: &'a str,
    /// What the company counts as a good consultation, for the feedback.
    pub feedback_rules: &'a str,
    pub provider: &'a Provider,
    pub secrets: Secrets<'a>,
    /// How long the requests take, kept for the job: a new one for each
    /// writing of the minutes.
    pub pace: Pace,
}

pub struct Output {
    pub minutes: Minutes,
    /// Names for speakers, found in what was said.
    pub speaker_names: Vec<(u32, String)>,
}

/// How far the minutes are, as the progress line tells it: a step that
/// moves ("근거 확인 12/30"), not a bar that stands still for most of the
/// job (#227).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    /// `writing_minutes` (the overview), `reading_minutes` (the windows,
    /// or the parts), `checking_minutes` (the checker's batches),
    /// `finishing_minutes` (the rest).
    pub stage: &'static str,
    /// Requests of the stage done, and of how many; 0 of 0 when it does
    /// not count.
    pub done: u32,
    pub of: u32,
    /// Of the whole job, from 0 to 1.
    pub fraction: f32,
}

impl Progress {
    fn at(stage: &'static str, done: usize, of: usize, from: f32, to: f32) -> Self {
        let part = if of == 0 {
            0.0
        } else {
            done.min(of) as f32 / of as f32
        };
        Self {
            stage,
            done: done as u32,
            of: of as u32,
            fraction: from + (to - from) * part,
        }
    }
}

/// Where each stage starts in the whole of the job, window by window.
const READING_FROM: f32 = 0.05;
const CHECKING_FROM: f32 = 0.6;
const FINISHING_FROM: f32 = 0.8;
/// The steps after the checker: reconciling, the summary, the tasks, the
/// story, the feedback and the check of what is told.
const FINISHING_STEPS: usize = 6;

/// Writes minutes. `progress` is told how far they are; `Ok(None)` if
/// `cancelled` was set along the way.
///
/// A model elsewhere (a signed-in tool, a key) reads the meeting in a few
/// large parts and finishes the minutes in one more request (#227,
/// [`read`]); `draft` is handed the minutes as they grow, part by part.
/// A model on this computer, which reads little at a time, writes them
/// window by window as below, and shows no draft.
pub fn write(
    input: &Input<'_>,
    progress: &dyn Fn(Progress),
    cancelled: &AtomicBool,
    draft: Option<&dyn Fn(Output)>,
) -> Result<Option<Output>> {
    if input.transcript.segments.is_empty() {
        return Err(anyhow!("the recording has no speech to write minutes from"));
    }
    if !input.provider.is_local() {
        return read::write(input, progress, cancelled, draft);
    }
    write_by_windows(input, progress, cancelled)
}

/// The template settled before any model reads the meeting: the one the
/// user or a calendar rule gave, or the memo for a recording the speaker
/// model heard as one voice with no one else known. `None` lets the model
/// choose from what was said.
///
/// No speakers at all is not one voice: the speaker model was missing,
/// failed or was off, and a meeting of three is then all "화자 1" too. It
/// went to the memo, which has no part for what was decided (#263).
pub(super) fn fixed_template<'a>(input: &Input<'a>) -> Option<&'a str> {
    match input.template_id {
        Some(id) => Some(id),
        None if input.transcript.speakers.len() == 1 && known_people(input) <= 1 => {
            Some(SOLO_TEMPLATE)
        }
        None => None,
    }
}

/// Whether the template a model chose may stand: a meeting with two or
/// more people known is not a memo to oneself.
pub(super) fn may_choose(input: &Input<'_>, template_id: &str) -> bool {
    template_id != SOLO_TEMPLATE || known_people(input) <= 1
}

/// How many different people were known before the meeting was read.
fn known_people(input: &Input<'_>) -> usize {
    let mut names: Vec<&str> = input
        .people
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .collect();
    names.sort_unstable();
    names.dedup();
    names.len()
}

/// The lines of `transcript` the minutes rest on: those the speech model
/// made up (a broken character, a line it is known to invent, foreign
/// scraps in a Korean meeting) are not something anyone said. The
/// transcript itself keeps them.
pub(super) fn heard(transcript: &Transcript) -> Transcript {
    let korean = super::facts::korean_meeting(transcript);
    let mut named = transcript.clone();
    let heard = named.segments.len();
    named
        .segments
        .retain(|segment| !super::facts::is_gibberish(&segment.text, korean));
    if named.segments.is_empty() {
        named.segments = transcript.segments.clone();
    } else if named.segments.len() < heard {
        info!(
            "Left {} noise lines out of the minutes",
            heard - named.segments.len()
        );
    }
    named
}

/// The minutes of a model on this computer, window by window.
fn write_by_windows(
    input: &Input<'_>,
    progress: &dyn Fn(Progress),
    cancelled: &AtomicBool,
) -> Result<Option<Output>> {
    let transcript = input.transcript;
    let stop = || cancelled.load(Ordering::Acquire);
    let sizes = SMALL;
    progress(Progress::at("writing_minutes", 0, 0, 0.0, 0.0));
    // 1. Overview.
    let overview = overview(input)?;
    if stop() {
        return Ok(None);
    }
    let template = input
        .templates
        .iter()
        .find(|t| t.id == overview.template_id)
        .or_else(|| input.templates.iter().find(|t| t.id == DEFAULT_TEMPLATE))
        .or_else(|| input.templates.first())
        .ok_or_else(|| anyhow!("there are no minutes templates"))?;
    let mut named = heard(transcript);
    for (id, name) in &overview.speaker_names {
        if let Some(speaker) = named.speakers.iter_mut().find(|s| s.id == *id) {
            speaker.name = name.clone();
        }
    }
    let gaps_ms: Vec<u64> = input.gaps.iter().map(|gap| gap.at_ms).collect();
    let index = Index::new(&named).cut_at(&gaps_ms);
    // What is said after the meeting seems to have ended is marked.
    let end_ms = super::facts::meeting_end(&named);

    let windows = windows(
        &named,
        input.marks_ms,
        input.mark_notes,
        end_ms,
        input.gaps,
        sizes.window,
    );
    let total = windows.len();

    // 2. Extract, 3. check by machine.
    progress(Progress::at(
        "reading_minutes",
        0,
        total,
        READING_FROM,
        CHECKING_FROM,
    ));
    let (answers, finished) = in_turns(
        &windows,
        &|| input.pace.at_once(input.provider),
        // Once stopped, what is still handed out is not asked about.
        &|at, window: &Vec<Line>| {
            if stop() {
                return Ok(Vec::new());
            }
            extract(input, template, window, at + 1, total)
        },
        &|done, answer: &Result<Vec<RawItem>>| {
            progress(Progress::at(
                "reading_minutes",
                done,
                total,
                READING_FROM,
                CHECKING_FROM,
            ));
            !stop() && answer.is_ok()
        },
    );
    let mut items: Vec<Item> = Vec::new();
    let mut dropped = 0u32;
    for answer in answers {
        for raw in answer? {
            match check_item(raw, template, &index, &named) {
                Some(mut item) => {
                    // Said after the farewells: it may be chat once the
                    // customer left, or it may be one more word of the
                    // meeting. Not stated as fact, not thrown away either.
                    if after_the_end(&item, &index, end_ms) {
                        push_reason(&mut item.entry, CheckReason::AfterTheEnd);
                    }
                    mark_elsewhere(&mut item, template, &index, &named, input.customer);
                    items.push(item);
                }
                None => dropped += 1,
            }
        }
    }
    if !finished {
        return Ok(None);
    }
    info!(
        "Extracted {} items from {} windows ({} without support)",
        items.len(),
        windows.len(),
        dropped
    );

    // 4. Compose.
    if stop() {
        return Ok(None);
    }
    let mut composed = compose(items);
    mark_sums(&mut composed.entries);
    check_choices(&mut composed.entries);

    // 5. Verify.
    if stop() {
        return Ok(None);
    }
    let mut entries = composed.entries;
    let Some(unbacked) = verify(
        input,
        template,
        &mut entries,
        &index,
        &named,
        &|done, of| {
            progress(Progress::at(
                "checking_minutes",
                done,
                of,
                CHECKING_FROM,
                FINISHING_FROM,
            ))
        },
        cancelled,
    ) else {
        return Ok(None);
    };
    dropped += unbacked;

    // 5b. Reconcile what disagrees: the later word stands.
    if stop() {
        return Ok(None);
    }
    let finishing = |done: usize| {
        progress(Progress::at(
            "finishing_minutes",
            done,
            FINISHING_STEPS,
            FINISHING_FROM,
            1.0,
        ))
    };
    finishing(0);
    let (gone, not_rechecked) = reconcile(input, template, &mut entries, &index, &named);
    dropped += gone;

    // 5c. Numbers said in the meeting that disagree with each other: both
    // places are put to the person; no number is changed.
    let disagreeing = mark_disagreements(template, &mut entries, &named, end_ms);
    if disagreeing > 0 {
        info!("Numbers that disagree with each other: {disagreeing}");
    }

    // 6. Tasks: one per promise, with who does it.
    if stop() {
        return Ok(None);
    }
    // The story is told from everything checked, light tasks included:
    // what is too small for the task list still belongs to how it went.
    // What may not have been said so, or may be someone else's, is not
    // told as fact: it waits in "확인 필요".
    let told: Vec<(String, Entry)> = entries
        .iter()
        .filter(|(_, entry)| !entry.reasons.iter().any(|r| DOUBTS_NOT_TOLD.contains(r)))
        .cloned()
        .collect();
    finishing(1);
    let summary = if told.is_empty() {
        String::new()
    } else {
        summarize(input, template, &told, &overview.title).unwrap_or_else(|e| {
            warn!("Could not write the summary line ({e:#}); leaving it out");
            String::new()
        })
    };
    let mut people: Vec<String> = input.people.to_vec();
    for speaker in &named.speakers {
        if !speaker_label(&speaker.name) && !people.contains(&speaker.name) {
            people.push(speaker.name.clone());
        }
    }
    finishing(2);
    if let Err(e) = tidy_tasks(input, template, &mut entries, &named, &people) {
        warn!("Could not tidy the tasks ({e:#}); keeping them as they were");
    }
    owners_by_name(template, &mut entries, &named, input.customer);

    // 7. The story of the meeting, from what is left.
    if stop() {
        return Ok(None);
    }
    finishing(3);
    let mut story = tell(input, template, &told, &overview.title).unwrap_or_else(|e| {
        warn!("Could not write the story ({e:#}); leaving it out");
        Story::default()
    });

    // 8. Feedback on the conversation, for a consultation.
    finishing(4);
    let feedback = if template.feedback && !stop() {
        let talk = super::talk::measure(&named);
        let line: Vec<String> = talk
            .speakers
            .iter()
            .map(|s| {
                format!(
                    "{} {:.0}% (질문 {}번, 상대 말이 끝나기 전에 이어받음 {}번)",
                    named.speaker_name(s.speaker),
                    s.share,
                    s.questions,
                    s.cut_ins
                )
            })
            .collect();
        let cited: Vec<(&str, &Entry)> = told
            .iter()
            .map(|(key, entry)| {
                let section = template
                    .section(key)
                    .map_or(key.as_str(), |s| s.title.as_str());
                (section, entry)
            })
            .collect();
        let ask = |system: &str, user: &str, schema: &Value| ask_again(input, system, user, schema);
        match super::feedback::write(&cited, input.feedback_rules, &line.join(", "), &ask) {
            Ok(feedback) => Some(feedback),
            Err(e) => {
                warn!("Could not write the feedback ({e:#}); leaving it out");
                Some(super::feedback::Feedback::default())
            }
        }
    } else {
        None
    };

    // 9. The story and the feedback, checked against the recording: what
    // the lines do not say is not told.
    let mut feedback = feedback;
    finishing(5);
    if !stop() {
        let started = std::time::Instant::now();
        let checked = check_told(
            input,
            &named,
            &mut story,
            feedback.as_mut(),
            &mut entries,
            &told,
            cancelled,
        );
        info!(
            "Checked the story and feedback: {} read, {} softened, {} left out, in {:.0}s",
            checked.read,
            checked.softened,
            checked.gone,
            started.elapsed().as_secs_f32()
        );
    }
    if let Some(feedback) = feedback.as_mut() {
        super::feedback::trim_times(feedback);
    }
    let story = story.finish();
    dropped += keep_checks(template, &mut entries, MOST_CHECKS);
    finishing(FINISHING_STEPS);
    info!("Minutes requests: {}", input.pace.told(input.provider));

    let sections = sections_of(template, &entries);
    let to_check = entries.iter().filter(|(_, e)| e.needs_check()).count() as u32;
    let minutes = Minutes {
        template_id: template.id.clone(),
        template_name: template.name.clone(),
        title: overview.title,
        summary,
        story,
        feedback,
        sections,
        verified: entries.len() as u32 - to_check,
        to_check,
        dropped,
        not_rechecked,
        // The model that really wrote them: a refused choice was replaced
        // by the tool's own.
        written_by: super::llm::in_use(input.provider).label(),
        draft: false,
        parts: Vec::new(),
    };
    Ok(Some(Output {
        minutes,
        speaker_names: overview.speaker_names,
    }))
}

/// The template's sections that have entries, in its order.
pub(super) fn sections_of(template: &Template, entries: &[(String, Entry)]) -> Vec<MinutesSection> {
    let mut sections: Vec<MinutesSection> = Vec::new();
    for section in &template.sections {
        let in_section: Vec<Entry> = entries
            .iter()
            .filter(|(key, _)| key == &section.key)
            .map(|(_, entry)| entry.clone())
            .collect();
        if !in_section.is_empty() {
            sections.push(MinutesSection {
                key: section.key.clone(),
                title: section.title.clone(),
                kind: section.kind,
                entries: in_section,
                removed: Vec::new(),
            });
        }
    }
    sections
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_changed_keeps_the_minutes_own_words_until_they_are_put_back() {
        let mut entry = Entry::added("처음 적은 일");
        entry.rewrite("고쳐 적은 일");
        assert_eq!(
            entry.original, None,
            "a task the user added has no words of the minutes"
        );
        let mut entry = Entry {
            added: false,
            id: String::new(),
            ..Entry::added("도면을 보내기로 했다.")
        };
        entry.rewrite("도면을 금요일에 보내기로 했다.");
        entry.rewrite("도면을 금요일 오전에 보내기로 했다.");
        assert_eq!(entry.original.as_deref(), Some("도면을 보내기로 했다."));
        entry.rewrite(" 도면을 보내기로 했다. ");
        assert_eq!(entry.original, None);
        assert_eq!(entry.text, "도면을 보내기로 했다.");
    }

    #[test]
    fn every_entry_gets_an_id_once_and_keeps_it() {
        let entry = |text: &str, id: &str| Entry {
            id: id.to_string(),
            ..Entry::added(text)
        };
        let mut minutes: Minutes = serde_json::from_value(serde_json::json!({
            "template_id": "meeting", "template_name": "회의", "title": "", "summary": "",
            "sections": [], "verified": 0, "to_check": 0, "dropped": 0, "written_by": ""
        }))
        .unwrap();
        minutes.sections.push(MinutesSection {
            key: "actions".into(),
            title: "할 일".into(),
            kind: SectionKind::Actions,
            entries: vec![entry("가", ""), entry("나", "kept"), entry("다", "")],
            removed: vec![Removed {
                index: 0,
                entry: entry("라", ""),
            }],
        });
        assert!(minutes.give_ids());
        let ids: Vec<String> = minutes.sections[0]
            .entries
            .iter()
            .chain(minutes.sections[0].removed.iter().map(|r| &r.entry))
            .map(|e| e.id.clone())
            .collect();
        assert_eq!(ids[1], "kept");
        assert!(ids.iter().all(|id| !id.is_empty()));
        let unique: std::collections::HashSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), 4);
        // Given once: nothing changes the second time, nor when a task is
        // changed.
        assert!(!minutes.give_ids());
        minutes.sections[0].entries[0].rewrite("가 고침");
        assert_eq!(minutes.sections[0].entries[0].id, ids[0]);
        // A task the user adds has its own at once; an old record has none.
        assert_eq!(Entry::added("새 일").id.len(), 12);
        let old: Entry = serde_json::from_value(serde_json::json!({
            "text": "옛 일", "owner": "", "due": "", "sources": [], "reasons": []
        }))
        .unwrap();
        assert!(old.id.is_empty());
    }

    /// #227: the minutes that replace a draft keep what the user did to it
    /// while they were written: ticks, their words, what they took out and
    /// added, even where the minutes word a task otherwise.
    #[test]
    fn what_the_user_did_to_the_draft_stays_in_the_minutes() {
        let tasks = |entries: Vec<Entry>, draft: bool| -> Minutes {
            let mut minutes: Minutes = serde_json::from_value(serde_json::json!({
                "template_id": "consult", "template_name": "상담", "title": "", "summary": "",
                "sections": [], "verified": 0, "to_check": 0, "dropped": 0, "written_by": ""
            }))
            .unwrap();
            minutes.draft = draft;
            minutes.sections.push(MinutesSection {
                key: "our_tasks".into(),
                title: "우리가 할 일".into(),
                kind: SectionKind::Actions,
                entries,
                removed: Vec::new(),
            });
            minutes.recount();
            minutes
        };
        let task = |text: &str, ms: u64| Entry {
            added: false,
            sources: vec![Source {
                ms,
                quote: String::new(),
            }],
            ..Entry::added(text)
        };
        let mut ticked = task("신발장 도면 다시 그려 보내기", 11_000);
        ticked.done = true;
        let mut changed = task("견적서 보내기", 20_000);
        changed.rewrite("견적서를 월요일까지 보내기");
        let mut gone = tasks(vec![task("현장 사진 정리하기", 30_000)], true);
        let mut alone = task("자재 목록 확인하기", 40_000);
        alone.done = true;
        let mut draft = tasks(
            vec![
                ticked,
                changed,
                alone,
                task("거실 조명 고르기", 50_000),
                Entry::added("관리사무소에 전화하기"),
            ],
            true,
        );
        draft.sections[0].removed = std::mem::take(&mut gone.sections[0].removed);
        draft.sections[0].removed.push(Removed {
            index: 2,
            entry: gone.sections[0].entries.remove(0),
        });

        let mut minutes = tasks(
            vec![
                // The same task in other words, on the same line.
                task("신발장 도면을 다시 그려서 보내기", 11_000),
                task("견적서 보내기", 20_000),
                task("현장 사진을 정리해 보내기", 30_000),
                // Alike words on another line: another task.
                task("자재 목록 확인", 45_000),
                task("거실 조명 고르기", 50_000),
            ],
            false,
        );
        minutes.carry_from_draft(&draft);
        let section = &minutes.sections[0];
        let shown: Vec<(&str, bool)> = section
            .entries
            .iter()
            .map(|e| (e.text.as_str(), e.done))
            .collect();
        assert_eq!(
            shown,
            [
                ("신발장 도면을 다시 그려서 보내기", true),
                ("견적서를 월요일까지 보내기", false),
                ("자재 목록 확인", false),
                ("거실 조명 고르기", false),
                // Not found among the minutes: kept as the user left it.
                ("자재 목록 확인하기", true),
                ("관리사무소에 전화하기", false),
            ]
        );
        assert_eq!(
            section.entries[1].original.as_deref(),
            Some("견적서 보내기")
        );
        assert!(section.entries[5].added);
        // Taken out of the draft, taken out of the minutes.
        assert_eq!(section.removed.len(), 1);
        assert_eq!(section.removed[0].entry.text, "현장 사진을 정리해 보내기");
        // The one kept from the draft was never checked.
        assert_eq!(section.entries[4].reasons, [CheckReason::Unchecked]);
        assert_eq!(minutes.to_check, 1);
        assert_eq!(minutes.verified, 4);

        // A draft nobody touched leaves the minutes as written.
        let untouched = tasks(vec![task("거실 조명 고르기", 50_000)], true);
        let mut plain = tasks(vec![task("거실 조명 고르기", 50_000)], false);
        let before = plain.clone();
        plain.carry_from_draft(&untouched);
        assert_eq!(plain, before);
    }

    /// Minutes with a list of tasks and a list of decisions, counted.
    fn tasks_and_decisions(tasks: Vec<Entry>, decisions: Vec<Entry>) -> Minutes {
        let mut minutes: Minutes = serde_json::from_value(serde_json::json!({
            "template_id": "consult", "template_name": "상담", "title": "", "summary": "",
            "sections": [
                { "key": "our_tasks", "title": "우리가 할 일", "kind": "actions", "entries": [] },
                { "key": "decisions", "title": "정한 것", "kind": "items", "entries": [] }
            ],
            "verified": 0, "to_check": 0, "dropped": 0, "written_by": ""
        }))
        .unwrap();
        minutes.sections[0].entries = tasks;
        minutes.sections[1].entries = decisions;
        minutes.recount();
        minutes
    }

    /// A line the checks doubt, said at `ms`.
    fn doubted(text: &str, ms: u64) -> Entry {
        Entry {
            added: false,
            sources: vec![Source {
                ms,
                quote: String::new(),
            }],
            reasons: vec![CheckReason::UnsureSpeech],
            ..Entry::added(text)
        }
    }

    #[test]
    fn a_doubt_is_settled_by_the_user_and_can_be_put_back() {
        let mut minutes = tasks_and_decisions(
            vec![doubted("견적서 보내기", 1_000)],
            vec![doubted("바닥은 마루", 2_000), doubted("벽은 흰색", 3_000)],
        );
        let before = minutes.clone();
        assert_eq!((minutes.to_check, minutes.verified), (3, 0));
        let shown = |minutes: &Minutes, section: usize, at: usize| {
            minutes.sections[section].entries[at].clone()
        };

        // Right as it stands, and right in the user's words.
        let floor = shown(&minutes, 1, 0);
        minutes.settle_check("decisions", 0, &floor, None).unwrap();
        let quote = shown(&minutes, 0, 0);
        minutes
            .settle_check("our_tasks", 0, &quote, Some("견적서 두 장 보내기"))
            .unwrap();
        assert_eq!((minutes.to_check, minutes.verified), (1, 2));
        let task = &minutes.sections[0].entries[0];
        assert_eq!(task.text, "견적서 두 장 보내기");
        assert_eq!(task.original.as_deref(), Some("견적서 보내기"));
        // What was doubted stays on record.
        assert_eq!(task.reasons, [CheckReason::UnsureSpeech]);

        // Refused, settling nothing: another line there by now, the same
        // words doubted for something else, on another moment or with
        // another due, no words, a line nobody doubted.
        let now = minutes.clone();
        let wall = shown(&minutes, 1, 1);
        let mut otherwise = vec![wall.clone(); 4];
        otherwise[0].text = "벽은 회색".into();
        otherwise[1].reasons = vec![CheckReason::Conflicting];
        otherwise[2].sources[0].ms = 9_000;
        otherwise[3].due = "금요일".into();
        for shown in &otherwise {
            assert!(minutes.settle_check("decisions", 1, shown, None).is_err());
        }
        assert!(minutes
            .settle_check("decisions", 1, &wall, Some("  "))
            .is_err());
        assert!(minutes.settle_check("nowhere", 1, &wall, None).is_err());
        assert_eq!(minutes, now);
        let mut plain = tasks_and_decisions(vec![Entry::added("전화하기")], vec![]);
        let call = shown(&plain, 0, 0);
        assert!(plain.settle_check("our_tasks", 0, &call, None).is_err());

        // Both put back: everything is as it was.
        let floor = shown(&minutes, 1, 0);
        minutes.reopen_check("decisions", 0, &floor).unwrap();
        let quote = shown(&minutes, 0, 0);
        minutes.reopen_check("our_tasks", 0, &quote).unwrap();
        assert_eq!(minutes, before);

        // Words given after it was settled are not taken away with it.
        let entry = &mut minutes.sections[0].entries[0];
        entry.settle(None);
        entry.rewrite("견적서를 월요일에 보내기");
        assert!(!entry.needs_check());
        let quote = entry.clone();
        minutes.reopen_check("our_tasks", 0, &quote).unwrap();
        assert_eq!(
            minutes.sections[0].entries[0].text,
            "견적서를 월요일에 보내기"
        );
        assert_eq!(minutes.to_check, 3);

        // Words changed in the list of tasks answer nothing: the reasons
        // are not shown there.
        minutes.sections[0].entries[0].rewrite("견적서를 화요일에 보내기");
        minutes.recount();
        assert_eq!(minutes.to_check, 3);
    }

    #[test]
    fn a_settled_doubt_carries_over_only_to_the_same_line_told_the_same_way() {
        let settled = |text: &str, ms: u64, owner: &str| {
            let mut entry = doubted(text, ms);
            entry.owner = owner.into();
            entry.settle(None);
            entry
        };
        let mut fixed = doubted("줄눈은 회색", 4_000);
        fixed.settle(Some("줄눈은 밝은 회색"));
        let old = tasks_and_decisions(
            vec![settled("도면 보내기", 1_000, "김")],
            vec![
                settled("바닥은 마루", 2_000, ""),
                settled("문은 흰색", 3_000, ""),
                fixed,
                settled("창은 그대로", 5_000, ""),
            ],
        );
        let mut more = doubted("창은 그대로", 5_000);
        more.reasons.push(CheckReason::Conflicting);
        let mut new = tasks_and_decisions(
            // The same words, given to someone else: not what was settled.
            vec![doubted("도면 보내기", 1_000)],
            vec![
                // The same words said elsewhere in the recording.
                doubted("바닥은 마루", 9_000),
                // The same but for a full stop.
                doubted("바닥은 마루.", 2_000),
                // Told otherwise.
                doubted("문은 밝은 흰색", 3_000),
                // The words the user put right, wrong again.
                doubted("줄눈은 회색", 4_000),
                // Doubted for something the user was not shown.
                more,
            ],
        );
        new.carry_settled(&old);
        let left: Vec<bool> = new
            .sections
            .iter()
            .flat_map(|s| s.entries.iter().map(Entry::needs_check))
            .collect();
        assert_eq!(left, [true, true, false, true, true, true]);
        assert_eq!((new.to_check, new.verified), (5, 1));

        // The same words under another heading say another thing.
        let mut elsewhere = tasks_and_decisions(vec![], vec![doubted("바닥은 마루", 2_000)]);
        elsewhere.sections[1].key = "open".into();
        elsewhere.carry_settled(&old);
        assert_eq!(elsewhere.to_check, 1);
    }

    /// Two lines in the same words, one answered: which is which is told by
    /// the moments they rest on, whatever their order.
    #[test]
    fn of_two_lines_told_alike_only_the_answered_one_is_settled() {
        let at = |moments: &[u64]| {
            let mut entry = doubted("중문은 흰색", moments[0]);
            entry.sources = moments
                .iter()
                .map(|&ms| Source {
                    ms,
                    quote: String::new(),
                })
                .collect();
            entry
        };
        let mut answered = at(&[1_000, 2_000]);
        answered.settle(None);
        let mut old = tasks_and_decisions(vec![], vec![at(&[2_000]), answered]);
        let new = tasks_and_decisions(vec![], vec![at(&[2_000]), at(&[1_000, 2_000])]);
        for turned in [false, true] {
            let mut new = new.clone();
            if turned {
                new.sections[1].entries.reverse();
            }
            let mut minutes = new.clone();
            old.draft = false;
            new.carry_settled(&old);
            old.draft = true;
            minutes.carry_from_draft(&old);
            for minutes in [new, minutes] {
                assert_eq!(minutes.to_check, 1);
                for entry in &minutes.sections[1].entries {
                    assert_eq!(entry.needs_check(), entry.sources.len() == 1);
                }
            }
        }

        // Only the unanswered one is told again: it is not settled by the
        // other's answer, though they share a moment.
        let mut again = tasks_and_decisions(vec![], vec![at(&[2_000])]);
        let mut minutes = again.clone();
        again.carry_settled(&old);
        assert_eq!(again.to_check, 1);
        minutes.carry_from_draft(&old);
        assert!(minutes.sections[1].entries[0].needs_check());
    }

    /// Two decisions of one moment read alike: what the user did to one is
    /// not written over the other, and is not lost either.
    #[test]
    fn what_was_done_to_one_decision_leaves_the_one_beside_it() {
        for (drafted, theirs, told_here, want) in [
            (
                "거실 바닥은 강마루",
                Some("거실 바닥은 원목 마루"),
                ["거실은 원목 마루로 시공", "안방 바닥은 강마루"].as_slice(),
                [
                    "거실은 원목 마루로 시공",
                    "안방 바닥은 강마루",
                    "거실 바닥은 원목 마루",
                ]
                .as_slice(),
            ),
            (
                "계약금은 300만 원",
                None,
                &["잔금은 3,000만 원"],
                &["잔금은 3,000만 원", "계약금은 300만 원"],
            ),
        ] {
            let mut draft = tasks_and_decisions(vec![], vec![doubted(drafted, 2_000)]);
            draft.draft = true;
            let shown = draft.sections[1].entries[0].clone();
            let key = draft.sections[1].key.clone();
            draft.settle_check(&key, 0, &shown, theirs).unwrap();
            let here: Vec<Entry> = told_here
                .iter()
                .map(|text| Entry {
                    reasons: vec![],
                    ..doubted(text, 2_000)
                })
                .collect();
            let again = here.clone();
            let mut minutes = tasks_and_decisions(vec![], here);
            minutes.carry_from_draft(&draft);
            // The two may disagree: the user is asked, and still is when a
            // draft came in between.
            assert_eq!(minutes.to_check, 1);
            let mut last = tasks_and_decisions(vec![], again);
            last.carry_from_draft(&minutes);
            assert_eq!(last.to_check, 1);
            assert_eq!(last.sections[1].entries.len(), want.len());
            let told: Vec<&str> = minutes.sections[1]
                .entries
                .iter()
                .map(|e| e.text.as_str())
                .collect();
            assert_eq!(told, want);
        }
    }

    #[test]
    fn a_doubt_settled_on_the_draft_stays_settled_in_the_minutes() {
        let mut draft = tasks_and_decisions(
            vec![doubted("견적서 보내기", 1_000)],
            vec![
                doubted("바닥은 마루", 2_000),
                doubted("벽은 흰색 무광 페인트", 3_000),
                doubted("창문은 그대로", 4_000),
                doubted("조명은 네 개", 5_000),
                doubted("선반은 두 단", 6_000),
            ],
        );
        draft.draft = true;
        for (section, index, text) in [
            (0, 0, Some("견적서 두 장 보내기")),
            (1, 0, None),
            (1, 1, None),
            (1, 2, None),
            (1, 4, Some("선반은 세 단")),
        ] {
            let shown = draft.sections[section].entries[index].clone();
            let key = draft.sections[section].key.clone();
            draft.settle_check(&key, index, &shown, text).unwrap();
        }
        let mut shelf = doubted("선반은 두 단", 6_000);
        shelf.reasons = vec![CheckReason::NumbersDiffer];
        let mut minutes = tasks_and_decisions(
            vec![doubted("견적서 보내기", 1_000)],
            vec![
                doubted("바닥은 마루", 2_000),
                // The same line in other words: asked again, not guessed at.
                doubted("벽은 흰색 유광 페인트", 3_000),
                doubted("조명은 네 개", 5_000),
                // Doubted for something new: the user's words are put back,
                // and it is asked again.
                shelf,
            ],
        );
        minutes.carry_from_draft(&draft);
        assert_eq!(minutes.sections[0].entries[0].text, "견적서 두 장 보내기");
        let decisions: Vec<(&str, bool)> = minutes.sections[1]
            .entries
            .iter()
            .map(|e| (e.text.as_str(), e.needs_check()))
            .collect();
        assert_eq!(
            decisions,
            [
                ("바닥은 마루", false),
                ("벽은 흰색 유광 페인트", true),
                ("조명은 네 개", true),
                ("선반은 세 단", true),
                // Not among the minutes: kept as the user left it, with the
                // reasons they saw.
                ("창문은 그대로", false),
            ]
        );
        assert_eq!(
            minutes.sections[1].entries[4].reasons,
            [CheckReason::UnsureSpeech]
        );
        assert_eq!(minutes.to_check, 3);

        // With no such heading in the minutes, it is made, tasks first.
        let mut none = tasks_and_decisions(vec![], vec![]);
        none.sections.remove(1);
        none.carry_from_draft(&draft);
        assert_eq!(none.sections[1].kind, SectionKind::Items);
        assert_eq!(none.to_check, 0);
    }

    /// Amounts that are the same letters and digits once their marks are
    /// dropped, and are not the same amount.
    const OTHER_AMOUNTS: [(&str, &str); 9] = [
        ("계약금은 1.5%", "계약금은 15%"),
        ("거실은 8.5평", "거실은 85평"),
        ("공사는 2~3일", "공사는 23일"),
        ("공사는 2 3일", "공사는 23일"),
        ("온도는 -5도", "온도는 5도"),
        ("할인은 15%", "할인은 15"),
        ("할인은 15 %", "할인은 15"),
        ("배선은 10M", "배선은 10m"),
        ("문은 두 짝", "문은 세 짝"),
    ];

    #[test]
    fn an_answer_never_settles_another_amount() {
        for (one, other) in OTHER_AMOUNTS {
            for (seen, new) in [(one, other), (other, one)] {
                let mut answered = doubted(seen, 1_000);
                answered.settle(None);
                let mut draft = tasks_and_decisions(vec![], vec![answered]);
                // Written again, and a draft made the minutes.
                let mut again = tasks_and_decisions(vec![], vec![doubted(new, 1_000)]);
                let mut minutes = again.clone();
                again.carry_settled(&draft);
                assert_eq!(again.to_check, 1, "{seen} settled {new}");
                draft.draft = true;
                minutes.carry_from_draft(&draft);
                assert_eq!(minutes.to_check, 1, "{seen} on the draft settled {new}");
                assert_eq!(minutes.sections[1].entries[0].text, new);
            }
        }
    }

    #[test]
    fn a_fix_of_an_amount_is_put_back_and_never_stands_as_the_old_one() {
        for (one, other) in OTHER_AMOUNTS {
            for (right, wrong) in [(one, other), (other, one)] {
                let mut fixed = doubted(wrong, 1_000);
                fixed.settle(Some(right));
                let mut draft = tasks_and_decisions(vec![], vec![fixed]);
                let mut again = tasks_and_decisions(vec![], vec![doubted(wrong, 1_000)]);
                let mut minutes = again.clone();
                again.carry_settled(&draft);
                assert_eq!(again.to_check, 1, "{wrong} stands for {right}");
                draft.draft = true;
                minutes.carry_from_draft(&draft);
                let entry = &minutes.sections[1].entries[0];
                assert_eq!(entry.text, right);
                assert_eq!(entry.original.as_deref(), Some(wrong));
                assert_eq!(minutes.to_check, 0);
            }
        }
    }

    #[test]
    fn a_tick_never_carries_over_to_another_amount() {
        for (one, other) in OTHER_AMOUNTS {
            // Letter case is not told apart for a tick.
            if one.to_lowercase() == other.to_lowercase() {
                continue;
            }
            let mut ticked = doubted(one, 1_000);
            ticked.done = true;
            let old = tasks_and_decisions(vec![ticked], vec![]);
            let mut new = tasks_and_decisions(vec![doubted(other, 1_000)], vec![]);
            new.carry_done(&old);
            assert!(!new.sections[0].entries[0].done, "{one} ticked {other}");
        }
    }

    /// Marks that are no part of an amount do not cost a tick, on a rewrite
    /// or from a draft; an answer still asks for the same words.
    #[test]
    fn a_tick_carries_over_other_punctuation() {
        for (one, other) in [
            ("견적서(도면) 보내기", "견적서 도면 보내기"),
            ("도면/견적", "도면 견적"),
            ("「도면」", "도면"),
            ("도면 - 금요일", "도면 금요일"),
            ("계약금 3,000만원", "계약금 3000만원"),
            ("도면(3장)", "도면 3장"),
            ("도면-3장", "도면 3장"),
            ("할인 10 % 확인", "할인 10% 확인"),
            ("도면 두 장 보내기", "도면 2장 보내기"),
        ] {
            for (seen, new) in [(one, other), (other, one)] {
                let mut ticked = doubted(seen, 1_000);
                ticked.done = true;
                ticked.settle(None);
                let mut old = tasks_and_decisions(vec![ticked], vec![]);
                let mut again = tasks_and_decisions(vec![doubted(new, 1_000)], vec![]);
                let mut minutes = again.clone();
                again.carry_done(&old);
                again.carry_settled(&old);
                old.draft = true;
                minutes.carry_from_draft(&old);
                for minutes in [again, minutes] {
                    let entries = &minutes.sections[0].entries;
                    assert_eq!(entries.len(), 1);
                    assert!(entries[0].done, "{seen} lost its tick to {new}");
                    assert_eq!(minutes.to_check, 1);
                }
            }
        }
    }

    /// The user worded a draft's line themselves, then said it is right:
    /// taken back in the minutes, it is doubted in their words still.
    #[test]
    fn an_answer_taken_back_after_the_draft_leaves_the_users_words() {
        let mut line = doubted("견적서 보내기", 1_000);
        line.rewrite("견적서를 월요일에 보내기");
        line.settle(None);
        let mut draft = tasks_and_decisions(vec![line], vec![]);
        draft.draft = true;
        let mut minutes = tasks_and_decisions(vec![doubted("견적서 보내기", 1_000)], vec![]);
        minutes.carry_from_draft(&draft);
        assert_eq!(minutes.to_check, 0);
        let shown = minutes.sections[0].entries[0].clone();
        minutes.reopen_check("our_tasks", 0, &shown).unwrap();
        let entry = &minutes.sections[0].entries[0];
        assert_eq!(entry.text, "견적서를 월요일에 보내기");
        assert_eq!(entry.original.as_deref(), Some("견적서 보내기"));
        assert_eq!(minutes.to_check, 1);
    }

    /// Words alike on the same line are the same task only when their
    /// figures agree: nothing done to one amount moves to another.
    #[test]
    fn what_was_done_to_a_draft_line_never_moves_to_another_amount() {
        let mut ticked = doubted("타일 견적 15% 할인 요청하기", 1_000);
        ticked.done = true;
        let mut fixed = doubted("문은 2짝으로 바꾸기", 2_000);
        fixed.rewrite("문은 4짝으로 바꾸기");
        let mut reworded = doubted("거울 3장 주문하기", 4_000);
        reworded.rewrite("거울 3장 바로 주문하기");
        let mut draft = tasks_and_decisions(vec![ticked, fixed, reworded], vec![]);
        draft.sections[0].removed.push(Removed {
            index: 0,
            entry: doubted("도면 2장 보내기", 3_000),
        });
        draft.draft = true;
        let written = [
            doubted("타일 견적을 1.5% 할인 요청하기", 1_000),
            doubted("문을 3짝으로 바꾸기", 2_000),
            doubted("도면을 12장 보내기", 3_000),
            doubted("거울을 3장 주문하기", 4_000),
        ];
        let mut minutes = tasks_and_decisions(written.to_vec(), vec![]);
        minutes.carry_from_draft(&draft);
        let section = &minutes.sections[0];
        assert_eq!(section.entries[..3], written[..3]);
        // The same figure: the same task, in the user's words.
        assert_eq!(section.entries[3].text, "거울 3장 바로 주문하기");
        // What the user did stays with the lines they did it to.
        let kept: Vec<(&str, bool)> = section.entries[4..]
            .iter()
            .map(|e| (e.text.as_str(), e.done))
            .collect();
        assert_eq!(
            kept,
            [
                ("타일 견적 15% 할인 요청하기", true),
                ("문은 4짝으로 바꾸기", false)
            ]
        );
        assert_eq!(section.removed.len(), 1);
        assert_eq!(section.removed[0].entry.text, "도면 2장 보내기");
    }

    /// A figure one text leaves out is no reason to tell two tasks apart; a
    /// figure each has and the other has not is, said in words or not.
    #[test]
    fn a_figure_left_out_keeps_a_tick_and_another_figure_does_not() {
        for (seen, new, same) in [
            (
                "현관 타일 견적서 3장 보내기",
                "현관 타일 견적서를 보내기",
                true,
            ),
            (
                "현관 타일 견적서 보내기",
                "현관 타일 견적서를 3장 보내기",
                true,
            ),
            ("현관 도면 두 장 보내기", "현관 도면을 2장 보내기", true),
            ("현관 도면 두 장 보내기", "현관 도면을 세 장 보내기", false),
            (
                "현관 도면 2장 3일에 보내기",
                "현관 도면을 2장 5일에 보내기",
                false,
            ),
            ("현관 온도 -5도 맞추기", "현관 온도를 5도 맞추기", false),
            // Said in words that are not written as digits.
            ("현관 도면 한 장 보내기", "현관 도면을 2장 보내기", false),
            ("현관 도면 네 장 보내기", "현관 도면을 2장 보내기", false),
            ("현관 도면 한장 보내기", "현관 도면을 두장 보내기", false),
            ("현관 문 두 짝 바꾸기", "현관 문을 4짝 바꾸기", false),
            ("현관 문 두짝으로 바꾸기", "현관 문을 4짝으로 바꾸기", false),
            ("도면 이틀 뒤 보내기", "도면을 3일 뒤 보내기", false),
            ("도면 하루 뒤 보내기", "도면을 이틀 뒤 보내기", false),
            ("도면 칠 일 뒤 보내기", "도면을 3일 뒤 보내기", false),
            ("현관 온도 오십도 맞추기", "현관 온도를 40도 맞추기", false),
            ("계약금 삼백 보내기", "계약금 500만 원 보내기", false),
            ("타일 두세 군데 고치기", "타일 5군데 고치기", false),
            ("타일 몇 군데 고치기", "타일 5군데 고치기", false),
            ("현관 도면 반 장 보내기", "현관 도면을 2장 보내기", false),
            ("이 층 현관 도면 보내기", "3층 현관 도면 보내기", false),
            ("Send two drawings", "Send the 3 drawings", false),
            // The same amount in other words, and one left out.
            ("현관 도면 한 장 보내기", "현관 도면을 1장 보내기", true),
            ("현관 도면 네장 보내기", "현관 도면을 4장 보내기", true),
            ("도면 이틀 뒤 보내기", "도면을 2일 뒤 보내기", true),
            ("현관 온도 오십도 맞추기", "현관 온도를 50도 맞추기", true),
            ("현관 도면 한 장 보내기", "현관 도면을 보내기", true),
            ("현관 도면 보내기", "현관 도면을 네 장 보내기", true),
            // One amount of two is not the other's.
            (
                "현관 도면 2장 3일에 보내기",
                "현관 도면을 3장 보내기",
                false,
            ),
            // Words that only look like numbers.
            ("이사 도면 보내기", "이사 갈 집 도면 3장 보내기", true),
            ("조명 도면 보내기", "현관 도면을 3장 보내기", true),
        ] {
            let mut ticked = doubted(seen, 1_000);
            ticked.done = true;
            let mut draft = tasks_and_decisions(vec![ticked], vec![]);
            draft.draft = true;
            let mut minutes = tasks_and_decisions(vec![doubted(new, 1_000)], vec![]);
            minutes.carry_from_draft(&draft);
            let entries = &minutes.sections[0].entries;
            assert_eq!(entries[0].done, same, "{seen} / {new}");
            assert_eq!(entries.len(), if same { 1 } else { 2 }, "{seen} / {new}");
        }
    }

    /// A figure the user left out of a task's words still tells it apart from
    /// a task with another one.
    #[test]
    fn a_figure_in_either_wording_tells_a_task_apart() {
        for (first, theirs, new, same) in [
            ("도면 2장 보내기", "도면 보내기", "도면 5장 보내기", false),
            ("도면 네 장 보내기", "도면 보내기", "도면 5장 보내기", false),
            (
                "한 번 더 도면 2장 보내기",
                "한 번 더 도면 보내기",
                "한 번 더 도면 5장 보내기",
                false,
            ),
            ("도면 보내기", "도면 2장 보내기", "도면 5장 보내기", false),
            (
                "도면 2장 보내기",
                "도면 4장 보내기",
                "도면 5장 보내기",
                false,
            ),
            ("도면 2장 보내기", "도면 보내기", "도면을 2장 보내기", true),
            ("도면 2장 보내기", "도면 보내기", "도면을 보내기", true),
            (
                "도면 2장 보내기",
                "도면 4장 보내기",
                "도면을 2장 보내기",
                true,
            ),
            (
                "도면 2장 보내기",
                "도면 4장 보내기",
                "도면을 4장 보내기",
                true,
            ),
        ] {
            let mut ticked = doubted(first, 1_000);
            ticked.rewrite(theirs);
            ticked.done = true;
            let mut draft = tasks_and_decisions(vec![ticked], vec![]);
            draft.draft = true;
            let mut minutes = tasks_and_decisions(vec![doubted(new, 1_000)], vec![]);
            minutes.carry_from_draft(&draft);
            let entries = &minutes.sections[0].entries;
            assert_eq!(entries[0].done, same, "{first} / {theirs} / {new}");
            assert_eq!(entries.len(), if same { 1 } else { 2 }, "{first} / {new}");
        }
    }

    /// A line told exactly as one of the draft is that one, whatever was
    /// done to others alike before it, or to none.
    #[test]
    fn the_same_words_are_matched_before_words_alike() {
        let mut first = doubted("현관 타일 견적서 보내기", 1_000);
        first.done = true;
        let mut second = doubted("현관 타일 견적서 다시 보내기", 1_000);
        second.rewrite("현관 타일 견적서 다시 확인하기");
        for touched in [true, false] {
            let mut draft = tasks_and_decisions(
                vec![
                    first.clone(),
                    if touched {
                        second.clone()
                    } else {
                        doubted("현관 타일 견적서 다시 보내기", 1_000)
                    },
                ],
                vec![],
            );
            draft.draft = true;
            let mut minutes =
                tasks_and_decisions(vec![doubted("현관 타일 견적서 다시 보내기", 1_000)], vec![]);
            minutes.carry_from_draft(&draft);
            let entries = &minutes.sections[0].entries;
            assert!(!entries[0].done);
            assert_eq!(entries[0].original.is_some(), touched);
            assert_eq!(entries[1].text, "현관 타일 견적서 보내기");
            assert!(entries[1].done);
        }
    }

    #[test]
    fn a_tick_carries_over_only_to_the_same_task_told_the_same_way() {
        let tasks = |entries: Vec<Entry>| -> Minutes {
            let mut minutes: Minutes = serde_json::from_value(serde_json::json!({
                "template_id": "meeting", "template_name": "회의", "title": "", "summary": "",
                "sections": [], "verified": 0, "to_check": 0, "dropped": 0, "written_by": ""
            }))
            .unwrap();
            minutes.sections.push(MinutesSection {
                key: "actions".into(),
                title: "할 일".into(),
                kind: SectionKind::Actions,
                entries,
                removed: Vec::new(),
            });
            minutes
        };
        let task = |text: &str, owner: &str, done: bool| Entry {
            owner: owner.into(),
            done,
            added: false,
            ..Entry::added(text)
        };
        let mut changed = task("견적서 고쳐 보내기", "박", true);
        changed.rewrite("견적서를 월요일까지 고쳐 보내기");
        let old = tasks(vec![
            task("도면을 금요일까지 보내기.", "김", true),
            task("현장 사진 정리", "", true),
            changed,
            task("자재 목록 확인", "이", false),
            task("예산표 공유", "최", true),
        ]);
        let mut new = tasks(vec![
            // The same words, but for spaces and marks: the same task.
            task("도면을 금요일까지  보내기", "김", false),
            // The same words, someone else: not the same task.
            task("현장 사진 정리", "정", false),
            // The minutes' own words of a task the user changed.
            task("견적서 고쳐 보내기", "박", false),
            // Never ticked: stays as it is.
            task("자재 목록 확인", "이", false),
            // Told otherwise: not guessed at.
            task("예산표를 모두에게 공유", "최", false),
            // Told twice: only one takes the one tick.
            task("도면을 금요일까지 보내기", "김", false),
        ]);
        new.carry_done(&old);
        let done: Vec<bool> = new.sections[0].entries.iter().map(|e| e.done).collect();
        assert_eq!(done, [true, false, true, false, false, false]);

        // Other sections are not tasks: nothing carries there.
        let mut items = old.clone();
        items.sections[0].kind = SectionKind::Items;
        let mut new = items.clone();
        for entry in &mut new.sections[0].entries {
            entry.done = false;
        }
        new.carry_done(&items);
        assert!(new.sections[0].entries.iter().all(|e| !e.done));
    }

    /// #263: a meeting of three recorded while the speaker model was
    /// missing has no speakers at all, and became a memo with no part for
    /// what was decided.
    #[test]
    fn a_meeting_heard_without_speakers_and_three_people_is_not_a_memo() {
        use super::test_help::{line, test_input, transcript};
        use crate::seogi::templates::{built_in, CHOICES_SECTION};
        let templates = built_in();
        let mut heard = transcript();
        heard.segments = vec![
            line(1_000, 0, "거실은 베란다 쪽으로 넓히기로 하죠."),
            line(6_000, 0, "공용 욕실 샤워는 반대쪽 벽으로 옮기겠습니다."),
            line(11_000, 0, "주방은 1안으로 가겠습니다."),
        ];
        heard.speakers = Vec::new();
        let people = ["고객".to_string(), "설계 담당".into(), "시공 담당".into()];
        let mut input = test_input(&heard, &templates);
        input.people = &people;

        assert_eq!(fixed_template(&input), None, "the model chooses");
        assert!(!may_choose(&input, SOLO_TEMPLATE));
        for template in templates.iter().filter(|t| may_choose(&input, &t.id)) {
            assert!(
                template.section(CHOICES_SECTION).is_some(),
                "{} has no part for what was decided",
                template.id
            );
        }

        // Without speakers and without names it may still be a memo, but
        // that is for the model to say from what was said.
        input.people = &[];
        assert_eq!(fixed_template(&input), None);
        assert!(may_choose(&input, SOLO_TEMPLATE));
    }

    #[test]
    fn a_recording_the_speaker_model_heard_as_one_voice_stays_a_memo() {
        use super::test_help::{test_input, transcript};
        use crate::seogi::templates::built_in;
        let templates = built_in();
        let mut heard = transcript();
        heard.speakers.truncate(1);
        let mut input = test_input(&heard, &templates);
        assert_eq!(fixed_template(&input), Some(SOLO_TEMPLATE));
        let me = ["나".to_string(), " 나 ".into()];
        input.people = &me;
        assert_eq!(fixed_template(&input), Some(SOLO_TEMPLATE));

        // One voice, but others were there: the content decides.
        let others = ["고객".to_string(), "설계 담당".into()];
        input.people = &others;
        assert_eq!(fixed_template(&input), None);

        // What the user or a calendar rule gave always stands.
        input.template_id = Some(SOLO_TEMPLATE);
        assert_eq!(fixed_template(&input), Some(SOLO_TEMPLATE));
        input.template_id = Some("consult");
        input.people = &[];
        assert_eq!(fixed_template(&input), Some("consult"));
    }
}
