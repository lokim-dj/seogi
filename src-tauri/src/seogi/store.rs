//! Meetings on disk.
//!
//! Every meeting is a folder in the library, named `2026-11-24 1400 제목`.
//! It holds the original recording (never changed), `회의록.md`, `전사.txt`,
//! `원본정보.json`, and `meeting.json`, which is the app's own record of the
//! meeting: its state, transcript and minutes. The folders are the truth;
//! the app keeps nothing about a meeting anywhere else, so a library can be
//! moved, synced or backed up as plain files.
//!
//! What the user changes is kept in `meeting.json` too: a task ticked off,
//! a speaker's name, a task changed, taken out or added (`Entry::original`,
//! `Entry::added`, `MinutesSection::removed`), a transcript line fixed
//! (`Segment::edited`), a misheard word fixed (`Segment::fixes`, also how
//! the vocabulary's own corrections are kept). New fields are only ever added, each with
//! `#[serde(default)]`, so a record saved by an older version still reads;
//! nothing denies fields it does not know, so an older version reads a
//! newer record too (and drops what it does not know if it saves it). The
//! words as transcribed stay in `Segment::text` and in `전사.txt`; the
//! minutes, `회의록.md` and searching read the user's words.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Datelike, Local, TimeZone};
use log::warn;
use serde::{Deserialize, Serialize};
use specta::Type;

use super::minutes::{Entry, Minutes, MinutesSection};
use super::pipeline::Stats;
use super::polish::Polish;
use super::render::{self, Header};
use super::templates::{SectionKind, OPEN_SECTION};
use super::transcript::Transcript;

/// The app's record of a meeting, inside its folder.
pub const RECORD_NAME: &str = "meeting.json";
pub const MINUTES_NAME: &str = "회의록.md";
pub const TRANSCRIPT_NAME: &str = "전사.txt";
/// The file an in-app recording is written to.
pub const RECORDING_NAME: &str = "녹음.wav";

/// The name an original arriving is kept under in its meeting's folder: its
/// own, unless the app writes a file of that name there (a transcript from
/// another app called `전사.txt` would be written over), then with `원본 `
/// in front. Compared as a Mac or Windows disk would, letter case and the
/// way Korean letters are put together aside.
pub fn kept_name(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let key = |name: &str| name.nfc().collect::<String>().to_lowercase();
    let own = [
        RECORD_NAME,
        MINUTES_NAME,
        TRANSCRIPT_NAME,
        super::evidence::SIDECAR_NAME,
    ];
    if own.iter().any(|own| key(own) == key(name)) {
        format!("원본 {name}")
    } else {
        name.to_string()
    }
}

/// A file the user saves into a meeting's folder from the minutes (#241):
/// the meeting report and the one-page summary as a picture or a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved {
    /// 회의 보고서.pdf
    Report,
    /// 한 장 요약.png
    CardPng,
    /// 한 장 요약.pdf
    CardPdf,
}

impl Saved {
    /// Every kind, in the order a rename goes through them.
    pub const ALL: [Saved; 3] = [Saved::Report, Saved::CardPng, Saved::CardPdf];

    /// The end of the file's name, and its whole name before #241.
    pub fn tail(self) -> &'static str {
        match self {
            Saved::Report => "회의 보고서.pdf",
            Saved::CardPng => "한 장 요약.png",
            Saved::CardPdf => "한 장 요약.pdf",
        }
    }

    /// The file's name for a meeting called `title`: the name in front,
    /// cleaned as a folder's is (characters Mac or Windows refuse, a long
    /// name cut), so the tail always stays whole. Without a name, the tail.
    pub fn name(self, title: &str) -> String {
        let title = safe_name(title);
        if title.is_empty() {
            self.tail().to_string()
        } else {
            format!("{title} {}", self.tail())
        }
    }

    /// The files of this kind in `folder` that Seogi wrote, the newest
    /// first: the old fixed name, or the name made from one of `titles`
    /// (the meeting's names now and before). A file the user put there with
    /// some other name is never one, nor `recording`, the meeting's
    /// original. Compared as a Mac or Windows disk compares names.
    pub fn find(self, folder: &Path, titles: &[&str], recording: &str) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return Vec::new();
        };
        let mut names = vec![name_key(self.tail())];
        names.extend(titles.iter().map(|title| name_key(&self.name(title))));
        let recording = name_key(recording);
        let mut found: Vec<(std::time::SystemTime, PathBuf)> = entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter(|entry| {
                let name = name_key(&entry.file_name().to_string_lossy());
                name != recording && names.contains(&name)
            })
            .map(|entry| {
                let at = entry
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                (at, entry.path())
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        found.into_iter().map(|(_, path)| path).collect()
    }

    /// Writes this kind of file for the meeting `title` into `folder`, and
    /// removes the one saved before under the old fixed name or the name
    /// the folder still carries, so one of each kind is left. Returns where
    /// it was written.
    pub fn write(
        self,
        folder: &Path,
        title: &str,
        recording: &str,
        bytes: &[u8],
    ) -> Result<PathBuf> {
        let path = folder.join(self.name(title));
        write_atomically(&path, bytes)?;
        let before = folder_title(folder).unwrap_or_default();
        for old in self.find(folder, &[title, &before], recording) {
            // The file just written, as the disk names it back, stays.
            if !same_name(&old, &path) {
                if let Err(e) = std::fs::remove_file(&old) {
                    warn!("Could not remove a saved file's earlier copy ({e})");
                }
            }
        }
        Ok(path)
    }

    /// Gives the saved files in `folder` the meeting's new name `title`
    /// when it changes (#238): the newest of each kind under the old fixed
    /// name or one of `former` takes it, unless a file already has it. A
    /// file that cannot be renamed keeps its name; it is still found.
    pub fn rename_all(folder: &Path, former: &[&str], title: &str, recording: &str) {
        for kind in Self::ALL {
            let wanted = folder.join(kind.name(title));
            let newest = kind.find(folder, former, recording).into_iter().next();
            let Some(newest) = newest else {
                continue;
            };
            if same_name(&newest, &wanted) || wanted.exists() {
                continue;
            }
            if let Err(e) = std::fs::rename(&newest, &wanted) {
                warn!("Could not rename a saved file ({e})");
            }
        }
    }
}

/// When the meeting in `folder` was, for the logs, which leave its name out.
fn when(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    name.chars().take("2026-11-24 1400".len()).collect()
}

/// The meeting's name in its folder's name (`2026-11-24 1400 제목 (2)` →
/// `제목`), what the saved files were named after when the folder was;
/// none when the folder carries no name.
pub fn folder_title(folder: &Path) -> Option<String> {
    let name = folder.file_name()?.to_string_lossy().into_owned();
    let rest = match name.strip_prefix("녹음 ") {
        Some(rest) => rest.to_string(),
        None => {
            let mut parts = name.splitn(3, ' ');
            let (day, time) = (parts.next()?, parts.next()?);
            let stamped = day.len() == 10
                && day.chars().all(|c| c.is_ascii_digit() || c == '-')
                && time.len() == 4
                && time.chars().all(|c| c.is_ascii_digit());
            if !stamped {
                return None;
            }
            parts.next()?.to_string()
        }
    };
    // " (2)" after a name another folder had.
    let spaced = format!(" {rest}");
    let rest = match spaced.rsplit_once(" (") {
        Some((head, number))
            if number
                .strip_suffix(')')
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) =>
        {
            head.trim_start().to_string()
        }
        _ => rest,
    };
    (!rest.is_empty()).then_some(rest)
}

/// A line for the log without the names of meetings: a meeting's folder is
/// written by its time alone, and what is in it by its kind ("2026-11-24 1400
/// ….json"), whatever error the path came with. The log is what a user sends
/// when something is wrong, and a meeting is found by its time or id.
pub fn without_titles(line: &str) -> String {
    use std::sync::LazyLock;
    static NAMED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(\d{4}-\d{2}-\d{2} \d{4}) [^:\r\n]*?(\.(?:json|md|txt|pdf|png|wav|m4a|mp3|mp4|aac|flac|ogg|opus|webm|3gp|amr|wma|aiff?)\b|[:\r\n]|$)",
        )
        .expect("a valid pattern")
    });
    NAMED.replace_all(line, "$1 …$2").into_owned()
}

/// A file's name as a Mac or Windows disk compares it: letter case and the
/// way Korean letters are put together aside.
fn name_key(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    name.nfc().collect::<String>().to_lowercase()
}

/// Whether two files in one folder have the same name, as a Mac or Windows
/// disk compares them: letter case and the way Korean letters are put
/// together aside.
fn same_name(a: &Path, b: &Path) -> bool {
    let key = |path: &Path| {
        path.file_name()
            .map(|name| name_key(&name.to_string_lossy()))
    };
    key(a) == key(b)
}

/// How a recording came to the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Recorded in the app.
    Recorded,
    /// Brought in by hand.
    Imported,
    /// Picked up from a watched folder.
    Watched,
    /// Recorded on the phone and brought in from the user's Drive.
    Phone,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Recorded => "recorded",
            Origin::Imported => "imported",
            Origin::Watched => "watched",
            Origin::Phone => "phone",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Being recorded in the app right now.
    Recording,
    /// Waiting its turn to be processed.
    Queued,
    /// Being transcribed or written up; `stage` and `percent` say how far.
    Working,
    /// Transcribed, and the minutes are still to come: the summary model
    /// could not be reached and will be tried again.
    Transcribed,
    /// The minutes are written.
    Done,
    /// It could not be processed; `error` says why.
    Failed,
}

/// The calendar event a meeting was matched to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct EventRef {
    pub uid: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

/// A stretch of a meeting the microphone did not hear: it went away
/// `at_ms` into the recording and came back `gap_ms` later. Nothing was
/// written for it, so the recording goes straight on from that moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct Meeting {
    pub id: String,
    pub title: String,
    /// Whether nobody chose the title: the minutes may then replace it with
    /// one taken from what was said.
    #[serde(default)]
    pub title_is_auto: bool,
    /// When the recording started, in milliseconds since 1970 UTC.
    pub started_at_ms: i64,
    /// Where `started_at_ms` comes from: `recorder` (recorded here),
    /// `file_name` (a time in the imported file's name), `file_metadata`
    /// (a time the recorder wrote inside the file), `file_modified`
    /// (the file's modification time, not yet corrected) or
    /// `file_modified_minus_length` (that time less the recording's length)
    /// or `text_header` (the time another app wrote above a transcript
    /// brought in).
    #[serde(default)]
    pub time_source: String,
    pub duration_ms: u64,
    pub origin: Origin,
    /// The original recording's file name, in the meeting's folder; for a
    /// meeting brought in as another app's transcript (#216), that `.txt`.
    pub audio_file: String,
    /// Where an imported or watched file came from.
    #[serde(default)]
    pub source_path: String,
    #[serde(default)]
    pub sha256: String,
    pub status: Status,
    /// What is being done to it while `Working`: `detecting_speech`,
    /// `diarizing`, `transcribing`, `writing_minutes`.
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub percent: u8,
    /// Why it is not done, as a short code the screen has words for:
    /// `cannot_decode`, `speech_model`, `speech_model_missing`,
    /// `summary_model`, `summary_model_refused`, `summary_limit`,
    /// `summary_cut_off`, `summary_login`, `summary_key`, `summary_credit`,
    /// `summary_rate_limit`, `summary_offline`, `summary_unavailable`,
    /// `summary_codex_old`, `no_speech`, `too_short`.
    /// Minutes that failed keep theirs; with `retry_at_ms` 0 nothing
    /// tries them again.
    #[serde(default)]
    pub error: String,
    /// The error as the failing part reported it, for the log and for help.
    #[serde(default)]
    pub error_detail: String,
    /// How many times transcription has been tried.
    #[serde(default)]
    pub attempts: u32,
    /// How many times writing the minutes has been tried.
    #[serde(default)]
    pub minutes_attempts: u32,
    /// When it joined the queue; the queue is worked in this order.
    #[serde(default)]
    pub queued_at_ms: i64,
    /// When it is next tried again after a failure; 0 when it is not waiting.
    #[serde(default)]
    pub retry_at_ms: i64,
    /// The minutes template chosen for it by a rule or the user; empty lets
    /// the content decide.
    #[serde(default)]
    pub template_id: String,
    #[serde(default)]
    pub people: Vec<String>,
    #[serde(default)]
    pub place: String,
    /// The customer, for a consultation: who the recording is about.
    #[serde(default)]
    pub customer: String,
    /// What the user wrote about this meeting beforehand (or before it is
    /// done again): what it is about, what to listen for.
    #[serde(default)]
    pub note: String,
    /// Names and words for this meeting only: picked from its documents or
    /// added by hand. With the vocabulary (which is for every meeting) they
    /// steer the speech model and the minutes.
    #[serde(default)]
    pub terms: Vec<String>,
    /// Times "중요 표시" was pressed, in milliseconds into the recording.
    #[serde(default)]
    pub marks_ms: Vec<u64>,
    /// What the user wrote beside each mark, in the order of `marks_ms`.
    #[serde(default)]
    pub mark_notes: Vec<String>,
    #[serde(default)]
    pub event: Option<EventRef>,
    /// The microphone, for a recording made in the app.
    #[serde(default)]
    pub device: String,
    /// Where the microphone went away while this was being recorded (a
    /// laptop's lid closed, a headset dropped) and came back, in the order
    /// they happened. The recording itself holds only what was heard.
    #[serde(default)]
    pub gaps: Vec<Gap>,
    /// Set when a recording made here did not end as it should have:
    /// `app_stopped`, `microphone_lost` or `file_incomplete`. It stays with
    /// the meeting and is stated in the minutes and the evidence record.
    #[serde(default)]
    pub capture_note: String,
    #[serde(default)]
    pub transcript: Option<Transcript>,
    #[serde(default)]
    pub stats: Option<Stats>,
    /// The minutes, one per template they were written with; the first is
    /// the one shown by default and saved as `회의록.md`.
    #[serde(default)]
    pub minutes: Vec<Minutes>,
    /// The user asked for the minutes to be written again. The ones there
    /// are stay, on the screen and on disk, until the new ones are written
    /// (#157). Not written while unset, so a record that asks for nothing
    /// reads as it always did.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rewrite_minutes: bool,
    /// How long writing the minutes took, and the whole of the processing.
    #[serde(default)]
    pub minutes_ms: u64,
    #[serde(default)]
    pub total_ms: u64,
    /// The transcript polished for reading, when the user turned polishing
    /// on (#108). A layer beside the transcript: `transcript` and
    /// `전사.txt` stay as transcribed, and the minutes do not read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polish: Option<Polish>,
}

/// The most places a search gives for one meeting; `Found::total` counts
/// them all.
pub const FOUND_PLACES: usize = 5;

/// What part of a meeting some words were found in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum FoundIn {
    Title,
    /// The one-line summary, where the minutes have no story.
    Summary,
    /// A part of the story; `index` says which.
    Story,
    /// A line of the minutes; `section` and `index` say which.
    Entry,
    /// A line of the transcript; `index` says which, `ms` when it was said.
    Transcript,
    /// The people at the meeting.
    People,
}

/// One place a search found its words: the whole line they are in, and
/// enough to find that line again on the screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct FoundPlace {
    pub kind: FoundIn,
    pub text: String,
    /// The minutes section's key, for an entry; empty otherwise.
    pub section: String,
    pub index: u32,
    /// When it was said, for a transcript line.
    pub ms: Option<u64>,
}

/// A meeting a search found, and where in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct Found {
    pub id: String,
    /// In the order the minutes screen shows them; at most `FOUND_PLACES`.
    pub places: Vec<FoundPlace>,
    /// How many places there are in all.
    pub total: u32,
}

/// `text` with Korean letters put together into syllables (NFC).
fn nfc(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    text.nfc().collect()
}

/// What a list of meetings shows of one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct MeetingSummary {
    pub id: String,
    pub title: String,
    pub started_at_ms: i64,
    pub duration_ms: u64,
    pub origin: Origin,
    pub status: Status,
    pub stage: String,
    pub percent: u8,
    /// Requests of the stage done, and of how many, while minutes are
    /// written (#227); 0 of 0 when the stage does not count.
    #[serde(default)]
    pub step: u32,
    #[serde(default)]
    pub steps: u32,
    pub error: String,
    /// The template the minutes were written with: `고객 상담`.
    pub kind: String,
    /// That template's id, or the one chosen for it before the minutes.
    pub template_id: String,
    pub summary: String,
    /// Tasks in the minutes.
    pub actions: u32,
    /// Entries the checks found nothing to doubt in, or whose doubt the user
    /// settled.
    pub verified: u32,
    /// Entries marked for a look, and things the meeting left unsettled.
    pub to_check: u32,
    /// Tasks ticked off.
    pub done: u32,
    pub speakers: u32,
    pub folder: String,
    /// When it is next tried again after a failure; 0 when it is not
    /// waiting. Transcribed with an error and 0: the minutes stopped.
    #[serde(default)]
    pub retry_at_ms: i64,
}

impl Meeting {
    /// A meeting that has just arrived and has had nothing done to it.
    pub fn new(started_at_ms: i64, origin: Origin, audio_file: &str) -> Self {
        Self {
            id: new_id(started_at_ms),
            title: String::new(),
            title_is_auto: true,
            started_at_ms,
            time_source: String::new(),
            duration_ms: 0,
            origin,
            audio_file: audio_file.to_string(),
            source_path: String::new(),
            sha256: String::new(),
            status: Status::Queued,
            stage: String::new(),
            percent: 0,
            error: String::new(),
            error_detail: String::new(),
            attempts: 0,
            minutes_attempts: 0,
            queued_at_ms: 0,
            retry_at_ms: 0,
            template_id: String::new(),
            people: Vec::new(),
            place: String::new(),
            customer: String::new(),
            note: String::new(),
            terms: Vec::new(),
            marks_ms: Vec::new(),
            mark_notes: Vec::new(),
            event: None,
            device: String::new(),
            gaps: Vec::new(),
            capture_note: String::new(),
            transcript: None,
            stats: None,
            minutes: Vec::new(),
            rewrite_minutes: false,
            minutes_ms: 0,
            total_ms: 0,
            polish: None,
        }
    }

    /// Where the mark made at `at_ms` is in the list now. The screen says
    /// both the place it last showed and the moment: when a mark before it
    /// has gone since, the places have moved up, so the mark is the one of
    /// that moment nearest at or before the place shown. Two marks may
    /// share a moment (the clock stands still while the microphone is
    /// away), and then the place tells them apart.
    pub fn mark_place(&self, shown: usize, at_ms: u64) -> Option<usize> {
        let mut before = None;
        let mut after = None;
        for (place, _) in self
            .marks_ms
            .iter()
            .enumerate()
            .filter(|(_, &at)| at == at_ms)
        {
            if place <= shown {
                before = Some(place);
            } else if after.is_none() {
                after = Some(place);
            }
        }
        before.or(after)
    }

    /// Takes back the mark made at this moment (see `mark_place`), with the
    /// note beside it. Whether there was one.
    pub fn take_mark(&mut self, shown: usize, at_ms: u64) -> bool {
        let Some(place) = self.mark_place(shown, at_ms) else {
            return false;
        };
        self.marks_ms.remove(place);
        // The notes may be fewer than the marks: a mark nobody wrote beside
        // has no entry yet.
        if place < self.mark_notes.len() {
            self.mark_notes.remove(place);
        }
        true
    }

    /// Whether the meeting has a recording. One brought in as another app's
    /// transcript (#216) has only that text: nothing to play or to
    /// transcribe again.
    pub fn has_recording(&self) -> bool {
        !super::text_in::is_text(Path::new(&self.audio_file))
    }

    /// Whether minutes are to be written: there are none yet, only a draft
    /// of them (#227), or the user asked for new ones.
    pub fn wants_minutes(&self) -> bool {
        self.minutes.is_empty() || self.rewrite_minutes || self.has_draft()
    }

    /// Whether the minutes shown are a draft, waiting to be replaced by
    /// minutes checked line by line (#227).
    pub fn has_draft(&self) -> bool {
        self.minutes.first().is_some_and(|minutes| minutes.draft)
    }

    /// Shows a draft where the minutes go, while they are written. Minutes
    /// already there are not replaced by a draft (old ones being written
    /// again); an earlier draft is, as the meeting is read part by part,
    /// with what the user did to it kept ([`Minutes::carry_from_draft`]).
    /// Returns whether it was put in.
    pub fn show_draft(&mut self, mut draft: Minutes) -> bool {
        match self.minutes.first() {
            None => {}
            Some(old) if old.draft => {
                draft.carry_from_draft(old);
                draft.verified = 0;
            }
            Some(_) => return false,
        }
        self.minutes = vec![draft];
        true
    }

    /// Asks for the minutes to be written again. The ones there are stay
    /// until [`take_minutes`](Self::take_minutes) puts the new ones in
    /// their place, so a rewrite that fails or waits leaves them be.
    pub fn ask_for_new_minutes(&mut self) {
        self.rewrite_minutes = true;
    }

    /// Puts newly written minutes in place of the old ones, if any. A task
    /// the user ticked off stays ticked when the new minutes have the same
    /// task ([`Minutes::carry_done`]), and a doubt they settled stays settled
    /// the same way ([`Minutes::carry_settled`]); what the user did to a draft is kept
    /// as a whole ([`Minutes::carry_from_draft`]).
    pub fn take_minutes(&mut self, mut minutes: Minutes) {
        match self.minutes.first() {
            Some(old) if old.draft => minutes.carry_from_draft(old),
            Some(old) => {
                minutes.carry_done(old);
                minutes.carry_settled(old);
            }
            None => {}
        }
        self.minutes = vec![minutes];
        self.rewrite_minutes = false;
    }

    pub fn summary(&self, folder: &Path) -> MeetingSummary {
        let minutes = self.minutes.first();
        MeetingSummary {
            id: self.id.clone(),
            title: self.title.clone(),
            started_at_ms: self.started_at_ms,
            duration_ms: self.duration_ms,
            origin: self.origin,
            status: self.status,
            stage: self.stage.clone(),
            percent: self.percent,
            step: 0,
            steps: 0,
            error: self.error.clone(),
            kind: minutes.map_or(String::new(), |m| m.template_name.clone()),
            template_id: minutes
                .map_or_else(|| self.template_id.clone(), |m| m.template_id.clone()),
            summary: minutes.map_or(String::new(), |m| m.summary.clone()),
            actions: minutes.map_or(0, |m| {
                m.sections
                    .iter()
                    .filter(|s| s.kind == super::templates::SectionKind::Actions)
                    .map(|s| s.entries.len() as u32)
                    .sum()
            }),
            verified: minutes.map_or(0, |m| m.verified),
            // Only what is worth a listen; what was left unsettled is part
            // of the minutes, not something to check.
            to_check: minutes.map_or(0, |m| m.to_check),
            done: minutes.map_or(0, |m| {
                m.sections
                    .iter()
                    .filter(|s| s.kind == super::templates::SectionKind::Actions)
                    .map(|s| s.entries.iter().filter(|e| e.done).count() as u32)
                    .sum()
            }),
            speakers: self
                .transcript
                .as_ref()
                .map_or(0, |t| t.speakers.len() as u32),
            folder: folder.display().to_string(),
            retry_at_ms: self.retry_at_ms,
        }
    }

    /// Where `words` are in the meeting as its minutes screen shows it: the
    /// title, the tasks, the story (or the one-line summary when there is
    /// none), the other sections, the transcript lines, the people. `None`
    /// when they are nowhere. Case does not matter.
    pub fn found(&self, words: &str) -> Option<Found> {
        // One way of writing Korean: syllables typed on one computer and
        // letters saved apart on another are the same words.
        let words = nfc(words.trim()).to_lowercase();
        if words.is_empty() {
            return None;
        }
        let has = |text: &str| nfc(text).to_lowercase().contains(&words);
        // A task found by who does it shows who, as the minutes line does.
        let line = |entry: &Entry| {
            if has(&entry.text) {
                entry.text.clone()
            } else {
                format!("{} {}", entry.owner, entry.text)
            }
        };
        let mut places = Vec::new();
        let mut add = |kind, text: &str, section: &str, index: usize, ms| {
            places.push(FoundPlace {
                kind,
                text: nfc(text),
                section: section.to_string(),
                index: index as u32,
                ms,
            });
        };
        if has(&self.title) {
            add(FoundIn::Title, &self.title, "", 0, None);
        }
        if let Some(minutes) = self.minutes.first() {
            let entries = |section: &MinutesSection, add: &mut dyn FnMut(&Entry, usize)| {
                for (index, entry) in section.entries.iter().enumerate() {
                    if has(&entry.text) || has(&entry.owner) {
                        add(entry, index);
                    }
                }
            };
            let tasks = minutes
                .sections
                .iter()
                .filter(|s| s.kind == SectionKind::Actions);
            for section in tasks {
                entries(section, &mut |entry, index| {
                    add(FoundIn::Entry, &line(entry), &section.key, index, None)
                });
            }
            for (index, part) in minutes.story.iter().enumerate() {
                if has(&part.text) {
                    add(FoundIn::Story, &part.text, "", index, None);
                } else if has(&part.title) {
                    let text = format!("{} · {}", part.title, part.text);
                    add(FoundIn::Story, &text, "", index, None);
                }
            }
            // The screen shows the summary only where there is no story.
            if minutes.story.is_empty() && has(&minutes.summary) {
                add(FoundIn::Summary, &minutes.summary, "", 0, None);
            }
            // The rest as the screen folds them, the unsettled last.
            let rest = minutes
                .sections
                .iter()
                .filter(|s| s.kind != SectionKind::Actions && s.key != OPEN_SECTION)
                .chain(
                    minutes
                        .sections
                        .iter()
                        .filter(|s| s.kind != SectionKind::Actions && s.key == OPEN_SECTION),
                );
            for section in rest {
                entries(section, &mut |entry, index| {
                    add(FoundIn::Entry, &line(entry), &section.key, index, None)
                });
            }
        }
        if let Some(transcript) = &self.transcript {
            for (index, segment) in transcript.segments.iter().enumerate() {
                if has(segment.said()) {
                    add(
                        FoundIn::Transcript,
                        segment.said(),
                        "",
                        index,
                        Some(segment.start_ms),
                    );
                }
            }
        }
        let people = self.people.join(", ");
        if has(&people) {
            add(FoundIn::People, &people, "", 0, None);
        }
        if places.is_empty() {
            return None;
        }
        let total = places.len() as u32;
        places.truncate(FOUND_PLACES);
        Some(Found {
            id: self.id.clone(),
            places,
            total,
        })
    }

    /// When it was recorded, as the minutes show it: `2026-11-24 (화) 14:00`.
    pub fn recorded_at(&self) -> String {
        local(self.started_at_ms).map_or(String::new(), |time| {
            const WEEKDAYS: [&str; 7] = ["월", "화", "수", "목", "금", "토", "일"];
            format!(
                "{} ({}) {}",
                time.format("%Y-%m-%d"),
                WEEKDAYS[time.weekday().num_days_from_monday() as usize],
                time.format("%H:%M")
            )
        })
    }

    /// The day it was recorded, for the summary model to read dates against.
    /// What the user told about this meeting, for the minutes' writer: the
    /// place, their note and this meeting's words. Empty when nothing.
    pub fn context(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        if !self.place.is_empty() {
            lines.push(format!("현장·장소: {}", self.place));
        }
        if !self.terms.is_empty() {
            lines.push(format!(
                "이 회의에 나오는 이름·용어: {}",
                self.terms.join(", ")
            ));
        }
        if !self.note.is_empty() {
            lines.push(format!("회의 메모: {}", self.note));
        }
        lines.join("\n")
    }

    /// Whether the meeting is with a customer: one is named, or it is
    /// written as a consultation.
    pub fn with_customer(&self) -> bool {
        !self.customer.trim().is_empty() || self.template_id == "consult"
    }

    /// Minutes after its event began that a recording may start without
    /// having missed anything worth saying.
    const LATE_AFTER_MS: i64 = 3 * 60_000;

    /// How many whole minutes after its calendar event began the recording
    /// started: 0 when there is no event, the recording began in time (or
    /// before), or after the event was over (then it is not that event's
    /// start that was missed).
    pub fn late_minutes(&self) -> u32 {
        let Some(event) = &self.event else {
            return 0;
        };
        let late = self.started_at_ms - event.start_ms;
        if late < Self::LATE_AFTER_MS || self.started_at_ms >= event.end_ms {
            return 0;
        }
        (late / 60_000) as u32
    }

    pub fn recorded_on(&self) -> String {
        local(self.started_at_ms).map_or(String::new(), |time| {
            const WEEKDAYS: [&str; 7] = ["월", "화", "수", "목", "금", "토", "일"];
            format!(
                "{} {}요일",
                time.format("%Y-%m-%d"),
                WEEKDAYS[time.weekday().num_days_from_monday() as usize]
            )
        })
    }
}

fn local(ms: i64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}

/// The time a recorder wrote into a file's name, as most phone and desktop
/// recorders do: `20261124_140012`, `2026-11-24 14-00-12`, `261124_140012`,
/// or this app's own `2026-11-24 1400 제목`. `None` when the name has none,
/// or what looks like one is not a real date.
pub fn time_in_name(name: &str) -> Option<i64> {
    date_in_name(name).map(|(at, _)| at)
}

/// The time a recorder wrote into a name and where in the name it was
/// written. The one rule both for the meeting's start ([`time_in_name`]) and
/// for what is taken out of the title ([`title_in_name`]), so a date that
/// gave the start is never left in the title for the folder to repeat.
fn date_in_name(name: &str) -> Option<(i64, std::ops::Range<usize>)> {
    use regex::Regex;
    use std::sync::LazyLock;
    static FULL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(20\d{2})[-_. ]?(\d{2})[-_. ]?(\d{2})[-_ T]+(\d{2})[-_.:시 ]?(\d{2})(?:[-_.:분]?(\d{2}))?(?:[^\p{L}\d]|[분초]|$)",
        )
        .expect("a valid pattern")
    });
    static SHORT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|\D)(\d{2})(\d{2})(\d{2})[-_ ](\d{2})(\d{2})(\d{2})(?:\D|$)")
            .expect("a valid pattern")
    });
    // The phone's own form first. In every form a title that starts with a
    // number ("12월 계획") must not be read as the seconds, so seconds never
    // follow the minutes after a space: they would be cut out of the title.
    // Nor as the hour and minutes ("2026년 계획" after a bare date): the
    // last number read must not run on into a word or another digit.
    if let Some((at, rest)) = dated_prefix(name) {
        return Some((at, 0..name.len() - rest.len()));
    }
    let number = |captures: &regex::Captures<'_>, index: usize| -> Option<u32> {
        captures.get(index).and_then(|m| m.as_str().parse().ok())
    };
    let (year, captures) = match FULL.captures(name) {
        Some(captures) => (number(&captures, 1)? as i32, captures),
        None => {
            let captures = SHORT.captures(name)?;
            (2000 + number(&captures, 1)? as i32, captures)
        }
    };
    // From the year to the last number read, without the edges SHORT looks at.
    let first = captures.get(1)?.start();
    let last = (1..=6)
        .filter_map(|index| captures.get(index))
        .map(|m| m.end())
        .max()?;
    let time = Local
        .with_ymd_and_hms(
            year,
            number(&captures, 2)?,
            number(&captures, 3)?,
            number(&captures, 4)?,
            number(&captures, 5)?,
            number(&captures, 6).unwrap_or(0),
        )
        .single()?;
    // A "time" in the future is a number that only looks like one.
    let latest = Local::now() + chrono::Duration::days(1);
    (time <= latest).then(|| (time.timestamp_millis(), first..last))
}

/// The start time in front of a name the way the phone (and this app's own
/// folders) write it, `2026-11-24 1400 제목`, and what follows it. `None`
/// unless the name starts exactly so and the date is a real one that has
/// happened.
fn dated_prefix(name: &str) -> Option<(i64, &str)> {
    use regex::Regex;
    use std::sync::LazyLock;
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(20\d{2})-(\d{2})-(\d{2}) (\d{2})(\d{2}) ").expect("a valid pattern")
    });
    let captures = PREFIX.captures(name)?;
    let number = |index: usize| -> Option<u32> { captures.get(index)?.as_str().parse().ok() };
    let time = Local
        .with_ymd_and_hms(
            number(1)? as i32,
            number(2)?,
            number(3)?,
            number(4)?,
            number(5)?,
            0,
        )
        .single()?;
    let latest = Local::now() + chrono::Duration::days(1);
    let rest = &name[captures.get(0)?.end()..];
    (time <= latest).then(|| (time.timestamp_millis(), rest))
}

/// The title a person gave a file by naming it, or nothing when the name is
/// only what a recorder made up (a date, a counter, "녹음", "Recording").
/// The start time the name gave, in whatever form and wherever it stands, is
/// not part of the title: the meeting's folder puts it in front again.
pub fn title_in_name(stem: &str) -> String {
    use regex::Regex;
    use std::sync::LazyLock;
    static NOISE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)20\d{2}[-_. ]?\d{2}[-_. ]?\d{2}|\d{2,}|새로운 녹음|새 녹음|통화 ?녹음|음성 ?녹음|음성 ?메모|녹음|음성|new recording|voice memo|recording|voice|audio|memo|rec|am|pm|오전|오후",
        )
        .expect("a valid pattern")
    });
    let joint = |c: char| matches!(c, '-' | '_' | '.' | ' ');
    let rest = match date_in_name(stem) {
        Some((_, span)) => {
            let before = stem[..span.start].trim_end_matches(joint);
            let after = stem[span.end..].trim_start_matches(joint);
            format!("{before} {after}")
        }
        None => stem.to_string(),
    };
    let left = NOISE.replace_all(&rest, " ");
    let letters = left.chars().filter(|c| c.is_alphabetic()).count();
    if letters >= 2 {
        safe_name(&rest)
    } else {
        String::new()
    }
}

/// ISO 8601 with the local offset, for the evidence record.
pub fn iso_local(ms: i64) -> String {
    local(ms).map_or(String::new(), |time| {
        time.to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    })
}

/// A new meeting id: the start time and a few random characters, so ids sort
/// by time and two recordings in the same second still differ.
pub fn new_id(started_at_ms: i64) -> String {
    let stamp = local(started_at_ms).map_or_else(
        || started_at_ms.to_string(),
        |time| time.format("%Y%m%d-%H%M%S").to_string(),
    );
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    format!("{stamp}-{:04x}", (nanos ^ std::process::id()) & 0xffff)
}

/// Writes `bytes` to `path` so that a crash leaves either the old file or
/// the new one, never half of one.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    let partial = path.with_extension(format!(
        "{}.partial",
        path.extension().and_then(|e| e.to_str()).unwrap_or("tmp")
    ));
    // Without the path: these reach the logs, and it carries the meeting's name.
    std::fs::write(&partial, bytes).context("could not write a file")?;
    std::fs::rename(&partial, path).context("could not put a written file in its place")
}

/// A folder or file name that every system accepts: no path separators or
/// characters Windows forbids, no leading or trailing dots and spaces.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    cleaned
        .trim_matches(|c: char| c == '.' || c == ' ')
        .chars()
        .take(60)
        .collect::<String>()
        .trim()
        .to_string()
}

/// The library: the folder that holds every meeting's folder.
#[derive(Debug, Clone)]
pub struct Library {
    root: PathBuf,
}

impl Library {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder name for a meeting: `2026-11-24 1400 제목`.
    pub fn folder_name(started_at_ms: i64, title: &str) -> String {
        let stamp = local(started_at_ms).map_or_else(
            || "녹음".to_string(),
            |time| time.format("%Y-%m-%d %H%M").to_string(),
        );
        let title = safe_name(title);
        if title.is_empty() {
            stamp
        } else {
            format!("{stamp} {title}")
        }
    }

    /// Makes a new, empty folder for a meeting and returns it. A name already
    /// taken gets a number after it.
    pub fn create_folder(&self, started_at_ms: i64, title: &str) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.root)
            .with_context(|| format!("could not create {}", self.root.display()))?;
        let name = Self::folder_name(started_at_ms, title);
        for number in 1..1000 {
            let candidate = if number == 1 {
                self.root.join(&name)
            } else {
                self.root.join(format!("{name} ({number})"))
            };
            match std::fs::create_dir(&candidate) {
                Ok(()) => return Ok(candidate),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(e)
                        .with_context(|| format!("could not create {}", candidate.display()))
                }
            }
        }
        Err(anyhow!("too many meetings named {name}"))
    }

    /// Renames a meeting's folder once its title or its start time is known
    /// better, and the saved report and summary with it (#241). The folder keeps its name if the new one is taken or the
    /// rename fails: a name is not worth losing track of a meeting for.
    /// The folder stays in the folder that holds it, not in whichever library is
    /// set now: the library may be changed while a meeting is being written.
    pub fn retitle_folder(folder: &Path, started_at_ms: i64, title: &str) -> PathBuf {
        let Some(parent) = folder.parent() else {
            return folder.to_path_buf();
        };
        let wanted = parent.join(Self::folder_name(started_at_ms, title));
        if wanted == folder || wanted.exists() {
            return folder.to_path_buf();
        }
        match std::fs::rename(folder, &wanted) {
            Ok(()) => {
                // The saved report and summary follow the name (#241).
                let before = folder_title(folder).unwrap_or_default();
                let recording = Self::read(&wanted)
                    .map(|meeting| meeting.audio_file)
                    .unwrap_or_default();
                Saved::rename_all(&wanted, &[&before], title, &recording);
                wanted
            }
            Err(e) => {
                warn!("Could not rename the folder of {}: {e}", when(folder));
                folder.to_path_buf()
            }
        }
    }

    /// Gives a meeting the name the user typed (#238): the record and the
    /// first line of the minutes document say it at once, and the folder is
    /// renamed by [`retitle_folder`](Self::retitle_folder) when `move_folder`
    /// (the meeting is not being recorded or worked on). The saved report
    /// and one-page summary take the new name too (#241); the recording and
    /// the other files keep their names inside it. Returns the meeting and
    /// where its folder is now; a name with nothing left in it is refused.
    pub fn rename(folder: &Path, title: &str, move_folder: bool) -> Result<(Meeting, PathBuf)> {
        let title = safe_name(title);
        if title.is_empty() {
            bail!("a meeting's name cannot be empty");
        }
        let mut meeting = Self::read(folder)?;
        let before = meeting.title.clone();
        let in_folder = folder_title(folder).unwrap_or_default();
        meeting.title = title;
        meeting.title_is_auto = false;
        Self::save(&meeting, folder)?;
        let folder = if move_folder {
            Self::retitle_folder(folder, meeting.started_at_ms, &meeting.title)
        } else {
            folder.to_path_buf()
        };
        Saved::rename_all(
            &folder,
            &[&before, &in_folder],
            &meeting.title,
            &meeting.audio_file,
        );
        Ok((meeting, folder))
    }

    /// Every meeting in the library with its folder, newest first. A folder
    /// whose record cannot be read is skipped: one damaged file must not hide
    /// the rest.
    pub fn scan(&self) -> Vec<(Meeting, PathBuf)> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut meetings: Vec<(Meeting, PathBuf)> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_dir())
            .filter_map(|folder| match Self::read(&folder) {
                Ok(meeting) => Some((meeting, folder)),
                Err(e) => {
                    if folder.join(RECORD_NAME).exists() {
                        warn!("Skipping {}: {e:#}", when(&folder));
                    }
                    None
                }
            })
            .collect();
        meetings.sort_by_key(|(meeting, _)| std::cmp::Reverse(meeting.started_at_ms));
        meetings
    }

    pub fn read(folder: &Path) -> Result<Meeting> {
        let path = folder.join(RECORD_NAME);
        let text = std::fs::read_to_string(&path).context("could not read the meeting's record")?;
        serde_json::from_str(&text).context("the meeting's record is damaged")
    }

    /// Saves the meeting's record, and its minutes and transcript as plain
    /// documents when it has them: the minutes with the user's changes, the
    /// transcript as it was transcribed.
    pub fn save(meeting: &Meeting, folder: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(meeting)?;
        write_atomically(&folder.join(RECORD_NAME), json.as_bytes())?;
        if let Some(transcript) = &meeting.transcript {
            write_atomically(
                &folder.join(TRANSCRIPT_NAME),
                transcript.to_text_with_gaps(&meeting.gaps).as_bytes(),
            )?;
            if let Some(markdown) = meeting.minutes_document(render::minutes_markdown) {
                write_atomically(&folder.join(MINUTES_NAME), markdown.as_bytes())?;
            }
        }
        Ok(())
    }
}

impl Meeting {
    /// The minutes as a document that `render` writes: Markdown, or plain
    /// text. `None` when there are none.
    pub fn minutes_document(
        &self,
        render: fn(&Minutes, &Transcript, &Header, &[u64]) -> String,
    ) -> Option<String> {
        let (minutes, transcript) = (self.minutes.first()?, self.transcript.as_ref()?);
        Some(render(
            minutes,
            &transcript.as_read(),
            &self.header(),
            &self.marks_ms,
        ))
    }

    /// What the minutes document says about the recording itself.
    pub fn header(&self) -> Header {
        Header {
            title: self.title.clone(),
            recorded_at: self.recorded_at(),
            duration_ms: self.duration_ms,
            attendees: self.people.clone(),
            place: self.place.clone(),
            customer: self.customer.clone(),
            late_minutes: self.late_minutes(),
            // Only for a consultation: a meeting among colleagues or a memo
            // often starts straight into talk.
            mid_talk: self.with_customer()
                && self
                    .transcript
                    .as_ref()
                    .is_some_and(super::facts::starts_mid_talk),
            source_file: self.audio_file.clone(),
            sha256: self.sha256.clone(),
            transcribed_by: self.transcript.as_ref().map_or(String::new(), |t| {
                if super::text_in::is_text_model(&t.model) {
                    "가져온 글".to_string()
                } else {
                    short_model_name(&t.model)
                }
            }),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            capture_note: self.capture_note.clone(),
            gaps: self.gaps.clone(),
        }
    }
}

/// Whether a meeting's folder may be renamed now (#238): not while it is
/// recorded or the queue has it in hand (`in_hand`, from taking it up until
/// it is finished with), since those hold the folder's path. One waiting
/// its turn, a way to write its minutes or the user's "try again" may move.
pub fn folder_may_move(status: Status, in_hand: bool) -> bool {
    !in_hand && !matches!(status, Status::Recording | Status::Working)
}

/// The meeting as it is to be saved, with the name the user gave it while
/// the queue was working on a copy read before (#238).
pub fn with_title<'a>(meeting: &'a Meeting, given: Option<&str>) -> Cow<'a, Meeting> {
    match given {
        Some(title) if title != meeting.title || meeting.title_is_auto => {
            let mut meeting = meeting.clone();
            meeting.title = title.to_string();
            meeting.title_is_auto = false;
            Cow::Owned(meeting)
        }
        _ => Cow::Borrowed(meeting),
    }
}

/// A model id as people know it: `whisper-large-v3-turbo` from
/// `org/repo-gguf/whisper-large-v3-turbo-Q8_0.gguf`.
pub fn short_model_name(id: &str) -> String {
    let file = id.rsplit('/').next().unwrap_or(id);
    let stem = file.strip_suffix(".gguf").unwrap_or(file);
    // The quantization tag is the last dash-separated part: Q8_0, F16, ...
    let is_quant = |tag: &str| {
        matches!(tag, "F16" | "F32" | "BF16")
            || (tag.starts_with('Q') && tag[1..].starts_with(|c: char| c.is_ascii_digit()))
    };
    match stem.rsplit_once('-') {
        Some((name, tag)) if is_quant(tag) => name.to_string(),
        _ => stem.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meeting(id: &str, started_at_ms: i64) -> Meeting {
        let mut meeting = Meeting::new(started_at_ms, Origin::Imported, "a.m4a");
        meeting.id = id.to_string();
        meeting.title = "주간 회의".to_string();
        meeting.duration_ms = 60_000;
        meeting
    }

    #[test]
    fn the_log_names_a_meeting_by_its_time() {
        for (line, want) in [
            (
                "Could not recover /가/2026-11-24 1400 한빛 상담 (2): could not read /가/2026-11-24 1400 한빛 상담 (2)/meeting.json: denied",
                "Could not recover /가/2026-11-24 1400 …: could not read /가/2026-11-24 1400 ….json: denied",
            ),
            (
                r"Could not remove C:\서기\2026-11-24 1400 한빛 상담\회의록 한빛 상담.pdf (in use)",
                r"Could not remove C:\서기\2026-11-24 1400 ….pdf (in use)",
            ),
            (
                "Renamed the folder of m1 to /가/2026-11-24 1400 한빛 상담",
                "Renamed the folder of m1 to /가/2026-11-24 1400 …",
            ),
            (
                "[2026-12-27][09:00:00][seogi][INFO] Queued m1 at 2026-11-24 1400",
                "[2026-12-27][09:00:00][seogi][INFO] Queued m1 at 2026-11-24 1400",
            ),
        ] {
            assert_eq!(without_titles(line), want);
        }
    }

    /// #227: a draft goes where the minutes go while they are written, and
    /// the meeting still wants its minutes; minutes already written (and
    /// being written again) are not replaced by a draft.
    #[test]
    fn a_draft_shows_until_the_minutes_take_its_place() {
        let mut meeting = Meeting::new(1_772_000_000_000, Origin::Imported, "a.wav");
        let mut draft = minutes_with_tasks("초안", &[("도면 보내기", "", true)]);
        draft.draft = true;
        assert!(meeting.wants_minutes());
        assert!(meeting.show_draft(draft.clone()));
        assert!(meeting.has_draft());
        assert!(meeting.wants_minutes());
        let json = serde_json::to_string(&meeting).unwrap();
        assert!(json.contains("\"draft\":true"));

        // The minutes take its place, with its tick.
        meeting.take_minutes(minutes_with_tasks("최종", &[("도면 보내기", "", false)]));
        assert!(!meeting.has_draft());
        assert!(!meeting.wants_minutes());
        assert!(meeting.minutes[0].sections[0].entries[0].done);
        assert!(!serde_json::to_string(&meeting)
            .unwrap()
            .contains("\"draft\""));

        // Written again: the old minutes stay until the new ones are done.
        meeting.ask_for_new_minutes();
        assert!(!meeting.show_draft(draft.clone()));
        assert_eq!(meeting.minutes[0].summary, "최종");

        // The draft of the next part takes the place of the first, and a
        // tick given on the first stays.
        let mut fresh = Meeting::new(1_772_000_000_000, Origin::Imported, "b.wav");
        assert!(fresh.show_draft(draft.clone()));
        let mut other = minutes_with_tasks("두 번째 초안", &[("도면 보내기", "", false)]);
        other.draft = true;
        assert!(fresh.show_draft(other));
        assert_eq!(fresh.minutes[0].summary, "두 번째 초안");
        assert!(fresh.minutes[0].draft);
        assert!(fresh.minutes[0].sections[0].entries[0].done);
        assert_eq!(meeting.minutes[0].summary, "최종");
    }

    #[test]
    fn an_original_never_takes_the_name_of_a_file_the_app_writes() {
        use unicode_normalization::UnicodeNormalization;
        assert_eq!(kept_name("전사.txt"), "원본 전사.txt");
        let apart: String = "전사.TXT".nfd().collect();
        assert_eq!(kept_name(&apart), format!("원본 {apart}"));
        assert_eq!(kept_name("Meeting.json"), "원본 Meeting.json");
        assert_eq!(kept_name("회의 전사.txt"), "회의 전사.txt");
        assert_eq!(kept_name("녹음.m4a"), "녹음.m4a");
    }

    #[test]
    fn only_a_consultation_says_it_started_in_the_middle_of_talk() {
        use crate::seogi::transcript::{Segment, Transcript};
        let mut meeting = Meeting::new(0, Origin::Recorded, "녹음.wav");
        meeting.transcript = Some(Transcript {
            segments: vec![Segment {
                start_ms: 0,
                end_ms: 9_000,
                speaker: 1,
                text: "그래서 이 벽을 이렇게 옮기면 거실이 훨씬 넓어 보이는 구조가 되는 거고요"
                    .into(),
                confidence: None,
                unsure: false,
                overlap: false,
                edited: None,
                fixes: Vec::new(),
            }],
            ..Default::default()
        });
        assert!(!meeting.header().mid_talk);
        meeting.customer = "이서진".into();
        assert!(meeting.header().mid_talk);
    }

    #[test]
    fn a_recording_started_well_after_its_event_says_by_how_much() {
        let start = 1_000_000_000_000;
        let mut meeting = Meeting::new(start + 8 * 60_000 + 5_000, Origin::Recorded, "녹음.wav");
        assert_eq!(meeting.late_minutes(), 0);
        meeting.event = Some(EventRef {
            uid: "a".into(),
            title: "상담".into(),
            start_ms: start,
            end_ms: start + 3_600_000,
        });
        assert_eq!(meeting.late_minutes(), 8);
        assert_eq!(meeting.header().late_minutes, 8);
        // Two minutes is in time; after the event is over is another matter.
        meeting.started_at_ms = start + 2 * 60_000;
        assert_eq!(meeting.late_minutes(), 0);
        meeting.started_at_ms = start + 3_700_000;
        assert_eq!(meeting.late_minutes(), 0);
    }

    #[test]
    fn what_the_user_told_about_a_meeting_is_given_to_the_minutes() {
        let mut meeting = Meeting::new(0, Origin::Recorded, "녹음.wav");
        assert_eq!(meeting.context(), "");
        meeting.place = "새봄마을 101동".into();
        meeting.terms = vec!["원목마루".into(), "우물천장".into()];
        meeting.note = "주방 위치를 정함".into();
        assert_eq!(
            meeting.context(),
            "현장·장소: 새봄마을 101동\n이 회의에 나오는 이름·용어: 원목마루, 우물천장\n회의 메모: 주방 위치를 정함"
        );
        // A record from before these existed still reads.
        let old: Meeting = serde_json::from_value(serde_json::json!({
            "id": "x", "title": "", "started_at_ms": 0, "duration_ms": 0,
            "origin": "recorded", "audio_file": "a.wav", "status": "done"
        }))
        .unwrap();
        assert!(old.terms.is_empty() && old.note.is_empty());
    }

    #[test]
    fn a_search_says_which_lines_have_the_words_in_the_order_they_are_shown() {
        use super::super::transcript::{Segment, Transcript};
        let mut meeting = meeting("m1", 0);
        meeting.minutes = vec![serde_json::from_value(serde_json::json!({
            "template_id": "meeting", "template_name": "회의", "title": "",
            "summary": "이사 일정을 정했다.",
            "story": [{ "title": "일정", "text": "이사는 다음 달로 미뤘다.", "sources": [] }],
            "sections": [
                { "key": "open", "title": "남은 것", "kind": "items", "entries": [
                    { "text": "이사 날짜 다시 확인", "owner": "", "due": "", "sources": [], "reasons": [] }
                ] },
                { "key": "decisions", "title": "결정", "kind": "items", "entries": [
                    { "text": "바닥은 원목", "owner": "", "due": "", "sources": [], "reasons": [] },
                    { "text": "이사 전에 청소", "owner": "", "due": "", "sources": [], "reasons": [] }
                ] },
                { "key": "tasks", "title": "할 일", "kind": "actions", "entries": [
                    { "text": "견적 보내기", "owner": "이사팀", "due": "", "sources": [], "reasons": [] }
                ] }
            ],
            "verified": 0, "to_check": 0, "dropped": 0, "written_by": ""
        }))
        .unwrap()];
        meeting.transcript = Some(Transcript {
            segments: vec![
                Segment {
                    start_ms: 1_000,
                    text: "안녕하세요".into(),
                    ..Default::default()
                },
                Segment {
                    start_ms: 65_000,
                    text: "이사는 언제 하세요?".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });

        let found = meeting.found(" 이사 ").unwrap();
        assert_eq!(found.id, "m1");
        let order: Vec<(FoundIn, &str, u32)> = found
            .places
            .iter()
            .map(|p| (p.kind, p.section.as_str(), p.index))
            .collect();
        assert_eq!(
            order,
            vec![
                (FoundIn::Entry, "tasks", 0),
                (FoundIn::Story, "", 0),
                (FoundIn::Entry, "decisions", 1),
                (FoundIn::Entry, "open", 0),
                (FoundIn::Transcript, "", 1),
            ]
        );
        assert_eq!(found.places[4].ms, Some(65_000));
        assert_eq!(found.places[4].text, "이사는 언제 하세요?");
        assert_eq!(found.total, 5);

        // Found only in who does a task, or in a story part's heading: the
        // line shows those words too.
        assert_eq!(
            meeting.found("이사팀").unwrap().places[0].text,
            "이사팀 견적 보내기"
        );
        assert_eq!(
            meeting.found("일정").unwrap().places[0].text,
            "일정 · 이사는 다음 달로 미뤘다."
        );

        // Letters saved apart find and are found as syllables.
        let apart = |text: &str| -> String {
            use unicode_normalization::UnicodeNormalization;
            text.nfd().collect()
        };
        meeting.minutes[0].sections[2].entries[0].text = apart("견적 보내기");
        let found = meeting.found("견적").unwrap();
        assert_eq!(found.places[0].text, "견적 보내기");
        assert!(meeting.found(&apart("견적")).is_some());

        // Without a story the screen shows the summary, and so does a search.
        meeting.minutes[0].story.clear();
        let found = meeting.found("일정").unwrap();
        assert_eq!(found.places[0].kind, FoundIn::Summary);

        assert_eq!(
            meeting.found("주간").unwrap().places[0].kind,
            FoundIn::Title
        );
        assert!(meeting.found("없는 말").is_none());
        assert!(meeting.found("  ").is_none());

        // A long meeting gives the first places and counts the rest.
        let transcript = meeting.transcript.as_mut().unwrap();
        transcript.segments = (0..50)
            .map(|i| Segment {
                start_ms: i * 1000,
                text: "또 그 말".into(),
                ..Default::default()
            })
            .collect();
        let found = meeting.found("그 말").unwrap();
        assert_eq!(found.places.len(), FOUND_PLACES);
        assert_eq!(FOUND_PLACES, 5);
        assert_eq!(found.total, 50);
    }

    #[test]
    fn names_are_safe_on_every_system() {
        assert_eq!(
            safe_name("  [회의실A] 김OO / 상담: 1차?  "),
            "[회의실A] 김OO 상담 1차"
        );
        assert_eq!(safe_name("..."), "");
        assert_eq!(safe_name("a\tb\nc"), "a b c");
        assert!(safe_name(&"가".repeat(200)).chars().count() <= 60);
    }

    #[test]
    fn folders_are_named_by_time_and_title_and_never_collide() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::new(dir.path().join("서기"));
        let at = Local
            .with_ymd_and_hms(2026, 11, 24, 14, 0, 3)
            .unwrap()
            .timestamp_millis();
        let first = library.create_folder(at, "주간 회의").unwrap();
        assert_eq!(first.file_name().unwrap(), "2026-11-24 1400 주간 회의");
        let second = library.create_folder(at, "주간 회의").unwrap();
        assert_eq!(second.file_name().unwrap(), "2026-11-24 1400 주간 회의 (2)");
        let untitled = library.create_folder(at, "").unwrap();
        assert_eq!(untitled.file_name().unwrap(), "2026-11-24 1400");

        // A title learned later renames the folder, unless the name is taken.
        let renamed = Library::retitle_folder(&untitled, at, "한빛아파트 상담");
        assert_eq!(
            renamed.file_name().unwrap(),
            "2026-11-24 1400 한빛아파트 상담"
        );
        assert!(renamed.is_dir() && !untitled.exists());
        assert_eq!(Library::retitle_folder(&second, at, "주간 회의"), second);
    }

    /// A meeting with minutes, saved in a new folder of `library`.
    fn saved_with_minutes(library: &Library, at: i64, title: &str) -> PathBuf {
        use crate::seogi::transcript::Transcript;
        let folder = library.create_folder(at, title).unwrap();
        let mut meeting = meeting("m1", at);
        meeting.title = title.to_string();
        meeting.audio_file = "녹음.wav".to_string();
        meeting.transcript = Some(Transcript::default());
        meeting.minutes = vec![minutes_with_tasks("요약", &[("도면 보내기", "", false)])];
        meeting.status = Status::Done;
        Library::save(&meeting, &folder).unwrap();
        std::fs::write(folder.join("녹음.wav"), b"original").unwrap();
        folder
    }

    fn first_line(folder: &Path) -> String {
        std::fs::read_to_string(folder.join(MINUTES_NAME))
            .unwrap()
            .lines()
            .next()
            .unwrap_or_default()
            .to_string()
    }

    /// #238: a meeting renamed after the fact gets its folder renamed, and
    /// the record and the minutes' heading say the new name; the recording
    /// keeps its own name inside.
    #[test]
    fn a_renamed_meeting_moves_its_folder_and_heading() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::new(dir.path().join("서기"));
        let at = Local
            .with_ymd_and_hms(2026, 11, 24, 14, 0, 3)
            .unwrap()
            .timestamp_millis();
        let folder = saved_with_minutes(&library, at, "녹음");

        let (meeting, moved) = Library::rename(&folder, "  견적/회의 ", true).unwrap();
        assert_eq!(moved.file_name().unwrap(), "2026-11-24 1400 견적 회의");
        assert!(moved.is_dir() && !folder.exists());
        assert_eq!(meeting.title, "견적 회의");
        assert!(!meeting.title_is_auto);
        let read = Library::read(&moved).unwrap();
        assert_eq!(read.title, "견적 회의");
        assert_eq!(first_line(&moved), "# 견적 회의");
        assert_eq!(std::fs::read(moved.join("녹음.wav")).unwrap(), b"original");
        assert_eq!(library.scan().len(), 1, "still one meeting in the library");

        // Nothing left of the name: refused, nothing changes.
        assert!(Library::rename(&moved, " / ", true).is_err());
        assert_eq!(Library::read(&moved).unwrap().title, "견적 회의");
    }

    /// #241: a saved file carries the meeting's name, cleaned as a folder's
    /// is; a long name is cut but the kind at its end stays whole.
    #[test]
    fn a_saved_file_is_named_after_its_meeting() {
        assert_eq!(
            Saved::Report.name("[본점]견적 미팅"),
            "[본점]견적 미팅 회의 보고서.pdf"
        );
        assert_eq!(
            Saved::CardPng.name("견적/회의: 1차?"),
            "견적 회의 1차 한 장 요약.png"
        );
        assert_eq!(
            Saved::CardPdf.name(" a\\b*c\"d<e>f|g\nh. "),
            "a b c d e f g h 한 장 요약.pdf"
        );
        assert_eq!(Saved::Report.name(" / "), "회의 보고서.pdf");
        let long = "가".repeat(200);
        let name = Saved::CardPdf.name(&long);
        assert!(name.ends_with(" 한 장 요약.pdf"), "{name}");
        assert_eq!(name.chars().count(), 60 + " 한 장 요약.pdf".chars().count());
        assert!(name.len() < 255, "fits a Mac or Windows name");
    }

    /// #241: the meeting's name is read back from its folder's name.
    #[test]
    fn a_folder_names_its_meeting() {
        let title = |name: &str| folder_title(Path::new("/서기").join(name).as_path());
        assert_eq!(title("2026-11-24 1400 주간 회의"), Some("주간 회의".into()));
        assert_eq!(
            title("2026-11-24 1400 주간 회의 (2)"),
            Some("주간 회의".into())
        );
        assert_eq!(
            title("2026-11-24 1400 1차 (견적)"),
            Some("1차 (견적)".into())
        );
        assert_eq!(title("녹음 주간 회의"), Some("주간 회의".into()));
        assert_eq!(title("2026-11-24 1400"), None);
        assert_eq!(title("2026-11-24 1400 (2)"), None);
        assert_eq!(title("내 폴더"), None);
    }

    /// #241: saving again leaves one file of each kind, the old fixed name
    /// and the name the folder still carries replaced; other kinds, the
    /// recording and the user's own files, even ones that end alike, stay.
    #[test]
    fn saving_again_replaces_the_older_names() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("2026-11-24 1400 옛 이름");
        std::fs::create_dir(&folder).unwrap();
        let folder = folder.as_path();
        for name in [
            "회의 보고서.pdf",
            "옛 이름 회의 보고서.pdf",
            "옛 이름 한 장 요약.png",
            "작년 회의 보고서.pdf",
            "녹음.wav",
            "메모.pdf",
            "회의 보고서.pdf.txt",
        ] {
            std::fs::write(folder.join(name), b"old").unwrap();
        }
        let path = Saved::Report
            .write(folder, "새 이름", "녹음.wav", b"new")
            .unwrap();
        assert_eq!(path, folder.join("새 이름 회의 보고서.pdf"));
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(
            Saved::Report.find(folder, &["새 이름", "옛 이름"], "녹음.wav"),
            vec![path.clone()]
        );
        assert!(!folder.join("회의 보고서.pdf").exists());
        assert!(!folder.join("옛 이름 회의 보고서.pdf").exists());
        for kept in [
            "옛 이름 한 장 요약.png",
            "작년 회의 보고서.pdf",
            "녹음.wav",
            "메모.pdf",
            "회의 보고서.pdf.txt",
        ] {
            assert!(folder.join(kept).exists(), "{kept}");
        }

        // Saved again under the same name: still one, the new bytes.
        Saved::Report
            .write(folder, "새 이름", "녹음.wav", b"newer")
            .unwrap();
        assert_eq!(
            Saved::Report.find(folder, &["새 이름"], "녹음.wav").len(),
            1
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"newer");
    }

    /// #241: the original is never taken for a saved file, whatever its name.
    #[test]
    fn the_recording_is_never_a_saved_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        std::fs::write(folder.join("한 장 요약.png"), b"original").unwrap();
        assert!(Saved::CardPng
            .find(folder, &[], "한 장 요약.png")
            .is_empty());
        Saved::CardPng
            .write(folder, "회의", "한 장 요약.png", b"card")
            .unwrap();
        assert_eq!(
            std::fs::read(folder.join("한 장 요약.png")).unwrap(),
            b"original"
        );
    }

    /// #241: a meeting renamed after the fact (#238) renames its saved
    /// report and summary too; the recording and the user's files keep
    /// their names.
    #[test]
    fn a_renamed_meeting_renames_its_saved_files() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::new(dir.path().join("서기"));
        let at = Local
            .with_ymd_and_hms(2026, 11, 24, 14, 0, 3)
            .unwrap()
            .timestamp_millis();
        let folder = saved_with_minutes(&library, at, "주간");
        Saved::Report
            .write(&folder, "주간", "녹음.wav", b"report")
            .unwrap();
        std::fs::write(folder.join("한 장 요약.png"), b"card").unwrap();
        std::fs::write(folder.join("작년 회의 보고서.pdf"), b"mine").unwrap();

        let (_, moved) = Library::rename(&folder, "견적/회의", true).unwrap();
        assert_eq!(
            std::fs::read(moved.join("견적 회의 회의 보고서.pdf")).unwrap(),
            b"report"
        );
        assert_eq!(
            std::fs::read(moved.join("견적 회의 한 장 요약.png")).unwrap(),
            b"card"
        );
        assert!(!moved.join("주간 회의 보고서.pdf").exists());
        assert!(!moved.join("한 장 요약.png").exists());
        assert!(!moved.join("견적 회의 한 장 요약.pdf").exists());
        assert_eq!(
            std::fs::read(moved.join("작년 회의 보고서.pdf")).unwrap(),
            b"mine"
        );
        assert_eq!(std::fs::read(moved.join("녹음.wav")).unwrap(), b"original");

        // In place, as when the new folder name is taken: renamed all the same.
        let (_, kept) = Library::rename(&moved, "주간 회의", false).unwrap();
        assert_eq!(kept, moved);
        assert!(moved.join("주간 회의 회의 보고서.pdf").exists());
        assert!(moved.join("주간 회의 한 장 요약.png").exists());
    }

    /// #241: a name given while the queue held the meeting is on the record
    /// before the folder moves; the files are found by the folder's old name.
    /// A name the minutes give moves them along with the folder.
    #[test]
    fn saved_files_follow_the_folder_when_it_is_renamed_later() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::new(dir.path().join("서기"));
        let at = Local
            .with_ymd_and_hms(2026, 11, 24, 14, 0, 3)
            .unwrap()
            .timestamp_millis();
        let folder = saved_with_minutes(&library, at, "주간");
        Saved::CardPdf
            .write(&folder, "주간", "녹음.wav", b"page")
            .unwrap();
        // The queue's save already carries the new name.
        let mut meeting = Library::read(&folder).unwrap();
        meeting.title = "견적 회의".to_string();
        Library::save(&meeting, &folder).unwrap();

        let (_, moved) = Library::rename(&folder, "견적 회의", true).unwrap();
        assert_eq!(
            std::fs::read(moved.join("견적 회의 한 장 요약.pdf")).unwrap(),
            b"page"
        );

        let retitled = Library::retitle_folder(&moved, at, "자재 회의");
        assert_eq!(retitled.file_name().unwrap(), "2026-11-24 1400 자재 회의");
        assert_eq!(
            std::fs::read(retitled.join("자재 회의 한 장 요약.pdf")).unwrap(),
            b"page"
        );
        assert_eq!(
            std::fs::read(retitled.join("녹음.wav")).unwrap(),
            b"original"
        );
    }

    /// #238: a name another folder already has keeps the folder where it is;
    /// the meeting still takes the name.
    #[test]
    fn a_rename_to_a_taken_name_keeps_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::new(dir.path().join("서기"));
        let at = Local
            .with_ymd_and_hms(2026, 11, 24, 14, 0, 3)
            .unwrap()
            .timestamp_millis();
        let taken = library.create_folder(at, "주간 회의").unwrap();
        let folder = saved_with_minutes(&library, at, "녹음");

        let (meeting, kept) = Library::rename(&folder, "주간 회의", true).unwrap();
        assert_eq!(kept, folder);
        assert!(taken.is_dir() && folder.is_dir());
        assert_eq!(meeting.title, "주간 회의");
        assert_eq!(Library::read(&folder).unwrap().title, "주간 회의");
        assert_eq!(first_line(&folder), "# 주간 회의");
    }

    /// #238: a meeting being transcribed or written up keeps its folder; the
    /// name is saved at once and the folder follows when the work ends, as
    /// the queue renames it then.
    #[test]
    fn a_meeting_in_progress_is_renamed_without_moving_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::new(dir.path().join("서기"));
        let at = Local
            .with_ymd_and_hms(2026, 11, 24, 14, 0, 3)
            .unwrap()
            .timestamp_millis();
        let folder = saved_with_minutes(&library, at, "녹음");
        assert!(!folder_may_move(Status::Working, false));
        assert!(!folder_may_move(Status::Recording, false));
        assert!(
            !folder_may_move(Status::Queued, true),
            "the queue took it up"
        );
        assert!(
            !folder_may_move(Status::Done, true),
            "the queue still holds it"
        );
        // Waiting its turn or for a way to write the minutes: it may move.
        assert!(folder_may_move(Status::Queued, false));
        assert!(folder_may_move(Status::Transcribed, false));

        let (_, kept) = Library::rename(&folder, "견적 회의", false).unwrap();
        assert_eq!(kept, folder);
        let read = Library::read(&folder).unwrap();
        assert_eq!(read.title, "견적 회의");
        assert_eq!(first_line(&folder), "# 견적 회의");

        // The work ends: the folder takes the name the record has.
        assert!(folder_may_move(Status::Done, false));
        assert!(folder_may_move(Status::Failed, false));
        let moved = Library::retitle_folder(&folder, read.started_at_ms, &read.title);
        assert_eq!(moved.file_name().unwrap(), "2026-11-24 1400 견적 회의");
    }

    /// #238: the queue's own saves of a meeting it read before the user
    /// renamed it keep the user's name.
    #[test]
    fn a_name_given_meanwhile_stands_over_the_queues_copy() {
        let mut stale = meeting("m1", 0);
        stale.title = "녹음".to_string();
        stale.title_is_auto = true;
        assert_eq!(with_title(&stale, None).title, "녹음");
        let kept = with_title(&stale, Some("견적 회의"));
        assert_eq!(kept.title, "견적 회의");
        assert!(!kept.title_is_auto);
    }

    #[test]
    fn a_retitled_folder_stays_in_the_library_it_is_in() {
        // The library folder may be changed in settings while a meeting's
        // minutes are being written; the meeting stays where it was (#158).
        let dir = tempfile::tempdir().unwrap();
        let old = Library::new(dir.path().join("예전"));
        let at = Local
            .with_ymd_and_hms(2026, 11, 24, 14, 0, 3)
            .unwrap()
            .timestamp_millis();
        let untitled = old.create_folder(at, "").unwrap();
        std::fs::write(untitled.join("녹음.wav"), b"original").unwrap();

        let renamed = Library::retitle_folder(&untitled, at, "주간 회의");
        assert_eq!(
            renamed,
            dir.path().join("예전").join("2026-11-24 1400 주간 회의")
        );
        assert!(renamed.is_dir() && !untitled.exists());
        assert_eq!(
            std::fs::read(renamed.join("녹음.wav")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn a_library_is_read_back_newest_first_and_skips_damage() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::new(dir.path().to_path_buf());
        for (id, at) in [("old", 1_000_000), ("new", 9_000_000)] {
            let folder = library.create_folder(at, id).unwrap();
            Library::save(&meeting(id, at), &folder).unwrap();
        }
        let broken = dir.path().join("broken");
        std::fs::create_dir(&broken).unwrap();
        std::fs::write(broken.join(RECORD_NAME), "{").unwrap();
        std::fs::create_dir(dir.path().join("not a meeting")).unwrap();

        let ids: Vec<String> = library.scan().into_iter().map(|(m, _)| m.id).collect();
        assert_eq!(ids, vec!["new", "old"]);
    }

    #[test]
    fn the_recorded_time_reads_in_korean() {
        let at = Local
            .with_ymd_and_hms(2026, 11, 24, 14, 5, 0)
            .unwrap()
            .timestamp_millis();
        let meeting = meeting("a", at);
        assert_eq!(meeting.recorded_at(), "2026-11-24 (화) 14:05");
        assert_eq!(meeting.recorded_on(), "2026-11-24 화요일");
        assert!(new_id(at).starts_with("20261124-140500-"));
    }

    #[test]
    fn model_names_lose_their_repository_and_quantization() {
        assert_eq!(
            short_model_name(
                "handy-computer/whisper-large-v3-turbo-gguf/whisper-large-v3-turbo-Q8_0.gguf"
            ),
            "whisper-large-v3-turbo"
        );
        assert_eq!(
            short_model_name("Qwen3-ASR-1.7B-F16.gguf"),
            "Qwen3-ASR-1.7B"
        );
        assert_eq!(short_model_name("custom-model"), "custom-model");
    }

    #[test]
    fn a_recorder_s_file_name_gives_the_time_it_was_made() {
        let at = |y, mo, d, h, mi, sec| {
            Local
                .with_ymd_and_hms(y, mo, d, h, mi, sec)
                .unwrap()
                .timestamp_millis()
        };
        assert_eq!(
            time_in_name("20251124_140012.m4a"),
            Some(at(2025, 11, 24, 14, 0, 12))
        );
        assert_eq!(
            time_in_name("녹음 2025-11-24 14-00-12.m4a"),
            Some(at(2025, 11, 24, 14, 0, 12))
        );
        assert_eq!(
            time_in_name("음성 251124_140012.m4a"),
            Some(at(2025, 11, 24, 14, 0, 12))
        );
        assert_eq!(
            time_in_name("2025-11-24 1400 주간 회의.wav"),
            Some(at(2025, 11, 24, 14, 0, 0))
        );
        // A title that starts with a number does not become the seconds.
        assert_eq!(
            time_in_name("2025-11-24 1400 12월 계획.m4a"),
            Some(at(2025, 11, 24, 14, 0, 0))
        );
        assert_eq!(time_in_name("회의.m4a"), None);
        assert_eq!(time_in_name("IMG_1234.m4a"), None);
        // Not a date, and not a time that has happened yet.
        assert_eq!(time_in_name("20251340_140012.m4a"), None);
        assert_eq!(time_in_name("20991124_140012.m4a"), None);
    }

    #[test]
    fn a_phone_s_dated_file_gets_its_date_once_in_the_folder() {
        // As `Secretary::bring_in` names a file brought in by hand or from
        // a watched folder: the start from the name, the title from the stem.
        let name = "2025-11-26 1335 동네 모임.m4a";
        let stem = "2025-11-26 1335 동네 모임";
        let start = time_in_name(name).unwrap();
        assert_eq!(
            start,
            Local
                .with_ymd_and_hms(2025, 11, 26, 13, 35, 0)
                .unwrap()
                .timestamp_millis()
        );
        let title = title_in_name(stem);
        assert_eq!(title, "동네 모임");
        assert_eq!(
            Library::folder_name(start, &title),
            "2025-11-26 1335 동네 모임"
        );
        // A file without the date in front is named as before.
        assert_eq!(title_in_name("동네 모임"), "동네 모임");
    }

    #[test]
    fn a_recorder_s_date_in_any_form_is_in_the_folder_once() {
        // #124: the start read from the name, in any form and wherever it
        // stands, is the one the folder puts in front, and only there.
        let folder = |name: &str| {
            let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
            Library::folder_name(time_in_name(name).unwrap(), &title_in_name(stem))
        };
        for name in [
            "2025-11-26 1335 동네 모임.m4a",
            "2025-11-26 133512 동네 모임.m4a",
            "20251126_133512 동네 모임.m4a",
            "2025-11-26 13-35 동네 모임.m4a",
            "동네 모임 2025-11-26 1335.m4a",
            "동네 모임 251126_133512.m4a",
        ] {
            assert_eq!(folder(name), "2025-11-26 1335 동네 모임", "{name}");
        }
    }

    #[test]
    fn a_name_a_person_gave_is_a_title_and_a_recorder_s_is_not() {
        assert_eq!(title_in_name("한빛아파트 상담"), "한빛아파트 상담");
        // The phone's names: the time in front is the start, not the title.
        assert_eq!(title_in_name("2025-11-24 1400 주간 회의"), "주간 회의");
        assert_eq!(title_in_name("2025-11-24 1400 녹음"), "");
        // Every form the start is read from is taken off, wherever it is;
        // what is not a real date stays, since it gave no start either.
        assert_eq!(title_in_name("2025-11-24 14-00 주간 회의"), "주간 회의");
        assert_eq!(title_in_name("주간 회의 2025-11-24 1400"), "주간 회의");
        assert_eq!(title_in_name("주간_회의_20251124_140012"), "주간_회의");
        // A title that starts with a number keeps it, whatever the form.
        assert_eq!(title_in_name("2025-11-26 13-35 12월 계획"), "12월 계획");
        assert_eq!(title_in_name("20251126_1335 10차 회의"), "10차 회의");
        assert_eq!(
            title_in_name("동네 모임 2025-11-26 1335 12월"),
            "동네 모임 12월"
        );
        // After a date with no time, a title's leading number is not a time:
        // it stays whole, and the start comes from elsewhere.
        assert_eq!(
            title_in_name("2025-11-26 2026년 사업계획"),
            "2025-11-26 2026년 사업계획"
        );
        assert_eq!(time_in_name("2025-11-26 1500명 집회.m4a"), None);
        assert_eq!(
            time_in_name("2025-11-26 13-35 12월 계획.m4a"),
            Local
                .with_ymd_and_hms(2025, 11, 26, 13, 35, 0)
                .single()
                .map(|time| time.timestamp_millis())
        );
        assert_eq!(
            title_in_name("2025-13-24 1400 주간 회의"),
            "2025-13-24 1400 주간 회의"
        );
        assert_eq!(time_in_name("2025-13-24 1400 주간 회의.m4a"), None);
        assert_eq!(title_in_name("녹음 2025-11-24 14-00-12"), "");
        assert_eq!(title_in_name("20251124_140012"), "");
        assert_eq!(title_in_name("New Recording 12"), "");
        assert_eq!(title_in_name("음성 251124_140012"), "");
    }

    #[test]
    fn what_the_user_changed_stays_and_the_transcript_file_keeps_the_words_transcribed() {
        use crate::seogi::minutes::Removed;
        // A record saved before tasks and lines could be changed.
        let old = include_str!("../../../src/seogi/preview/fixtures/consult.json");
        let mut meeting: Meeting = serde_json::from_str(old).expect("an older record reads");
        let transcript = meeting.transcript.as_mut().unwrap();
        let first = transcript.segments[0].clone();
        transcript
            .edit_lines(first.start_ms, first.end_ms, "새로 고친 첫 줄입니다")
            .unwrap();
        let minutes = &mut meeting.minutes[0];
        let tasks = minutes
            .sections
            .iter_mut()
            .find(|s| s.kind == SectionKind::Actions)
            .unwrap();
        let written = tasks.entries[0].text.clone();
        tasks.entries[0].rewrite("새로 고친 할 일");
        let gone = tasks.entries.remove(1);
        tasks.removed.push(Removed {
            index: 1,
            entry: gone,
        });
        minutes.recount();

        let dir = tempfile::tempdir().unwrap();
        Library::save(&meeting, dir.path()).unwrap();
        let back = Library::read(dir.path()).unwrap();
        assert_eq!(back, meeting);
        assert_eq!(
            back.minutes[0].sections[0].entries[0].original.as_deref(),
            Some(written.as_str())
        );
        let plain = std::fs::read_to_string(dir.path().join(TRANSCRIPT_NAME)).unwrap();
        assert!(plain.contains(&first.text));
        assert!(!plain.contains("새로 고친 첫 줄입니다"));
        let markdown = std::fs::read_to_string(dir.path().join(MINUTES_NAME)).unwrap();
        assert!(markdown.contains("새로 고친 할 일"));
        // A search finds the line in the user's words.
        let found = back.found("새로 고친 첫 줄").expect("found");
        assert_eq!(found.places[0].kind, FoundIn::Transcript);
    }

    #[test]
    fn the_transcript_file_has_the_vocabulary_s_corrections_and_never_the_user_s_fixes() {
        use crate::seogi::pipeline::apply_vocabulary;
        use crate::seogi::transcript::{Segment, Transcript};
        use crate::seogi::vocab::Vocabulary;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("v.txt");
        std::fs::write(&file, "걸레바지 => 걸레받이\n").unwrap();
        let vocabulary = Vocabulary::load(&file).unwrap();
        let mut lines = Vec::new();
        for (start_ms, heard) in [
            (0, "그  걸레바지는 흰색으로"),
            (5_000, "우물천장탄을 내리면"),
        ] {
            let mut line = Segment {
                start_ms,
                end_ms: start_ms + 900,
                speaker: 1,
                ..Default::default()
            };
            apply_vocabulary(&mut line, heard, &vocabulary);
            lines.push(line);
        }
        let mut transcript = Transcript {
            segments: lines,
            ..Default::default()
        };
        // The vocabulary's correction is marked with what was heard.
        assert_eq!(transcript.segments[0].fixes[0].from, "걸레바지");
        // The user fixes a word, and rewrites the first line.
        let none = Vocabulary::default();
        transcript
            .fix_word(
                5_000,
                0,
                "우물천장탄",
                "우물천장",
                &Vocabulary::one_correction("우물천장탄", "우물천장", &none),
            )
            .unwrap();
        transcript
            .edit_lines(0, 900, "그 걸레받이는 회색으로")
            .unwrap();
        let mut meeting = Meeting::new(0, Origin::Recorded, "녹음.wav");
        meeting.transcript = Some(transcript);
        let folder = tempfile::tempdir().unwrap();
        Library::save(&meeting, folder.path()).unwrap();
        // Byte for byte what it was before words could be fixed: the speech
        // model's words with the vocabulary's corrections, cleaned.
        assert_eq!(
            std::fs::read_to_string(folder.path().join(TRANSCRIPT_NAME)).unwrap(),
            "[00:00:00] 그 걸레받이는 흰색으로\n[00:00:05] 우물천장탄을 내리면\n"
        );
        let read = meeting.transcript.as_ref().unwrap().as_read();
        assert_eq!(read.segments[0].text, "그 걸레받이는 회색으로");
        assert_eq!(read.segments[1].text, "우물천장을 내리면");
    }

    /// The doubts the user settled go down everywhere they are counted, stay
    /// so when the app starts again and when the minutes are written again,
    /// and the record keeps why they were doubted.
    #[test]
    fn a_settled_doubt_leaves_every_count_and_stays_settled() {
        // A record saved before doubts could be settled reads, and is
        // written back without anything of it.
        let old = include_str!("../../../src/seogi/preview/fixtures/consult.json");
        let mut meeting: Meeting = serde_json::from_str(old).expect("an older record reads");
        assert!(!serde_json::to_string(&meeting).unwrap().contains("settled"));
        let dir = tempfile::tempdir().unwrap();
        let count = |meeting: &Meeting| {
            Library::save(meeting, dir.path()).unwrap();
            let back = Library::read(dir.path()).unwrap();
            assert_eq!(&back, meeting);
            let markdown = std::fs::read_to_string(dir.path().join(MINUTES_NAME)).unwrap();
            let phone: serde_json::Value =
                serde_json::from_slice(&crate::seogi::upload::meeting_json(&back, false, 0))
                    .unwrap();
            let on_phone = phone["sections"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|s| s["entries"].as_array().unwrap())
                .filter(|e| e["needs_check"] == true)
                .count();
            let heading = markdown.contains("## 확인 필요") || markdown.contains("_(확인 필요)_");
            (back.summary(dir.path()).to_check, on_phone, heading)
        };
        assert_eq!(count(&meeting), (1, 1, true));

        let (key, index) = meeting.minutes[0]
            .sections
            .iter()
            .find_map(|s| {
                let at = s.entries.iter().position(|e| e.needs_check())?;
                Some((s.key.clone(), at))
            })
            .unwrap();
        let shown = |meeting: &Meeting| {
            let sections = &meeting.minutes[0].sections;
            sections.iter().find(|s| s.key == key).unwrap().entries[index].clone()
        };
        let mut again = meeting.minutes[0].clone();
        let entry = shown(&meeting);
        meeting.minutes[0]
            .settle_check(&key, index, &entry, None)
            .unwrap();
        assert_eq!(count(&meeting), (0, 0, false));
        let saved = std::fs::read_to_string(dir.path().join(RECORD_NAME)).unwrap();
        assert!(saved.contains("unsure_speech"));

        // Written again with the same line: still settled.
        again.summary = "다시 쓴 요약".into();
        meeting.take_minutes(again);
        assert_eq!(count(&meeting), (0, 0, false));

        let entry = shown(&meeting);
        meeting.minutes[0]
            .reopen_check(&key, index, &entry)
            .unwrap();
        assert_eq!(count(&meeting), (1, 1, true));
    }

    /// Minutes with one list of tasks, `(text, owner, done)` each.
    fn minutes_with_tasks(summary: &str, tasks: &[(&str, &str, bool)]) -> Minutes {
        let entries: Vec<serde_json::Value> = tasks
            .iter()
            .map(|(text, owner, done)| {
                serde_json::json!({
                    "text": text, "owner": owner, "due": "", "done": done,
                    "sources": [{ "ms": 0, "quote": "" }], "reasons": []
                })
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "template_id": "meeting", "template_name": "회의", "title": "",
            "summary": summary,
            "sections": [{ "key": "actions", "title": "할 일", "kind": "actions", "entries": entries }],
            "verified": 0, "to_check": 0, "dropped": 0, "written_by": ""
        }))
        .unwrap()
    }

    #[test]
    fn minutes_asked_for_again_stay_until_the_new_ones_are_written() {
        use crate::seogi::transcript::Transcript;
        let mut meeting = meeting("m1", 0);
        meeting.transcript = Some(Transcript::default());
        meeting.minutes = vec![minutes_with_tasks(
            "예전 회의록",
            &[("도면 보내기", "김", true)],
        )];
        assert!(!meeting.wants_minutes());

        meeting.ask_for_new_minutes();
        assert!(meeting.wants_minutes(), "new minutes are to be written");
        assert_eq!(meeting.minutes[0].summary, "예전 회의록");

        // On disk too, through a restart: the old minutes and the request.
        let folder = tempfile::tempdir().unwrap();
        Library::save(&meeting, folder.path()).unwrap();
        assert!(folder.path().join(MINUTES_NAME).exists());
        let read = Library::read(folder.path()).unwrap();
        assert_eq!(read.minutes[0].summary, "예전 회의록");
        assert!(read.wants_minutes());

        // The new ones are written: only now do they take the old ones' place.
        let mut meeting = read;
        meeting.take_minutes(minutes_with_tasks(
            "새 회의록",
            &[("도면 보내기", "김", false), ("견적 다시 내기", "", false)],
        ));
        assert!(!meeting.wants_minutes(), "the request is answered");
        assert_eq!(meeting.minutes.len(), 1);
        assert_eq!(meeting.minutes[0].summary, "새 회의록");
        let done: Vec<bool> = meeting.minutes[0].sections[0]
            .entries
            .iter()
            .map(|entry| entry.done)
            .collect();
        assert_eq!(done, [true, false], "the same task keeps its tick");

        // A record without the request, as every meeting before it, reads
        // as one that asks for nothing; and it is not written when unset.
        let json = serde_json::to_string(&meeting).unwrap();
        assert!(!json.contains("rewrite_minutes"));
    }

    /// A mark taken back goes with its own note and no other: the marks
    /// after it keep theirs, whether or not their notes were ever written.
    #[test]
    fn taking_a_mark_back_takes_its_own_note_with_it() {
        let mut meeting = meeting("m1", 1_772_000_000_000);
        meeting.marks_ms = vec![10_000, 20_000, 30_000];
        meeting.mark_notes = vec!["첫째".to_string(), "둘째".to_string(), "셋째".to_string()];

        assert!(meeting.take_mark(1, 20_000));
        assert_eq!(meeting.marks_ms, [10_000, 30_000]);
        assert_eq!(meeting.mark_notes, ["첫째", "셋째"]);

        // Asked again, or for a moment that was never marked: nothing goes.
        assert!(!meeting.take_mark(1, 20_000));
        assert!(!meeting.take_mark(0, 99_000));
        assert_eq!(meeting.marks_ms, [10_000, 30_000]);
        assert_eq!(meeting.mark_notes, ["첫째", "셋째"]);

        // Notes are written only for the marks someone wrote beside, so the
        // list may be shorter than the marks: the later marks have none.
        let mut meeting = meeting_with_marks_and_one_note();
        assert!(meeting.take_mark(2, 30_000));
        assert_eq!(meeting.marks_ms, [10_000, 20_000]);
        assert_eq!(meeting.mark_notes, ["첫째"]);
        assert!(meeting.take_mark(0, 10_000));
        assert_eq!(meeting.marks_ms, [20_000]);
        assert!(meeting.mark_notes.is_empty());
    }

    /// A request made from a screen that has not yet seen an earlier mark go
    /// still reaches its own mark, not the one that moved into its place.
    #[test]
    fn a_stale_place_still_finds_its_own_mark() {
        let mut meeting = meeting("m3", 1_772_000_000_000);
        meeting.marks_ms = vec![10_000, 20_000, 30_000];
        meeting.mark_notes = vec!["첫째".to_string(), "둘째".to_string(), "셋째".to_string()];

        // The first goes; the screen still shows the second at place 1 and
        // asks for it there: it is at place 0 now.
        assert!(meeting.take_mark(0, 10_000));
        assert_eq!(meeting.mark_place(1, 20_000), Some(0));
        assert_eq!(meeting.mark_place(2, 30_000), Some(1));
        // A moment nobody marked, or one that has gone, is nowhere.
        assert_eq!(meeting.mark_place(1, 10_000), None);
        assert_eq!(meeting.mark_place(0, 99_000), None);
        assert!(meeting.take_mark(2, 30_000));
        assert_eq!(meeting.marks_ms, [20_000]);
        assert_eq!(meeting.mark_notes, ["둘째"]);
    }

    /// The clock stands still while the microphone is away, so two marks can
    /// share a moment: each is reached by its place, and the second goes
    /// without taking the first with it.
    #[test]
    fn two_marks_of_one_moment_go_one_at_a_time() {
        let mut meeting = meeting("m4", 1_772_000_000_000);
        meeting.marks_ms = vec![5_000, 8_000, 8_000, 9_000];
        meeting.mark_notes = vec![
            "가".to_string(),
            "나".to_string(),
            "다".to_string(),
            "라".to_string(),
        ];

        assert!(meeting.take_mark(2, 8_000));
        assert_eq!(meeting.marks_ms, [5_000, 8_000, 9_000]);
        assert_eq!(meeting.mark_notes, ["가", "나", "라"]);

        // The other of the pair, now alone, still goes by its place.
        assert!(meeting.take_mark(1, 8_000));
        assert_eq!(meeting.marks_ms, [5_000, 9_000]);
        assert_eq!(meeting.mark_notes, ["가", "라"]);
        assert!(!meeting.take_mark(1, 8_000));
    }

    fn meeting_with_marks_and_one_note() -> Meeting {
        let mut meeting = meeting("m2", 1_772_000_000_000);
        meeting.marks_ms = vec![10_000, 20_000, 30_000];
        meeting.mark_notes = vec!["첫째".to_string()];
        meeting
    }
}
