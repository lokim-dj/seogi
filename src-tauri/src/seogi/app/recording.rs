//! Recording here: the microphone, marks, and the shortcuts.

use super::*;

impl Secretary {
    // ----- recording --------------------------------------------------------

    /// Starts recording a meeting from the microphone. Returns its id.
    pub fn start_recording(
        self: &Arc<Self>,
        title: Option<String>,
        event: Option<(String, i64)>,
    ) -> Result<String> {
        let mut recording = lock(&self.recording);
        if recording.is_some() {
            bail!(crate::seogi::refusal::Refusal::Recording);
        }
        self.refuse_while_restarting()?;
        let config = self.config();
        let started_at_ms = now_ms();
        let title = title.map(|t| t.trim().to_string()).unwrap_or_default();
        let folder = self.library().create_folder(started_at_ms, &title)?;
        let path = folder.join(store::RECORDING_NAME);

        let me = Arc::downgrade(self);
        let device = (!config.input_device.is_empty()).then(|| config.input_device.clone());
        // What the microphone does is told on the recording's own thread
        // and handled on one other thread, in the order it happened, so a
        // quick loss and return never leave the screen saying "away". The
        // thread ends when the recording does (its sender goes with it).
        let (tell, told) = std::sync::mpsc::channel::<recorder::Event>();
        let session_folder = folder.clone();
        std::thread::spawn(move || {
            for event in told {
                let Some(me) = me.upgrade() else {
                    return;
                };
                me.microphone_event(&session_folder, event);
            }
        });
        let tell = Mutex::new(tell);
        let session = recorder::Session::start(&path, device, move |event| {
            let _ = lock(&tell).send(event);
        });
        let session = match session {
            Ok(session) => session,
            Err(e) => {
                // Nothing was recorded, so there is no meeting.
                let _ = std::fs::remove_file(&path);
                let _ = std::fs::remove_dir(&folder);
                return Err(e);
            }
        };

        let mut meeting = Meeting::new(started_at_ms, Origin::Recorded, store::RECORDING_NAME);
        meeting.title_is_auto = title.is_empty();
        meeting.title = title;
        meeting.time_source = "recorder".to_string();
        meeting.status = Status::Recording;
        meeting.device = session.device();
        self.apply_calendar(
            &mut meeting,
            event.as_ref().map(|(uid, start)| (uid.as_str(), *start)),
        );
        self.save(&meeting, &folder)?;
        *recording = Some(Active {
            id: meeting.id.clone(),
            folder,
            session,
            started_at_ms,
            marks_ms: Vec::new(),
            _awake: KeepAwake::new(),
        });
        drop(recording);
        info!("Recording {} from {}", meeting.id, meeting.device);
        self.recording_changed(true);
        self.watch_for_no_sound(&meeting.id);
        Ok(meeting.id)
    }

    /// A microphone macOS does not let Seogi use gives silence, not an
    /// error. A recording started by its shortcut or by the calendar may have
    /// no window in sight, so a recording that hears nothing at all a few
    /// seconds in is said once with a notification.
    fn watch_for_no_sound(self: &Arc<Self>, id: &str) {
        let me = Arc::downgrade(self);
        let id = id.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(6));
            let Some(me) = me.upgrade() else {
                return;
            };
            let dead = lock(&me.recording)
                .as_ref()
                .is_some_and(|active| active.id == id && active.session.is_dead());
            if dead {
                warn!("Recording {id} hears nothing: muted, or the microphone is not allowed");
                me.notify(
                    say(&me.app, "소리가 들어오지 않습니다", "No sound is coming in"),
                    say(
                        &me.app,
                        "마이크 음소거나, 시스템 설정 › 개인정보 보호 및 보안 › 마이크에서 서기가 켜져 있는지 확인해 주세요.",
                        "Check that the microphone is not muted and that Seogi is on in System Settings › Privacy & Security › Microphone.",
                    ),
                );
            }
        });
    }

    /// Ends the recording and queues it. Returns its id.
    pub fn stop_recording(&self) -> Result<String> {
        let active = lock(&self.recording)
            .take()
            .ok_or_else(|| anyhow!("no recording is in progress"))?;
        self.finish_recording(active, None)
    }

    /// What the recording in `folder` says about its microphone. A laptop's
    /// lid closed or a headset dropped does not end the meeting: the
    /// recording goes on when the microphone is back, and only one that
    /// stays away for long ends it.
    fn microphone_event(&self, folder: &Path, event: recorder::Event) {
        // Said by a recording that has ended since: nothing to do.
        let current = lock(&self.recording)
            .as_ref()
            .is_some_and(|active| active.folder == folder);
        if !current {
            return;
        }
        match event {
            recorder::Event::Lost { reason } => {
                warn!("The microphone went away; reconnecting: {reason}");
                // Where it went is kept with the meeting at once, so a
                // crash while it is away still knows.
                self.keep_microphone_state(folder);
                self.reconnecting_changed(folder);
                // Said now, and said again when it is back: a notice shown
                // while the lid is shut is seen by nobody.
                self.notify(
                    say(
                        &self.app,
                        "마이크 끊김, 다시 연결 중",
                        "Microphone lost, reconnecting",
                    ),
                    say(
                        &self.app,
                        "회의는 끝내지 않았습니다. 마이크가 돌아오면 같은 녹음에 이어서 씁니다.",
                        "The meeting goes on. When the microphone is back, the same recording continues.",
                    ),
                );
            }
            recorder::Event::Back { gap, device } => {
                info!("The microphone is back after {} ms: {device}", gap.gap_ms);
                // The gap and the microphone now in use (the default one
                // when the chosen one stayed away) are kept with the
                // meeting at once.
                self.keep_microphone_state(folder);
                self.reconnecting_changed(folder);
                let words = gap.words();
                self.notify(
                    say(
                        &self.app,
                        "마이크가 다시 연결됐습니다",
                        "The microphone is back",
                    ),
                    &if is_korean(&self.app) {
                        format!("{words} 끊겼던 녹음을 같은 회의에 이어서 씁니다.")
                    } else {
                        format!(
                            "The recording goes on in the same meeting after {} s.",
                            gap.gap_ms.div_ceil(1_000)
                        )
                    },
                );
            }
            recorder::Event::GaveUp { reason } => self.recording_broke(
                reason,
                say(
                    &self.app,
                    "마이크가 10분 동안 돌아오지 않았습니다. 그때까지의 녹음으로 회의록을 만듭니다.",
                    "The microphone did not come back for 10 minutes. Minutes will be made from what was recorded.",
                ),
            ),
            recorder::Event::Broken { reason } => self.recording_broke(
                reason,
                say(
                    &self.app,
                    "마이크가 끊기면서 녹음을 더 이어 쓸 수 없게 됐습니다. 저장된 데까지의 녹음으로 회의록을 만듭니다.",
                    "When the microphone went away the recording could not be continued. Minutes will be made from what was saved.",
                ),
            ),
        }
    }

    /// Keeps the recording's gaps so far (one still open has no length
    /// yet) and its microphone with the meeting.
    fn keep_microphone_state(&self, folder: &Path) {
        let recording = lock(&self.recording);
        let Some(active) = recording.as_ref().filter(|a| a.folder == folder) else {
            return;
        };
        let kept = Library::read(&active.folder).and_then(|mut meeting| {
            meeting.gaps = active.session.gaps_so_far();
            meeting.device = active.session.device();
            self.save(&meeting, &active.folder)
        });
        if let Err(e) = kept {
            warn!("Could not keep the microphone's gap: {e:#}");
        }
    }

    /// The menu bar and the window follow whether the recording's
    /// microphone is away now, as the recording says at this moment.
    fn reconnecting_changed(&self, folder: &Path) {
        let Some(reconnecting) = lock(&self.recording)
            .as_ref()
            .filter(|active| active.folder == folder)
            .map(|active| active.session.is_reconnecting())
        else {
            return;
        };
        let _ = RecordingChanged { recording: true }.emit(&self.app);
        if self.quiet {
            return;
        }
        use crate::notices::{self, Notice, NoticeCode, NoticeSource};
        super::status::set_meeting_reconnecting(&self.app, reconnecting);
        if reconnecting {
            notices::raise_without_overlay(
                &self.app,
                Notice::new(NoticeCode::MicrophoneReconnecting, NoticeSource::Recording),
            );
        } else {
            notices::clear_matching(
                &self.app,
                NoticeSource::Recording,
                Some(NoticeCode::MicrophoneReconnecting),
            );
        }
    }

    /// The recording cannot go on without its microphone: the meeting ends
    /// with what was recorded, and `why` says so.
    fn recording_broke(&self, reason: String, why: &str) {
        let Some(active) = lock(&self.recording).take() else {
            return;
        };
        warn!("The recording ends without a microphone: {reason}");
        match self.finish_recording(active, Some(("microphone_lost", reason))) {
            Ok(_) => self.notify(
                say(&self.app, "녹음이 멈췄습니다", "The recording stopped"),
                why,
            ),
            Err(e) => error!("Could not finish the interrupted recording: {e:#}"),
        }
    }

    fn finish_recording(
        &self,
        active: Active,
        trouble: Option<(&'static str, String)>,
    ) -> Result<String> {
        let Active {
            id,
            folder,
            session,
            ..
        } = active;
        let path = folder.join(store::RECORDING_NAME);
        let gaps_so_far = session.gaps();
        let (frames, trouble, gaps) = match session.stop() {
            Ok(finished) => (
                finished.frames,
                trouble.or(finished.trouble.map(|why| ("microphone_lost", why))),
                finished.gaps,
            ),
            // The file was not completed; make whole what reached the disk.
            Err(e) => (
                recorder::repair(&path).unwrap_or(0),
                Some(("file_incomplete", format!("{e:#}"))),
                gaps_so_far,
            ),
        };
        let mut meeting = Library::read(&folder)?;
        meeting.duration_ms = frames * 1_000 / u64::from(recorder::RATE);
        meeting.gaps = gaps;
        let queued = self.queue_recorded(&mut meeting, &folder, trouble);
        self.recording_changed(false);
        queued.map(|()| id)
    }

    /// A finished recording gets its hash and evidence record and joins the
    /// queue.
    pub(super) fn queue_recorded(
        &self,
        meeting: &mut Meeting,
        folder: &Path,
        trouble: Option<(&'static str, String)>,
    ) -> Result<()> {
        meeting.sha256 = evidence::sha256_file(&folder.join(&meeting.audio_file))?;
        if let Some((note, detail)) = trouble {
            meeting.capture_note = note.to_string();
            meeting.error_detail = detail;
        }
        if meeting.duration_ms < 1_000 {
            // Kept, like every recording, but there is nothing to write up.
            meeting.status = Status::Failed;
            meeting.error = "too_short".to_string();
        } else {
            meeting.status = Status::Queued;
            meeting.queued_at_ms = now_ms();
            self.remember(&meeting.sha256, &meeting.id);
        }
        self.save(meeting, folder)?;
        self.write_evidence(meeting, folder);
        self.wake();
        Ok(())
    }

    /// Marks this moment of the recording as important. Returns the moment,
    /// in milliseconds into the recording.
    pub fn mark(&self) -> Result<u64> {
        // The edit lock first, as for every write of the meeting's record:
        // a title saved at the same moment must not drop the new mark.
        let _editing = lock(&self.edit_lock);
        let mut recording = lock(&self.recording);
        let active = recording
            .as_mut()
            .ok_or_else(|| anyhow!("no recording is in progress"))?;
        let at = active.session.elapsed_ms();
        let mut meeting = Library::read(&active.folder)?;
        meeting.marks_ms.push(at);
        self.save(&meeting, &active.folder)?;
        active.marks_ms.push(at);
        Ok(at)
    }

    /// Takes back a mark of the recording in progress, with its note. The
    /// mark is the one made `at_ms` into the recording, shown at place
    /// `shown` (see `Meeting::mark_place`). One that is already gone is
    /// not an error: a second press before the screen has caught up.
    pub fn remove_mark(&self, shown: usize, at_ms: u64) -> Result<()> {
        let _editing = lock(&self.edit_lock);
        let mut recording = lock(&self.recording);
        let active = recording
            .as_mut()
            .ok_or_else(|| anyhow!("no recording is in progress"))?;
        let mut meeting = Library::read(&active.folder)?;
        if meeting.take_mark(shown, at_ms) {
            self.save(&meeting, &active.folder)?;
            active.marks_ms = meeting.marks_ms.clone();
        }
        Ok(())
    }
    pub fn recording(&self) -> Option<RecordingState> {
        lock(&self.recording).as_ref().map(|active| RecordingState {
            id: active.id.clone(),
            started_at_ms: active.started_at_ms,
            elapsed_ms: active.session.elapsed_ms(),
            level: active.session.level(),
            marks_ms: active.marks_ms.clone(),
            device: active.session.device(),
            no_sound: active.session.is_dead(),
            reconnecting: active.session.is_reconnecting(),
        })
    }

    /// Whether a recording is in progress, without waiting for one that is
    /// just starting (which counts).
    pub fn is_recording(&self) -> bool {
        self.recording
            .try_lock()
            .map_or(true, |recording| recording.is_some())
    }

    fn recording_changed(&self, recording: bool) {
        let _ = RecordingChanged { recording }.emit(&self.app);
        if !self.quiet {
            if !recording {
                // Ended while the microphone was away: that is over too.
                crate::notices::clear_matching(
                    &self.app,
                    crate::notices::NoticeSource::Recording,
                    Some(crate::notices::NoticeCode::MicrophoneReconnecting),
                );
            }
            super::status::set_meeting_recording(&self.app, recording);
            crate::tray::set_tray_state(
                &self.app,
                if recording {
                    crate::tray::TrayIconState::Recording
                } else {
                    crate::tray::TrayIconState::Idle
                },
            );
            crate::tray::rebuild_tray_menu(&self.app);
        }
    }

    /// Starts a recording, or ends the one in progress.
    pub fn toggle_recording(self: &Arc<Self>) {
        let result = if self.is_recording() {
            self.stop_recording()
        } else {
            self.start_recording(None, None)
        };
        if let Err(e) = result {
            warn!("Could not start or stop recording: {e:#}");
            self.notify(
                say(&self.app, "녹음을 시작하지 못했습니다", "Could not record"),
                &format!("{e:#}"),
            );
        }
    }

    pub(super) fn register_shortcuts(self: &Arc<Self>) {
        let mut held = lock(&self.shortcuts);
        let config = self.config();
        for (kind, keys) in [
            (ShortcutKind::Record, config.record_shortcut),
            (ShortcutKind::Mark, config.mark_shortcut),
        ] {
            if keys.trim().is_empty() {
                continue;
            }
            // One that fails stays out of `held`, and the settings say so.
            match self.bind_shortcut(kind, &keys) {
                Ok(()) => held.set(kind, &keys),
                Err(e) => warn!("Could not set the shortcut {keys}: {e}"),
            }
        }
    }

    /// The meeting shortcuts whose saved key the system does not hold: it
    /// was taken by another program, or is not a key at all.
    pub fn shortcuts_not_working(&self) -> Vec<ShortcutKind> {
        let held = lock(&self.shortcuts);
        held.not_working(&self.config())
    }

    /// Registers `keys` with the system for `kind`'s action.
    fn bind_shortcut(self: &Arc<Self>, kind: ShortcutKind, keys: &str) -> Result<()> {
        use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
        let action: Shortcut = match kind {
            ShortcutKind::Record => |me| me.toggle_recording(),
            ShortcutKind::Mark => |me| {
                let _ = me.mark();
            },
        };
        let me = self.clone();
        self.app
            .global_shortcut()
            .on_shortcut(keys, move |_, _, event| {
                if event.state == ShortcutState::Pressed {
                    let me = me.clone();
                    std::thread::spawn(move || action(&me));
                }
            })
            .map_err(|e| anyhow!("{e}"))
    }

    /// Changes one of the two shortcuts, registering the new key before it
    /// is saved, so a key that is saved is a key that works. Empty keys turn
    /// it off. When the system will not take a key, the key it held before
    /// stays. The whole change happens under one lock, so two changes at
    /// once cannot leave a key registered that the file no longer names. An
    /// error is a code the screen turns into words: `shortcut_refused` or
    /// `shortcut_taken:<record|mark|dictation>`.
    pub fn set_shortcut(self: &Arc<Self>, kind: ShortcutKind, keys: &str) -> Result<(), String> {
        use tauri_plugin_global_shortcut::GlobalShortcutExt;
        let mut held = lock(&self.shortcuts);
        let keys = keys.trim().to_string();
        let current = self.config();
        let dictation_keys = crate::settings::get_settings(&self.app)
            .bindings
            .get("transcribe")
            .map(|b| b.current_binding.clone())
            .unwrap_or_default();
        if let Some(code) = shortcut_problem(kind, &keys, &current, &dictation_keys) {
            return Err(code);
        }
        let saved_keys = match kind {
            ShortcutKind::Record => current.record_shortcut.clone(),
            ShortcutKind::Mark => current.mark_shortcut.clone(),
        };
        let old = held.get(kind).map(str::to_string);
        if unchanged(&saved_keys, old.as_deref(), &keys) {
            return Ok(());
        }
        let shortcuts = self.app.global_shortcut();
        // Puts back the key held before, after a failure.
        let restore = |held: &mut HeldShortcuts| {
            held.set(kind, "");
            if let Some(old) = old.as_deref() {
                match self.bind_shortcut(kind, old) {
                    Ok(()) => held.set(kind, old),
                    Err(e) => warn!("Could not set the shortcut {old} back: {e:#}"),
                }
            }
        };
        if let Some(old) = old.as_deref() {
            let _ = shortcuts.unregister(old);
        }
        held.set(kind, "");
        if !keys.is_empty() {
            if let Err(e) = self.bind_shortcut(kind, &keys) {
                warn!("Could not set the shortcut {keys}: {e:#}");
                restore(&mut *held);
                return Err("shortcut_refused".to_string());
            }
        }
        let saved = {
            let mut config = lock(&self.config);
            let mut next = config.clone();
            match kind {
                ShortcutKind::Record => next.record_shortcut = keys.clone(),
                ShortcutKind::Mark => next.mark_shortcut = keys.clone(),
            }
            next.save(&self.data_dir).map(|()| *config = next)
        };
        if let Err(e) = saved {
            // Not saved: the key the file still names is the one registered.
            if !keys.is_empty() {
                let _ = shortcuts.unregister(keys.as_str());
            }
            restore(&mut *held);
            return Err(format!("{e:#}"));
        }
        held.set(kind, &keys);
        Ok(())
    }
}

/// The meeting shortcuts as the system holds them now: a key is here only
/// once it was registered, so a saved key missing here does not work.
#[derive(Debug, Default)]
pub(super) struct HeldShortcuts {
    record: Option<String>,
    mark: Option<String>,
}

impl HeldShortcuts {
    /// The key the system holds for `kind`, if any.
    fn get(&self, kind: ShortcutKind) -> Option<&str> {
        match kind {
            ShortcutKind::Record => self.record.as_deref(),
            ShortcutKind::Mark => self.mark.as_deref(),
        }
    }

    /// Notes that the system holds `keys` for `kind`; empty keys, none.
    fn set(&mut self, kind: ShortcutKind, keys: &str) {
        let keys = Some(keys.trim().to_string()).filter(|k| !k.is_empty());
        match kind {
            ShortcutKind::Record => self.record = keys,
            ShortcutKind::Mark => self.mark = keys,
        }
    }

    /// The shortcuts `config` names a key for that the system does not hold.
    fn not_working(&self, config: &Config) -> Vec<ShortcutKind> {
        [
            (ShortcutKind::Record, config.record_shortcut.as_str()),
            (ShortcutKind::Mark, config.mark_shortcut.as_str()),
        ]
        .into_iter()
        .filter(|(kind, saved)| {
            !saved.trim().is_empty()
                && !self
                    .get(*kind)
                    .is_some_and(|held| dictation::same_keys(held, saved))
        })
        .map(|(kind, _)| kind)
        .collect()
    }
}

/// Whether picking `keys` changes nothing: the file already names them and
/// the system already holds them (both empty for "none"). A saved key that
/// never registered is not unchanged, so picking it again tries again.
fn unchanged(saved: &str, held: Option<&str>, keys: &str) -> bool {
    let same = |a: &str, b: &str| {
        (a.trim().is_empty() && b.trim().is_empty()) || dictation::same_keys(a, b)
    };
    same(saved, keys) && same(held.unwrap_or(""), keys)
}

/// What a global shortcut does.
type Shortcut = fn(&Arc<Secretary>);

/// Which of the two meeting shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutKind {
    /// Starts and ends a recording.
    Record,
    /// Marks a moment as important.
    Mark,
}

/// Why `keys` cannot be `kind`'s shortcut, as a code; `None` when it can be
/// tried with the system. Empty keys turn the shortcut off and are always
/// fine. Keys that are not keys (`⌃⌥R` written out, words) are refused, and
/// so is a key Seogi already answers to elsewhere.
fn shortcut_problem(
    kind: ShortcutKind,
    keys: &str,
    config: &Config,
    dictation_keys: &str,
) -> Option<String> {
    use dictation::same_keys;
    let keys = keys.trim();
    if keys.is_empty() {
        return None;
    }
    if keys
        .parse::<tauri_plugin_global_shortcut::Shortcut>()
        .is_err()
    {
        return Some("shortcut_refused".to_string());
    }
    let others = [
        (
            ShortcutKind::Record,
            config.record_shortcut.as_str(),
            "record",
        ),
        (ShortcutKind::Mark, config.mark_shortcut.as_str(), "mark"),
    ];
    others
        .iter()
        .filter(|(other, _, _)| *other != kind)
        .map(|(_, used, by)| (*used, *by))
        .chain(std::iter::once((dictation_keys, "dictation")))
        .find(|(used, _)| same_keys(used, keys))
        .map(|(_, by)| format!("shortcut_taken:{by}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        Config {
            record_shortcut: "Ctrl+Alt+R".to_string(),
            mark_shortcut: "Ctrl+Alt+M".to_string(),
            ..Config::default()
        }
    }

    #[test]
    fn a_key_the_system_can_take_is_tried() {
        let config = config();
        let ok = |kind, keys| shortcut_problem(kind, keys, &config, "option+space");
        assert_eq!(ok(ShortcutKind::Record, "Ctrl+Shift+F9"), None);
        assert_eq!(ok(ShortcutKind::Mark, "Shift+Cmd+5"), None);
        assert_eq!(ok(ShortcutKind::Mark, "F8"), None);
        // Keeping the key it has is never refused.
        assert_eq!(ok(ShortcutKind::Record, "ctrl+alt+r"), None);
    }

    #[test]
    fn written_words_are_not_a_key() {
        let config = config();
        for keys in ["⌃⌥R", "컨트롤 알트 R", "Ctrl+Alt+"] {
            assert_eq!(
                shortcut_problem(ShortcutKind::Record, keys, &config, "").as_deref(),
                Some("shortcut_refused"),
                "{keys}"
            );
        }
    }

    /// "None" turns a shortcut off, as the settings file has always allowed,
    /// even while the dictation key is also empty.
    #[test]
    fn no_key_turns_a_shortcut_off() {
        let config = config();
        for keys in ["", "  "] {
            assert_eq!(
                shortcut_problem(ShortcutKind::Record, keys, &config, ""),
                None
            );
            assert_eq!(
                shortcut_problem(ShortcutKind::Mark, keys, &config, ""),
                None
            );
        }
        let off = Config {
            record_shortcut: String::new(),
            mark_shortcut: String::new(),
            ..Config::default()
        };
        assert_eq!(shortcut_problem(ShortcutKind::Mark, "", &off, ""), None);
    }

    /// Picking the key already saved is skipped only when the system really
    /// holds it; a key that failed at startup is tried again, and turning off
    /// a key that never worked still saves "none".
    #[test]
    fn the_same_key_is_skipped_only_when_it_works() {
        assert!(unchanged("Ctrl+Alt+R", Some("ctrl+alt+r"), "Ctrl+Alt+R"));
        assert!(unchanged("", None, ""));
        assert!(unchanged("", None, "  "));
        assert!(!unchanged("Ctrl+Alt+R", None, "Ctrl+Alt+R"));
        assert!(!unchanged("Ctrl+Alt+R", None, ""));
        assert!(!unchanged("Ctrl+Alt+R", Some("Ctrl+Alt+R"), ""));
        assert!(!unchanged("Ctrl+Alt+R", Some("Ctrl+Alt+R"), "Ctrl+Alt+F9"));
    }

    /// A saved key the system does not hold is named, so the settings can
    /// say it does not work; an empty one is off, not broken.
    #[test]
    fn a_saved_key_the_system_does_not_hold_is_named() {
        let config = config();
        let mut held = HeldShortcuts::default();
        assert_eq!(
            held.not_working(&config),
            vec![ShortcutKind::Record, ShortcutKind::Mark]
        );
        held.set(ShortcutKind::Record, "ctrl+alt+r");
        assert_eq!(held.not_working(&config), vec![ShortcutKind::Mark]);
        held.set(ShortcutKind::Mark, "Ctrl+Alt+M");
        assert!(held.not_working(&config).is_empty());
        assert_eq!(held.get(ShortcutKind::Mark), Some("Ctrl+Alt+M"));
        held.set(ShortcutKind::Mark, "");
        assert_eq!(held.get(ShortcutKind::Mark), None);
        let off = Config {
            mark_shortcut: String::new(),
            ..config.clone()
        };
        assert!(held.not_working(&off).is_empty());
    }

    #[test]
    fn a_key_seogi_already_uses_is_named() {
        let config = config();
        let problem = |kind, keys| shortcut_problem(kind, keys, &config, "option+space");
        assert_eq!(
            problem(ShortcutKind::Record, "alt+ctrl+m").as_deref(),
            Some("shortcut_taken:mark")
        );
        assert_eq!(
            problem(ShortcutKind::Mark, "Ctrl+Alt+R").as_deref(),
            Some("shortcut_taken:record")
        );
        assert_eq!(
            problem(ShortcutKind::Mark, "Alt+Space").as_deref(),
            Some("shortcut_taken:dictation")
        );
    }
}
