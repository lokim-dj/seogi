//! Asking Codex with its tools off.
//!
//! What Seogi sends Codex is text from a recording or a document, and text
//! can hold sentences that read like instructions. Codex is made to act on
//! instructions, so it is asked with nothing to act with: no commands, no
//! opening files, no web, no apps, plugins, hooks or helpers, and without the
//! user's own Codex settings (the servers and tools they connected for their
//! own work). Claude Code is asked the same way (`--tools ""`).
//!
//! A Codex too old to know these options is not asked at all, never asked
//! with more: the user is told to update it ([`TOO_OLD`]).
//!
//! What is left was read from the request Codex sends (0.147 to 0.180,
//! answered by a server on the same computer): `apply_patch`, which the
//! read-only sandbox refuses; the lists of connected servers, of which there
//! are none; a clock, and a question to the user that nobody answers.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::{bail, Result};
use log::warn;

use super::llm;

/// What the error says when Codex is older than [`OLDEST`].
pub const TOO_OLD: &str = "this codex is too old to be asked with its tools off";

/// The oldest Codex that knows every option here, as (major, minor): 0.147
/// (August 2026) is the first with a switch for `view_image`; 0.144 and
/// older refuse `agents.enabled`. Tried on 0.122 to 0.180.
const OLDEST: (u32, u32) = (0, 147);

/// How long Codex may take to say its version.
const VERSION_LIMIT: Duration = Duration::from_secs(10);

/// The options every request carries.
const OPTIONS: [&str; 8] = [
    "--skip-git-repo-check",
    "--ignore-user-config",
    "--ignore-rules",
    "--ephemeral",
    "-c",
    "web_search=\"disabled\"",
    "-c",
    "agents.enabled=false",
];

/// Running commands and opening pictures: the tools that reach the user's
/// files.
const READS_FILES: [&str; 2] = ["shell_tool", "view_image"];

/// The other parts of Codex that are turned off, by feature name.
const OTHER_FEATURES: [&str; 11] = [
    "image_generation",
    "apps",
    "plugins",
    "multi_agent",
    "hooks",
    "browser_use",
    "computer_use",
    "in_app_browser",
    "goals",
    "memories",
    "tool_suggest",
];

/// In place of the read-only sandbox, which may read every file: one that
/// may read none. Used only when a newer Codex no longer knows one of
/// [`READS_FILES`] by name, so the tool may be there under another.
const READ_NOTHING: [&str; 4] = [
    "-c",
    "default_permissions=\"seogi\"",
    "-c",
    "permissions.seogi.filesystem={\":root\"=\"deny\"}",
];

/// Has `run` finish and run `codex exec` with its tools off. A feature a
/// newer Codex no longer has is left out and Codex is started again: it
/// stops at the unknown name before it reads or sends anything.
pub fn ask<T>(codex: &Path, run: impl Fn(Command) -> Result<T>) -> Result<T> {
    let said = version(codex)?;
    if !new_enough(&said) {
        bail!("{TOO_OLD} ({})", said.trim());
    }
    let mut gone: Vec<&str> = Vec::new();
    loop {
        let mut command = Command::new(codex);
        command.args(arguments(&gone));
        match run(command) {
            Err(e) => match unknown_feature(&format!("{e:#}")) {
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

/// What `codex exec` is started with, the features in `gone` not named.
fn arguments(gone: &[&str]) -> Vec<&'static str> {
    let mut arguments = vec!["exec"];
    if READS_FILES.iter().any(|name| gone.contains(name)) {
        arguments.extend(READ_NOTHING);
    } else {
        arguments.extend(["--sandbox", "read-only"]);
    }
    arguments.extend(OPTIONS);
    for name in READS_FILES.into_iter().chain(OTHER_FEATURES) {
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
    READS_FILES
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
        assert!(has(["--sandbox", "read-only"]));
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
        let some = arguments(&["goals"]);
        assert!(!some.contains(&"goals"));
        assert!(some.contains(&"shell_tool"));
        assert!(some.contains(&"read-only"));

        // Without the name that turns commands off, nothing may be read.
        // The two ways to say it do not mix: `--sandbox` would win.
        let narrow = arguments(&["shell_tool"]);
        assert!(!narrow.contains(&"--sandbox"));
        assert!(narrow.iter().any(|a| a.contains("\":root\"=\"deny\"")));
        assert!(narrow.contains(&"view_image"));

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
    fn an_old_codex_is_not_asked_and_a_newer_one_is_asked_without_the_name() {
        let run = |command| llm::run_tool(command, "words", "Codex");

        let old = tempfile::tempdir().unwrap();
        let codex = stand_in(old.path(), "0.146.0", "none");
        let error = format!("{:#}", ask(&codex, run).unwrap_err());
        assert!(error.contains(TOO_OLD), "{error}");
        assert!(!old.path().join("asked").exists(), "it was asked");

        let new = tempfile::tempdir().unwrap();
        let codex = stand_in(new.path(), "0.200.0", "view_image");
        assert_eq!(ask(&codex, run).unwrap().trim(), "answered");
        let asked = std::fs::read_to_string(new.path().join("asked")).unwrap();
        let asked: Vec<&str> = asked.lines().collect();
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert!(!asked[1].contains("view_image"));
        assert!(asked[1].contains("--disable shell_tool"));
        assert!(asked[1].contains(":root"));
    }
}
