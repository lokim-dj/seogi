//! Restarting, and the queue: transcribing, writing the minutes, trying
//! again later when a step fails.

use super::*;
use crate::seogi::key_check::{key_of, Checks, KeyCheck};
use crate::seogi::sign_in::{SignIns, Tool};

impl Slot {
    /// Whether the queue may take this meeting up now: waiting its turn,
    /// not set aside, and any wait before trying again over.
    pub(super) fn due(&self, now: i64) -> bool {
        matches!(self.summary.status, Status::Queued | Status::Transcribed)
            && !self.parked
            && self.retry_at_ms <= now
    }
}

impl Secretary {
    // ----- restarting -------------------------------------------------------

    /// What a crash or a restart left half done goes back in the queue.
    pub(super) fn recover(&self) {
        let unfinished: Vec<(PathBuf, Status)> = lock(&self.slots)
            .values()
            .filter(|slot| matches!(slot.summary.status, Status::Recording | Status::Working))
            .map(|slot| (slot.folder.clone(), slot.summary.status))
            .collect();
        for (folder, status) in unfinished {
            let Ok(mut meeting) = Library::read(&folder) else {
                continue;
            };
            let result = if status == Status::Recording {
                let path = folder.join(&meeting.audio_file);
                // Still being written: another copy of the app is recording.
                let fresh =
                    Look::at(&path).is_some_and(|look| now_ms() - look.modified_ms < 15_000);
                if fresh {
                    continue;
                }
                let frames = recorder::repair(&path).unwrap_or(0);
                meeting.duration_ms = frames * 1_000 / u64::from(recorder::RATE);
                info!(
                    "Recovering the recording {} ({} s)",
                    meeting.id,
                    meeting.duration_ms / 1_000
                );
                self.queue_recorded(
                    &mut meeting,
                    &folder,
                    Some((
                        "app_stopped",
                        "the app stopped while this was being recorded".to_string(),
                    )),
                )
            } else {
                meeting.status = if meeting.transcript.is_some() {
                    Status::Transcribed
                } else {
                    Status::Queued
                };
                meeting.stage.clear();
                meeting.percent = 0;
                self.save(&meeting, &folder)
            };
            if let Err(e) = result {
                warn!("Could not recover {}: {e:#}", folder.display());
            }
        }
    }

    // ----- the queue --------------------------------------------------------

    pub(super) fn wake(&self) {
        *lock(&self.wake.0) = true;
        self.wake.1.notify_all();
    }

    pub(super) fn work_loop(self: Arc<Self>) {
        llm::remove_left_rules(&std::env::temp_dir());
        loop {
            match self.next_job() {
                Some(id) => {
                    // The faint dot while minutes are being written.
                    if !self.quiet {
                        super::status::set_meeting_busy(&self.app, true);
                    }
                    let result = self.process(&id);
                    *lock(&self.in_hand) = None;
                    // A name given meanwhile renames the folder now (#238).
                    self.settle_title(&id);
                    if let Err(e) = result {
                        // The meeting's own record could not be read or
                        // written. Leave it be for a while, not in a spin.
                        error!("Could not work on {id}: {e:#}");
                        if let Some(slot) = lock(&self.slots).get_mut(&id) {
                            slot.retry_at_ms = now_ms() + 60_000;
                        }
                    }
                }
                None => {
                    // Nothing left to do, however the last job ended: the
                    // faint dot goes. Checked here rather than after each
                    // job, so a job that failed (its retry written only
                    // afterwards) cannot pass for the next one and leave the
                    // dot on. Setting it when already off does nothing.
                    if !self.quiet {
                        super::status::set_meeting_busy(&self.app, false);
                    }
                    let mut woken = lock(&self.wake.0);
                    if !*woken {
                        // Wakes on its own too: a retry may have come due.
                        woken = self
                            .wake
                            .1
                            .wait_timeout(woken, Duration::from_secs(15))
                            .map_or_else(|e| e.into_inner().0, |(guard, _)| guard);
                    }
                    *woken = false;
                }
            }
        }
    }

    /// The meeting to work on next: recordings waiting to be transcribed
    /// first, in the order they arrived, then minutes waiting to be retried.
    /// None while the app restarts for a new version, so no job starts
    /// only to be cut off; looked at under the meetings' lock, the one the
    /// restart is agreed under.
    fn next_job(&self) -> Option<String> {
        let now = now_ms();
        let slots = lock(&self.slots);
        if self.restart_gate.held() {
            return None;
        }
        let id = slots
            .iter()
            .filter(|(_, slot)| slot.due(now))
            .min_by_key(|(_, slot)| (slot.summary.status != Status::Queued, slot.queued_at_ms))
            .map(|(id, _)| id.clone())?;
        // Taken in hand under the meetings' lock, the one a rename moves a
        // folder under (#238): no folder moves once the queue has its path.
        *lock(&self.in_hand) = Some(id.clone());
        Some(id)
    }

    /// Whether nothing is waiting or being worked on. Minutes waiting for a
    /// model that cannot be reached do not count: that can last for hours.
    pub fn is_settled(&self) -> bool {
        !lock(&self.slots).values().any(|slot| {
            matches!(slot.summary.status, Status::Queued | Status::Working)
                && slot.summary.error != "speech_model_missing"
        })
    }

    /// The speech model to transcribe with now: the chosen one, or one that
    /// stands in while it is not on this computer; `None` when no usable
    /// model is here yet.
    pub(super) fn speech_model_now(&self) -> Option<SpeechModelNow> {
        self.config().speech_model_now(self.model_here())
    }

    /// Whether a speech model is downloaded. Without the model manager (a
    /// run that has none) every model counts as here, as it always did.
    fn model_here(&self) -> impl Fn(&str) -> bool + '_ {
        use crate::managers::model::ModelManager;
        let models = self.app.try_state::<Arc<ModelManager>>();
        move |id: &str| {
            models.as_ref().is_none_or(|models| {
                models
                    .get_model_info(id)
                    .is_some_and(|model| model.is_downloaded)
            })
        }
    }

    fn process(&self, id: &str) -> Result<()> {
        let mut folder = self.folder(id)?;
        let mut meeting = Library::read(&folder)?;
        let _awake = KeepAwake::new();
        let started = Instant::now();
        let cancel = AtomicBool::new(false);

        if meeting.transcript.is_none() && self.speech_model_now().is_none() {
            // Nothing is wrong with the recording. It waits, without using
            // up its tries, until the model has been downloaded.
            if meeting.error != "speech_model_missing" {
                meeting.error = "speech_model_missing".to_string();
                meeting.status = Status::Queued;
                self.save(&meeting, &folder)?;
            }
            if let Some(slot) = lock(&self.slots).get_mut(id) {
                slot.retry_at_ms = now_ms() + 30_000;
            }
            return Ok(());
        }

        if meeting.transcript.is_none() {
            meeting.status = Status::Working;
            meeting.stage = "decoding".to_string();
            meeting.percent = 0;
            meeting.error.clear();
            meeting.error_detail.clear();
            meeting.attempts += 1;
            self.save(&meeting, &folder)?;

            match self.transcribe(&mut meeting, &folder, &cancel) {
                Ok(true) => {}
                Ok(false) => {
                    meeting.status = Status::Queued;
                    meeting.stage.clear();
                    return self.save(&meeting, &folder);
                }
                Err(trouble) => return self.set_back(&mut meeting, &folder, trouble),
            }
            // The start time may be known better now; the folder is named by
            // it, and by a name the user gave meanwhile (#238).
            self.take_given_title(&mut meeting);
            folder = Library::retitle_folder(&folder, meeting.started_at_ms, &meeting.title);
            meeting.status = Status::Transcribed;
            meeting.stage.clear();
            meeting.retry_at_ms = 0;
            meeting.total_ms += started.elapsed().as_millis() as u64;
            self.save(&meeting, &folder)?;
            self.write_evidence(&meeting, &folder);
        }

        let has_speech = meeting
            .transcript
            .as_ref()
            .is_some_and(|transcript| !transcript.segments.is_empty());
        if !has_speech {
            meeting.status = Status::Done;
            meeting.error = "no_speech".to_string();
            meeting.percent = 100;
            self.save(&meeting, &folder)?;
            self.notify(
                say(
                    &self.app,
                    "녹음에서 말소리를 찾지 못했습니다",
                    "No speech was found in the recording",
                ),
                &shown_title(&meeting),
            );
            return Ok(());
        }

        // Minutes asked for again replace the old ones only once written;
        // a draft is shown first only where there are none (#227).
        let rewriting = !meeting.minutes.is_empty() && meeting.rewrite_minutes;
        let from_draft = meeting.has_draft();
        if meeting.wants_minutes() {
            let to_try = self.ways_to_write();
            if to_try.is_empty() {
                return self.wait_for_a_way(&mut meeting, &folder);
            }
            if self.still_waits_for_codex(&meeting, &to_try) {
                if let Some(slot) = lock(&self.slots).get_mut(id) {
                    slot.retry_at_ms = now_ms() + LOOK_FOR_A_WAY_MS;
                }
                return Ok(());
            }
            let minutes_started = Instant::now();
            self.save_queue_fields(&mut meeting, &folder, |meeting| {
                meeting.status = Status::Working;
                meeting.stage = "writing_minutes".to_string();
                meeting.percent = 80;
                meeting.minutes_attempts += 1;
            })?;

            // The meeting is read again before each save from here on: the
            // user may have ticked, changed or named things on the draft.
            match self.write_minutes(&mut meeting, &folder, &to_try, &cancel) {
                Ok(true) => {}
                Ok(false) => {
                    return self.save_queue_fields(&mut meeting, &folder, |meeting| {
                        meeting.status = Status::Transcribed;
                        meeting.stage.clear();
                    });
                }
                Err(trouble) => {
                    // The transcript is kept and readable; the minutes are
                    // tried again later. A draft stays, as a draft.
                    warn!(
                        "Minutes for {} failed (try {}): {}",
                        meeting.id, meeting.minutes_attempts, trouble.detail
                    );
                    if trouble.code == CODEX_OLD {
                        lock(&self.codex_waits).insert(meeting.id.clone(), to_try);
                    }
                    let another_account = trouble.another_account_may_do(meeting.minutes_attempts);
                    let mut after = None;
                    self.save_queue_fields(&mut meeting, &folder, |meeting| {
                        after = Some(minutes_failed(
                            meeting,
                            trouble,
                            now_ms(),
                            &mut lock(&self.limit_told),
                        ));
                    })?;
                    if another_account {
                        lock(&self.sign_ins).minutes_failed();
                    }
                    let Some(after) = after else {
                        return Ok(());
                    };
                    if after.parked {
                        if let Some(slot) = lock(&self.slots).get_mut(&meeting.id) {
                            slot.parked = true;
                        }
                    }
                    match after.notice {
                        Some(MinutesNotice::WaitingForReset(resets_at_ms)) => self.notify(
                            say(
                                &self.app,
                                "회의록을 아직 쓰지 못했습니다",
                                "The minutes are not written yet",
                            ),
                            &limit_notice(is_korean(&self.app), resets_at_ms, now_ms()),
                        ),
                        Some(MinutesNotice::CodexOld) => self.notify(
                            say(
                                &self.app,
                                "회의록을 아직 쓰지 못했습니다",
                                "The minutes are not written yet",
                            ),
                            say(
                                &self.app,
                                "이 컴퓨터의 Codex 버전으로는 안전하게 쓸 수 없습니다. Codex를 업데이트하면 알아서 씁니다. 이미 최신이면 서기를 업데이트해 주세요.",
                                "This version of Codex cannot be used safely. Update Codex and the minutes are written by themselves. If it is up to date, update Seogi.",
                            ),
                        ),
                        Some(MinutesNotice::Stopped) => self.notify(
                            say(
                                &self.app,
                                "회의록을 쓰지 못했습니다",
                                "The minutes could not be written",
                            ),
                            say(
                                &self.app,
                                "여러 번 해 봤지만 쓰지 못했습니다. 받아쓴 글은 저장했습니다. 회의록의 ··· 에서 회의록 다시 쓰기를 눌러 주세요.",
                                "Tried several times without success. The transcript is saved. Open the minutes and choose Write the minutes again.",
                            ),
                        ),
                        None => {}
                    }
                    return Ok(());
                }
            }
            meeting.minutes_ms = minutes_started.elapsed().as_millis() as u64;
            meeting.total_ms += meeting.minutes_ms;
        }

        self.take_given_title(&mut meeting);
        folder = Library::retitle_folder(&folder, meeting.started_at_ms, &meeting.title);
        meeting.status = Status::Done;
        meeting.stage.clear();
        meeting.percent = 100;
        meeting.error.clear();
        meeting.error_detail.clear();
        meeting.retry_at_ms = 0;
        self.save(&meeting, &folder)?;
        if rewriting || from_draft {
            // New minutes, new tasks: changes made to the old ones, here and
            // on the phone, are set aside now that the old ones are gone
            // (what was done to a draft is in the new ones already).
            self.uploads.reset_edits(&meeting.id, now_ms());
        }
        self.write_evidence(&meeting, &folder);
        self.leave_minutes_beside_source(&meeting, &folder);

        let summary = meeting.summary(&folder);
        info!(
            "Minutes ready for {}: {} verified, {} to check, in {} s",
            meeting.id,
            summary.verified,
            summary.to_check,
            meeting.total_ms / 1_000
        );
        self.show_banner(Banner::Ready {
            id: meeting.id.clone(),
            title: shown_title(&meeting),
            actions: summary.actions,
            to_check: summary.to_check,
        });
        self.polish(&meeting.id, &cancel);
        self.put_in_drive(&meeting);
        Ok(())
    }

    /// Polishes a finished meeting's transcript for reading, when the user
    /// turned it on (#108), with the model that writes the minutes. Only the
    /// polished layer is saved, onto the meeting as it is by then, so a fix
    /// the user made meanwhile stays; nothing else of it changes.
    fn polish(&self, id: &str, cancel: &AtomicBool) {
        let config = self.config();
        if !config.polish {
            return;
        }
        let Ok(meeting) = self.meeting(id) else {
            return;
        };
        let keychain = |name: &str| super::secrets::get(name);
        let vocabulary = config.vocabulary(&self.data_dir);
        let Some(polished) =
            polish::meeting(&meeting, &vocabulary, &config.summary, &keychain, cancel)
        else {
            return;
        };
        let _editing = lock(&self.edit_lock);
        let saved = self.folder(id).and_then(|folder| {
            let mut now = Library::read(&folder)?;
            now.polish = Some(polished);
            self.save(&now, &folder)
        });
        if let Err(e) = saved {
            warn!("The polished transcript of {id} could not be saved: {e:#}");
        }
    }

    /// Has a meeting whose minutes are ready put in the shared Drive
    /// folder, when Google is connected: a phone's meeting always (it came
    /// from that account's Drive), one of this computer's when the setting
    /// says so and it was made after the account was connected here (older
    /// ones go up with "지난 회의 올리기"). Not connected, nothing changes.
    fn put_in_drive(&self, meeting: &Meeting) {
        if !self.phone_status().connected {
            return;
        }
        if meeting.origin == Origin::Phone {
            self.uploads.want(&meeting.id);
        } else if self.config().drive_upload_own {
            self.uploads.want_if_new(&meeting.id, meeting.started_at_ms);
        }
    }

    /// Copies the minutes of a recording that came from a watched folder to
    /// that folder, beside the recording: `<its name> 회의록.md`, and the
    /// same as `.txt` for phones that will not open the first. The copy is a
    /// convenience; the meeting's own folder stays the record.
    fn leave_minutes_beside_source(&self, meeting: &Meeting, folder: &Path) {
        if meeting.origin != Origin::Watched || !self.config().minutes_beside_source {
            return;
        }
        let source = Path::new(&meeting.source_path);
        let (Some(beside), Some(name)) = (
            source.parent().filter(|dir| dir.is_dir()),
            source.file_stem().and_then(|stem| stem.to_str()),
        ) else {
            return;
        };
        let minutes = folder.join(store::MINUTES_NAME);
        let copy = |ending: &str| beside.join(format!("{name} 회의록.{ending}"));
        let text = meeting
            .minutes_document(crate::seogi::render::minutes_text)
            .map_or(Ok(()), |text| std::fs::write(copy("txt"), text));
        for left in [std::fs::copy(&minutes, copy("md")).map(drop), text] {
            if let Err(e) = left {
                warn!(
                    "Could not leave the minutes of {} beside its recording: {e}",
                    meeting.id
                );
            }
        }
    }

    /// Records why a meeting could not be transcribed and when to try again.
    fn set_back(&self, meeting: &mut Meeting, folder: &Path, trouble: Trouble) -> Result<()> {
        warn!(
            "Transcribing {} failed (try {}): {}",
            meeting.id, meeting.attempts, trouble.detail
        );
        meeting.stage.clear();
        meeting.percent = 0;
        meeting.error = trouble.code.to_string();
        meeting.error_detail = trouble.detail;
        if trouble.retry && meeting.attempts < MAX_TRANSCRIBE_ATTEMPTS {
            meeting.status = Status::Queued;
            meeting.retry_at_ms = now_ms() + backoff_ms(meeting.attempts);
            return self.save(meeting, folder);
        }
        meeting.status = Status::Failed;
        meeting.retry_at_ms = 0;
        self.save(meeting, folder)?;
        self.notify(
            say(
                &self.app,
                "녹음을 정리하지 못했습니다",
                "A recording could not be processed",
            ),
            &shown_title(meeting),
        );
        Ok(())
    }

    /// `Ok(false)` if it was stopped part way.
    fn transcribe(
        &self,
        meeting: &mut Meeting,
        folder: &Path,
        cancel: &AtomicBool,
    ) -> Result<bool, Trouble> {
        let audio = folder.join(&meeting.audio_file);
        // A file that cannot be read will not read better next time.
        let pcm = audio_in::decode(&audio).map_err(|e| Trouble::new("cannot_decode", e, false))?;
        meeting.duration_ms = pcm.len() as u64 * 1_000 / RATE as u64;
        if meeting.time_source == "file_modified" {
            meeting.started_at_ms -= meeting.duration_ms as i64;
            meeting.time_source = "file_modified_minus_length".to_string();
        }
        // Now that its start and length are known, the calendar can say
        // which meeting this was.
        self.apply_calendar(meeting, None);

        let config = self.config();
        let vocabulary = Vocabulary::load(&config.vocabulary(&self.data_dir)).unwrap_or_else(|e| {
            warn!("The vocabulary could not be read, going without: {e:#}");
            Vocabulary::default()
        });
        // What is known about this meeting beforehand steers the hints.
        let mut mentions: Vec<String> = Vec::new();
        if !meeting.title_is_auto && !meeting.title.is_empty() {
            mentions.push(meeting.title.clone());
        }
        mentions.extend(meeting.people.iter().cloned());
        if !meeting.customer.is_empty() {
            mentions.push(meeting.customer.clone());
        }
        if let Some(event) = &meeting.event {
            mentions.push(event.title.clone());
        }
        if !meeting.place.is_empty() {
            mentions.push(meeting.place.clone());
        }
        mentions.extend(meeting.terms.iter().cloned());

        let gaps_ms: Vec<u64> = meeting.gaps.iter().map(|gap| gap.at_ms).collect();
        let monitor = JobMonitor {
            secretary: self,
            id: &meeting.id,
            cancel,
        };
        let outcome = transcribe_now(&config, self.model_here(), |model| {
            let request = Request {
                pcm: &pcm,
                language: &config.language,
                vocabulary: &vocabulary,
                mentions: &mentions,
                diarize: config.diarize,
                model_id: Some(model),
                gaps_ms: &gaps_ms,
            };
            pipeline::transcribe(&self.app, &request, &monitor)
        });
        match outcome {
            Ok(Some(outcome)) => {
                if let Some(chosen) = &outcome.stats.stood_in_for {
                    info!(
                        "{chosen} is not here; {} was transcribed with {}",
                        meeting.id, outcome.transcript.model
                    );
                }
                meeting.transcript = Some(outcome.transcript);
                meeting.stats = Some(outcome.stats);
                Ok(true)
            }
            Ok(None) => Ok(false),
            Err(e) => Err(Trouble::new("speech_model", e, true)),
        }
    }

    /// The ways minutes can be written with now, in the order they are
    /// tried ([`Ways::to_try`]): the one chosen first when it can be used.
    /// A model on this computer that is not ready yet is still tried, as
    /// before, and its own error says why.
    pub(super) fn ways_to_write(&self) -> Vec<Provider> {
        let chosen = self.config().summary;
        let ways = Ways::look(&chosen, &|name| super::secrets::has(name));
        let mut to_try = ways.to_try(&chosen);
        if to_try.is_empty() && ways.runs_here(&chosen) {
            to_try.push(chosen);
        }
        to_try
    }

    /// The way that would write minutes now with `chosen` as the setting,
    /// going past what is known to fail without asking it: a Codex too old,
    /// and a key that was refused or has nothing left. Also whether such a
    /// Codex was gone past. Blocks for as long as the tools take to answer.
    pub fn way_to_write_now(&self, chosen: &Provider) -> (Option<Provider>, bool) {
        let checks = Checks::new(&self.data_dir);
        let codex_old = std::cell::Cell::new(false);
        let to_try = Ways::look(chosen, &|name| super::secrets::has(name)).to_try(chosen);
        let way = llm::first_to_write(&to_try, chosen, |way| {
            if matches!(way, Provider::CodexCli { .. }) {
                codex_old.set(
                    llm::find_codex_cli().is_some_and(|path| crate::seogi::codex::too_old(&path)),
                );
                return codex_old
                    .get()
                    .then_some(crate::seogi::codex::WRONG_VERSION);
            }
            match checks.get(key_of(way)?)? {
                KeyCheck::Wrong => Some("invalid api key"),
                KeyCheck::NoCredit => Some("credit balance"),
                KeyCheck::Works | KeyCheck::Unchecked => None,
            }
        });
        (way.cloned(), codex_old.get())
    }

    /// Puts a name the user gave while the queue held the meeting on the
    /// queue's own copy of it (#238).
    fn take_given_title(&self, meeting: &mut Meeting) {
        if let Some(title) = lock(&self.titles).get(&meeting.id) {
            meeting.title = title.clone();
            meeting.title_is_auto = false;
        }
    }

    /// Saves what the queue changes of a meeting the user may be changing
    /// meanwhile: old minutes stay open to ticks while new ones wait to be
    /// written (#157). The meeting is read again under the lock the user's
    /// changes take, and `mark` sets only the queue's own fields on it, so
    /// a tick made since [`process`](Self::process) read the meeting is
    /// kept and later carried to the new minutes. The lock is held only
    /// for the read and the save, never while a model works.
    fn save_queue_fields(
        &self,
        meeting: &mut Meeting,
        folder: &Path,
        mark: impl FnOnce(&mut Meeting),
    ) -> Result<()> {
        let _editing = lock(&self.edit_lock);
        *meeting = Library::read(folder)?;
        mark(meeting);
        self.save(meeting, folder)
    }

    /// Whether minutes waiting for Codex to be updated would only fail
    /// again: the same Codex is here and the ways are those that failed
    /// ([`only_codex_can_change`]). A model on this computer is then not put
    /// through the whole meeting once more for each look.
    fn still_waits_for_codex(&self, meeting: &Meeting, to_try: &[Provider]) -> bool {
        // Read before the lock on the waits is taken.
        let chosen = self.config().summary;
        meeting.error == CODEX_OLD
            && lock(&self.codex_waits)
                .get(&meeting.id)
                .is_some_and(|failed| only_codex_can_change(&chosen, failed, to_try))
            && llm::find_codex_cli().is_some_and(|codex| {
                crate::seogi::codex::still_refused(&codex, &meeting.error_detail)
            })
    }

    /// Minutes that nothing on this computer can write: no key, no
    /// signed-in plan, no model here. They wait without using up their tries
    /// and are written as soon as a way appears; the user hears of it once.
    fn wait_for_a_way(&self, meeting: &mut Meeting, folder: &Path) -> Result<()> {
        let first_time = meeting.error != "summary_unavailable";
        if first_time {
            warn!(
                "Minutes for {}: nothing can write them ({} cannot be used, no other plan is signed in, no other key is saved, no model on this computer)",
                meeting.id,
                self.config().summary.label()
            );
        }
        let detail = format!(
            "{} cannot be used, and no other way to write minutes is ready",
            self.config().summary.label()
        );
        self.save_queue_fields(meeting, folder, |meeting| {
            meeting.status = Status::Transcribed;
            meeting.stage.clear();
            meeting.error = "summary_unavailable".to_string();
            meeting.error_detail = detail;
            meeting.retry_at_ms = now_ms() + LOOK_FOR_A_WAY_MS;
        })?;
        if first_time {
            self.notify(
                say(
                    &self.app,
                    "회의록을 아직 쓰지 못했습니다",
                    "The minutes are not written yet",
                ),
                say(
                    &self.app,
                    "받아쓴 글은 저장했습니다. 로그인하거나 키를 넣으면 바로 씁니다.",
                    "The transcript is saved. Sign in or add a key and the minutes are written at once.",
                ),
            );
        }
        Ok(())
    }

    /// The screen looked at the tools' sign-ins: one that is new, or may be
    /// another account since minutes failed, may be the way minutes waiting
    /// to be written needed.
    pub fn sign_ins_seen(&self, now: &SignIns) {
        if lock(&self.sign_ins).signed_in(now) {
            self.minutes_may_go();
        }
    }

    /// The sign-in of `tool` was opened from the screen.
    pub fn sign_in_opened(&self, tool: Tool) {
        lock(&self.sign_ins).opened(tool);
    }

    /// Minutes waiting for another try are tried now: a way to write them
    /// may have appeared (a sign-in, a key, other settings). Only within
    /// their tries: minutes that used them all up and stopped still wait for
    /// the user; those waiting out a plan's limit are tried now too.
    pub fn minutes_may_go(&self) {
        lock(&self.codex_waits).clear();
        let mut any = false;
        for slot in lock(&self.slots).values_mut() {
            if slot.summary.status == Status::Transcribed
                && slot.summary.error.starts_with("summary_")
                && !slot.parked
                && slot.retry_at_ms > 0
            {
                slot.retry_at_ms = 0;
                any = true;
            }
        }
        if any {
            self.wake();
        }
    }

    /// `Ok(false)` if it was stopped part way. `to_try` are the ways to
    /// write them with, in order: when one cannot be used (a key refused, no
    /// sign-in) the next writes them, and the minutes say which did. A
    /// limit moves only to a model on this computer ([`llm::next_way`]);
    /// with none, a plan's limit is waited out until it resets, and a Codex
    /// that wants updating until it is.
    fn write_minutes(
        &self,
        meeting: &mut Meeting,
        folder: &Path,
        to_try: &[Provider],
        cancel: &AtomicBool,
    ) -> Result<bool, Trouble> {
        let chosen = self.config().summary;
        let id = meeting.id.clone();
        with_first_that_writes(to_try, &chosen, &id, |provider| {
            // The key it starts with: one saved while the minutes are
            // written has its own check.
            let checks = Checks::new(&self.data_dir);
            let key = key_of(provider).map(|name| (name, checks.key_now(name)));
            let written = self.write_minutes_with(meeting, folder, provider, cancel)?;
            if let (true, Some((name, asked))) = (written, key) {
                checks.wrote_with(name, asked);
            }
            Ok(written)
        })
    }

    fn write_minutes_with(
        &self,
        meeting: &mut Meeting,
        folder: &Path,
        provider: &Provider,
        cancel: &AtomicBool,
    ) -> Result<bool> {
        let all_templates = templates::load(&self.data_dir.join("templates"));
        // The lines as the user fixed them: the minutes rest on those.
        let Some(transcript) = meeting
            .transcript
            .as_ref()
            .map(super::transcript::Transcript::as_read)
        else {
            return Err(anyhow!("there is no transcript"));
        };
        let recorded_on = meeting.recorded_on();
        let context = meeting.context();
        let feedback_rules = super::feedback::rules(&self.data_dir);
        let mut people = meeting.people.clone();
        if !meeting.customer.is_empty() && !people.contains(&meeting.customer) {
            people.push(meeting.customer.clone());
        }
        // Keys for the user's own paid models come from the system's
        // keychain, and only when such a model is the one writing.
        let keychain = |name: &str| super::secrets::get(name);
        let id = meeting.id.clone();
        let progress = |now: minutes::Progress| {
            self.progress_steps(
                &id,
                now.stage,
                80 + (now.fraction.clamp(0.0, 1.0) * 19.0) as u8,
                now.done,
                now.of,
            )
        };
        // The speakers' names as the job found them: a name the user gives
        // while the draft is up is theirs, and stays.
        let names_before: Vec<(u32, String)> = transcript
            .speakers
            .iter()
            .map(|speaker| (speaker.id, speaker.name.clone()))
            .collect();
        // A draft where there are no minutes yet (#227), put in place as
        // soon as it is written.
        let show_draft = |draft: minutes::Output| {
            if let Err(e) = self.show_draft(&id, folder, draft, &names_before) {
                warn!("Could not show the draft of {id}: {e:#}");
            }
        };
        // Whether there are minutes is read from the disk: an earlier way of
        // writing them may have shown a draft before it failed.
        let none_yet = Library::read(folder)
            .map_or(meeting.minutes.is_empty(), |saved| saved.minutes.is_empty());
        let draft: Option<&dyn Fn(minutes::Output)> = none_yet.then_some(&show_draft);
        let input = minutes::Input {
            transcript: &transcript,
            gaps: &meeting.gaps,
            templates: &all_templates,
            template_id: (!meeting.template_id.is_empty()).then_some(meeting.template_id.as_str()),
            marks_ms: &meeting.marks_ms,
            mark_notes: &meeting.mark_notes,
            people: &people,
            customer: &meeting.customer,
            recorded_on: &recorded_on,
            context: &context,
            feedback_rules: &feedback_rules,
            provider,
            secrets: &keychain,
            pace: minutes::Pace::default(),
        };
        let written = minutes::write(&input, &progress, cancel, draft);
        match written {
            Ok(Some(output)) => {
                // Read again under the lock the user's changes take: what
                // they did to the draft meanwhile is kept.
                let _editing = lock(&self.edit_lock);
                let mut fresh = Library::read(folder)?;
                let renamed = user_names(&fresh, &output.speaker_names, &names_before);
                give_names(&mut fresh, &output.speaker_names, &names_before);
                let title = output.minutes.title.trim();
                if fresh.title_is_auto && !title.is_empty() {
                    fresh.title = store::safe_name(title);
                }
                let mut minutes = output.minutes;
                // Tasks given to a speaker the user named since go to that
                // name, as naming a speaker does.
                for section in &mut minutes.sections {
                    for entry in &mut section.entries {
                        if let Some((_, theirs)) =
                            renamed.iter().find(|(ours, _)| *ours == entry.owner)
                        {
                            entry.owner = theirs.clone();
                        }
                    }
                }
                minutes.give_ids();
                fresh.take_minutes(minutes);
                // Saved before the lock is let go: from here the minutes
                // are no draft, so nothing more is changed on them until
                // the meeting is done.
                self.save(&fresh, folder)?;
                *meeting = fresh;
                Ok(true)
            }
            Ok(None) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Puts a draft of the minutes in place while they are written (#227),
    /// with the speakers' names and the title it found where the user has
    /// not given their own. Minutes already there stay.
    fn show_draft(
        &self,
        id: &str,
        folder: &Path,
        draft: minutes::Output,
        names_before: &[(u32, String)],
    ) -> Result<()> {
        let _editing = lock(&self.edit_lock);
        let mut meeting = Library::read(folder)?;
        let title = draft.minutes.title.trim().to_string();
        let mut minutes = draft.minutes;
        minutes.give_ids();
        if !meeting.show_draft(minutes) {
            return Ok(());
        }
        give_names(&mut meeting, &draft.speaker_names, names_before);
        if meeting.title_is_auto && !title.is_empty() {
            meeting.title = store::safe_name(&title);
        }
        info!("Showing a draft of the minutes of {id}");
        // The step the job is on stays shown.
        let (stage, percent, step, steps) = lock(&self.slots)
            .get(id)
            .map(|slot| {
                let s = &slot.summary;
                (s.stage.clone(), s.percent, s.step, s.steps)
            })
            .unwrap_or_default();
        self.save(&meeting, folder)?;
        self.progress_steps(id, &stage, percent, step, steps);
        Ok(())
    }
}

/// Gives the speakers the names the minutes found, each only where the
/// user has not named the speaker since the job began.
fn give_names(meeting: &mut Meeting, found: &[(u32, String)], before: &[(u32, String)]) {
    let Some(transcript) = meeting.transcript.as_mut() else {
        return;
    };
    for (speaker, name) in found {
        let then = before.iter().find(|(id, _)| id == speaker).map(|(_, n)| n);
        if let Some(entry) = transcript.speakers.iter_mut().find(|s| s.id == *speaker) {
            if Some(&entry.name) == then || entry.name == *name {
                entry.name = name.clone();
            }
        }
    }
}

/// The speakers the user named while the job ran: the name the minutes
/// know each by, and the user's.
fn user_names(
    meeting: &Meeting,
    found: &[(u32, String)],
    before: &[(u32, String)],
) -> Vec<(String, String)> {
    let Some(transcript) = meeting.transcript.as_ref() else {
        return Vec::new();
    };
    transcript
        .speakers
        .iter()
        .filter_map(|speaker| {
            let then = before.iter().find(|(id, _)| *id == speaker.id)?.1.clone();
            let ours = found
                .iter()
                .find(|(id, _)| *id == speaker.id)
                .map_or_else(|| then.clone(), |(_, name)| name.clone());
            (speaker.name != then && speaker.name != ours).then(|| (ours, speaker.name.clone()))
        })
        .collect()
}

/// Reports the pipeline's progress as the meeting's.
struct JobMonitor<'a> {
    secretary: &'a Secretary,
    id: &'a str,
    cancel: &'a AtomicBool,
}

impl Monitor for JobMonitor<'_> {
    fn progress(&self, stage: Stage, fraction: f32) {
        let fraction = fraction.clamp(0.0, 1.0);
        // Transcribing is most of the work; the minutes take the last fifth.
        let (name, from, span) = match stage {
            Stage::DetectingSpeech => ("detecting_speech", 2.0, 3.0),
            Stage::Diarizing => ("diarizing", 5.0, 20.0),
            Stage::Transcribing => ("transcribing", 25.0, 55.0),
        };
        self.secretary
            .progress(self.id, name, (from + fraction * span) as u8);
    }

    fn cancel_flag(&self) -> &AtomicBool {
        self.cancel
    }
}

/// Whether nothing but another Codex would make ways that `failed` write
/// after all. Only when Codex is the way chosen: standing in for another, the
/// one chosen may answer again (a sign-in that had run out), so it is asked
/// each time.
fn only_codex_can_change(chosen: &Provider, failed: &[Provider], to_try: &[Provider]) -> bool {
    matches!(chosen, Provider::CodexCli { .. }) && failed == to_try
}

/// Has `write` write the minutes of meeting `id` with the first of `to_try`
/// that can; what each does, and what comes of it when none can, is said at
/// [`Secretary::write_minutes`].
fn with_first_that_writes(
    to_try: &[Provider],
    chosen: &Provider,
    id: &str,
    mut write: impl FnMut(&Provider) -> Result<bool>,
) -> Result<bool, Trouble> {
    // A plan that hit its limit: the minutes wait for it whatever a
    // model here does after it, since the plan is the way chosen.
    let mut limited: Option<(anyhow::Error, i64)> = None;
    let mut codex_old: Option<anyhow::Error> = None;
    // The ways really asked: `next_way` may pass over some.
    let mut tried: Vec<Provider> = Vec::new();
    let mut index = 0;
    let last = loop {
        let Some(provider) = to_try.get(index) else {
            break anyhow!("there is no way to write minutes");
        };
        tried.push(provider.clone());
        let e = match write(provider) {
            Ok(written) => return Ok(written),
            Err(e) => e,
        };
        let error = format!("{e:#}");
        // Waited out only when nothing tried so far costs per call:
        // otherwise each reset would pay again for a key's calls (#140).
        if limited.is_none() && llm::hit_limit(&error) && llm::waits_out_limit(&tried) {
            let resets_at_ms = llm::limit_resets_at(&error, chrono::Local::now())
                .filter(|&at| at > now_ms())
                .unwrap_or_else(|| now_ms() + LIMIT_UNSAID_MS);
            warn!(
                "Minutes for {}: {} hit its limit; it resets at {resets_at_ms}",
                id,
                provider.label()
            );
            limited = Some((anyhow!(error.clone()), resets_at_ms));
        }
        if llm::codex_too_old(&error) {
            codex_old = Some(anyhow!(error.clone()));
        }
        match llm::next_way(to_try, index, &error, chosen) {
            Some(next) => {
                warn!(
                    "Minutes for {} could not be written with {} ({error}); trying {}",
                    id,
                    provider.label(),
                    to_try[next].label()
                );
                index = next;
            }
            None => break e,
        }
    };
    let mut trouble = nothing_wrote(last, limited, codex_old, &tried);
    // With Codex chosen the same ways are not tried again
    // ([`only_codex_can_change`]): only its version is looked at.
    trouble.ran_here = !matches!(chosen, Provider::CodexCli { .. })
        && tried.last().is_some_and(Provider::is_local);
    trouble.only_plans = !tried
        .iter()
        .any(|way| way.is_local() || way.costs_per_call());
    Err(trouble)
}

/// Why no way in `tried` wrote the minutes, from what the `last` one said:
/// a plan's limit met on the way there comes first (with when it resets),
/// then a Codex that wants updating, since a model here that failed after
/// it is not what the user can put right. A Codex is not waited for when a
/// way that costs per call was tried too: each look would pay again (#140).
fn nothing_wrote(
    last: anyhow::Error,
    limited: Option<(anyhow::Error, i64)>,
    codex_old: Option<anyhow::Error>,
    tried: &[Provider],
) -> Trouble {
    if let Some((e, resets_at_ms)) = limited {
        let mut trouble = Trouble::new("summary_limit", e, true);
        trouble.resets_at_ms = Some(resets_at_ms);
        return trouble;
    }
    match codex_old {
        Some(e) if !tried.iter().any(Provider::costs_per_call) => Trouble::new(CODEX_OLD, e, true),
        _ => Trouble::new(llm::trouble_code(&format!("{last:#}")), last, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seogi::transcript::Transcript;

    /// #227: a name the user gives a speaker while the draft is up stays
    /// when the minutes come, and the tasks follow it; the names the
    /// minutes found go where the user gave none.
    #[test]
    fn a_name_given_on_the_draft_stays() {
        let mut meeting = Meeting::new(1_772_000_000_000, Origin::Imported, "a.wav");
        let transcript = Transcript {
            speakers: [(1, "화자 1"), (2, "화자 2"), (3, "화자 3")]
                .into_iter()
                .map(|(id, name)| Speaker {
                    id,
                    name: name.into(),
                })
                .collect(),
            ..Transcript::default()
        };
        meeting.transcript = Some(transcript);
        let before: Vec<(u32, String)> = vec![
            (1, "화자 1".into()),
            (2, "화자 2".into()),
            (3, "화자 3".into()),
        ];
        let found = vec![(1, "김 실장".to_string()), (2, "고객".to_string())];
        // The draft gives the names it found.
        give_names(&mut meeting, &found, &before);
        // Then the user names speaker 2 and speaker 3 themselves.
        if let Some(t) = meeting.transcript.as_mut() {
            t.speakers[1].name = "이 소장".into();
            t.speakers[2].name = "박 대리".into();
        }
        let renamed = user_names(&meeting, &found, &before);
        assert_eq!(
            renamed,
            vec![
                ("고객".to_string(), "이 소장".to_string()),
                ("화자 3".to_string(), "박 대리".to_string())
            ]
        );
        give_names(&mut meeting, &found, &before);
        let names: Vec<&str> = meeting
            .transcript
            .as_ref()
            .unwrap()
            .speakers
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(names, ["김 실장", "이 소장", "박 대리"]);
    }

    /// A Codex too old, then a model here that fails as well: the minutes
    /// wait for Codex, and the user is told to update it, however the model
    /// here failed. Not when a key was tried too: that would pay again.
    #[test]
    fn a_codex_too_old_is_remembered_when_the_next_way_fails() {
        let codex = Provider::CodexCli {
            model: String::new(),
        };
        let here = Provider::Ollama {
            base_url: "http://localhost:11434".into(),
            model: "gemma3:12b".into(),
        };
        let key = Provider::Anthropic {
            model: "claude-opus-5-5".into(),
            key: "anthropic".into(),
        };
        let old = || anyhow!("{} (codex-cli 0.98.0)", crate::seogi::codex::WRONG_VERSION);
        let broke = || anyhow!("Ollama ran out of memory");

        let trouble = nothing_wrote(broke(), None, Some(old()), &[codex.clone(), here.clone()]);
        assert_eq!(trouble.code, CODEX_OLD);
        let trouble = nothing_wrote(old(), None, Some(old()), std::slice::from_ref(&codex));
        assert_eq!(trouble.code, CODEX_OLD);

        let trouble = nothing_wrote(broke(), None, Some(old()), &[codex.clone(), key]);
        assert_eq!(trouble.code, "summary_model");
        let trouble = nothing_wrote(broke(), Some((broke(), 7)), Some(old()), &[codex, here]);
        assert_eq!(
            (trouble.code, trouble.resets_at_ms),
            ("summary_limit", Some(7))
        );
    }

    /// Claude is the way chosen and signed out, the Codex standing in is too
    /// old, and the model here goes through the whole meeting and fails: that
    /// is not done again every few minutes. With Codex chosen the same ways
    /// are not tried again at all, and only Codex's version is looked at.
    #[test]
    fn a_model_here_that_fails_is_not_run_again_every_few_minutes() {
        let codex = Provider::CodexCli {
            model: String::new(),
        };
        let claude = Provider::ClaudeCli {
            model: String::new(),
        };
        let here = Provider::default_ollama();
        let wait = |to_try: &[Provider], chosen: &Provider| {
            let trouble = with_first_that_writes(to_try, chosen, "m", |provider| {
                Err(if provider.is_local() {
                    anyhow!("Ollama ran out of memory")
                } else {
                    anyhow!("{} (codex-cli 0.98.0)", crate::seogi::codex::WRONG_VERSION)
                })
            })
            .err()
            .expect("nothing wrote them");
            assert_eq!(trouble.code, CODEX_OLD);
            let mut meeting = Meeting::new(0, Origin::Recorded, "녹음.wav");
            minutes_failed(&mut meeting, trouble, 0, &mut 0);
            meeting.retry_at_ms
        };
        let both = [codex.clone(), here];
        assert_eq!(wait(&both, &claude), 30 * 60_000);
        assert_eq!(wait(&both[..1], &claude), LOOK_FOR_A_WAY_MS);
        assert_eq!(wait(&both, &codex), LOOK_FOR_A_WAY_MS);
    }

    /// Minutes that met a plan's limit, or a sign-in that did not work, have
    /// the next look at the sign-ins try them again: not when a model here
    /// or a paid key would go through the meeting each time, nor for a Codex
    /// too old, nor with the last tries of a sign-in.
    #[test]
    fn another_account_is_looked_for_only_where_asking_again_is_free() {
        let claude = Provider::ClaudeCli {
            model: String::new(),
        };
        let codex = Provider::CodexCli {
            model: String::new(),
        };
        let key = Provider::Anthropic {
            model: "claude-opus-5-5".into(),
            key: "anthropic".into(),
        };
        let looks = |to_try: &[Provider], error: &str, attempts: u32| {
            with_first_that_writes(to_try, &to_try[0], "m", |provider| {
                Err(if provider.is_local() {
                    anyhow!("Ollama ran out of memory")
                } else {
                    anyhow!("{error}")
                })
            })
            .err()
            .expect("nothing wrote them")
            .another_account_may_do(attempts)
        };
        let limit = "You've hit your usage limit";
        let login = "Claude Code: Not logged in · Please run /login";
        let claude_only = std::slice::from_ref(&claude);
        assert!(looks(claude_only, limit, 11));
        assert!(looks(claude_only, login, 1));
        assert!(!looks(claude_only, login, 6));
        assert!(!looks(claude_only, "Ollama ran out of memory", 1));
        let with_here = [claude.clone(), Provider::default_ollama()];
        assert!(!looks(&with_here, limit, 1));
        let codex_here = [codex.clone(), Provider::default_ollama()];
        assert!(!looks(&codex_here, limit, 1));
        assert!(!looks(&[key, claude], login, 1));
        let old = format!("{} (codex-cli 0.98.0)", crate::seogi::codex::WRONG_VERSION);
        assert!(!looks(&[codex], &old, 1));
    }

    /// The ways a Codex too old passes over are not ways that were tried: a
    /// key never asked cost nothing, so the minutes still wait for Codex.
    #[test]
    fn a_key_passed_over_does_not_count_as_tried() {
        let chosen = Provider::CodexCli {
            model: String::new(),
        };
        let ways = Ways {
            claude: false,
            codex: true,
            keys: vec!["anthropic".into()],
            ollama: vec!["gemma3:12b".into()],
            ollama_here: true,
            ollama_remote: Vec::new(),
        };
        let to_try = ways.to_try(&chosen);
        assert!(to_try.iter().any(Provider::costs_per_call), "{to_try:?}");
        let mut asked = Vec::new();
        let trouble = with_first_that_writes(&to_try, &chosen, "m", |provider| {
            asked.push(provider.clone());
            Err(if provider.is_local() {
                anyhow!("Ollama ran out of memory")
            } else {
                anyhow!("{} (codex-cli 0.98.0)", crate::seogi::codex::WRONG_VERSION)
            })
        })
        .err()
        .expect("nothing wrote them");
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert!(!asked.iter().any(Provider::costs_per_call), "{asked:?}");
        assert_eq!(trouble.code, CODEX_OLD);
    }

    /// A Codex too old that only stood in for Claude does not keep Claude
    /// from being asked again.
    #[test]
    fn only_a_chosen_codex_is_waited_for_alone() {
        let codex = Provider::CodexCli {
            model: String::new(),
        };
        let claude = Provider::ClaudeCli {
            model: String::new(),
        };
        let here = Provider::Ollama {
            base_url: "http://localhost:11434".into(),
            model: "gemma3:12b".into(),
        };
        let stood_in = [claude.clone(), codex.clone()];
        assert!(!only_codex_can_change(&claude, &stood_in, &stood_in));
        let failed = [codex.clone(), here];
        assert!(only_codex_can_change(&codex, &failed, &failed));
        assert!(!only_codex_can_change(&codex, &failed, &failed[..1]));
    }
}
