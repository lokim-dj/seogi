//! Copied from src-tauri/src/seogi/app.rs (set_config, update_dictation's
//! sibling), app/schedule.rs (mute_event) and config.rs (keep_dictation_of),
//! with the disk save and side effects removed. Config trimmed to the fields
//! exercised.
use std::sync::{Mutex, MutexGuard};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DictationConfig { pub enabled: bool }

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    pub record_shortcut: String,
    pub mark_shortcut: String,
    pub muted_events: Vec<String>,
    pub dictation: DictationConfig,
}

impl Config {
    // config.rs:192
    pub fn keep_dictation_of(&mut self, current: &Config) {
        self.dictation = current.dictation.clone();
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

pub struct Secretary { pub config: Mutex<Config> }

impl Secretary {
    pub fn config(&self) -> Config { lock(&self.config).clone() }

    // app.rs:435 (save, library re-read and wakes left out)
    pub fn set_config(&self, mut config: Config) -> Result<(), String> {
        let mut current = lock(&self.config);
        config.keep_dictation_of(&current);
        *current = config;
        Ok(())
    }

    // app/schedule.rs:534 — reached from the banner window's "mute" (app/tray.rs:63)
    pub fn mute_event(&self, uid: &str, muted: bool) -> Result<(), String> {
        let mut config = self.config();
        config.muted_events.retain(|other| other != uid);
        if muted {
            config.muted_events.push(uid.to_string());
        }
        self.set_config(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reminder_turned_off_in_the_banner_stays_off_after_a_settings_save() {
        let secretary = Secretary { config: Mutex::new(Config {
            record_shortcut: "Ctrl+Alt+R".into(), mark_shortcut: "Ctrl+Alt+M".into(), ..Default::default() }) };
        // store.ts:172 — the main window reads the config once and keeps it.
        let window_copy = secretary.config();
        // The banner window's "이 일정 알림 끄기": mute_event, BannerChanged only;
        // the main window's store does not listen to it (store.ts:160-170).
        secretary.mute_event("weekly-standup", true).unwrap();
        assert_eq!(secretary.config().muted_events, vec!["weekly-standup".to_string()]);
        // Settings.tsx:244/985 — save({ ...config, record_shortcut }) from the stale copy.
        let mut next = window_copy.clone();
        next.record_shortcut = "Ctrl+Alt+Q".into();
        secretary.set_config(next).unwrap();
        assert_eq!(secretary.config().muted_events, vec!["weekly-standup".to_string()],
            "the muted event was overwritten by the settings screen's stale copy");
    }
}
