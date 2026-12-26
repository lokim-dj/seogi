//! The secretary: what happens to a recording without anyone asking.
//!
//! A recording arrives one of three ways: recorded here, brought in by hand,
//! or found in a watched folder. From then on it needs nobody. It waits its
//! turn, is transcribed, has its minutes written, and the user is told once.
//! When a step fails it is tried again later, and whatever was achieved (the
//! original, the transcript) is kept.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use log::{error, info, warn};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use super::audio_in;
use super::calendar;
use super::chunks::RATE;
use super::config::{Config, SpeechModelNow, WatchedFolder};
use super::edits;
use super::evidence::{self, Evidence};
use super::google::Google;
use super::llm::{self, Provider, Ways};
use super::minutes;
use super::phone::{self, Arrival, Phone, PhoneStatus};
use super::pipeline::{self, Monitor, Request, Stage};
use super::polish;
use super::power::KeepAwake;
use super::recorder;
use super::store::{self, EventRef, Found, Library, Meeting, MeetingSummary, Origin, Status};
use super::templates;
use super::transcript::{LineSpeaker, NameScope, Speaker, SpeakerJoin};
use super::upload::{self, Backlog, DriveStatus, Uploads};
use super::vocab::Vocabulary;
use super::watch::{self, Ledger, Look, Settling};
// The parts below reach these as `super::vocab` and so on, as they did when
// they were in this file.
use super::{
    ask, banner, dictation, documents, feedback, mac_calendar, secrets, status, text_in,
    transcript, vocab,
};

mod changes;
mod library;
mod linked;
mod queue;
mod recording;
mod schedule;
mod tray;
mod update;

use changes::*;
pub use changes::{tidy_names, KeptTask, Naming};
pub use library::to_trash;
pub use recording::ShortcutKind;
pub use schedule::{CalendarCheck, CalendarStatus};
pub use tray::{tray_action, tray_menu};
use update::RestartGate;

/// How long to wait before trying a failed step again: one minute, then
/// longer each time, half an hour at most.
const BACKOFF_SECS: [i64; 6] = [60, 120, 300, 600, 1_200, 1_800];
/// A recording that cannot be transcribed after this many tries is failed.
const MAX_TRANSCRIBE_ATTEMPTS: u32 = 4;
/// Minutes that cannot be written after this many tries stop and wait for
/// the user or the next start ([`minutes_next`]); the transcript is kept
/// meanwhile.
const MAX_MINUTES_ATTEMPTS: u32 = 12;
/// How often minutes with no way to be written look again for one (a
/// sign-in, a saved key, a model on this computer). Waiting does not use up
/// their tries.
const LOOK_FOR_A_WAY_MS: i64 = 5 * 60_000;
/// The same when each look has a model on this computer go through the whole
/// meeting ([`wait_for_codex`]).
const RUN_HERE_AGAIN_MS: i64 = 30 * 60_000;
/// The code of minutes whose Codex is too old (`llm::trouble_code`).
const CODEX_OLD: &str = "summary_codex_old";
/// How often watched folders are looked at.
const WATCH_EVERY: Duration = Duration::from_secs(10);

/// A meeting was added or something about it changed.
#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct MeetingChanged {
    pub id: String,
}

/// A recording started or ended.
#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct RecordingChanged {
    pub recording: bool,
}

/// A calendar event is about to start (or has just started) and nothing is
/// being recorded: the moment to offer recording it.
#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct MeetingStarting {
    pub event: calendar::Event,
    /// Minutes until it starts; negative once it has.
    pub minutes_until: i32,
}

/// What the small window above everything else shows.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Banner {
    /// A calendar event is starting: offer to record it.
    Starting { event: calendar::Event },
    /// A meeting's minutes are ready.
    Ready {
        id: String,
        title: String,
        actions: u32,
        to_check: u32,
    },
}

impl Banner {
    /// Counts again on "the minutes are ready" of the meeting `now` is of,
    /// which was changed since. Not while it is written again: minutes that
    /// are not there have nothing left to check. Returns whether it reads
    /// otherwise.
    fn recount(&mut self, now: &MeetingSummary) -> bool {
        match self {
            Banner::Ready {
                id,
                actions,
                to_check,
                ..
            } if *id == now.id
                && now.status == Status::Done
                && (*actions, *to_check) != (now.actions, now.to_check) =>
            {
                (*actions, *to_check) = (now.actions, now.to_check);
                true
            }
            _ => false,
        }
    }
}

/// The banner has something new to show, or nothing any more.
#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct BannerChanged {}

/// The dictation choices were saved (from the settings or the tray), so a
/// screen showing them reads them again.
#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct DictationChanged {}

/// The main window should show this meeting.
#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct OpenMeeting {
    pub id: String,
}

/// A calendar event of today, for the band at the top.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct Upcoming {
    pub event: calendar::Event,
    /// The user turned its reminder off.
    pub muted: bool,
}

/// What the user may tell the app about a meeting. A field left out is not
/// changed.
#[derive(Clone, Debug, Default, Serialize, Deserialize, Type)]
pub struct MeetingInfo {
    pub title: Option<String>,
    pub template_id: Option<String>,
    pub customer: Option<String>,
    pub people: Option<Vec<String>>,
    /// The place or site.
    pub place: Option<String>,
    pub note: Option<String>,
    /// Names and words for this meeting only.
    pub terms: Option<Vec<String>>,
}

/// What fixing a misheard word did in a meeting.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct WordFixOutcome {
    /// How many places were fixed.
    pub places: u32,
    /// The lines as they were, to put back if the user undoes the fix.
    pub before: Vec<super::transcript::Segment>,
    /// The vocabulary learnt the misheard words, for meetings from now on.
    pub remembered: bool,
}

/// The recording in progress, as the screen shows it.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct RecordingState {
    pub id: String,
    pub started_at_ms: i64,
    pub elapsed_ms: u64,
    /// How loud the microphone is right now, 0 to 1.
    pub level: f32,
    /// When "중요 표시" was pressed, in milliseconds into the recording.
    pub marks_ms: Vec<u64>,
    pub device: String,
    /// No sound at all is arriving: the microphone is muted or not allowed.
    pub no_sound: bool,
    /// The microphone went away (a lid closed, a headset dropped) and is
    /// being opened again. The meeting stays open meanwhile.
    pub reconnecting: bool,
}

/// What bringing a file in led to.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct Imported {
    pub id: String,
    /// The same recording was already here; nothing was added.
    pub duplicate: bool,
    pub sha256: String,
}

struct Slot {
    folder: PathBuf,
    summary: MeetingSummary,
    queued_at_ms: i64,
    retry_at_ms: i64,
    /// Not tried again until the app restarts or the user asks.
    parked: bool,
}

/// A meeting moved to the trash a moment ago.
struct Trashed {
    id: String,
    /// Its Drive folder went to Drive's trash with it (decision 5 of #67).
    from_drive: bool,
    folder: PathBuf,
    sha256: String,
    /// Where it lies in the trash, when the system says.
    in_trash: Option<PathBuf>,
    at: Instant,
}

struct Active {
    id: String,
    folder: PathBuf,
    session: recorder::Session,
    started_at_ms: i64,
    marks_ms: Vec<u64>,
    _awake: KeepAwake,
}

/// Why a step could not be done.
struct Trouble {
    code: &'static str,
    detail: String,
    /// Whether trying again could help.
    retry: bool,
    /// When a signed-in plan's limit resets, in milliseconds, for minutes
    /// that wait it out ([`wait_out_limit`]).
    resets_at_ms: Option<i64>,
    /// A model on this computer went through the meeting before a Codex too
    /// old was waited for, and would each time ([`wait_for_codex`]).
    ran_here: bool,
    /// Only signed-in plans were asked: asking again puts no model here
    /// through the meeting and costs nothing per call.
    only_plans: bool,
}

impl Trouble {
    fn new(code: &'static str, error: anyhow::Error, retry: bool) -> Self {
        Self {
            code,
            detail: format!("{error:#}"),
            retry,
            resets_at_ms: None,
            ran_here: false,
            only_plans: false,
        }
    }

    /// Whether another account, signed in from here on, could write what
    /// this one could not after `attempts` tries. A sign-in that does not
    /// work uses up a try each time, so half are kept for later.
    fn another_account_may_do(&self, attempts: u32) -> bool {
        self.only_plans
            && (self.resets_at_ms.is_some()
                || (self.code == "summary_login" && attempts < MAX_MINUTES_ATTEMPTS / 2))
    }
}

pub struct Secretary {
    app: AppHandle,
    data_dir: PathBuf,
    config: Mutex<Config>,
    slots: Mutex<HashMap<String, Slot>>,
    ledger: Mutex<Ledger>,
    /// The meeting last moved to the trash, which can be brought back for a
    /// minute from the screen.
    trashed: Mutex<Option<Trashed>>,
    /// Held while a meeting is read, changed and written back by the user
    /// or by a change from the phone, so neither writes over the other.
    edit_lock: Mutex<()>,
    /// The meeting the queue has in hand, from taking it up until it is
    /// finished with, polishing and Drive included.
    in_hand: Mutex<Option<String>>,
    /// Names the user gave meetings while the queue held them (#238): its
    /// saves keep them, and their folders are renamed when it lets go.
    titles: Mutex<HashMap<String, String>>,
    /// Set when there may be work; the queue sleeps on it.
    wake: (Mutex<bool>, Condvar),
    recording: Mutex<Option<Active>>,
    /// Held while the app restarts for a new version: no recording starts.
    restart_gate: RestartGate,
    /// The user's calendars as iCalendar text, as last read.
    calendars: Mutex<Arc<calendar::Calendars>>,
    /// Set to have the calendars read again now.
    calendars_stale: std::sync::atomic::AtomicBool,
    /// The calendars are being read right now.
    calendar_reading: std::sync::atomic::AtomicBool,
    /// How the calendars answered when last read.
    calendar_status: Mutex<CalendarStatus>,
    /// What the banner window shows, if anything.
    banner: Mutex<Option<Banner>>,
    /// The reset last told of for minutes waiting out a plan's limit, so
    /// meetings waiting for the same reset are told of once.
    limit_told: Mutex<i64>,
    /// The meetings waiting for Codex to be updated, each with the ways
    /// that failed when they were last tried.
    codex_waits: Mutex<HashMap<String, Vec<Provider>>>,
    /// What the screen last saw of the tools' sign-ins.
    sign_ins: Mutex<super::sign_in::Seen>,
    /// The meeting shortcuts the system holds now; also held for the whole
    /// of a shortcut change.
    shortcuts: Mutex<recording::HeldShortcuts>,
    /// A run from the command line: no notifications, tray or shortcuts.
    quiet: bool,
    /// The phone's recordings in the user's Google Drive.
    phone: Phone,
    /// Meetings put in the same Drive folder, for the phone.
    uploads: Uploads,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Clears a "being done" flag when it goes out of scope, a panic included.
struct ClearOnDrop<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for ClearOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Transcribes with the speech model to use now (`run` does the work with
/// a model id): the chosen one, or, while it is not here, the best stand-in
/// that is, and then the outcome's stats name the chosen one. With no
/// usable model here it tries the chosen one, whose own error says why.
fn transcribe_now<E>(
    config: &Config,
    here: impl Fn(&str) -> bool,
    run: impl FnOnce(&str) -> Result<Option<pipeline::Outcome>, E>,
) -> Result<Option<pipeline::Outcome>, E> {
    let speech = config
        .speech_model_now(here)
        .unwrap_or_else(|| SpeechModelNow {
            model: config.speech_model().to_string(),
            standing_in_for: None,
        });
    let mut outcome = run(&speech.model)?;
    if let Some(outcome) = outcome.as_mut() {
        outcome.stats.stood_in_for = speech.standing_in_for;
    }
    Ok(outcome)
}

/// How long after a plan's limit resets the minutes are tried again, so the
/// plan has surely let go of it.
const AFTER_RESET_MS: i64 = 60_000;
/// When a plan does not say when its limit resets, how long minutes wait
/// before trying again.
const LIMIT_UNSAID_MS: i64 = 60 * 60_000;
/// Resets this close together are the same one, told of once.
const SAME_RESET_MS: i64 = 10 * 60_000;

/// Minutes whose plan hit its limit, with no model on this computer to
/// write them instead, wait for the limit to reset and are written then
/// (ADR 0002, 4). The try that met the limit is not counted: waiting is
/// what the user was told, and a plan costs nothing per call. Returns
/// whether to tell the user: once, not again for a meeting already waiting
/// out a limit, nor for one waiting for a reset already told of.
fn wait_out_limit(meeting: &mut Meeting, resets_at_ms: i64, told: &mut i64) -> bool {
    let already_waiting = meeting.error == "summary_limit" && meeting.retry_at_ms > 0;
    meeting.minutes_attempts = meeting.minutes_attempts.saturating_sub(1);
    meeting.error = "summary_limit".to_string();
    meeting.retry_at_ms = resets_at_ms + AFTER_RESET_MS;
    if already_waiting || (resets_at_ms - *told).abs() < SAME_RESET_MS {
        return false;
    }
    *told = resets_at_ms;
    true
}

/// Minutes that Codex would write, but the one here is too old to be asked
/// (`codex::ask`), wait for it to be updated and are written then: nothing
/// was sent, so no try is used up, and looking again only asks Codex its
/// version ([`Secretary::still_waits_for_codex`]). Unless a model here goes
/// through the whole meeting each time (`ran_here`): then half an hour
/// apart. Returns whether to tell the user: once a meeting.
fn wait_for_codex(meeting: &mut Meeting, now: i64, ran_here: bool) -> bool {
    let already_waiting = meeting.error == CODEX_OLD;
    meeting.minutes_attempts = meeting.minutes_attempts.saturating_sub(1);
    meeting.error = CODEX_OLD.to_string();
    meeting.retry_at_ms = now
        + if ran_here {
            RUN_HERE_AGAIN_MS
        } else {
            LOOK_FOR_A_WAY_MS
        };
    !already_waiting
}

/// The one notice for minutes waiting out a plan's limit, saying when
/// they are written: "구독 한도가 차서 오후 4시에 다시 써요", with the day
/// when it is not today.
fn limit_notice(korean: bool, resets_at_ms: i64, now: i64) -> String {
    use chrono::{Local, TimeZone, Timelike};
    let (Some(when), Some(today)) = (
        Local.timestamp_millis_opt(resets_at_ms).single(),
        Local.timestamp_millis_opt(now).single(),
    ) else {
        return if korean {
            "구독 한도가 차서 한도가 풀리면 다시 써요".to_string()
        } else {
            "Your plan's limit is reached. The minutes will be written once it lifts.".to_string()
        };
    };
    let days = (when.date_naive() - today.date_naive()).num_days();
    if korean {
        let half = if when.hour() < 12 { "오전" } else { "오후" };
        let hour = match when.hour() % 12 {
            0 => 12,
            hour => hour,
        };
        let day = match days {
            0 => String::new(),
            1 => "내일 ".to_string(),
            _ => when.format("%-m월 %-d일 ").to_string(),
        };
        let minute = match when.minute() {
            0 => String::new(),
            minute => format!(" {minute}분"),
        };
        format!("구독 한도가 차서 {day}{half} {hour}시{minute}에 다시 써요")
    } else {
        let day = match days {
            0 => String::new(),
            1 => "tomorrow ".to_string(),
            _ => when.format("on %b %-d ").to_string(),
        };
        format!(
            "Your plan's limit is reached. The minutes will be written {day}at {}.",
            when.format("%-I:%M %p")
        )
    }
}

fn backoff_ms(attempts: u32) -> i64 {
    let index = (attempts.saturating_sub(1) as usize).min(BACKOFF_SECS.len() - 1);
    BACKOFF_SECS[index] * 1_000
}

/// What follows minutes that could not be written.
#[derive(Debug, PartialEq, Eq)]
enum MinutesNext {
    /// Tried again after this long.
    Again { after_ms: i64 },
    /// Not tried again until the user asks or the app starts again.
    Stop,
}

/// What follows the `attempts`-th failure to write minutes: within their
/// tries they come back sooner each time; past them, or when trying again
/// cannot help, they stop (#140). A plan's limit never comes here: it is
/// waited out until its reset without using up a try ([`wait_out_limit`]).
fn minutes_next(retry: bool, attempts: u32) -> MinutesNext {
    if retry && attempts < MAX_MINUTES_ATTEMPTS {
        MinutesNext::Again {
            after_ms: backoff_ms(attempts),
        }
    } else {
        MinutesNext::Stop
    }
}

/// What the user is told when minutes fail, besides the meeting itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MinutesNotice {
    /// A plan's limit holds them: they are written after it resets, at
    /// this time (ADR 0002, 4).
    WaitingForReset(i64),
    /// They wait for the user to update Codex ([`wait_for_codex`]).
    CodexOld,
    /// Nothing tries again until the user asks.
    Stopped,
}

/// What the queue does besides saving the meeting after minutes failed.
#[derive(Debug, PartialEq, Eq)]
struct AfterFailure {
    /// Kept out of the queue until the user asks or the app starts again.
    parked: bool,
    notice: Option<MinutesNotice>,
}

/// Writes into `meeting` that its minutes failed with `trouble` at `now`,
/// and says what else to do. The cause stays in `error`, so the screen says
/// why; minutes that stopped are told by their state alone: transcribed,
/// an error, and `retry_at_ms` 0 (#140). A plan's limit (`resets_at_ms`)
/// waits for the reset without using up a try and is told of once
/// ([`wait_out_limit`], `told`), and a Codex too old waits to be updated
/// ([`wait_for_codex`]); anything else uses a try and, when they
/// stop, is told of then.
fn minutes_failed(
    meeting: &mut Meeting,
    trouble: Trouble,
    now: i64,
    told: &mut i64,
) -> AfterFailure {
    meeting.status = Status::Transcribed;
    meeting.stage.clear();
    meeting.error_detail = trouble.detail;
    if let Some(resets_at_ms) = trouble.resets_at_ms {
        let tell = wait_out_limit(meeting, resets_at_ms, told);
        return AfterFailure {
            parked: false,
            notice: tell.then_some(MinutesNotice::WaitingForReset(resets_at_ms)),
        };
    }
    if trouble.code == CODEX_OLD {
        let tell = wait_for_codex(meeting, now, trouble.ran_here);
        return AfterFailure {
            parked: false,
            notice: tell.then_some(MinutesNotice::CodexOld),
        };
    }
    meeting.error = trouble.code.to_string();
    match minutes_next(trouble.retry, meeting.minutes_attempts) {
        MinutesNext::Again { after_ms } => {
            meeting.retry_at_ms = now + after_ms;
            AfterFailure {
                parked: false,
                notice: None,
            }
        }
        MinutesNext::Stop => {
            meeting.retry_at_ms = 0;
            AfterFailure {
                parked: true,
                notice: Some(MinutesNotice::Stopped),
            }
        }
    }
}

impl Secretary {
    /// Reads the library and gets ready; nothing runs until [`start`].
    ///
    /// [`start`]: Secretary::start
    pub fn new(app: &AppHandle, data_dir: PathBuf, config: Config, quiet: bool) -> Arc<Self> {
        let google = Arc::new(Google::new(&data_dir));
        let secretary = Arc::new(Self {
            app: app.clone(),
            ledger: Mutex::new(Ledger::load(&data_dir)),
            phone: Phone::new(&data_dir, google.clone()),
            uploads: Uploads::new(&data_dir, google),
            trashed: Mutex::new(None),
            edit_lock: Mutex::new(()),
            in_hand: Mutex::new(None),
            titles: Mutex::new(HashMap::new()),
            data_dir,
            config: Mutex::new(config),
            slots: Mutex::new(HashMap::new()),
            wake: (Mutex::new(true), Condvar::new()),
            recording: Mutex::new(None),
            restart_gate: RestartGate::default(),
            calendars: Mutex::default(),
            calendars_stale: std::sync::atomic::AtomicBool::new(true),
            calendar_reading: std::sync::atomic::AtomicBool::new(false),
            calendar_status: Mutex::new(CalendarStatus::default()),
            banner: Mutex::new(None),
            limit_told: Mutex::new(0),
            codex_waits: Mutex::default(),
            sign_ins: Mutex::default(),
            shortcuts: Mutex::new(Default::default()),
            quiet,
        });
        secretary.read_library();
        secretary
    }

    /// The secretary of a running app.
    pub fn of(app: &AppHandle) -> Option<Arc<Self>> {
        app.try_state::<Arc<Secretary>>()
            .map(|state| state.inner().clone())
    }

    /// Starts the queue and the folder watcher, and picks up what a crash or
    /// a restart left unfinished.
    pub fn start(self: &Arc<Self>) {
        self.recover();
        for (name, run) in [
            ("seogi-queue", Self::work_loop as fn(Arc<Self>)),
            ("seogi-watch", Self::watch_loop as fn(Arc<Self>)),
            ("seogi-calendar", Self::calendar_loop as fn(Arc<Self>)),
        ] {
            let me = self.clone();
            if let Err(e) = std::thread::Builder::new()
                .name(name.into())
                .spawn(move || run(me))
            {
                error!("Could not start {name}: {e}");
            }
        }
        if !self.quiet {
            let me = self.clone();
            if let Err(e) = std::thread::Builder::new()
                .name("seogi-phone".into())
                .spawn(move || me.phone_loop())
            {
                error!("Could not start seogi-phone: {e}");
            }
            let me = self.clone();
            if let Err(e) = std::thread::Builder::new()
                .name("seogi-drive".into())
                .spawn(move || me.drive_loop())
            {
                error!("Could not start seogi-drive: {e}");
            }
            self.register_shortcuts();
            super::banner::prepare(&self.app);
        }
        // For looking at the banner while working on it:
        // SEOGI_TEST_BANNER=starting or ready shows one a moment after the
        // app starts.
        if let Ok(kind) = std::env::var("SEOGI_TEST_BANNER") {
            let me = self.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(4));
                let now = now_ms();
                me.show_banner(if kind == "ready" {
                    Banner::Ready {
                        id: me
                            .meetings()
                            .first()
                            .map_or(String::new(), |m| m.id.clone()),
                        title: "[미팅] 새봄타일 / 욕실 타일 샘플".to_string(),
                        actions: 4,
                        to_check: 1,
                    }
                } else {
                    Banner::Starting {
                        event: calendar::Event {
                            uid: "test".to_string(),
                            title: "[회의실A] 김서윤 / 초도 상담".to_string(),
                            start_ms: now,
                            end_ms: now + 3_600_000,
                            location: String::new(),
                            attendees: Vec::new(),
                        },
                    }
                });
            });
        }
    }

    // ----- settings ---------------------------------------------------------

    pub fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    /// The language recordings are in, which dictation listens for too.
    pub fn language(&self) -> String {
        lock(&self.config).language.clone()
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Saves what a screen changed: the settings that differ between
    /// `before`, the copy it read, and `after`, the one it sends back.
    /// Every other setting stays as it is now, so a screen holding an old
    /// copy cannot undo what another place changed meanwhile
    /// ([`Config::with_changes`]).
    pub fn set_config(&self, before: &Config, after: &Config) -> Result<()> {
        self.update_config(|current| {
            *current = current.with_changes(before, after)?;
            Ok(())
        })
    }

    /// Changes the settings and saves them: `change` is applied to what is
    /// saved now, under the lock, so two places changing different settings
    /// never undo each other. The dictation settings change only through
    /// [`Secretary::update_dictation`]. A new library folder is read at
    /// once; meetings in the old one stay where they are.
    pub fn update_config(&self, change: impl FnOnce(&mut Config) -> Result<()>) -> Result<()> {
        let library_moved = {
            let mut current = lock(&self.config);
            let mut config = current.clone();
            change(&mut config)?;
            config.keep_dictation_of(&current);
            config.keep_shortcuts_of(&current);
            config.save(&self.data_dir)?;
            let moved = current.library() != config.library();
            *current = config;
            moved
        };
        self.calendars_stale
            .store(true, std::sync::atomic::Ordering::Release);
        if library_moved {
            self.read_library();
        }
        self.minutes_may_go();
        self.wake();
        // A meeting waiting for "이 컴퓨터에서 녹음한 회의도 올리기" may go now.
        self.uploads.wake_up();
        Ok(())
    }

    /// The one way the dictation settings in `seogi.json` change: `change`
    /// is applied to what is saved now, under the lock, and the result is
    /// saved. So the settings screen and the tray never undo each other.
    /// Nothing else is read again.
    pub fn update_dictation(
        &self,
        change: impl FnOnce(&mut super::dictation::DictationConfig),
    ) -> Result<()> {
        let mut current = lock(&self.config);
        let mut config = current.clone();
        change(&mut config.dictation);
        config.save(&self.data_dir)?;
        *current = config;
        Ok(())
    }

    fn library(&self) -> Library {
        Library::new(lock(&self.config).library())
    }

    /// Starts watching `folder` for new recordings, making it if need be.
    /// Recordings already in it are left alone.
    pub fn watch_folder(&self, folder: &Path) -> Result<()> {
        std::fs::create_dir_all(folder)
            .with_context(|| format!("could not create {}", folder.display()))?;
        let path = folder.display().to_string();
        self.update_config(|config| {
            match config.watched.iter_mut().find(|w| w.path == path) {
                Some(watched) => watched.enabled = true,
                None => config.watched.push(WatchedFolder {
                    path,
                    enabled: true,
                    template_id: String::new(),
                    since_ms: now_ms(),
                }),
            }
            Ok(())
        })?;
        // What is in it now is noted at once, so that a file dropped in a
        // moment later is new.
        self.note_watched_folders();
        Ok(())
    }

    /// Notes, for each watched folder not yet looked at, the recordings it
    /// already holds: they are left alone.
    fn note_watched_folders(&self) {
        for watched in self.config().watched.iter().filter(|w| w.enabled) {
            let folder = Path::new(&watched.path);
            let mut ledger = lock(&self.ledger);
            if let watch::Noted::Now(left) = ledger.note_what_is_there(folder, watched.since_ms) {
                info!(
                    "Watching {}: {left} recording(s) already there are left alone",
                    folder.display()
                );
                if let Err(e) = ledger.save(&self.data_dir) {
                    warn!("Could not save the ledger: {e:#}");
                }
            }
        }
    }

    // ----- telling the user -------------------------------------------------

    fn notify(&self, title: &str, body: &str) {
        if self.quiet {
            return;
        }
        use tauri_plugin_notification::NotificationExt;
        if let Err(e) = self
            .app
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show()
        {
            warn!("Could not show a notification: {e}");
        }
    }
}

fn shown_title(meeting: &Meeting) -> String {
    if meeting.title.is_empty() {
        meeting.recorded_at()
    } else {
        meeting.title.clone()
    }
}

fn is_korean(app: &AppHandle) -> bool {
    crate::settings::get_settings(app)
        .app_language
        .starts_with("ko")
}

/// The Korean text, or the English one when the app is not set to Korean.
fn say<'a>(app: &AppHandle, korean: &'a str, english: &'a str) -> &'a str {
    if is_korean(app) {
        korean
    } else {
        english
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "The minutes are ready" counts what is left to check as lines are
    /// answered, of its own meeting only.
    #[test]
    fn the_ready_banner_counts_again_when_its_meeting_changes() {
        let meeting = Meeting::new(1_800_000_000_000, Origin::Recorded, "a.wav");
        let mut now = meeting.summary(Path::new("/nowhere"));
        (now.actions, now.to_check, now.status) = (4, 1, Status::Done);
        let mut banner = Banner::Ready {
            id: now.id.clone(),
            title: "상담".into(),
            actions: 4,
            to_check: 2,
        };
        assert!(banner.recount(&now));
        assert!(matches!(banner, Banner::Ready { to_check: 1, .. }));
        assert!(!banner.recount(&now));
        now.to_check = 0;
        now.status = Status::Transcribed;
        assert!(!banner.recount(&now));
        now.status = Status::Done;
        now.id = "another".into();
        assert!(!banner.recount(&now));
    }

    /// Minutes that wait out a plan's limit wait until it resets without
    /// using up a try, and the user hears of it once: not again at each
    /// reset that comes and goes still limited, and not once per meeting
    /// waiting for the same reset (ADR 0002, 4).
    #[test]
    fn a_plans_limit_is_waited_out_with_one_notice() {
        let now = 1_800_000_000_000;
        let resets = now + 3 * 3_600_000;
        let mut announced = 0;
        let mut first = Meeting::new(now, Origin::Recorded, "a.wav");
        first.minutes_attempts = 3;
        assert!(wait_out_limit(&mut first, resets, &mut announced));
        assert_eq!(first.minutes_attempts, 2);
        assert_eq!(first.error, "summary_limit");
        assert!(first.retry_at_ms >= resets && first.retry_at_ms <= resets + 5 * 60_000);

        // Another meeting waiting for the same reset: no second notice.
        let mut second = Meeting::new(now, Origin::Recorded, "b.wav");
        second.minutes_attempts = 1;
        assert!(!wait_out_limit(&mut second, resets, &mut announced));
        assert_eq!(second.minutes_attempts, 0);

        // Still limited after the reset (a weekly limit behind the daily
        // one): the meeting keeps waiting, and says nothing more.
        let later = resets + 24 * 3_600_000;
        first.minutes_attempts += 1;
        assert!(!wait_out_limit(&mut first, later, &mut announced));
        assert_eq!(first.minutes_attempts, 2);
        assert!(first.retry_at_ms >= later);
    }

    fn limit_trouble(resets_at_ms: Option<i64>) -> Trouble {
        let mut trouble = Trouble::new(
            "summary_limit",
            anyhow::anyhow!("Claude Code: You've hit your limit · resets 4pm"),
            true,
        );
        trouble.resets_at_ms = resets_at_ms;
        trouble
    }

    /// The queue's handling of minutes that failed: a plan's limit waits
    /// for its reset, uses no try, is not set aside, and is told of once;
    /// any other failure counts a try and, at the last, is set aside.
    #[test]
    fn minutes_that_failed_on_a_plans_limit_wait_for_the_reset() {
        let now = 1_800_000_000_000;
        let resets = now + 2 * 3_600_000;
        let mut told = 0;
        let mut meeting = Meeting::new(now, Origin::Recorded, "a.wav");
        meeting.minutes_attempts = MAX_MINUTES_ATTEMPTS;
        let after = minutes_failed(&mut meeting, limit_trouble(Some(resets)), now, &mut told);
        assert_eq!(after.notice, Some(MinutesNotice::WaitingForReset(resets)));
        assert!(!after.parked);
        assert_eq!(meeting.minutes_attempts, MAX_MINUTES_ATTEMPTS - 1);
        assert_eq!(meeting.status, Status::Transcribed);
        assert_eq!(meeting.error, "summary_limit");
        assert!(meeting.retry_at_ms > resets);

        // Tried again at the reset and still limited: no second notice.
        meeting.minutes_attempts += 1;
        let after = minutes_failed(&mut meeting, limit_trouble(Some(resets)), resets, &mut told);
        assert_eq!(after.notice, None);
        assert!(!after.parked);
        assert_eq!(meeting.minutes_attempts, MAX_MINUTES_ATTEMPTS - 1);

        // Any other failure: a try used, set aside at the last, told then.
        let mut other = Meeting::new(now, Origin::Recorded, "b.wav");
        other.minutes_attempts = 1;
        let after = minutes_failed(&mut other, limit_trouble(None), now, &mut told);
        assert_eq!(after.notice, None);
        assert!(!after.parked);
        assert_eq!(other.retry_at_ms, now + backoff_ms(1));
        other.minutes_attempts = MAX_MINUTES_ATTEMPTS;
        let after = minutes_failed(&mut other, limit_trouble(None), now, &mut told);
        assert_eq!(after.notice, Some(MinutesNotice::Stopped));
        assert!(after.parked);
        assert_eq!(other.retry_at_ms, 0);
    }

    /// The notice says when, in plain words, today or another day.
    #[test]
    fn the_limit_notice_says_when() {
        use chrono::{Local, TimeZone};
        let at = |d, h, m| {
            Local
                .with_ymd_and_hms(2026, 11, d, h, m, 0)
                .unwrap()
                .timestamp_millis()
        };
        let now = at(29, 13, 0);
        assert_eq!(
            limit_notice(true, at(29, 16, 0), now),
            "구독 한도가 차서 오후 4시에 다시 써요"
        );
        assert_eq!(
            limit_notice(true, at(30, 9, 30), now),
            "구독 한도가 차서 내일 오전 9시 30분에 다시 써요"
        );
        let dec = Local
            .with_ymd_and_hms(2026, 12, 3, 0, 5, 0)
            .unwrap()
            .timestamp_millis();
        assert_eq!(
            limit_notice(true, dec, now),
            "구독 한도가 차서 12월 3일 오전 12시 5분에 다시 써요"
        );
        assert_eq!(
            limit_notice(false, at(29, 16, 0), now),
            "Your plan's limit is reached. The minutes will be written at 4:00 PM."
        );
        assert_eq!(
            limit_notice(false, at(30, 9, 30), now),
            "Your plan's limit is reached. The minutes will be written tomorrow at 9:30 AM."
        );
        assert_eq!(
            limit_notice(false, dec, now),
            "Your plan's limit is reached. The minutes will be written on Dec 3 at 12:05 AM."
        );
    }

    #[test]
    fn a_read_that_panics_still_lets_the_calendars_be_read_again() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let reading = AtomicBool::new(true);
        let read = std::panic::catch_unwind(|| {
            let _done = ClearOnDrop(&reading);
            panic!("the read broke");
        });
        assert!(read.is_err());
        assert!(!reading.load(Ordering::Acquire));
    }

    /// The path a recording takes in `Secretary::transcribe`: the chosen
    /// model when it is here; while it is not, the best stand-in, named in
    /// the meeting's stats; with none here, the chosen one (whose error
    /// says why; `process` keeps the recording waiting before that).
    #[test]
    fn a_recording_is_transcribed_by_a_stand_in_while_its_model_is_missing() {
        use super::super::config::{FUN_ASR_NANO, QWEN3_ASR_1_7B, WHISPER_TURBO};
        use super::super::transcript::Transcript;
        let run = |model: &str| -> Result<Option<pipeline::Outcome>, ()> {
            Ok(Some(pipeline::Outcome {
                transcript: Transcript {
                    language: "ko".into(),
                    model: model.to_string(),
                    segments: Vec::new(),
                    speakers: Vec::new(),
                    corrections: Vec::new(),
                    missed: Vec::new(),
                },
                stats: pipeline::Stats::default(),
            }))
        };
        let with = |ids: &'static [&'static str]| move |id: &str| ids.contains(&id);
        let config = Config::default();

        let done = transcribe_now(&config, with(&[QWEN3_ASR_1_7B, WHISPER_TURBO]), run)
            .unwrap()
            .unwrap();
        assert_eq!(done.transcript.model, QWEN3_ASR_1_7B);
        assert_eq!(done.stats.stood_in_for, None);

        let done = transcribe_now(&config, with(&[WHISPER_TURBO, FUN_ASR_NANO]), run)
            .unwrap()
            .unwrap();
        assert_eq!(done.transcript.model, WHISPER_TURBO);
        assert_eq!(done.stats.stood_in_for.as_deref(), Some(QWEN3_ASR_1_7B));

        // A model the user picked is used when it is here, and nothing is
        // said to stand in.
        let picked = Config {
            speech_model: WHISPER_TURBO.to_string(),
            ..Config::default()
        };
        let done = transcribe_now(&picked, with(&[WHISPER_TURBO]), run)
            .unwrap()
            .unwrap();
        assert_eq!(done.transcript.model, WHISPER_TURBO);
        assert_eq!(done.stats.stood_in_for, None);

        // Nothing here: the chosen model is tried and its error comes back.
        let mut tried = String::new();
        let failed = transcribe_now(&config, with(&[]), |model| {
            tried = model.to_string();
            Err::<Option<pipeline::Outcome>, _>("not downloaded")
        });
        assert_eq!(failed.err(), Some("not downloaded"));
        assert_eq!(tried, QWEN3_ASR_1_7B);
        assert!(config.speech_model_now(with(&[])).is_none());
    }

    #[test]
    fn retries_wait_longer_each_time_up_to_half_an_hour() {
        assert_eq!(backoff_ms(1), 60_000);
        assert_eq!(backoff_ms(2), 120_000);
        assert_eq!(backoff_ms(6), 1_800_000);
        assert_eq!(backoff_ms(40), 1_800_000);
        assert_eq!(backoff_ms(0), 60_000);
    }

    /// Minutes that keep failing (#140): within their tries they come back
    /// sooner; past them, or when trying again cannot help, they stop and
    /// wait for the user. A plan's limit is not counted here at all: it
    /// waits for its reset ([`wait_out_limit`]).
    #[test]
    fn minutes_that_keep_failing_stop_after_their_tries() {
        assert_eq!(
            minutes_next(true, 1),
            MinutesNext::Again { after_ms: 60_000 }
        );
        assert_eq!(
            minutes_next(true, MAX_MINUTES_ATTEMPTS - 1),
            MinutesNext::Again {
                after_ms: 1_800_000
            }
        );
        assert_eq!(minutes_next(true, MAX_MINUTES_ATTEMPTS), MinutesNext::Stop);
        assert_eq!(
            minutes_next(true, MAX_MINUTES_ATTEMPTS + 30),
            MinutesNext::Stop
        );
        assert_eq!(minutes_next(false, 1), MinutesNext::Stop);
    }

    fn a_failure(code: &'static str) -> Trouble {
        Trouble {
            code,
            detail: "it broke".to_string(),
            retry: true,
            resets_at_ms: None,
            ran_here: false,
            only_plans: false,
        }
    }

    /// A Codex too old to be asked: the minutes wait for the update without
    /// using a try, however long it takes, and the user is told once.
    #[test]
    fn minutes_wait_for_codex_to_be_updated() {
        let mut meeting = Meeting::new(0, Origin::Recorded, "녹음.wav");
        for round in 0..40 {
            let now = round * LOOK_FOR_A_WAY_MS;
            meeting.minutes_attempts += 1;
            let after = minutes_failed(&mut meeting, a_failure(CODEX_OLD), now, &mut 0);
            assert!(!after.parked);
            assert_eq!(
                after.notice,
                (round == 0).then_some(MinutesNotice::CodexOld)
            );
            assert_eq!(meeting.minutes_attempts, 0);
            assert_eq!(meeting.error, "summary_codex_old");
            assert_eq!(meeting.retry_at_ms, now + LOOK_FOR_A_WAY_MS);
        }
    }

    /// What the queue writes when the minutes fail (#140): the cause is
    /// kept, so the screen says why; within the tries they come back later;
    /// on the twelfth failure they stop, parked with nothing to wait for
    /// (the state the screens read as "stopped"), and the user is told once;
    /// a plan's limit waits for its reset instead, without using a try.
    #[test]
    fn a_failure_keeps_its_cause_and_the_twelfth_stops_and_says_so_once() {
        let now = 1_000_000;
        let mut meeting = Meeting::new(0, Origin::Recorded, "녹음.wav");
        meeting.status = Status::Working;
        meeting.stage = "writing_minutes".to_string();
        meeting.minutes_attempts = 3;
        let after = minutes_failed(
            &mut meeting,
            a_failure("summary_model_refused"),
            now,
            &mut 0,
        );
        assert_eq!(
            after,
            AfterFailure {
                parked: false,
                notice: None
            }
        );
        assert_eq!(meeting.status, Status::Transcribed);
        assert!(meeting.stage.is_empty());
        assert_eq!(meeting.error, "summary_model_refused");
        assert_eq!(meeting.error_detail, "it broke");
        assert_eq!(meeting.retry_at_ms, now + backoff_ms(3));

        meeting.minutes_attempts = MAX_MINUTES_ATTEMPTS;
        let after = minutes_failed(
            &mut meeting,
            a_failure("summary_model_refused"),
            now,
            &mut 0,
        );
        assert_eq!(
            after,
            AfterFailure {
                parked: true,
                notice: Some(MinutesNotice::Stopped)
            }
        );
        assert_eq!(meeting.status, Status::Transcribed);
        assert_eq!(meeting.error, "summary_model_refused");
        assert_eq!(meeting.retry_at_ms, 0);
        // The list of meetings sees the same state.
        let summary = meeting.summary(Path::new("회의"));
        assert_eq!(summary.error, "summary_model_refused");
        assert_eq!(summary.retry_at_ms, 0);

        // A key's limit stops too, its cause kept.
        let after = minutes_failed(&mut meeting, a_failure("summary_limit"), now, &mut 0);
        assert!(after.parked);
        assert_eq!(after.notice, Some(MinutesNotice::Stopped));
        assert_eq!(meeting.error, "summary_limit");
        assert_eq!(meeting.retry_at_ms, 0);

        // A plan's limit, even past the tries: it waits for its reset,
        // neither stopped nor counted, and is told of once.
        let mut told = 0;
        let mut limited = a_failure("summary_limit");
        limited.resets_at_ms = Some(now + 3_600_000);
        let after = minutes_failed(&mut meeting, limited, now, &mut told);
        assert_eq!(
            after,
            AfterFailure {
                parked: false,
                notice: Some(MinutesNotice::WaitingForReset(now + 3_600_000))
            }
        );
        assert_eq!(meeting.minutes_attempts, MAX_MINUTES_ATTEMPTS - 1);
        assert!(meeting.retry_at_ms > now + 3_600_000);
        assert_eq!(meeting.error, "summary_limit");
    }
}
