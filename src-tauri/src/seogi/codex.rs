//! Asking Codex with its tools off.
//!
//! What Seogi sends Codex is text from a recording or a document, and text
//! can hold sentences that read like instructions. Codex is made to act on
//! instructions, so it is asked with nothing to act with: no commands, no
//! opening files, no web, no apps, plugins, hooks or helpers, and without the
//! user's own Codex settings (the servers and tools they connected for their
//! own work). Claude Code is asked the same way (`--tools ""`).
//!
//! A Codex that does not know these options is not asked at all, never asked
//! with more: the user is told ([`WRONG_VERSION`]).
//!
//! A switch can stop working without a word: Codex keeps the name of a
//! feature it retired and accepts it. So Codex is also always asked under a
//! sandbox that may read no file ([`OPTIONS`]), whatever tools it has.
//!
//! What is left was read from the request Codex sends (0.147 to 0.180,
//! answered by a server on the same computer): `apply_patch`, which can
//! neither read nor write a file under that sandbox, nor where the sandbox
//! cannot start; the lists of connected servers, of which there are none; a
//! clock, and a question to the user that nobody answers. Tried on Linux
//! only.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::{bail, Result};
use log::warn;

use super::llm;

/// What the error says when the Codex here is older than [`OLDEST`], or so
/// new that a switch of [`REACH_OUTSIDE`] is gone.
pub const WRONG_VERSION: &str = "this codex cannot be asked with its tools off";

/// The oldest Codex that knows every option here, as (major, minor): 0.147
/// (August 2026) is the first with a switch for `view_image`; 0.144 and
/// older refuse `agents.enabled`. Tried on 0.122 to 0.180.
const OLDEST: (u32, u32) = (0, 147);

/// How long Codex may take to say its version.
const VERSION_LIMIT: Duration = Duration::from_secs(10);

/// The options every request carries.
///
/// `default_permissions` names the sandbox that may read nothing; it does
/// not go with `--sandbox`, which would win. `project_doc_max_bytes=0` has
/// Codex not look for a project's `AGENTS.md`: it looks through the sandbox,
/// and where that cannot start it would stop before asking anything.
/// Single quotes: Windows takes double ones away from some commands.
const OPTIONS: [&str; 14] = [
    "--skip-git-repo-check",
    "--ignore-user-config",
    "--ignore-rules",
    "--ephemeral",
    "-c",
    "default_permissions='seogi'",
    "-c",
    "permissions.seogi.filesystem={':root'='deny'}",
    "-c",
    "project_doc_max_bytes=0",
    "-c",
    "web_search=\"disabled\"",
    "-c",
    "agents.enabled=false",
];

/// The parts of Codex that reach past this computer's files, to accounts,
/// the browser and other apps, by feature name. No sandbox holds these, so
/// a Codex that does not know one of the names is not asked.
const REACH_OUTSIDE: [&str; 4] = ["apps", "plugins", "browser_use", "computer_use"];

/// The other parts that are turned off. One that a newer Codex no longer
/// knows is left out: the sandbox still holds.
const OTHER_FEATURES: [&str; 9] = [
    "shell_tool",
    "view_image",
    "image_generation",
    "multi_agent",
    "hooks",
    "in_app_browser",
    "goals",
    "memories",
    "tool_suggest",
];

/// Has `run` finish and run `codex exec` with its tools off. A name of
/// [`OTHER_FEATURES`] a newer Codex no longer knows is left out and Codex is
/// started again: it stops at the name before it reads or sends anything.
pub fn ask<T>(codex: &Path, run: impl Fn(Command) -> Result<T>) -> Result<T> {
    let said = version(codex)?;
    if !new_enough(&said) {
        bail!("{WRONG_VERSION} ({})", said.trim());
    }
    let mut gone: Vec<&str> = Vec::new();
    loop {
        let mut command = Command::new(codex);
        command.args(arguments(&gone));
        match run(command) {
            Err(e) => match unknown_feature(&format!("{e:#}")) {
                Some(name) if REACH_OUTSIDE.contains(&name) => {
                    bail!("{WRONG_VERSION} ({}, no feature {name})", said.trim());
                }
                Some(name) if !gone.contains(&name) => {
                    warn!("Codex no longer has the feature {name}; asking without naming it");
                    gone.push(name);
                }
                _ => return Err(e),
            },
            answered => return answered,
        }
    }
}

/// Whether the Codex here is still the one that `error` says cannot be
/// asked: it says the same version now.
pub fn still_refused(codex: &Path, error: &str) -> bool {
    version(codex).is_ok_and(|said| {
        let refused = format!("{WRONG_VERSION} ({}", said.trim());
        error
            .split_once(&refused)
            .is_some_and(|(_, rest)| rest.starts_with([')', ',']))
    })
}

/// Whether the Codex here is older than [`OLDEST`], so asking it would only
/// be refused. Starts Codex for its version, a tenth of a second; not known
/// is not old.
pub fn too_old(codex: &Path) -> bool {
    version(codex).is_ok_and(|said| !new_enough(&said))
}

/// What `codex exec` is started with, the features in `gone` not named.
fn arguments(gone: &[&str]) -> Vec<&'static str> {
    let mut arguments = vec!["exec"];
    arguments.extend(OPTIONS);
    for name in REACH_OUTSIDE.into_iter().chain(OTHER_FEATURES) {
        if !gone.contains(&name) {
            arguments.extend(["--disable", name]);
        }
    }
    arguments
}

/// The feature of ours that `error` says Codex does not know.
fn unknown_feature(error: &str) -> Option<&'static str> {
    let (_, rest) = error.split_once("Unknown feature flag: ")?;
    let named = rest.split_whitespace().next()?;
    REACH_OUTSIDE
        .into_iter()
        .chain(OTHER_FEATURES)
        .find(|name| *name == named)
}

/// What `codex --version` prints: "codex-cli 0.180.0".
fn version(codex: &Path) -> Result<String> {
    let mut command = Command::new(codex);
    command.arg("--version");
    llm::within(Some(llm::Limits::whole(VERSION_LIMIT)), || {
        llm::run_tool(command, "", "Codex")
    })
}

/// Whether what Codex said of its version is [`OLDEST`] or newer. Words
/// with no version in them are not.
fn new_enough(said: &str) -> bool {
    said.split_whitespace()
        .find_map(|word| {
            let mut parts = word.split('.');
            let major = parts.next()?.parse::<u32>().ok()?;
            let minor = parts.next()?.parse::<u32>().ok()?;
            Some((major, minor))
        })
        .is_some_and(|found| found >= OLDEST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_is_asked_with_its_tools_off() {
        let all = arguments(&[]);
        let has = |pair: [&str; 2]| all.windows(2).any(|two| two == pair);
        assert_eq!(all[0], "exec");
        // The two ways to name a sandbox do not mix: `--sandbox` would win.
        assert!(!all.contains(&"--sandbox"));
        assert!(has(["-c", "default_permissions='seogi'"]));
        assert!(has(["-c", "permissions.seogi.filesystem={':root'='deny'}"]));
        assert!(has(["-c", "project_doc_max_bytes=0"]));
        assert!(has(["--disable", "shell_tool"]));
        assert!(has(["--disable", "view_image"]));
        assert!(has(["--disable", "apps"]));
        assert!(has(["-c", "web_search=\"disabled\""]));
        assert!(has(["-c", "agents.enabled=false"]));
        assert!(all.contains(&"--ignore-user-config"));
        assert!(all.contains(&"--ephemeral"));
    }

    #[test]
    fn a_feature_a_newer_codex_dropped_is_not_named() {
        let some = arguments(&["goals", "shell_tool"]);
        assert!(!some.contains(&"goals"));
        assert!(!some.contains(&"shell_tool"));
        assert!(some.contains(&"view_image"));
        assert!(some.contains(&"apps"));
        assert!(some.iter().any(|a| a.contains("':root'='deny'")));

        assert_eq!(
            unknown_feature("Codex failed: Error: Unknown feature flag: goals"),
            Some("goals")
        );
        assert_eq!(unknown_feature("Codex failed: stream disconnected"), None);
    }

    #[test]
    fn the_version_says_whether_codex_is_new_enough() {
        assert!(new_enough("codex-cli 0.147.0\n"));
        assert!(new_enough("codex-cli 0.180.0"));
        assert!(new_enough("codex-cli 1.0.0"));
        assert!(!new_enough("codex-cli 0.146.1"));
        assert!(!new_enough("codex-cli 0.98.0"));
        assert!(!new_enough("codex"));
        assert!(!new_enough(""));
    }

    /// A stand-in for Codex: says `version`, notes how it was started in
    /// `asked`, and does not know the feature `lacks`.
    #[cfg(unix)]
    fn stand_in(dir: &Path, version: &str, lacks: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("codex");
        let asked = dir.join("asked");
        let script = format!(
            "#!/bin/sh\n\
             if [ \"$1\" = --version ]; then echo 'codex-cli {version}'; exit 0; fi\n\
             echo \"$*\" >> '{}'\n\
             case \" $* \" in *' --disable {lacks} '*) \
             echo 'Error: Unknown feature flag: {lacks}' >&2; exit 1;; esac\n\
             echo answered\n",
            asked.display()
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn a_codex_is_asked_only_when_what_reaches_outside_can_be_turned_off() {
        let run = |command| llm::run_tool(command, "words", "Codex");

        let old = tempfile::tempdir().unwrap();
        let codex = stand_in(old.path(), "0.146.0", "none");
        let error = format!("{:#}", ask(&codex, run).unwrap_err());
        assert!(error.contains(WRONG_VERSION), "{error}");
        assert!(!old.path().join("asked").exists(), "it was asked");
        assert!(too_old(&codex));
        assert!(still_refused(&codex, &error));
        let updated = tempfile::tempdir().unwrap();
        for version in ["0.180.0", "0.146.0-beta", "0.14"] {
            let codex = stand_in(updated.path(), version, "none");
            assert!(!still_refused(&codex, &error), "{version}");
        }

        let new = tempfile::tempdir().unwrap();
        let codex = stand_in(new.path(), "0.200.0", "view_image");
        assert!(!too_old(&codex));
        assert!(!too_old(&new.path().join("missing")));
        assert_eq!(ask(&codex, run).unwrap().trim(), "answered");
        let asked = std::fs::read_to_string(new.path().join("asked")).unwrap();
        let asked: Vec<&str> = asked.lines().collect();
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert!(!asked[1].contains("view_image"));
        assert!(asked[1].contains("--disable shell_tool"));
        assert!(asked[1].contains(":root"));

        // Without the switch for what reaches outside, it is not asked again.
        let newer = tempfile::tempdir().unwrap();
        let codex = stand_in(newer.path(), "0.200.0", "apps");
        let error = format!("{:#}", ask(&codex, run).unwrap_err());
        assert!(error.contains(WRONG_VERSION), "{error}");
        let asked = std::fs::read_to_string(newer.path().join("asked")).unwrap();
        assert_eq!(asked.lines().count(), 1, "{asked}");
        assert!(still_refused(&codex, &error));
    }
}
