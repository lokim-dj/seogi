//! The library of meetings, and recordings arriving in it: brought in,
//! deleted and put back, tried again.

use super::*;

impl Secretary {
    // ----- the library ------------------------------------------------------

    pub(super) fn read_library(&self) {
        let found = self.library().scan();
        let mut slots = lock(&self.slots);
        let mut ledger = lock(&self.ledger);
        slots.clear();
        for (meeting, folder) in found {
            if !meeting.sha256.is_empty() {
                ledger
                    .hashes
                    .entry(meeting.sha256.clone())
                    .or_insert_with(|| meeting.id.clone());
            }
            slots.insert(meeting.id.clone(), Self::slot(&meeting, &folder));
        }
    }

    /// Takes in meeting folders that appeared in the library since it was
    /// read: put there by another copy of the app, or copied in by hand. A
    /// meeting already known (by its id or its folder) is left as it is.
    /// One that is not finished may still be in another program's hands,
    /// so it waits for the user's "try again" instead of being started.
    pub(super) fn pick_up_library(&self) {
        let found = self.library().scan();
        let mut added: Vec<String> = Vec::new();
        {
            let mut slots = lock(&self.slots);
            let mut ledger = lock(&self.ledger);
            for (meeting, folder) in found {
                if slots.contains_key(&meeting.id)
                    || slots.values().any(|slot| slot.folder == folder)
                {
                    continue;
                }
                // A record written moments ago is one being made right now,
                // by this app or another: it is looked at again later.
                let settled = std::fs::metadata(folder.join(store::RECORD_NAME))
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|at| at.elapsed().ok())
                    .is_some_and(|age| age >= Duration::from_secs(60));
                if !settled {
                    continue;
                }
                if !meeting.sha256.is_empty() {
                    ledger
                        .hashes
                        .entry(meeting.sha256.clone())
                        .or_insert_with(|| meeting.id.clone());
                }
                let mut slot = Self::slot(&meeting, &folder);
                slot.parked = !matches!(meeting.status, Status::Done | Status::Failed);
                info!("Found {} in the library", meeting.id);
                added.push(meeting.id.clone());
                slots.insert(meeting.id.clone(), slot);
            }
        }
        for id in added {
            self.changed(&id);
        }
    }

    fn slot(meeting: &Meeting, folder: &Path) -> Slot {
        Slot {
            folder: folder.to_path_buf(),
            summary: meeting.summary(folder),
            queued_at_ms: meeting.queued_at_ms,
            retry_at_ms: meeting.retry_at_ms,
            parked: false,
        }
    }

    /// Every meeting, newest first.
    pub fn meetings(&self) -> Vec<MeetingSummary> {
        let mut meetings: Vec<MeetingSummary> = lock(&self.slots)
            .values()
            .map(|slot| slot.summary.clone())
            .collect();
        meetings.sort_by_key(|meeting| std::cmp::Reverse(meeting.started_at_ms));
        meetings
    }

    /// The meetings whose title, minutes or transcript have `query` in them.
    pub fn search(&self, query: &str) -> Vec<Found> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        let folders: Vec<PathBuf> = lock(&self.slots)
            .values()
            .map(|slot| slot.folder.clone())
            .collect();
        folders
            .into_iter()
            .filter_map(|folder| Library::read(&folder).ok()?.found(query))
            .collect()
    }

    pub fn folder(&self, id: &str) -> Result<PathBuf> {
        lock(&self.slots)
            .get(id)
            .map(|slot| slot.folder.clone())
            .ok_or_else(|| anyhow!("there is no meeting {id}"))
    }

    /// The meeting as saved, with a name the user gave it while the queue
    /// holds it (#238).
    pub fn meeting(&self, id: &str) -> Result<Meeting> {
        let meeting = Library::read(&self.folder(id)?)?;
        let given = lock(&self.titles).get(id).cloned();
        Ok(store::with_title(&meeting, given.as_deref()).into_owned())
    }

    /// Writes the meeting to its folder and tells the screen.
    pub(super) fn save(&self, meeting: &Meeting, folder: &Path) -> Result<()> {
        // A name the user gave while the queue worked on its own copy stands.
        let given = lock(&self.titles).get(&meeting.id).cloned();
        let meeting = &*store::with_title(meeting, given.as_deref());
        Library::save(meeting, folder)?;
        self.saved(meeting, folder);
        Ok(())
    }

    /// Notes a meeting just written to `folder` in its slot and tells the
    /// screen.
    fn saved(&self, meeting: &Meeting, folder: &Path) {
        let mut slot = Self::slot(meeting, folder);
        let recounted = lock(&self.banner)
            .as_mut()
            .is_some_and(|banner| banner.recount(&slot.summary));
        if recounted {
            let _ = BannerChanged {}.emit(&self.app);
        }
        {
            let mut slots = lock(&self.slots);
            if let Some(old) = slots.get(&meeting.id) {
                slot.parked = old.parked;
                // A change the user made on a draft while the minutes are
                // written does not set the progress line back (#227).
                if meeting.status == Status::Working
                    && meeting.has_draft()
                    && old.summary.status == Status::Working
                {
                    slot.summary.stage = old.summary.stage.clone();
                    slot.summary.percent = old.summary.percent;
                    slot.summary.step = old.summary.step;
                    slot.summary.steps = old.summary.steps;
                }
            }
            slots.insert(meeting.id.clone(), slot);
        }
        self.changed(&meeting.id);
    }

    /// [`save`] for a change the user made: what it changed of the things
    /// the phone can change too (a task's tick, a line, a speaker's name)
    /// is noted with the time, and a meeting in Drive goes up again so the
    /// phone sees it (issue #67).
    ///
    /// [`save`]: Secretary::save
    pub(super) fn save_edit(&self, meeting: &Meeting, folder: &Path) -> Result<()> {
        let before = Library::read(folder)
            .map(|old| edits::values(&old))
            .unwrap_or_default();
        self.save(meeting, folder)?;
        let changes = edits::changed(&before, &edits::values(meeting));
        self.uploads.edited(&meeting.id, changes, now_ms());
        Ok(())
    }

    /// The things changed on both this computer and the phone that say
    /// different things: the change that stands is in the meeting, the
    /// other is kept as a faint line (issue #67).
    pub fn edit_conflicts(&self, id: &str) -> Vec<edits::Conflict> {
        self.uploads.conflicts(id)
    }

    /// Takes the change of `key` that did not stand instead of the one that
    /// did; it is noted as made now, so it stands on both sides.
    pub fn take_other_edit(&self, id: &str, key: &str) -> Result<()> {
        let other = self
            .uploads
            .losing_edit(id, key)
            .ok_or_else(|| anyhow!("there is nothing else to take"))?;
        let _editing = lock(&self.edit_lock);
        let (mut meeting, folder) = self.editable(id)?;
        let old = key
            .strip_prefix("speaker:")
            .and_then(|n| n.parse::<u32>().ok())
            .and_then(|n| meeting.transcript.as_ref().map(|t| t.speaker_name(n)));
        if edits::apply(&mut meeting, key, &other.value) {
            if let (Some(old), Some(name)) = (old, other.value.as_str()) {
                owners_follow(&mut meeting, &old, name.trim(), 0, u64::MAX);
            }
            self.save_edit(&meeting, &folder)
        } else {
            // Already so here (the phone's change stands): note it as made now.
            self.uploads
                .edited(id, vec![(key.to_string(), other.value)], now_ms());
            self.changed(id);
            Ok(())
        }
    }

    pub(super) fn changed(&self, id: &str) {
        let _ = MeetingChanged { id: id.to_string() }.emit(&self.app);
    }

    pub(super) fn progress(&self, id: &str, stage: &str, percent: u8) {
        self.progress_steps(id, stage, percent, 0, 0);
    }

    /// [`progress`](Self::progress) with the requests of the stage done,
    /// of how many, for the line under the meeting (#227).
    pub(super) fn progress_steps(&self, id: &str, stage: &str, percent: u8, step: u32, steps: u32) {
        let moved = match lock(&self.slots).get_mut(id) {
            Some(slot)
                if slot.summary.stage != stage
                    || slot.summary.percent != percent
                    || (slot.summary.step, slot.summary.steps) != (step, steps) =>
            {
                slot.summary.stage = stage.to_string();
                slot.summary.percent = percent;
                slot.summary.step = step;
                slot.summary.steps = steps;
                true
            }
            _ => false,
        };
        if moved {
            self.changed(id);
        }
    }

    /// Gives a speaker a name. The transcript and the minutes document are
    /// written again; the recording is not touched.
    pub fn rename_speaker(&self, id: &str, speaker: u32, name: &str) -> Result<()> {
        self.name_speaker(id, speaker, name, NameScope::All, 0, 0)
    }

    /// Names a speaker in the transcript: throughout, from a moment on, or
    /// in one stretch (see [`NameScope`]). Tasks given to the speaker's old
    /// name in that part follow the person, except one resting on a line
    /// someone still called the old name says; the minutes are not written
    /// again.
    pub fn name_speaker(
        &self,
        id: &str,
        speaker: u32,
        name: &str,
        scope: NameScope,
        from_ms: u64,
        to_ms: u64,
    ) -> Result<()> {
        let _editing = lock(&self.edit_lock);
        let (mut meeting, folder) = self.editable(id)?;
        let transcript = meeting
            .transcript
            .as_mut()
            .ok_or_else(|| anyhow!("it has not been transcribed yet"))?;
        let (old, from, to) = transcript
            .name_speaker(speaker, name, scope, from_ms, to_ms)
            .ok_or_else(|| anyhow!("there is no speaker {speaker}, or no name"))?;
        owners_follow(&mut meeting, &old, name.trim(), from, to);
        self.save_edit(&meeting, &folder)
    }

    /// Tidies the speakers in one step (#224): names some throughout and
    /// makes others one with them, tasks following, written once. Nothing
    /// changes when any part is refused. The recording and the file brought
    /// in are not touched; a naming kept before can put it back.
    pub fn tidy_speakers(&self, id: &str, names: &[Speaker], joins: &[SpeakerJoin]) -> Result<()> {
        let _editing = lock(&self.edit_lock);
        let (mut meeting, folder) = self.editable(id)?;
        tidy_speakers(&mut meeting, names, joins)?;
        self.save_edit(&meeting, &folder)
    }

    /// Puts a naming back: the speakers, who said each line and who was
    /// given each task, as the screen kept them just before it named
    /// someone (`kept`). Refused, changing nothing, unless the meeting is
    /// still as the screen saw it just after (`now`): any later change of a
    /// name, or minutes written again, keeps it as it is.
    pub fn restore_naming(&self, id: &str, kept: &Naming, now: &Naming) -> Result<()> {
        let _editing = lock(&self.edit_lock);
        let (mut meeting, folder) = self.editable(id)?;
        put_back_naming(&mut meeting, kept, now)?;
        self.save_edit(&meeting, &folder)
    }

    // ----- arriving ---------------------------------------------------------

    /// Brings a recording file into the library and queues it. The file is
    /// copied; the one given is left exactly as it was. A recording already
    /// here (the same bytes, whatever its name) is not added again. A `.txt`
    /// is a transcript another app wrote (#216): it is kept the same way, and
    /// its words go straight to the minutes.
    pub fn import(&self, source: &Path, origin: Origin, template_id: &str) -> Result<Imported> {
        self.bring_in(source, origin, template_id, None)
    }

    /// [`import`] for a recording from the phone: its title, start, marks
    /// and phone come from the JSON the phone wrote, not from the file.
    ///
    /// [`import`]: Secretary::import
    pub(super) fn import_from_phone(&self, file: &Path, arrival: &Arrival) -> Result<Imported> {
        self.bring_in(file, Origin::Phone, "", Some(arrival))
    }

    fn bring_in(
        &self,
        source: &Path,
        origin: Origin,
        template_id: &str,
        arrival: Option<&Arrival>,
    ) -> Result<Imported> {
        if !source.is_file() {
            bail!("{} is not a file", source.display());
        }
        let sha256 = evidence::sha256_file(source)?;
        {
            let mut ledger = lock(&self.ledger);
            if ledger.deleted.contains(&sha256) {
                if matches!(origin, Origin::Watched | Origin::Phone) {
                    // Its meeting went to the trash: the copy in the watched
                    // folder (or the phone's) is left alone and not brought
                    // in again.
                    return Ok(Imported {
                        id: String::new(),
                        duplicate: true,
                        sha256,
                    });
                }
                // Brought in by hand: the user wants it back.
                ledger.deleted.remove(&sha256);
                if let Err(e) = ledger.save(&self.data_dir) {
                    warn!("Could not save the ledger: {e:#}");
                }
            }
        }
        let known = lock(&self.ledger).hashes.get(&sha256).cloned();
        if let Some(id) = known {
            if lock(&self.slots).contains_key(&id) {
                return Ok(Imported {
                    id,
                    duplicate: true,
                    sha256,
                });
            }
        }

        // A transcript another app wrote (#216) is read now, before anything
        // is made of it: a file that cannot be read is told about at once,
        // and its words are the meeting's transcript, with no speech model.
        let text = if arrival.is_none() && text_in::is_text(source) {
            let mut text = text_in::read(source)?;
            let config = self.config();
            match Vocabulary::load(&config.vocabulary(&self.data_dir)) {
                Ok(vocabulary) => text_in::apply_vocabulary(&mut text.transcript, &vocabulary),
                Err(e) => warn!("The vocabulary could not be read, going without: {e:#}"),
            }
            Some(text)
        } else {
            None
        };

        let name = source
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .ok_or_else(|| anyhow!("{} has no usable name", source.display()))?;
        let (started_at_ms, time_source, title) = arriving(source, &name, arrival, text.as_ref());

        let folder = self.library().create_folder(started_at_ms, &title)?;
        // Kept under its own name, unless the app writes a file of that name
        // in the folder (a transcript called 전사.txt would be written over).
        let name = store::kept_name(&name);
        let copy = folder.join(&name);
        let copied = std::fs::copy(source, &copy)
            .with_context(|| format!("could not copy {}", source.display()))
            .and_then(|_| evidence::sha256_file(&copy))
            .and_then(|copied| {
                if copied == sha256 {
                    Ok(())
                } else {
                    Err(anyhow!(
                        "{} changed while it was being copied",
                        source.display()
                    ))
                }
            });
        if let Err(e) = copied {
            // Only the half-made copy is removed; the file given is untouched.
            let _ = std::fs::remove_file(&copy);
            let _ = std::fs::remove_dir(&folder);
            return Err(e);
        }

        let mut meeting = Meeting::new(started_at_ms, origin, &name);
        meeting.title_is_auto = title.is_empty() || arrival.is_some_and(|a| a.title_is_auto);
        meeting.title = title;
        meeting.time_source = time_source.to_string();
        meeting.source_path = match arrival {
            Some(arrival) => arrival.source.clone(),
            None => std::path::absolute(source)
                .unwrap_or_else(|_| source.to_path_buf())
                .display()
                .to_string(),
        };
        if let Some(arrival) = arrival {
            meeting.duration_ms = arrival.duration_ms;
            meeting.marks_ms = arrival.marks_ms.clone();
            meeting.mark_notes = vec![String::new(); arrival.marks_ms.len()];
            meeting.device = arrival.device.clone();
            if arrival.recovered {
                meeting.capture_note = "app_stopped".to_string();
            }
        }
        if let Some(text) = text {
            // Nothing to transcribe: the minutes are next. The calendar can
            // say which meeting it was now that its time is known.
            text_in::fill(&mut meeting, text);
            self.apply_calendar(&mut meeting, None);
        }
        meeting.sha256 = sha256.clone();
        meeting.template_id = template_id.to_string();
        meeting.queued_at_ms = now_ms();
        self.save(&meeting, &folder)?;
        self.write_evidence(&meeting, &folder);
        self.remember(&sha256, &meeting.id);
        // Not the file's name, which may say whom the meeting is with.
        info!("Queued {} ({})", meeting.id, origin.as_str());
        self.wake();
        Ok(Imported {
            id: meeting.id,
            duplicate: false,
            sha256,
        })
    }

    pub(super) fn remember(&self, sha256: &str, id: &str) {
        let mut ledger = lock(&self.ledger);
        ledger.hashes.insert(sha256.to_string(), id.to_string());
        if let Err(e) = ledger.save(&self.data_dir) {
            warn!("Could not save the ledger: {e:#}");
        }
    }

    /// Moves a meeting's whole folder (the original recording, the
    /// transcript, the minutes) to the system's trash, where the user can
    /// still bring it back. Nothing is deleted for good. A meeting being
    /// recorded or worked on is refused. The recording is noted, so the same
    /// file in a watched folder is not brought in again.
    pub fn delete(&self, id: &str) -> Result<()> {
        let folder = self.folder(id)?;
        let meeting = Library::read(&folder)?;
        let busy = matches!(meeting.status, Status::Recording | Status::Working)
            || lock(&self.slots).get(id).is_some_and(|slot| {
                matches!(slot.summary.status, Status::Recording | Status::Working)
            });
        if busy {
            bail!("busy");
        }
        if !meeting.sha256.is_empty() {
            let mut ledger = lock(&self.ledger);
            ledger.deleted.insert(meeting.sha256.clone());
            if let Err(e) = ledger.save(&self.data_dir) {
                warn!("Could not save the ledger: {e:#}");
            }
        }
        // Out of the queue first, so nothing starts on it meanwhile.
        let slot = lock(&self.slots).remove(id);
        let in_trash = match to_trash(&folder) {
            Ok(in_trash) => in_trash,
            Err(e) => {
                // Not in the trash: the meeting stays as it was.
                if let Some(slot) = slot {
                    lock(&self.slots).insert(id.to_string(), slot);
                }
                bail!("the meeting could not be moved to the trash ({e})");
            }
        };
        // Its folder in Drive goes to Drive's trash too, so the phone's list
        // follows; the meeting here is in the system's trash, not gone.
        let from_drive = self.uploads.in_drive(id);
        if from_drive {
            self.uploads.exclude(id);
        }
        *lock(&self.trashed) = Some(Trashed {
            id: id.to_string(),
            from_drive,
            folder: folder.clone(),
            sha256: meeting.sha256.clone(),
            in_trash,
            at: Instant::now(),
        });
        info!("A meeting was moved to the trash");
        self.changed(id);
        Ok(())
    }

    /// Brings the meeting moved to the trash in the last minute back to
    /// where it was.
    pub fn undo_delete(&self) -> Result<()> {
        let Some(trashed) = lock(&self.trashed).take() else {
            bail!("nothing to bring back");
        };
        if trashed.at.elapsed() > Duration::from_secs(90) {
            bail!("too late; it is still in the trash");
        }
        if trashed.folder.exists() {
            bail!("something else is in its place");
        }
        from_trash(&trashed.folder, trashed.in_trash.as_deref())?;
        {
            let mut ledger = lock(&self.ledger);
            ledger.deleted.remove(&trashed.sha256);
            if let Err(e) = ledger.save(&self.data_dir) {
                warn!("Could not save the ledger: {e:#}");
            }
        }
        self.pick_up_library();
        if trashed.from_drive {
            self.uploads.include(&trashed.id);
        }
        info!("A meeting was brought back from the trash");
        Ok(())
    }

    /// Queues a meeting again: one that failed, or one whose minutes should
    /// be written afresh (`rewrite`).
    pub fn retry(&self, id: &str, rewrite: bool) -> Result<()> {
        let folder = self.folder(id)?;
        let mut meeting = Library::read(&folder)?;
        if matches!(meeting.status, Status::Recording | Status::Working) {
            bail!(crate::seogi::refusal::Refusal::Busy);
        }
        if rewrite {
            // The old minutes, and the changes made to them, stay until the
            // new ones are written (#157).
            meeting.ask_for_new_minutes();
        }
        self.requeue(meeting, &folder, id)
    }

    /// Transcribes a meeting again from its original recording, with what is
    /// now known about it (its people, place and words), and writes its
    /// minutes afresh. The recording itself is not touched. The transcript
    /// and the minutes there are go at once, so it is refused while nothing
    /// here could make them again, or the recording cannot be read now (not
    /// downloaded, its disk gone). That is looked at first and takes a
    /// moment for a long one: not for the main thread.
    pub fn retranscribe(&self, id: &str) -> Result<()> {
        // Looked at before the meeting is read to be changed: it takes a
        // moment, and the user may change the meeting meanwhile.
        let seen = self.meeting(id)?;
        if seen.has_recording()
            && would_be_lost(&seen, self.speech_model_now().is_some(), || {
                self.way_to_write_now(&self.config().summary).0.is_some()
            })
        {
            bail!(crate::seogi::refusal::Refusal::CannotRedo);
        }
        let folder = self.folder(id)?;
        if let Err(e) = can_be_heard_again(&seen, &folder) {
            warn!("{id} is kept as it is, its recording cannot be read: {e:#}");
            let refused = crate::seogi::refusal::Refusal::CannotRedo.to_string();
            bail!(
                "{}",
                say(
                    &self.app,
                    "녹음 파일을 지금 읽을 수 없어 받아쓴 글과 회의록을 그대로 두었습니다. 파일이 이 컴퓨터에 있는지 확인한 뒤 다시 해 보세요.",
                    &refused,
                )
            );
        }
        let mut meeting = Library::read(&folder)?;
        if matches!(meeting.status, Status::Recording | Status::Working) {
            bail!(crate::seogi::refusal::Refusal::Busy);
        }
        // Another app's transcript is the whole of it: there is nothing to
        // hear again.
        if !meeting.has_recording() {
            bail!(crate::seogi::refusal::Refusal::NoRecording);
        }
        meeting.transcript = None;
        meeting.stats = None;
        meeting.minutes.clear();
        // The polished layer and its note belonged to the old lines: the new
        // transcript is polished afresh, when the user has it on (#108).
        meeting.polish = None;
        // A new transcript: changes made to the old one are set aside, here and
        // on the phone.
        self.uploads.reset_edits(id, now_ms());
        self.requeue(meeting, &folder, id)
    }

    fn requeue(&self, mut meeting: Meeting, folder: &Path, id: &str) -> Result<()> {
        meeting.status = if meeting.transcript.is_some() {
            Status::Transcribed
        } else {
            Status::Queued
        };
        meeting.attempts = 0;
        meeting.minutes_attempts = 0;
        meeting.retry_at_ms = 0;
        meeting.error.clear();
        meeting.error_detail.clear();
        meeting.queued_at_ms = now_ms();
        self.save(&meeting, folder)?;
        if let Some(slot) = lock(&self.slots).get_mut(id) {
            slot.parked = false;
        }
        self.wake();
        Ok(())
    }

    pub(super) fn write_evidence(&self, meeting: &Meeting, folder: &Path) {
        let evidence = Evidence {
            file: meeting.audio_file.clone(),
            sha256: meeting.sha256.clone(),
            size_bytes: std::fs::metadata(folder.join(&meeting.audio_file)).map_or(0, |m| m.len()),
            recorded_start: store::iso_local(meeting.started_at_ms),
            recorded_end: if meeting.duration_ms > 0 {
                store::iso_local(meeting.started_at_ms + meeting.duration_ms as i64)
            } else {
                String::new()
            },
            time_source: meeting.time_source.clone(),
            duration_ms: meeting.duration_ms,
            origin: meeting.origin.as_str().to_string(),
            original_path: meeting.source_path.clone(),
            input_device: meeting.device.clone(),
            capture_note: meeting.capture_note.clone(),
            event_title: meeting
                .event
                .as_ref()
                .map_or(String::new(), |event| event.title.clone()),
            event_start: meeting
                .event
                .as_ref()
                .map_or(String::new(), |event| store::iso_local(event.start_ms)),
            app: format!(
                "{} {}",
                crate::brand::APP_NAME_ASCII,
                env!("CARGO_PKG_VERSION")
            ),
            written_at: store::iso_local(now_ms()),
        };
        if let Err(e) = evidence::write_sidecar(folder, &evidence) {
            warn!("Could not write {}: {e:#}", evidence::SIDECAR_NAME);
        }
    }
}

/// Whether transcribing `meeting` again now would take away what it has for
/// good, as far as can be told: words with no speech model to hear them
/// again, or minutes with no way to write them (`can_write`, asked only
/// then). The screens ask the same (`mayTranscribeAgain`).
fn would_be_lost(
    meeting: &Meeting,
    can_transcribe: bool,
    can_write: impl FnOnce() -> bool,
) -> bool {
    (has_text(meeting) && !can_transcribe) || (!meeting.minutes.is_empty() && !can_write())
}

/// Whether a meeting has words or minutes to lose.
fn has_text(meeting: &Meeting) -> bool {
    let has_words = meeting
        .transcript
        .as_ref()
        .is_some_and(|transcript| !transcript.segments.is_empty());
    has_words || !meeting.minutes.is_empty()
}

/// An error when `meeting` has text to lose and its recording in `folder`
/// cannot be read now. With nothing to lose the queue finds out by itself.
fn can_be_heard_again(meeting: &Meeting, folder: &Path) -> Result<()> {
    if meeting.has_recording() && has_text(meeting) {
        crate::seogi::audio_in::check_readable(&folder.join(&meeting.audio_file))?;
    }
    Ok(())
}

/// When a file arriving was recorded (or held), where that time comes from,
/// and its title: the phone's own record, the header another app wrote
/// above a transcript, the time and words in the file's name, a time the
/// recorder wrote inside the file, or the file's own time.
fn arriving(
    source: &Path,
    name: &str,
    arrival: Option<&Arrival>,
    text: Option<&text_in::TextIn>,
) -> (i64, &'static str, String) {
    let stem = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    // When it was recorded: the time in its name if a recorder put one
    // there, else the file's own time, which is when the recording ended
    // and is corrected by its length once that is known.
    let modified_ms = Look::at(source).map_or_else(now_ms, |look| look.modified_ms);
    // A time the recorder wrote inside the file is the next best: it is
    // still true when the file was uploaded or renamed hours later.
    let written_start = text.and_then(|text| text.started_at_ms);
    let (started_at_ms, time_source) = match (arrival, written_start, store::time_in_name(name)) {
        // The phone's own clock, written when it started recording.
        (Some(arrival), _, _) => (arrival.started_at_ms, "phone"),
        // The time the other app wrote above the transcript.
        (None, Some(at), _) => (at, "text_header"),
        (None, None, Some(at)) => (at, "file_name"),
        (None, None, None) => match evidence::created_in_file(source) {
            Some(at) if at > 946_684_800_000 && at <= modified_ms + 86_400_000 => {
                (at, "file_metadata")
            }
            _ => (modified_ms, "file_modified"),
        },
    };
    let title = match (arrival, text) {
        (Some(arrival), _) => store::safe_name(&arrival.title),
        (None, Some(text)) if !text.title.trim().is_empty() => store::safe_name(&text.title),
        (None, _) => store::title_in_name(stem),
    };
    (started_at_ms, time_source, title)
}

/// Moves a file or folder to the system's trash. On macOS through the file
/// manager itself, not by asking Finder, which would make the system ask the
/// user for permission to control Finder.
pub fn to_trash(path: &Path) -> Result<Option<PathBuf>> {
    #[cfg(target_os = "macos")]
    {
        use objc2::rc::Retained;
        use objc2_foundation::{NSFileManager, NSString, NSURL};
        let text = path
            .to_str()
            .ok_or_else(|| anyhow!("the folder's name cannot be read"))?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(text));
        let mut landed: Option<Retained<NSURL>> = None;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut landed))
            .map_err(|e| anyhow!("{}", e.localizedDescription()))?;
        Ok(landed
            .and_then(|url| url.path())
            .map(|path| PathBuf::from(path.to_string())))
    }
    #[cfg(not(target_os = "macos"))]
    {
        trash::delete(path).map_err(|e| anyhow!("{e}"))?;
        Ok(None)
    }
}

/// Puts back what [`to_trash`] moved: from where it landed (macOS), or by
/// asking the system's trash for the item that was at `original`.
fn from_trash(original: &Path, in_trash: Option<&Path>) -> Result<()> {
    if let Some(in_trash) = in_trash {
        return std::fs::rename(in_trash, original)
            .map_err(|e| anyhow!("it could not be put back ({e})"));
    }
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        let items: Vec<_> = trash::os_limited::list()
            .map_err(|e| anyhow!("{e}"))?
            .into_iter()
            .filter(|item| item.original_path() == original)
            .collect();
        if items.is_empty() {
            bail!("it is no longer in the trash");
        }
        trash::os_limited::restore_all(items).map_err(|e| anyhow!("{e}"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        bail!("it is no longer in the trash")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_line() -> crate::seogi::transcript::Transcript {
        serde_json::from_value(serde_json::json!({
            "model": "m", "language": "ko", "duration_ms": 1_000,
            "segments": [{ "start_ms": 0, "end_ms": 900, "speaker": 1, "text": "네" }],
            "speakers": [], "corrections": []
        }))
        .unwrap()
    }

    /// Nor while its recording cannot be read: only when there is text that
    /// would go.
    #[test]
    fn a_meeting_is_not_cleared_when_its_recording_cannot_be_read() {
        let folder = tempfile::tempdir().unwrap();
        let mut meeting = Meeting::new(0, Origin::Recorded, "녹음.wav");
        assert!(can_be_heard_again(&meeting, folder.path()).is_ok());
        meeting.transcript = Some(one_line());
        assert!(can_be_heard_again(&meeting, folder.path()).is_err());
        std::fs::write(folder.path().join("녹음.wav"), [0; 64]).unwrap();
        assert!(can_be_heard_again(&meeting, folder.path()).is_err());
        // Another app's text has no recording: refused as that.
        meeting.audio_file = "글.txt".to_string();
        assert!(can_be_heard_again(&meeting, folder.path()).is_ok());
    }

    /// Transcribing again clears what there is before it begins: refused
    /// while that could not be made again, and only for what is there.
    #[test]
    fn a_meeting_is_not_cleared_when_nothing_could_make_it_again() {
        let mut meeting = Meeting::new(0, Origin::Recorded, "녹음.wav");
        // Nothing heard yet: there is nothing to lose, only to wait for.
        assert!(!would_be_lost(&meeting, false, || false));
        meeting.transcript = Some(one_line());
        assert!(would_be_lost(&meeting, false, || true));
        assert!(!would_be_lost(&meeting, true, || false));
        meeting.minutes = vec![serde_json::from_value(serde_json::json!({
            "template_id": "meeting", "template_name": "회의", "title": "", "summary": "",
            "sections": [], "verified": 0, "to_check": 0, "dropped": 0, "written_by": ""
        }))
        .unwrap()];
        assert!(would_be_lost(&meeting, true, || false));
        assert!(would_be_lost(&meeting, false, || true));
        assert!(!would_be_lost(&meeting, true, || true));
    }

    /// A transcript brought in (#216) takes its start and title from the
    /// header another app wrote; plain text from its file's name.
    #[test]
    fn a_transcript_s_header_gives_its_start_and_title() {
        let dir = tempfile::tempdir().unwrap();
        let clova = dir.path().join("내보내기.txt");
        std::fs::write(
            &clova,
            "주간 회의\n2026.03.05 목 오후 2:00 ・ 5분\n참석자 1 참석자 2\n\n\
             참석자 1 00:00\n시작하겠습니다.\n\n참석자 2 00:05\n네.\n",
        )
        .unwrap();
        let text = text_in::read(&clova).unwrap();
        let (at, from, title) = arriving(&clova, "내보내기.txt", None, Some(&text));
        assert_eq!(Some(at), text.started_at_ms);
        assert_eq!(from, "text_header");
        assert_eq!(title, "주간 회의");

        let plain = dir.path().join("2026-03-05 1400 상담 메모.txt");
        std::fs::write(&plain, "오늘은 일정을 정했다.\n").unwrap();
        let text = text_in::read(&plain).unwrap();
        let (_, from, title) = arriving(&plain, "2026-03-05 1400 상담 메모.txt", None, Some(&text));
        assert_eq!(from, "file_name");
        assert_eq!(title, "상담 메모");
    }

    #[test]
    #[ignore = "moves a folder to the real trash"]
    fn a_folder_goes_to_the_trash_whole_and_comes_back() {
        let home = std::env::var("HOME").unwrap();
        let dir = Path::new(&home).join(format!("seogi-trash-selftest-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("녹음.wav"), b"x").unwrap();
        let landed = to_trash(&dir).unwrap();
        assert!(!dir.exists());
        from_trash(&dir, landed.as_deref()).unwrap();
        assert!(dir.join("녹음.wav").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
