//! Whether a key the user saved was taken by its company, so the settings
//! do not call a wrong key, or one with no balance left, ready (#181).
//!
//! Only the outcome is kept, never the key: `key_checks.json` in the app's
//! data folder maps a key's name (`anthropic`, `openai`, `gemini`) to what
//! its last check said.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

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

    fn load(&self) -> BTreeMap<String, KeyCheck> {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn store(&self, all: &BTreeMap<String, KeyCheck>) {
        let written = serde_json::to_string_pretty(all)
            .map_err(anyhow::Error::from)
            .and_then(|text| std::fs::write(&self.path, text).map_err(anyhow::Error::from));
        if let Err(e) = written {
            log::warn!("the key checks could not be saved: {e:#}");
        }
    }

    /// What the key called `name` was last checked as; `None` when it never
    /// was.
    pub fn get(&self, name: &str) -> Option<KeyCheck> {
        self.load().get(name).copied()
    }

    /// Keeps what checking the key called `name` said.
    pub fn record(&self, name: &str, check: KeyCheck) {
        let mut all = self.load();
        all.insert(name.to_string(), check);
        self.store(&all);
    }

    /// Forgets the check of a key that was removed.
    pub fn forget(&self, name: &str) {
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
        checks.record("openai", KeyCheck::NoCredit);
        checks.record("gemini", KeyCheck::Works);
        assert_eq!(
            Checks::new(dir.path()).get("openai"),
            Some(KeyCheck::NoCredit)
        );
        checks.forget("openai");
        assert_eq!(checks.get("openai"), None);
        assert_eq!(checks.get("gemini"), Some(KeyCheck::Works));
    }
}
