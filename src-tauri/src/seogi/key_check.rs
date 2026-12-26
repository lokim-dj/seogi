//! Whether a key the user saved was taken by its company, so the settings
//! do not call a wrong key, or one with no balance left, ready (#181).
//!
//! Only the outcome is kept, never the key: `key_checks.json` in the app's
//! data folder maps a key's name (`anthropic`, `openai`, `gemini`) to what
//! its last check said.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use specta::Type;

use super::llm::Provider;

/// What checking a key said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum KeyCheck {
    /// The company took the key and answered.
    Works,
    /// The company refused the key itself.
    Wrong,
    /// The key is right but has no balance or quota left.
    NoCredit,
    /// The check could not tell: no internet, or an answer that says
    /// nothing about the key.
    Unchecked,
}

impl KeyCheck {
    /// What a request with the key said, from `llm::trouble_code` of its
    /// error; `None` when it answered. A refused model, a cut-off answer, a
    /// busy service or a plan's limit all mean the key itself was taken.
    pub fn from_trouble(code: Option<&str>) -> Self {
        match code {
            None => KeyCheck::Works,
            Some("summary_key") => KeyCheck::Wrong,
            Some("summary_credit") => KeyCheck::NoCredit,
            Some(
                "summary_model_refused"
                | "summary_cut_off"
                | "summary_rate_limit"
                | "summary_limit",
            ) => KeyCheck::Works,
            Some(_) => KeyCheck::Unchecked,
        }
    }

    /// Whether the key is kept: a wrong one is not saved at all, any other
    /// is (one that could not be checked may well be right).
    pub fn keeps(self) -> bool {
        self != KeyCheck::Wrong
    }

    /// Whether minutes can be written with the key as far as is known.
    pub fn ready(self) -> bool {
        self == KeyCheck::Works
    }
}

/// Whether a saved key counts as ready: one checked and taken, or one saved
/// before keys were checked (`None`), which has been in use since.
pub fn ready(check: Option<KeyCheck>) -> bool {
    check.is_none_or(KeyCheck::ready)
}

/// The key a way uses, when it uses one.
pub fn key_of(provider: &Provider) -> Option<&str> {
    match provider {
        Provider::Anthropic { key, .. } | Provider::OpenAiCompatible { key, .. }
            if !key.is_empty() =>
        {
            Some(key)
        }
        _ => None,
    }
}

/// How often each key was saved or removed since the app started, by its
/// checks' file and its name: tells an answer given to the key there is now
/// from one given to the key before it, with nothing kept about either.
type Changes = BTreeMap<(PathBuf, String), u64>;

/// Held from reading the file to writing it: the queue and the settings
/// both change it.
static CHANGES: Mutex<Changes> = Mutex::new(BTreeMap::new());

fn changes() -> MutexGuard<'static, Changes> {
    CHANGES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The key saved under a name at one moment (`Checks::key_now`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyNow(u64);

/// The checks kept in `dir`.
pub struct Checks {
    path: PathBuf,
}

impl Checks {
    pub fn new(dir: &Path) -> Self {
        Self {
            path: dir.join("key_checks.json"),
        }
    }

    // `load` and `store` are called with `CHANGES` held.

    fn load(&self) -> BTreeMap<String, KeyCheck> {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn store(&self, all: &BTreeMap<String, KeyCheck>) {
        let written = serde_json::to_string_pretty(all)
            .map_err(anyhow::Error::from)
            .and_then(|text| super::store::write_atomically(&self.path, text.as_bytes()));
        if let Err(e) = written {
            log::warn!("the key checks could not be saved: {e:#}");
        }
    }

    fn place(&self, name: &str) -> (PathBuf, String) {
        (self.path.clone(), name.to_string())
    }

    fn now(&self, changes: &Changes, name: &str) -> KeyNow {
        KeyNow(changes.get(&self.place(name)).copied().unwrap_or(0))
    }

    /// What the key called `name` was last checked as; `None` when it never
    /// was.
    pub fn get(&self, name: &str) -> Option<KeyCheck> {
        let _held = changes();
        self.load().get(name).copied()
    }

    /// The key saved as `name` now: taken before asking something of it,
    /// and given back with what the answer said.
    pub fn key_now(&self, name: &str) -> KeyNow {
        self.now(&changes(), name)
    }

    /// A key was saved as `name`, in place of any before it, and checking it
    /// said `check`.
    pub fn saved(&self, name: &str, check: KeyCheck) {
        let mut changes = changes();
        *changes.entry(self.place(name)).or_default() += 1;
        let mut all = self.load();
        all.insert(name.to_string(), check);
        self.store(&all);
    }

    /// Keeps what asking with the key called `name` said, unless that key,
    /// `asked`, was replaced or removed meanwhile.
    pub fn record(&self, name: &str, asked: KeyNow, check: KeyCheck) {
        let changes = changes();
        if self.now(&changes, name) != asked {
            return;
        }
        let mut all = self.load();
        all.insert(name.to_string(), check);
        self.store(&all);
    }

    /// The key called `name`, `asked` when they were begun, really wrote
    /// minutes: it works, whatever its last check said (no balance then,
    /// topped up since). Written only when that changes something, and not
    /// for a key replaced meanwhile.
    pub fn wrote_with(&self, name: &str, asked: KeyNow) {
        let changes = changes();
        if self.now(&changes, name) != asked {
            return;
        }
        let mut all = self.load();
        if all.get(name).is_some_and(|check| !check.ready()) {
            all.insert(name.to_string(), KeyCheck::Works);
            self.store(&all);
        }
    }

    /// Forgets the check of a key that was removed.
    pub fn forget(&self, name: &str) {
        let mut changes = changes();
        *changes.entry(self.place(name)).or_default() += 1;
        let mut all = self.load();
        if all.remove(name).is_some() {
            self.store(&all);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_key_is_not_kept_and_only_a_taken_one_is_ready() {
        let wrong = KeyCheck::from_trouble(Some("summary_key"));
        assert_eq!(wrong, KeyCheck::Wrong);
        assert!(!wrong.keeps());
        assert!(!wrong.ready());

        let empty = KeyCheck::from_trouble(Some("summary_credit"));
        assert_eq!(empty, KeyCheck::NoCredit);
        assert!(empty.keeps());
        assert!(!empty.ready());

        // No internet: kept, but not called ready.
        let offline = KeyCheck::from_trouble(Some("summary_offline"));
        assert_eq!(offline, KeyCheck::Unchecked);
        assert!(offline.keeps());
        assert!(!offline.ready());
        assert_eq!(
            KeyCheck::from_trouble(Some("summary_model")),
            KeyCheck::Unchecked
        );

        assert!(KeyCheck::from_trouble(None).ready());
        // The key was taken even if the model or the moment was not.
        for code in [
            "summary_model_refused",
            "summary_rate_limit",
            "summary_limit",
            "summary_cut_off",
        ] {
            assert_eq!(
                KeyCheck::from_trouble(Some(code)),
                KeyCheck::Works,
                "{code}"
            );
        }
    }

    #[test]
    fn a_key_saved_before_checks_stays_ready() {
        assert!(ready(None));
        assert!(ready(Some(KeyCheck::Works)));
        assert!(!ready(Some(KeyCheck::Unchecked)));
    }

    #[test]
    fn checks_are_kept_by_name_and_forgotten_with_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let checks = Checks::new(dir.path());
        assert_eq!(checks.get("openai"), None);
        checks.saved("openai", KeyCheck::NoCredit);
        checks.saved("gemini", KeyCheck::Works);
        assert_eq!(
            Checks::new(dir.path()).get("openai"),
            Some(KeyCheck::NoCredit)
        );
        checks.forget("openai");
        assert_eq!(checks.get("openai"), None);
        assert_eq!(checks.get("gemini"), Some(KeyCheck::Works));
    }

    #[test]
    fn minutes_written_with_a_key_say_it_works_again() {
        let dir = tempfile::tempdir().unwrap();
        let checks = Checks::new(dir.path());
        checks.saved("anthropic", KeyCheck::NoCredit);
        checks.saved("openai", KeyCheck::NoCredit);
        checks.wrote_with("anthropic", checks.key_now("anthropic"));
        assert_eq!(checks.get("anthropic"), Some(KeyCheck::Works));
        assert_eq!(checks.get("openai"), Some(KeyCheck::NoCredit));

        // A key never checked counts as ready already; nothing is written.
        checks.forget("anthropic");
        checks.wrote_with("anthropic", checks.key_now("anthropic"));
        assert_eq!(checks.get("anthropic"), None);
    }

    #[test]
    fn an_answer_to_the_key_before_says_nothing_of_the_one_now() {
        let dir = tempfile::tempdir().unwrap();
        let checks = Checks::new(dir.path());
        checks.saved("openai", KeyCheck::Works);
        let old = checks.key_now("openai");

        // Replaced while minutes were written with it, or a try asked.
        checks.saved("openai", KeyCheck::NoCredit);
        checks.wrote_with("openai", old);
        assert_eq!(checks.get("openai"), Some(KeyCheck::NoCredit));
        checks.record("openai", old, KeyCheck::Works);
        assert_eq!(checks.get("openai"), Some(KeyCheck::NoCredit));

        // Another key's change does not count.
        let now = checks.key_now("openai");
        checks.saved("gemini", KeyCheck::Works);
        checks.record("openai", now, KeyCheck::Works);
        assert_eq!(checks.get("openai"), Some(KeyCheck::Works));

        // Removed meanwhile: it does not come back.
        checks.forget("openai");
        checks.record("openai", now, KeyCheck::Works);
        assert_eq!(checks.get("openai"), None);
    }

    #[test]
    fn checks_written_at_once_are_all_kept() {
        let dir = tempfile::tempdir().unwrap();
        std::thread::scope(|scope| {
            for i in 0..16 {
                let checks = Checks::new(dir.path());
                scope.spawn(move || checks.saved(&format!("key{i}"), KeyCheck::Works));
            }
        });
        let checks = Checks::new(dir.path());
        for i in 0..16 {
            assert_eq!(checks.get(&format!("key{i}")), Some(KeyCheck::Works));
        }
    }
}
