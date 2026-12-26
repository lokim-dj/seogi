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

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{anyhow, bail, Result};
use log::{info, warn};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use specta::Type;

use super::llm::{self, Provider, Secrets};
use super::refusal::Refusal;
use super::templates::{SectionKind, Template, DEFAULT_TEMPLATE, OPEN_SECTION, SOLO_TEMPLATE};
use super::transcript::{clock, Segment, Transcript};
// The parts below reach these as `super::amounts` and so on, as they did
// when they were in this file.
use super::{amounts, claims, facts, feedback};

mod checks;
mod choices;
mod extract;
mod finish;
mod pace;
mod quotes;
mod read;
mod story;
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

/// A text without its spaces, marks and letter case, to tell whether two
/// say the same.
fn bare(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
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
        } else if self.settled.is_some() && self.text != before {
            // Changed again after it was settled: going back only doubts it
            // again, and does not take these later words away.
            self.settled = Some(self.text.clone());
        }
    }

    /// Takes the answer back: the entry is doubted again, in the words it
    /// had when it was put to the user.
    fn reopen(&mut self) {
        if let Some(before) = self.settled.take() {
            self.rewrite(&before);
        }
    }

    /// The same line told the same way: its words, who does it and by when,
    /// spaces, marks and letter case aside.
    fn says_the_same(&self, other: &Entry) -> bool {
        bare(&self.text) == bare(&other.text)
            && bare(&self.owner) == bare(&other.owner)
            && bare(&self.due) == bare(&other.due)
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
    /// spaces, marks and letter case aside, each old tick used once. A task
    /// told in other words stays unticked: a task that looks done but is
    /// not is worse than a tick to give again. A source time alone is not
    /// enough either, since one line can hold more than one task.
    pub fn carry_done(&mut self, old: &Minutes) {
        let mut ticked: Vec<(Vec<String>, String)> = old
            .sections
            .iter()
            .filter(|section| section.kind == SectionKind::Actions)
            .flat_map(|section| &section.entries)
            .filter(|entry| entry.done && !entry.added)
            .map(|entry| {
                let mut words = vec![bare(&entry.text)];
                if let Some(original) = &entry.original {
                    words.push(bare(original));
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
            let (text, owner) = (bare(&entry.text), bare(&entry.owner));
            if text.is_empty() {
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
    /// meeting written before, by the same rule as a tick
    /// ([`carry_done`](Self::carry_done)): only the same line of the same
    /// section told the same way, as the user left it, each answer used
    /// once. A line told in other words is put to the user again: nobody has
    /// said those are right.
    pub fn carry_settled(&mut self, old: &Minutes) {
        let mut answers: Vec<(&str, &Entry)> = old
            .sections
            .iter()
            .flat_map(|section| section.entries.iter().map(|e| (section.key.as_str(), e)))
            .filter(|(_, entry)| entry.settled.is_some())
            .collect();
        for section in &mut self.sections {
            for entry in section.entries.iter_mut().filter(|e| e.needs_check()) {
                if let Some(at) = answers
                    .iter()
                    .position(|(key, old)| *key == section.key && old.says_the_same(entry))
                {
                    answers.remove(at);
                    entry.settle(None);
                }
            }
        }
        self.recount();
    }

    /// Takes the user's word on the doubted entry at `index` of a section:
    /// right as it stands, or in the words `text` gives it
    /// ([`Entry::settle`]). `shown` is what the screen showed: when another
    /// entry is there by now (the draft moved on), nothing is settled.
    pub fn settle_check(
        &mut self,
        section: &str,
        index: usize,
        shown: &str,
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
    pub fn reopen_check(&mut self, section: &str, index: usize, shown: &str) -> Result<()> {
        self.shown_entry(section, index, shown)?.reopen();
        self.recount();
        Ok(())
    }

    /// The entry at `index` of a section, if it still reads as `shown`.
    fn shown_entry(&mut self, section: &str, index: usize, shown: &str) -> Result<&mut Entry> {
        self.sections
            .iter_mut()
            .find(|s| s.key == section)
            .and_then(|s| s.entries.get_mut(index))
            .filter(|entry| entry.text == shown)
            .ok_or_else(|| Refusal::Changed.into())
    }

    /// Keeps in these minutes what the user did to `draft`, the draft they
    /// replace (#227). The draft was there to read and tick while these were
    /// written, so nothing done to it is lost:
    ///
    /// - a task ticked off, changed or taken out is found here by the same
    ///   words and owner, or else by a line both rest on and words alike
    ///   (the draft and the minutes word the same task differently), and is
    ///   ticked, given the user's words, or taken out here;
    /// - a doubt settled, in any section, is found the same way and settled
    ///   here when the line reads as the user settled it (its owner and due
    ///   too); told otherwise, it is put to the user again;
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
        let mut taken: HashSet<(usize, usize)> = HashSet::new();
        let mut take_out: Vec<(usize, usize)> = Vec::new();
        let mut keep: Vec<(&MinutesSection, Entry, bool)> = Vec::new();
        for (section, old, gone) in touched {
            if old.added {
                keep.push((section, old.clone(), gone));
                continue;
            }
            let mut words = vec![bare(&old.text)];
            if let Some(original) = &old.original {
                words.push(bare(original));
            }
            let old_times: HashSet<u64> = old.sources.iter().map(|s| s.ms).collect();
            let mut best: Option<((usize, usize), f32)> = None;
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
                    if taken.contains(&(at, index)) {
                        continue;
                    }
                    let same =
                        bare(&new.owner) == bare(&old.owner) && words.contains(&bare(&new.text));
                    let alike = checks::likeness(&old.text, &new.text).max(
                        old.original
                            .as_deref()
                            .map_or(0.0, |original| checks::likeness(original, &new.text)),
                    );
                    let shares_a_line = new.sources.iter().any(|s| old_times.contains(&s.ms));
                    let score = if same {
                        2.0
                    } else if shares_a_line && alike >= DRAFT_ALIKE {
                        alike
                    } else {
                        continue;
                    };
                    if best.is_none_or(|(_, b)| score > b) {
                        best = Some(((at, index), score));
                    }
                }
            }
            match best {
                Some((at, _)) => {
                    taken.insert(at);
                    let new = &mut self.sections[at.0].entries[at.1];
                    new.done |= old.done;
                    let written = new.text.clone();
                    if old.original.is_some() && bare(&old.text) != bare(&new.text) {
                        new.rewrite(&old.text);
                    }
                    if old.settled.is_some() && new.needs_check() && new.says_the_same(old) {
                        new.settled = Some(written);
                    }
                    if gone {
                        take_out.push(at);
                    }
                }
                None => keep.push((section, old.clone(), gone)),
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
            // The checker never saw it: not counted as checked.
            let mut entry = entry;
            if !entry.added && !entry.reasons.contains(&CheckReason::Unchecked) {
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

        // Right as it stands, and right in the user's words.
        minutes
            .settle_check("decisions", 0, "바닥은 마루", None)
            .unwrap();
        minutes
            .settle_check("our_tasks", 0, "견적서 보내기", Some("견적서 두 장 보내기"))
            .unwrap();
        assert_eq!((minutes.to_check, minutes.verified), (1, 2));
        let task = &minutes.sections[0].entries[0];
        assert_eq!(task.text, "견적서 두 장 보내기");
        assert_eq!(task.original.as_deref(), Some("견적서 보내기"));
        // What was doubted stays on record.
        assert_eq!(task.reasons, [CheckReason::UnsureSpeech]);

        // Refused, settling nothing: another line there by now, no words, a
        // line nobody doubted.
        let now = minutes.clone();
        for (section, shown, text) in [
            ("decisions", "바닥은 타일", None),
            ("decisions", "벽은 흰색", Some("  ")),
            ("nowhere", "벽은 흰색", None),
        ] {
            assert!(minutes.settle_check(section, 1, shown, text).is_err());
        }
        let mut plain = tasks_and_decisions(vec![Entry::added("전화하기")], vec![]);
        assert!(plain
            .settle_check("our_tasks", 0, "전화하기", None)
            .is_err());
        assert_eq!(minutes, now);

        // Both put back: everything is as it was.
        minutes.reopen_check("decisions", 0, "바닥은 마루").unwrap();
        minutes
            .reopen_check("our_tasks", 0, "견적서 두 장 보내기")
            .unwrap();
        assert_eq!(minutes, before);

        // Words given after it was settled are not taken away with it.
        let entry = &mut minutes.sections[0].entries[0];
        entry.settle(None);
        entry.settle(Some("견적서를 월요일에 보내기"));
        minutes
            .reopen_check("our_tasks", 0, "견적서를 월요일에 보내기")
            .unwrap();
        assert_eq!(
            minutes.sections[0].entries[0].text,
            "견적서를 월요일에 보내기"
        );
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
            ],
        );
        let mut new = tasks_and_decisions(
            // The same words, given to someone else: not what was settled.
            vec![doubted("도면 보내기", 1_000)],
            vec![
                // The same but for a full stop.
                doubted("바닥은 마루.", 2_000),
                // Told otherwise.
                doubted("문은 밝은 흰색", 3_000),
                // The words the user put right, wrong again.
                doubted("줄눈은 회색", 4_000),
                // Told twice: one answer settles one.
                doubted("바닥은 마루", 9_000),
            ],
        );
        new.carry_settled(&old);
        let left = |minutes: &Minutes| -> Vec<bool> {
            minutes
                .sections
                .iter()
                .flat_map(|s| s.entries.iter().map(Entry::needs_check))
                .collect()
        };
        assert_eq!(left(&new), [true, false, true, true, true]);
        assert_eq!((new.to_check, new.verified), (4, 1));

        // The same words under another heading say another thing.
        let mut elsewhere = tasks_and_decisions(vec![], vec![doubted("바닥은 마루", 2_000)]);
        elsewhere.sections[1].key = "open".into();
        elsewhere.carry_settled(&old);
        assert_eq!(elsewhere.to_check, 1);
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
            ],
        );
        draft.draft = true;
        for (section, index, shown, text) in [
            ("our_tasks", 0, "견적서 보내기", Some("견적서 두 장 보내기")),
            ("decisions", 0, "바닥은 마루", None),
            ("decisions", 1, "벽은 흰색 무광 페인트", None),
            ("decisions", 2, "창문은 그대로", None),
        ] {
            draft.settle_check(section, index, shown, text).unwrap();
        }
        let mut minutes = tasks_and_decisions(
            vec![doubted("견적서 보내기", 1_000)],
            vec![
                doubted("바닥은 마루", 2_000),
                // The same line in other words: asked again, not guessed at.
                doubted("벽은 흰색 유광 페인트", 3_000),
                doubted("조명은 네 개", 5_000),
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
                // Not among the minutes: kept as the user left it.
                ("창문은 그대로", false),
            ]
        );
        assert_eq!(minutes.to_check, 2);

        // With no such heading in the minutes, it is made, tasks first.
        let mut bare = tasks_and_decisions(vec![], vec![]);
        bare.sections.remove(1);
        bare.carry_from_draft(&draft);
        assert_eq!(bare.sections[1].kind, SectionKind::Items);
        assert_eq!(bare.to_check, 0);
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
