//! The language model that writes minutes: one request in, one JSON object
//! out, whichever provider the user chose.
//!
//! Every provider is asked for JSON that fits a schema. The ones that can
//! enforce a schema do; the answer is parsed leniently either way, because a
//! local model sometimes wraps its JSON in a code fence or a sentence.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use specta::Type;

use super::codex;
use super::platform::{find_program, hide_console};

/// How long one request may take before it is given up on.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// What the error says when a request was stopped by [`within`] for taking
/// far longer than the others, or for saying nothing for too long: the
/// caller sends it again.
pub const CUT_SLOW: &str = "took far longer than usual and was stopped";

/// When a request of a command-line tool is stopped (#227): after `quiet`
/// with no sign of work from the tool, or after `whole` in all. A request
/// that stalls shows it by going quiet, where one that works goes on
/// printing its events (see [`run_tool`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub quiet: Duration,
    pub whole: Duration,
}

impl Limits {
    /// Only a time in all, for a tool whose silence says nothing.
    pub fn whole(whole: Duration) -> Self {
        Self {
            quiet: whole,
            whole,
        }
    }
}

thread_local! {
    /// The limits [`within`] set for the requests made on this thread.
    static CALL_LIMIT: std::cell::Cell<Option<Limits>> = const { std::cell::Cell::new(None) };
    /// What the requests made on this thread sent and got, since it was
    /// last taken ([`take_tally`]).
    static TALLY: std::cell::Cell<Tally> = const { std::cell::Cell::new(Tally::ZERO) };
}

/// Runs `ask` with the requests it makes on this thread stopped at `limit`
/// instead of [`REQUEST_TIMEOUT`] (#227). Only a command-line tool is
/// stopped this way: its process is ended, so the stopped request stops
/// using the plan. A request over HTTP runs to its own end, because a key's
/// request is paid for however it ends and a model on this computer is not
/// faster when asked again.
pub fn within<T>(limit: Option<Limits>, ask: impl FnOnce() -> T) -> T {
    let before = CALL_LIMIT.with(|cell| cell.replace(limit));
    let answer = ask();
    CALL_LIMIT.with(|cell| cell.set(before));
    answer
}

/// How much was asked of the models (#227): every request really sent,
/// a model refused and its tool's own choice asked instead counted twice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// Requests sent.
    pub calls: usize,
    /// Characters sent (instructions and text), and answered.
    pub sent: usize,
    pub answered: usize,
    /// Tokens, where the tool says: read (cached ones included) and written.
    pub tokens_in: u64,
    pub tokens_out: u64,
}

impl Tally {
    const ZERO: Tally = Tally {
        calls: 0,
        sent: 0,
        answered: 0,
        tokens_in: 0,
        tokens_out: 0,
    };

    /// Adds `other` to this.
    pub fn add(&mut self, other: Tally) {
        self.calls += other.calls;
        self.sent += other.sent;
        self.answered += other.answered;
        self.tokens_in += other.tokens_in;
        self.tokens_out += other.tokens_out;
    }
}

/// What the requests made on this thread sent since the last time, and
/// starts counting again.
pub fn take_tally() -> Tally {
    TALLY.with(|cell| cell.replace(Tally::ZERO))
}

/// Counts one request as sent, as [`complete`] does, for tests of what
/// counts the requests.
#[cfg(test)]
pub fn tests_count_call() {
    count(|tally| tally.calls += 1);
}

fn count(change: impl FnOnce(&mut Tally)) {
    TALLY.with(|cell| {
        let mut tally = cell.get();
        change(&mut tally);
        cell.set(tally);
    });
}

/// Where the summary model runs. The default is local and free.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Provider {
    /// Ollama on this computer.
    Ollama { base_url: String, model: String },
    /// Claude Code's command-line tool, signed in with the user's own plan.
    /// An empty model leaves the choice to the tool.
    ClaudeCli { model: String },
    /// OpenAI's Codex command-line tool, signed in with the user's own plan.
    /// An empty model leaves the choice to the tool.
    CodexCli { model: String },
    /// An OpenAI-compatible endpoint with the user's own key: OpenAI, Gemini,
    /// Groq, OpenRouter, LM Studio and others. `key` names the key in the
    /// operating system's keychain; empty when the endpoint needs none.
    OpenAiCompatible {
        base_url: String,
        model: String,
        key: String,
    },
    /// Anthropic's API with the user's own key.
    Anthropic { model: String, key: String },
}

impl Provider {
    pub fn default_ollama() -> Self {
        Provider::Ollama {
            base_url: "http://localhost:11434".to_string(),
            model: "gemma3:12b".to_string(),
        }
    }

    /// A provider from a short spec, as the command line takes it:
    /// `ollama:gemma3:12b`, `claude:sonnet`, `codex`, `codex:gpt-5`.
    pub fn parse(spec: &str) -> Option<Self> {
        let (kind, model) = spec.split_once(':').unwrap_or((spec, ""));
        match kind {
            "ollama" if !model.is_empty() => Some(Provider::Ollama {
                base_url: "http://localhost:11434".to_string(),
                model: model.to_string(),
            }),
            "claude" => Some(Provider::ClaudeCli {
                model: if model.is_empty() { "sonnet" } else { model }.to_string(),
            }),
            "codex" => Some(Provider::CodexCli {
                model: model.to_string(),
            }),
            _ => None,
        }
    }

    /// A short name for logs and the minutes footer: `ollama gemma3:12b`.
    pub fn label(&self) -> String {
        match self {
            Provider::Ollama { model, .. } => format!("ollama {model}"),
            Provider::ClaudeCli { model } if model.is_empty() => "claude".to_string(),
            Provider::ClaudeCli { model } => format!("claude {model}"),
            Provider::CodexCli { model } if model.is_empty() => "codex".to_string(),
            Provider::CodexCli { model } => format!("codex {model}"),
            Provider::OpenAiCompatible { model, .. } => model.clone(),
            Provider::Anthropic { model, .. } => model.clone(),
        }
    }

    /// How many requests may be in flight at once: one, whatever the way.
    /// A model on this computer answers one at a time whatever is asked of
    /// it, an API key has a rate limit that a burst runs into, and three at
    /// once on one signed-in plan made the slow requests of #227 (the
    /// maintainer's decision there: one at a time, more only when measured
    /// to be faster).
    pub fn at_once(&self) -> usize {
        1
    }

    /// The same tool with the model it picks itself, for when the model the
    /// user chose is refused. `None` when there is nothing to fall back to:
    /// the tool's own choice is already in use, or the provider has no such
    /// default.
    pub fn automatic(&self) -> Option<Self> {
        match self {
            Provider::ClaudeCli { model } if !model.is_empty() => Some(Provider::ClaudeCli {
                model: String::new(),
            }),
            Provider::CodexCli { model } if !model.is_empty() => Some(Provider::CodexCli {
                model: String::new(),
            }),
            _ => None,
        }
    }

    /// The provider with a model from its tool's list (`codex` is Codex's,
    /// as [`codex_models`] gives it). A name typed in earlier becomes the
    /// listed model it names ("Astra" is GPT-6.2 Astra), and anything else
    /// becomes the recommended one, so a saved setting can never be a name
    /// the tool refuses.
    pub fn tidied(&self, codex: &[ModelChoice]) -> Self {
        match self {
            // An earlier Sonnet stays a Sonnet: it was picked to use less of
            // the plan than the recommended Opus.
            Provider::ClaudeCli { model } => Provider::ClaudeCli {
                model: listed(
                    if model.to_lowercase().contains("sonnet") {
                        "sonnet"
                    } else {
                        model
                    },
                    &claude_models(),
                ),
            },
            Provider::CodexCli { model } => Provider::CodexCli {
                model: listed(model, codex),
            },
            _ => self.clone(),
        }
    }

    /// Whether the text stays on this computer: the address is this
    /// computer's own and the model is not one that answers from a server
    /// through it (an Ollama cloud model). ADR 0002, decision 2.
    pub fn is_local(&self) -> bool {
        match self {
            Provider::Ollama { base_url, model }
            | Provider::OpenAiCompatible {
                base_url, model, ..
            } => is_this_computer(base_url) && !is_cloud_model(model),
            _ => false,
        }
    }

    /// Whether each request is paid for: a saved key for a service
    /// elsewhere. A signed-in plan and a model on this computer cost nothing
    /// per call.
    pub fn costs_per_call(&self) -> bool {
        match self {
            Provider::Anthropic { .. } => true,
            Provider::OpenAiCompatible { key, .. } => !key.is_empty() && !self.is_local(),
            _ => false,
        }
    }
}

/// Whether minutes that hit a limit after trying the ways in `tried`, in
/// order, may wait it out until it resets without using up a try: the last
/// way, the one whose error came back, is a signed-in plan, and no way tried
/// costs per call. A key's limit (a per-minute one can be hit partway
/// through a long meeting) would make every reset pay again for the calls
/// before it (#140).
pub fn waits_out_limit(tried: &[Provider]) -> bool {
    matches!(
        tried.last(),
        Some(Provider::ClaudeCli { .. } | Provider::CodexCli { .. })
    ) && !tried.iter().any(Provider::costs_per_call)
}

/// Whether Ollama's `names` hold `model` (`gemma3` is `gemma3:latest`).
fn listed_as(names: &[String], model: &str) -> bool {
    names
        .iter()
        .any(|name| name == model || name.strip_suffix(":latest") == Some(model))
}

/// Refuses a model that would answer from a server although it is asked
/// through this computer: a cloud model by its name, and, for Ollama, a
/// model whose entry in Ollama's list names a remote host. Called just
/// before anything is sent (ADR 0002, decision 2).
pub fn refuse_off_computer(provider: &Provider) -> Result<()> {
    match provider {
        Provider::Ollama { model, .. } if is_cloud_model(model) => {
            bail!("{model} {NOT_ON_THIS_COMPUTER}")
        }
        // Ollama's OpenAI-compatible address on this computer
        // (`localhost:11434/v1`) passes cloud models on too.
        Provider::OpenAiCompatible {
            base_url, model, ..
        } if is_this_computer(base_url) && is_cloud_model(model) => {
            bail!("{model} {NOT_ON_THIS_COMPUTER}")
        }
        Provider::Ollama { base_url, model } => {
            if ollama_list(base_url).is_some_and(|(_, remote)| listed_as(&remote, model)) {
                bail!("{model} {NOT_ON_THIS_COMPUTER}")
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// What an Ollama cloud model's error says: it is not sent.
pub const NOT_ON_THIS_COMPUTER: &str = "runs on a server, not on this computer";

/// Whether `base_url`'s host is this computer (`localhost`, `127.x.x.x`,
/// `::1`). Decided by the parsed host, so `localhost.example.com` or an
/// address that only mentions `localhost` is not.
pub fn is_this_computer(base_url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base_url.trim()) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Whether an Ollama model name is one of Ollama's cloud models, which
/// answer from Ollama's servers even when asked through this computer: the
/// `cloud` tag (`gemma4:cloud`) or a tag ending in `-cloud`
/// (`gpt-oss:120b-cloud`), as https://docs.ollama.com/cloud/models names
/// them.
pub fn is_cloud_model(model: &str) -> bool {
    let Some((_, tag)) = model.rsplit_once(':') else {
        return false;
    };
    let tag = tag.to_ascii_lowercase();
    tag == "cloud" || tag.ends_with("-cloud")
}

/// One request: instructions, the material, and the shape of the answer.
pub struct Request<'a> {
    pub system: &'a str,
    pub user: &'a str,
    /// JSON Schema of the object to return.
    pub schema: &'a Value,
}

impl<'a> Request<'a> {
    /// The same request with another schema.
    fn with_schema<'b>(&self, schema: &'b Value) -> Request<'b>
    where
        'a: 'b,
    {
        Request {
            system: self.system,
            user: self.user,
            schema,
        }
    }
}

/// Looks up a secret by name. The pipeline passes the keychain; tests pass a
/// closure.
pub type Secrets<'a> = &'a (dyn Fn(&str) -> Option<String> + Sync);

/// Providers whose chosen model was refused while this app has been
/// running. Their requests go to the tool's own choice of model instead.
static REFUSED: std::sync::Mutex<Vec<Provider>> = std::sync::Mutex::new(Vec::new());

/// Whether `provider`'s model was refused, so its tool's own choice is used.
pub fn model_refused(provider: &Provider) -> bool {
    REFUSED
        .lock()
        .map(|refused| refused.contains(provider))
        .unwrap_or(false)
}

/// The provider requests actually go to: the one chosen, or its tool's own
/// choice of model once the chosen model has been refused.
pub fn in_use(provider: &Provider) -> Provider {
    match provider.automatic() {
        Some(automatic) if model_refused(provider) => automatic,
        _ => provider.clone(),
    }
}

/// Whether an error says the model itself cannot be used: a name the tool
/// does not know, or one the user's plan does not include.
pub fn refuses_model(error: &str) -> bool {
    let error = error.to_lowercase();
    error.contains("model")
        && [
            "not supported",
            "not found",
            "does not exist",
            "issue with the selected model",
            "unknown model",
            "unsupported model",
            "invalid model",
            "unrecognized_model",
            "model_not_found",
            "not_found_error",
        ]
        .iter()
        .any(|sign| error.contains(sign))
}

/// Whether an error says the Codex here is of a version that cannot be asked
/// with its tools off ([`codex::ask`]), which is nearly always one too old:
/// nothing was sent, and updating it helps.
pub fn codex_too_old(error: &str) -> bool {
    error.contains(codex::WRONG_VERSION)
}

/// Whether an error says the user's plan has run out for now.
pub fn hit_limit(error: &str) -> bool {
    let error = error.to_lowercase();
    [
        "hit your",
        "usage limit",
        "rate limit",
        "quota",
        "429 too many",
    ]
    .iter()
    .any(|sign| error.contains(sign))
}

/// Whether an error says this way cannot write minutes now at all, so the
/// next way should: no key, no tool or one too old, not signed in, a key or
/// sign-in that is refused, or a plan or key that has run out.
pub fn cannot_use(error: &str) -> bool {
    if hit_limit(error) || codex_too_old(error) {
        return true;
    }
    let error = error.to_lowercase();
    [
        "no api key is saved",
        "is not installed",
        "not logged in",
        "please log in",
        "/login",
        "invalid api key",
        "invalid x-api-key",
        "incorrect api key",
        "api key not valid",
        "authentication",
        "unauthorized",
        "credit balance",
        "insufficient_quota",
    ]
    .iter()
    .any(|sign| error.contains(sign))
}

/// Which of `to_try` writes the minutes after the way at `index` failed
/// with `error`, or `None` when none should. `chosen` is the way the user
/// chose, which is not in `to_try` when it cannot be used.
///
/// A limit (a plan's usage limit, a key's quota or rate limit) moves only
/// to a model on this computer: never to another plan or key, not even the
/// same company's (ADR 0002, 4). The user chose which company sees the
/// text, and a plan running out is not consent to send it elsewhere. Nor is
/// a Codex that wants updating ([`codex_too_old`]), when Codex is the way
/// chosen. Any other reason this way cannot be used ([`cannot_use`]) moves
/// to the next.
pub fn next_way(
    to_try: &[Provider],
    index: usize,
    error: &str,
    chosen: &Provider,
) -> Option<usize> {
    let old_and_chosen = codex_too_old(error) && matches!(chosen, Provider::CodexCli { .. });
    if hit_limit(error) || out_of_credit(error) || old_and_chosen {
        return (index + 1..to_try.len()).find(|&next| to_try[next].is_local());
    }
    (cannot_use(error) && index + 1 < to_try.len()).then_some(index + 1)
}

/// The first of `to_try` that would write minutes, going past the ways that
/// `known` says would only fail (the error each would give), as writing them
/// goes on after that error ([`next_way`]). `None` when none would.
pub fn first_to_write<'a>(
    to_try: &'a [Provider],
    chosen: &Provider,
    known: impl Fn(&Provider) -> Option<&'static str>,
) -> Option<&'a Provider> {
    let mut index = 0;
    loop {
        let way = to_try.get(index)?;
        let Some(error) = known(way) else {
            return Some(way);
        };
        index = next_way(to_try, index, error, chosen)?;
    }
}

/// The furthest ahead a plan's reset is taken to be: a weekly limit's,
/// with a day to spare. Anything further is read as a mistake.
pub const MAX_RESET_AHEAD_MS: i64 = 8 * 24 * 3_600_000;
/// A stated reset this far past is taken to be now: the clock here or the
/// plan's may be a little off.
const JUST_PAST_MS: i64 = 3 * 3_600_000;
/// How soon a reset taken to be now is tried.
const RESET_SOON_MS: i64 = 15 * 60_000;

/// When a plan's limit resets, in milliseconds, as its answer says it:
/// Claude Code's "resets 4pm (Asia/Seoul)" or "resets Dec 3, 5am", Codex's
/// "try again in 2 hours 5 minutes" or "try again at 4:05 PM". A time
/// already past is the next day's. `None` when the answer does not say.
pub fn limit_resets_at<Tz: chrono::TimeZone>(
    error: &str,
    now: chrono::DateTime<Tz>,
) -> Option<i64> {
    use chrono::{Duration as Span, NaiveTime};
    let after = regex::Regex::new(
        r"(?i)try again in((?:\s*\d+\s*(?:days?|hours?|hrs?|minutes?|mins?|seconds?|secs?),?(?:\s*and)?)+)",
    )
    .ok()?;
    if let Some(found) = after.captures(error) {
        let part = regex::Regex::new(r"(?i)(\d+)\s*([a-z]+)").ok()?;
        let now_ms = now.timestamp_millis();
        let cap = now_ms + MAX_RESET_AHEAD_MS;
        let mut span = Span::zero();
        for unit in part.captures_iter(&found[1]) {
            // A number too large to read is further than any reset.
            let Ok(n) = unit[1].parse::<i64>() else {
                return Some(cap);
            };
            let piece = match unit[2][..1].to_ascii_lowercase().as_str() {
                "d" => Span::try_days(n),
                "h" => Span::try_hours(n),
                "m" => Span::try_minutes(n),
                _ => Span::try_seconds(n),
            };
            match piece.and_then(|piece| span.checked_add(&piece)) {
                Some(sum) => span = sum,
                None => return Some(cap),
            }
        }
        let when = now
            .checked_add_signed(span)
            .map_or(cap, |when| when.timestamp_millis());
        return Some(when.clamp(now_ms + 1, cap));
    }

    let at = regex::Regex::new(
        r"(?i)(?:resets|try again at)\s+(?:([a-z]{3})[a-z]*\.?\s+(\d{1,2})(?:st|nd|rd|th)?(?:,?\s+(\d{4}))?,?\s+(?:at\s+)?)?(\d{1,2})(?::(\d{2}))?\s*(am|pm)(?:\s*\(([^)]+)\))?",
    )
    .ok()?;
    let found = at.captures(error)?;
    let hour: u32 = found[4].parse().ok()?;
    let minute: u32 = found.get(5).map_or(Some(0), |m| m.as_str().parse().ok())?;
    if !(1..=12).contains(&hour) {
        return None;
    }
    let hour = hour % 12
        + if found[6].eq_ignore_ascii_case("pm") {
            12
        } else {
            0
        };
    let time = NaiveTime::from_hms_opt(hour, minute, 0)?;
    let month = match found.get(1) {
        Some(name) => Some(
            [
                "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
            ]
            .iter()
            .position(|month| month.eq_ignore_ascii_case(name.as_str()))? as u32
                + 1,
        ),
        None => None,
    };
    let day = match found.get(2) {
        Some(day) => Some(day.as_str().parse::<u32>().ok()?),
        None => None,
    };
    let year = match found.get(3) {
        Some(year) => Some(year.as_str().parse::<i32>().ok()?),
        None => None,
    };
    let date = month.zip(day).map(|(month, day)| (year, month, day));
    // The zone the answer names, as written ("Asia/Seoul"), else the one
    // `now` is in: the computer's, which the plan's tool runs in.
    let named = found
        .get(7)
        .and_then(|name| name.as_str().parse::<chrono_tz::Tz>().ok());
    match named {
        Some(zone) => next_at(&now.with_timezone(&zone), date, time),
        None => next_at(&now, date, time),
    }
}

/// The moment a stated reset at `time` (on `date`: year, month and day,
/// when given) means, in `now`'s zone, in milliseconds. A time up to a few
/// hours past is taken to be now and tried soon (a clock a little off); a
/// time of day further past is tomorrow's, a date further past next year's.
/// Never more than [`MAX_RESET_AHEAD_MS`] away.
fn next_at<Tz: chrono::TimeZone>(
    now: &chrono::DateTime<Tz>,
    date: Option<(Option<i32>, u32, u32)>,
    time: chrono::NaiveTime,
) -> Option<i64> {
    use chrono::{Datelike, NaiveDate};
    let zone = now.timezone();
    let today = now.date_naive();
    let at = |date: NaiveDate| {
        date.and_time(time)
            .and_local_timezone(zone.clone())
            .earliest()
            .map(|when| when.timestamp_millis())
    };
    let now_ms = now.timestamp_millis();
    let (stated, later) = match date {
        Some((year, month, day)) => {
            let stated = at(NaiveDate::from_ymd_opt(
                year.unwrap_or(today.year()),
                month,
                day,
            )?)?;
            let later = match year {
                Some(_) => None,
                None => NaiveDate::from_ymd_opt(today.year() + 1, month, day).and_then(at),
            };
            (stated, later)
        }
        None => (at(today)?, today.succ_opt().and_then(at)),
    };
    let when = if stated > now_ms {
        stated
    } else if now_ms - stated <= JUST_PAST_MS {
        now_ms + RESET_SOON_MS
    } else {
        later.unwrap_or(now_ms + RESET_SOON_MS)
    };
    Some(when.min(now_ms + MAX_RESET_AHEAD_MS))
}

/// The keys the settings offer, by the name each is kept under, with the
/// model first offered for it (as `src/seogi/lib/summary.ts` has them).
const KEY_NAMES: [&str; 3] = ["anthropic", "openai", "gemini"];

/// The way a saved key called `name` writes minutes, with the model first
/// offered for it; `None` for a name the settings do not offer.
pub fn key_way(name: &str) -> Option<Provider> {
    let compatible = |base_url: &str, model: &str| Provider::OpenAiCompatible {
        base_url: base_url.to_string(),
        model: model.to_string(),
        key: name.to_string(),
    };
    match name {
        "anthropic" => Some(Provider::Anthropic {
            model: "claude-opus-5-6".to_string(),
            key: name.to_string(),
        }),
        "openai" => Some(compatible("https://api.openai.com/v1", "gpt-6.2-astra")),
        "gemini" => Some(compatible(
            "https://generativelanguage.googleapis.com/v1beta/openai",
            "gemini-4-carbon",
        )),
        _ => None,
    }
}

/// Where Ollama answers on this computer unless told otherwise.
pub const LOCAL_OLLAMA: &str = "http://localhost:11434";

/// Whether two Ollama addresses are the same one, a trailing `/` aside.
fn same_address(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Whether two Ollama model names are the same model, as Ollama reads
/// them: `qwen3` is `qwen3:latest`.
fn same_model(a: &str, b: &str) -> bool {
    a.strip_suffix(":latest").unwrap_or(a) == b.strip_suffix(":latest").unwrap_or(b)
}

/// The ways a question is asked with ([`Ways::to_ask`]), in this order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asking {
    /// The way the user chose, when it can be used now.
    pub chosen: Option<Provider>,
    /// A model on this computer, asked when the chosen way cannot answer.
    pub here: Option<Provider>,
}

impl Asking {
    /// The chosen way, then the model here, as far as each is there.
    pub fn ways(&self) -> Vec<Provider> {
        self.chosen
            .iter()
            .chain(self.here.iter())
            .cloned()
            .collect()
    }
}

/// Asking a question about a meeting (ADR 0002, decision 4).
impl Ways {
    /// The ways to answer a question about a meeting with: the one chosen,
    /// when it can be used now, then a model on this computer. Never another
    /// company's plan or key, nor another key of the same company: a limit
    /// or a failure is not the user's consent to send the question elsewhere
    /// (ADR 0002, decision 4). `here` is what Ollama on this computer lists
    /// at `here_url` ([`Ways::models_here`]).
    pub fn to_ask(&self, chosen: &Provider, here: &[String], here_url: &str) -> Asking {
        let usable = self.can_use(chosen);
        let is_chosen = |model: &str| {
            usable
                && matches!(chosen, Provider::Ollama { base_url, model: picked }
                    if same_address(base_url, here_url) && same_model(picked, model))
        };
        // Not one Ollama answers from its cloud, and not the chosen one again.
        let candidates: Vec<&String> = here
            .iter()
            .filter(|name| !name.ends_with("-cloud") && !name.ends_with(":cloud"))
            .filter(|name| !is_chosen(name))
            .collect();
        let recommended = match Provider::default_ollama() {
            Provider::Ollama { model, .. } => model,
            _ => String::new(),
        };
        let stand_in = candidates
            .iter()
            .find(|name| same_model(&recommended, name))
            .or_else(|| candidates.first())
            .map(|model| Provider::Ollama {
                base_url: here_url.to_string(),
                model: model.to_string(),
            });
        Asking {
            chosen: usable.then(|| chosen.clone()),
            here: stand_in,
        }
    }

    /// What Ollama on this computer has, when [`Ways::look`] already asked
    /// it: always, unless `chosen` is an Ollama on another address, whose
    /// list says nothing of this computer.
    pub fn models_here(&self, chosen: &Provider) -> Option<(&[String], String)> {
        match chosen {
            Provider::Ollama { base_url, .. } if chosen.is_local() => {
                Some((self.ollama.as_slice(), base_url.clone()))
            }
            Provider::Ollama { .. } => None,
            _ => Some((self.ollama.as_slice(), LOCAL_OLLAMA.to_string())),
        }
    }
}

/// What this computer has to write minutes with right now.
#[derive(Debug, Clone, Default)]
pub struct Ways {
    /// Claude Code is installed and signed in.
    pub claude: bool,
    /// Codex is installed and signed in.
    pub codex: bool,
    /// The names of the keys saved in the keychain.
    pub keys: Vec<String>,
    /// The models Ollama has that run on the computer it is on, the largest
    /// first; empty when it is not running.
    pub ollama: Vec<String>,
    /// Whether that Ollama is on this computer (and not on another one of
    /// the network).
    pub ollama_here: bool,
    /// The models that Ollama lists but answers from a server: cloud models
    /// and any whose entry names a remote host.
    pub ollama_remote: Vec<String>,
}

impl Ways {
    /// Looks at this computer: the two sign-ins, the keychain and Ollama.
    /// Blocks for as long as the slowest tool takes to answer.
    pub fn look(chosen: &Provider, has_key: &dyn Fn(&str) -> bool) -> Self {
        use super::sign_in::SignIn;
        let signed_in = super::sign_in::statuses();
        let mut keys: Vec<String> = KEY_NAMES
            .iter()
            .filter(|name| has_key(name))
            .map(|name| name.to_string())
            .collect();
        if let Provider::Anthropic { key, .. } | Provider::OpenAiCompatible { key, .. } = chosen {
            if !key.is_empty() && !keys.contains(key) && has_key(key) {
                keys.push(key.clone());
            }
        }
        let ollama_url = match chosen {
            Provider::Ollama { base_url, .. } => base_url.clone(),
            _ => "http://localhost:11434".to_string(),
        };
        let (ollama, ollama_remote) = ollama_list(&ollama_url).unwrap_or_default();
        Self {
            claude: signed_in.claude == SignIn::SignedIn,
            codex: signed_in.codex == SignIn::SignedIn,
            keys,
            ollama,
            ollama_here: is_this_computer(&ollama_url),
            ollama_remote,
        }
    }

    /// Whether `provider` keeps the text on this computer, by its address
    /// and name and by what Ollama says about the model.
    pub fn runs_here(&self, provider: &Provider) -> bool {
        provider.is_local()
            && !matches!(provider, Provider::Ollama { model, .. } if listed_as(&self.ollama_remote, model))
    }

    /// Whether `provider` can be used as things stand. Whether its key or
    /// plan still works shows only when it is used.
    pub fn can_use(&self, provider: &Provider) -> bool {
        match provider {
            Provider::ClaudeCli { .. } => self.claude,
            Provider::CodexCli { .. } => self.codex,
            Provider::Anthropic { key, .. } => self.keys.contains(key),
            Provider::OpenAiCompatible { key, .. } => key.is_empty() || self.keys.contains(key),
            Provider::Ollama { model, .. } if is_cloud_model(model) => false,
            Provider::Ollama { model, .. } => listed_as(&self.ollama, model),
        }
    }

    /// The ways to write minutes with, in the order they are tried: the one
    /// chosen, the other signed-in plan, another saved key, then a model on
    /// this computer. Only the ones that can be used now; empty when none
    /// can. The setting itself is never changed.
    ///
    /// A way that keeps the text on this computer is never left for one
    /// that sends it away: the user chose to keep it here. Choosing Ollama
    /// is choosing that, whatever its model or address (ADR 0002, decision
    /// 2): a model it answers from a server, or an Ollama on another
    /// computer of the network, gives way only to a model on this computer.
    pub fn to_try(&self, chosen: &Provider) -> Vec<Provider> {
        let mut list = Vec::new();
        if self.can_use(chosen) {
            list.push(chosen.clone());
        }
        if let Provider::Ollama { base_url, .. } = chosen {
            if list.is_empty() && !self.runs_here(chosen) && is_this_computer(base_url) {
                list.extend(self.local_model());
            }
            return list;
        }
        if chosen.is_local() {
            return list;
        }
        let claude = Provider::ClaudeCli {
            model: String::new(),
        };
        let codex = Provider::CodexCli {
            model: String::new(),
        };
        let openai_first = matches!(chosen, Provider::CodexCli { .. })
            || matches!(chosen, Provider::OpenAiCompatible { key, .. } if key == "openai");
        let plans = if openai_first {
            [codex, claude]
        } else {
            [claude, codex]
        };
        for plan in plans {
            if std::mem::discriminant(&plan) != std::mem::discriminant(chosen)
                && self.can_use(&plan)
            {
                list.push(plan);
            }
        }
        let chosen_key = match chosen {
            Provider::Anthropic { key, .. } | Provider::OpenAiCompatible { key, .. } => {
                key.as_str()
            }
            _ => "",
        };
        for name in KEY_NAMES {
            if name != chosen_key && self.keys.iter().any(|key| key == name) {
                list.extend(key_way(name));
            }
        }
        list.extend(self.local_model());
        list
    }

    /// The model on this computer to fall back to: the default one if
    /// Ollama has it, otherwise the largest it has. `None` when Ollama is
    /// not running here or has none.
    fn local_model(&self) -> Option<Provider> {
        if !self.ollama_here {
            return None;
        }
        let largest = self.ollama.first()?;
        let local = Provider::default_ollama();
        Some(if self.can_use(&local) {
            local
        } else {
            Provider::Ollama {
                base_url: "http://localhost:11434".to_string(),
                model: largest.clone(),
            }
        })
    }
}

/// Whether `error` says any of `signs`, in any case.
fn says(error: &str, signs: &[&str]) -> bool {
    let error = error.to_lowercase();
    signs.iter().any(|sign| error.contains(sign))
}

/// Whether a provider refused the API key itself.
fn wrong_key(error: &str) -> bool {
    says(
        error,
        &[
            "status 401",
            "authentication_error",
            "invalid x-api-key",
            "invalid api key",
            "invalid_api_key",
            "incorrect api key",
            "api key not valid",
        ],
    )
}

/// Whether an error comes from a way the user signs in to (Claude Code,
/// Codex) rather than from an API key: those put their own name first in
/// what they report (see `run_tool`).
fn from_sign_in(error: &str) -> bool {
    let error = error.trim_start().to_lowercase();
    ["claude code:", "claude code failed", "codex failed"]
        .iter()
        .any(|start| error.starts_with(start))
}

/// Whether a sign-in way has lost its login: it answers with a 401 or asks
/// to log in again.
fn signed_out(error: &str) -> bool {
    from_sign_in(error)
        && (wrong_key(error) || says(error, &["not logged in", "please log in", "/login"]))
}

/// Whether the API key has no money or quota left. A bare "quota" is not
/// enough: Gemini's free tier says "exceeded your current quota" for a
/// burst within one minute, which is too many requests, not an empty balance.
fn out_of_credit(error: &str) -> bool {
    says(
        error,
        &[
            "status 402",
            "credit balance",
            "insufficient_quota",
            "insufficient balance",
        ],
    )
}

/// Whether a provider turned the request away for too many at once.
fn too_many_requests(error: &str) -> bool {
    says(
        error,
        &["status 429", "rate_limit_error", "rate_limit_exceeded"],
    )
}

/// Whether the provider could not be reached at all: no internet, or a
/// server that does not answer.
fn offline(error: &str) -> bool {
    says(
        error,
        &[
            "kind: connect",
            "kind: request, connect",
            "dns error",
            "failed to lookup address",
            "network is unreachable",
            "connection error",
        ],
    )
}

/// The code a failed minutes run is shown with: why, in the user's words.
/// The screen has words for each (`trouble.*` in `src/seogi/i18n`).
pub fn trouble_code(error: &str) -> &'static str {
    if error.contains(CUT_OFF) {
        // The model was reached; its answer was longer than it may be.
        "summary_cut_off"
    } else if codex_too_old(error) {
        "summary_codex_old"
    } else if signed_out(error) {
        "summary_login"
    } else if wrong_key(error) {
        "summary_key"
    } else if out_of_credit(error) {
        "summary_credit"
    } else if refuses_model(error) {
        "summary_model_refused"
    } else if too_many_requests(error) {
        "summary_rate_limit"
    } else if hit_limit(error) {
        "summary_limit"
    } else if offline(error) {
        "summary_offline"
    } else {
        "summary_model"
    }
}

/// Sends `request` to `provider` and returns the JSON object it answered
/// with. Blocks; call it from a worker thread.
///
/// A model the tool refuses does not fail the request: it goes to the
/// tool's own choice of model, and so do the requests after it.
pub fn complete(provider: &Provider, request: &Request<'_>, secrets: Secrets<'_>) -> Result<Value> {
    with_closed_schema(request, |request| {
        complete_closed(provider, request, secrets)
    })
}

/// Hands `send` the request with every object in its schema closed, as
/// OpenAI's strict mode requires (see [`crate::llm_client::closed_schema`]).
/// Both ways of sending go through here.
fn with_closed_schema<T>(
    request: &Request<'_>,
    send: impl FnOnce(&Request<'_>) -> Result<T>,
) -> Result<T> {
    let schema = crate::llm_client::closed_schema(request.schema);
    send(&request.with_schema(&schema))
}

fn complete_closed(
    provider: &Provider,
    request: &Request<'_>,
    secrets: Secrets<'_>,
) -> Result<Value> {
    let chosen = in_use(provider);
    match complete_with(&chosen, request, secrets) {
        Err(e) if refuses_model(&format!("{e:#}")) => match chosen.automatic() {
            Some(automatic) => {
                warn!(
                    "{} refused its model ({e:#}); using {} instead",
                    chosen.label(),
                    automatic.label()
                );
                if let Ok(mut refused) = REFUSED.lock() {
                    if !refused.contains(provider) {
                        refused.push(provider.clone());
                    }
                }
                complete_with(&automatic, request, secrets)
            }
            None => Err(e),
        },
        other => other,
    }
}

/// What the error of [`complete_with_images`] says when the provider cannot
/// be shown pictures.
pub const NO_IMAGES: &str = "this way of writing minutes cannot read pictures";

/// Like [`complete`], with pictures shown along with the request. Only the
/// signed-in command-line tools take pictures here; a model on this computer
/// is not given them (it reads them poorly and slowly), nor is a paid key
/// used for them.
pub fn complete_with_images(
    provider: &Provider,
    request: &Request<'_>,
    images: &[PathBuf],
) -> Result<Value> {
    with_closed_schema(request, |request| {
        let chosen = in_use(provider);
        let text = match &chosen {
            Provider::ClaudeCli { model } => claude_cli(model, request, images)?,
            Provider::CodexCli { model } => codex_cli(model, request, images)?,
            _ => bail!("{NO_IMAGES}"),
        };
        parse_json(&text).with_context(|| format!("{} did not answer with JSON", chosen.label()))
    })
}

fn complete_with(
    provider: &Provider,
    request: &Request<'_>,
    secrets: Secrets<'_>,
) -> Result<Value> {
    let started = Instant::now();
    count(|tally| {
        tally.calls += 1;
        tally.sent += request.system.chars().count() + request.user.chars().count();
    });
    // A model saved before ADR 0002 that answers from a server is not sent
    // (decision 2).
    refuse_off_computer(provider)?;
    let text = match provider {
        Provider::Ollama { base_url, model } => ollama(base_url, model, request)?,
        Provider::ClaudeCli { model } => claude_cli(model, request, &[])?,
        Provider::CodexCli { model } => codex_cli(model, request, &[])?,
        Provider::OpenAiCompatible {
            base_url,
            model,
            key,
        } => {
            let api_key = if key.is_empty() {
                String::new()
            } else {
                secrets(key).ok_or_else(|| anyhow!("no API key is saved for {key}"))?
            };
            open_ai_compatible(base_url, model, api_key, request)?
        }
        Provider::Anthropic { model, key } => {
            let api_key = secrets(key).ok_or_else(|| anyhow!("no API key is saved for {key}"))?;
            anthropic(model, api_key, request)?
        }
    };
    count(|tally| tally.answered += text.chars().count());
    debug!(
        "{} answered {} chars in {:.1}s",
        provider.label(),
        text.len(),
        started.elapsed().as_secs_f64()
    );
    parse_json(&text).with_context(|| format!("{} did not answer with JSON", provider.label()))
}

/// The JSON object in `text`, which may be wrapped in a code fence, a
/// reasoning block or a sentence.
pub fn parse_json(text: &str) -> Result<Value> {
    let mut text = text.trim();
    // A reasoning model may print its thinking first.
    if let Some(end) = text.rfind("</think>") {
        text = text[end + "</think>".len()..].trim();
    }
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        if value.is_object() {
            return Ok(value);
        }
    }
    let start = text
        .find('{')
        .ok_or_else(|| anyhow!("no JSON object in the answer"))?;
    let end = text
        .rfind('}')
        .ok_or_else(|| anyhow!("no JSON object in the answer"))?;
    if end <= start {
        bail!("no JSON object in the answer");
    }
    serde_json::from_str::<Value>(&text[start..=end])
        .context("the answer's JSON could not be read")
        .and_then(|value| {
            if value.is_object() {
                Ok(value)
            } else {
                Err(anyhow!("the answer is not a JSON object"))
            }
        })
}

/// What a provider's error says when the model ran out of room for its
/// answer. Callers look for it to ask about less at a time.
/// The key providers' cut-off answers say it too.
pub const CUT_OFF: &str = crate::llm_client::CUT_OFF;

/// The most tokens a local model may answer with. An answer that needs more
/// is reported as cut off, and the caller asks about less at a time.
const ANSWER_TOKENS: u32 = 8_192;

/// The most tokens a model behind an Anthropic key may answer with (the API
/// needs a number). Thinking counts toward it, and a window of a busy meeting
/// asks for many items each with a quote: 4,096, which is plenty for a
/// dictation, cut such answers off. Large, yet small enough that an answer
/// comes back without streaming.
const KEY_ANSWER_TOKENS: u32 = 16_000;

/// A context size that holds the request and its answer. Korean runs about a
/// token per character, sometimes more.
fn context_tokens(request: &Request<'_>) -> u32 {
    let chars = request.system.chars().count() + request.user.chars().count();
    let needed = chars * 13 / 10 + ANSWER_TOKENS as usize + 500;
    [8_192u32, 16_384, 32_768]
        .into_iter()
        .find(|&size| size as usize >= needed)
        .unwrap_or(32_768)
}

fn ollama(base_url: &str, model: &str, request: &Request<'_>) -> Result<String> {
    let url = format!("{}/api/chat", base_url.trim_end_matches('/'));
    let body = json!({
        "model": model,
        "stream": false,
        "format": request.schema,
        "messages": [
            { "role": "system", "content": request.system },
            { "role": "user", "content": request.user },
        ],
        "options": {
            "temperature": 0.1,
            "num_ctx": context_tokens(request),
            "num_predict": ANSWER_TOKENS,
        },
    });
    let response: Value = tauri::async_runtime::block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(REQUEST_TIMEOUT)
            .build()?;
        let response = client.post(&url).json(&body).send().await.map_err(|e| {
            if e.is_connect() {
                anyhow!("Ollama is not running at {base_url}")
            } else {
                anyhow!("the request to Ollama failed: {e}")
            }
        })?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            let reason = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
                .unwrap_or(text);
            bail!("Ollama answered {status}: {reason}");
        }
        serde_json::from_str::<Value>(&text).context("Ollama's answer could not be read")
    })?;
    if response.get("done_reason").and_then(Value::as_str) == Some("length") {
        bail!("{CUT_OFF}");
    }
    response
        .pointer("/message/content")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| anyhow!("Ollama's answer has no text"))
}

fn open_ai_compatible(
    base_url: &str,
    model: &str,
    api_key: String,
    request: &Request<'_>,
) -> Result<String> {
    use crate::settings::{PostProcessApiFormat, PostProcessProvider};
    let provider = PostProcessProvider {
        id: "custom".to_string(),
        label: "custom".to_string(),
        base_url: base_url.to_string(),
        allow_base_url_edit: true,
        models_endpoint: None,
        supports_structured_output: true,
        api_format: PostProcessApiFormat::OpenAi,
    };
    let system = format!(
        "{}\n\nAnswer with one JSON object that fits this JSON Schema:\n{}",
        request.system, request.schema
    );
    let answer = tauri::async_runtime::block_on(async {
        // Schema enforcement is strict on some endpoints and absent on
        // others; the schema in the prompt works on all of them.
        crate::llm_client::send_chat_completion_with_schema(
            &provider,
            api_key,
            model,
            request.user.to_string(),
            Some(system),
            None,
            true,
        )
        .await
    })
    .map_err(|e| anyhow!(e))?;
    answer.ok_or_else(|| anyhow!("the endpoint's answer has no text"))
}

fn anthropic(model: &str, api_key: String, request: &Request<'_>) -> Result<String> {
    anthropic_at("https://api.anthropic.com/v1", model, api_key, request)
}

/// [`anthropic`] at `base_url`, which tests point at this computer.
fn anthropic_at(
    base_url: &str,
    model: &str,
    api_key: String,
    request: &Request<'_>,
) -> Result<String> {
    use crate::settings::{PostProcessApiFormat, PostProcessProvider};
    let provider = PostProcessProvider {
        id: "anthropic".to_string(),
        label: "Anthropic".to_string(),
        base_url: base_url.to_string(),
        allow_base_url_edit: false,
        models_endpoint: None,
        supports_structured_output: false,
        api_format: PostProcessApiFormat::Anthropic,
    };
    let prompt = format!(
        "{}\n\nAnswer with one JSON object that fits this JSON Schema, and nothing else:\n{}\n\n{}",
        request.system, request.schema, request.user
    );
    let send = |max_tokens: u32| {
        tauri::async_runtime::block_on(crate::llm_client::send_anthropic_message(
            &provider,
            api_key.clone(),
            model,
            prompt.clone(),
            max_tokens,
        ))
    };
    let answer = match send(KEY_ANSWER_TOKENS) {
        Err(e) => match output_room(&e) {
            Some(room) => {
                warn!("{model} may answer with at most {room} tokens; asking again within that");
                send(room)
            }
            None => Err(e),
        },
        answered => answered,
    }
    .map_err(|e| anyhow!(e))?;
    answer.ok_or_else(|| anyhow!("Anthropic's answer has no text"))
}

/// The room a model behind an Anthropic key may answer within, when `error`
/// says it refused [`KEY_ANSWER_TOKENS`] as more than its maximum (400
/// "max_tokens: 16000 > 8192, which is the maximum allowed…"). 4,096, which
/// every model allows, when the error names no number below the room asked.
fn output_room(error: &str) -> Option<u32> {
    let error = error.to_lowercase();
    if !error.contains("status 400") || !error.contains("maximum") {
        return None;
    }
    let after = &error[error.find("max_tokens")?..];
    let named = after.split_once('>').and_then(|(_, rest)| {
        let digits: String = rest
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse::<u32>().ok()
    });
    Some(
        named
            .filter(|&room| room > 0 && room < KEY_ANSWER_TOKENS)
            .unwrap_or(4_096),
    )
}

/// The models the company behind `provider` offers to the user's key, from
/// its model list (`GET /models`), keeping only the ones that write text,
/// newest names first. Empty for a provider without a key, or with none
/// saved yet.
pub fn key_models(provider: &Provider, secrets: Secrets<'_>) -> Result<Vec<String>> {
    use crate::settings::{PostProcessApiFormat, PostProcessProvider};
    let (base_url, key, api_format) = match provider {
        Provider::Anthropic { key, .. } => (
            "https://api.anthropic.com/v1",
            key,
            PostProcessApiFormat::Anthropic,
        ),
        Provider::OpenAiCompatible { base_url, key, .. } => {
            (base_url.as_str(), key, PostProcessApiFormat::OpenAi)
        }
        _ => return Ok(Vec::new()),
    };
    let Some(api_key) = (!key.is_empty()).then(|| secrets(key)).flatten() else {
        return Ok(Vec::new());
    };
    let endpoint = PostProcessProvider {
        id: "custom".to_string(),
        label: "custom".to_string(),
        base_url: base_url.to_string(),
        allow_base_url_edit: true,
        models_endpoint: None,
        supports_structured_output: false,
        api_format,
    };
    let names = tauri::async_runtime::block_on(crate::llm_client::fetch_models(&endpoint, api_key))
        .map_err(|e| anyhow!(e))?;
    Ok(text_models(names))
}

/// The names in a model list that write text: no pictures, voices,
/// embeddings or moderation. Gemini's names lose their `models/` prefix.
fn text_models(names: Vec<String>) -> Vec<String> {
    const NOT_TEXT: [&str; 18] = [
        "audio",
        "realtime",
        "image",
        "transcribe",
        "tts",
        "live",
        "search",
        "embedding",
        "moderation",
        "whisper",
        "dall-e",
        "sora",
        "veo",
        "imagen",
        "aqa",
        "cyber",
        "robotics",
        "computer-use",
    ];
    let mut models: Vec<String> = names
        .into_iter()
        .map(|name| name.trim_start_matches("models/").to_string())
        .filter(|name| {
            let lower = name.to_lowercase();
            ["claude-", "gpt-", "gemini-"]
                .iter()
                .any(|start| lower.starts_with(start))
                && !NOT_TEXT.iter().any(|word| lower.contains(word))
                && !lower.starts_with("gpt-oss")
                && !crate::llm_client::openai_responses_only(&lower)
        })
        .collect();
    models.sort_by(|a, b| b.cmp(a));
    models.dedup();
    models
}

/// Runs a command-line tool with `input` on its stdin and returns its
/// stdout. The tool is killed if it runs past the request timeout, or the
/// limits [`within`] set.
pub(super) fn run_tool(command: Command, input: &str, name: &str) -> Result<String> {
    run_tool_watched(command, input, name, None).map(|(stdout, _)| stdout)
}

/// What a tool printed, line by line, with the seconds after its start each
/// line came.
type Timeline = Vec<(f32, String)>;

/// [`run_tool`], with the lines of its output timed. With `work`, a tool
/// that prints no line `work` counts as a sign of work for the `quiet`
/// limit is stopped then (#227): a tool that prints its events as it goes
/// can be seen to have stalled long before its time is up.
fn run_tool_watched(
    mut command: Command,
    input: &str,
    name: &str,
    work: Option<fn(&str) -> bool>,
) -> Result<(String, Timeline)> {
    use std::io::BufRead;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(&mut command);
    // Its own process group, so a request stopped for being slow ends with
    // whatever the tool started (an npm install's `codex` is a wrapper that
    // starts the real one).
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let started = Instant::now();
    let mut child = command
        .spawn()
        .with_context(|| format!("could not start {name}"))?;
    let mut stdin = child.stdin.take().expect("stdin was piped");
    let input = input.to_string();
    // Written from its own thread: a tool that prints before it has read
    // everything would otherwise block both sides.
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let stdout = child.stdout.take().expect("stdout was piped");
    let stderr = child.stderr.take().expect("stderr was piped");
    // When the last sign of work came, in milliseconds after the start.
    let worked = Arc::new(AtomicU64::new(0));
    let out = {
        let worked = Arc::clone(&worked);
        std::thread::spawn(move || {
            let mut text = String::new();
            let mut timeline: Timeline = Vec::new();
            let mut reader = std::io::BufReader::new(stdout);
            let mut line = Vec::new();
            while reader.read_until(b'\n', &mut line).unwrap_or(0) > 0 {
                let said = String::from_utf8_lossy(&line).into_owned();
                let at = started.elapsed();
                if work.is_some_and(|work| work(said.trim())) {
                    worked.store(at.as_millis() as u64, Ordering::Release);
                }
                timeline.push((at.as_secs_f32(), said.trim_end().to_string()));
                text.push_str(&said);
                line.clear();
            }
            (text, timeline)
        })
    };
    let err = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut { stderr }, &mut text);
        text
    });

    let limit = CALL_LIMIT.with(std::cell::Cell::get);
    let whole = limit.map_or(REQUEST_TIMEOUT, |limit| limit.whole.min(REQUEST_TIMEOUT));
    let quiet = limit.filter(|_| work.is_some()).map(|limit| limit.quiet);
    let status = loop {
        match child
            .try_wait()
            .with_context(|| format!("could not wait for {name}"))?
        {
            Some(status) => break status,
            None => {
                let now = started.elapsed();
                let last = Duration::from_millis(worked.load(Ordering::Acquire));
                if quiet.is_some_and(|quiet| now.saturating_sub(last) > quiet) {
                    end_tree(&mut child);
                    bail!(
                        "{name} {CUT_SLOW} after {}s, {}s without a sign of work",
                        now.as_secs(),
                        now.saturating_sub(last).as_secs()
                    );
                }
                if now > whole {
                    end_tree(&mut child);
                    if limit.is_some() && whole < REQUEST_TIMEOUT {
                        bail!("{name} {CUT_SLOW} after {}s", now.as_secs());
                    }
                    bail!(
                        "{name} did not answer within {} minutes",
                        REQUEST_TIMEOUT.as_secs() / 60
                    );
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    };
    let _ = writer.join();
    let (stdout, timeline) = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    // A tool that prints its events says what went wrong among them.
    if !status.success() && work.is_some() {
        if let Some(reason) = stream_error(&stdout) {
            bail!("{name} failed: {reason}");
        }
    }
    if !status.success() && stdout.trim().is_empty() {
        // The line that says what went wrong, else the last one.
        let reason = stderr
            .lines()
            .find(|line| line.trim_start().to_lowercase().starts_with("error"))
            .or_else(|| stderr.lines().rev().find(|line| !line.trim().is_empty()))
            .unwrap_or("it failed")
            .trim()
            .to_string();
        bail!("{name} failed: {reason}");
    }
    Ok((stdout, timeline))
}

/// The last error a tool's stream of events gives: Codex's `error` or
/// `turn.failed` event, or Claude Code's result marked as an error.
fn stream_error(stdout: &str) -> Option<String> {
    stdout.lines().rev().find_map(|line| {
        let event: Value = serde_json::from_str(line.trim()).ok()?;
        let kind = event.get("type").and_then(Value::as_str)?;
        let message = match kind {
            "turn.failed" => event.get("error").and_then(|e| e.get("message")),
            "error" => event.get("message"),
            "result" if event.get("is_error").and_then(Value::as_bool) == Some(true) => {
                event.get("result")
            }
            _ => None,
        };
        message.and_then(Value::as_str).map(str::to_string)
    })
}

/// Ends a tool and every process it started, then waits for it.
fn end_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // The tool leads its own process group (see `run_tool`).
        if let Ok(group) = i32::try_from(child.id()) {
            // SAFETY: killpg only sends a signal to the group that `child`
            // leads; it touches no memory.
            unsafe {
                libc::killpg(group, libc::SIGKILL);
            }
        }
    }
    #[cfg(windows)]
    {
        let mut taskkill = Command::new("taskkill");
        taskkill.args(["/T", "/F", "/PID", &child.id().to_string()]);
        hide_console(&mut taskkill);
        let _ = taskkill.output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Where Claude Code's command-line tool is, if it is installed.
pub fn find_claude_cli() -> Option<PathBuf> {
    let home = dirs_home();
    let mut extra = Vec::new();
    if let Some(home) = &home {
        extra.push(home.join(".local").join("bin"));
        extra.push(home.join(".claude").join("local"));
        extra.push(home.join(".claude").join("bin"));
    }
    find_program("claude", &extra)
}

/// Where OpenAI's Codex command-line tool is, if it is installed.
pub fn find_codex_cli() -> Option<PathBuf> {
    let mut extra = Vec::new();
    if let Some(home) = dirs_home() {
        extra.push(home.join(".local").join("bin"));
        extra.push(home.join(".codex").join("bin"));
    }
    // Where OpenAI's installer for Windows puts it. The app's PATH is the
    // one it started with, so a tool installed while Seogi runs is found
    // here rather than through PATH.
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)) {
        extra.push(
            PathBuf::from(local)
                .join("Programs")
                .join("OpenAI")
                .join("Codex")
                .join("bin"),
        );
    }
    find_program("codex", &extra)
}

fn dirs_home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// The media type Claude takes a picture file as, by its name.
fn image_type(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// How the files with Claude Code's rules are named: this, and the
/// [`RULES_RANDOM`] letters and digits `tempfile` ends a name with.
const RULES_PREFIX: &str = "seogi-claude-";
const RULES_RANDOM: usize = 6;

/// No request runs this long ([`REQUEST_TIMEOUT`]), of another Seogi either.
const RULES_LEFT_BEHIND: Duration = Duration::from_secs(60 * 60);

/// Removes the files [`claude_command`] left in `dir`, the temporary folder,
/// when the app was stopped during a request.
pub(super) fn remove_left_rules(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let ours = name
            .to_str()
            .and_then(|name| name.strip_prefix(RULES_PREFIX))
            .is_some_and(|end| {
                end.len() == RULES_RANDOM && end.bytes().all(|b| b.is_ascii_alphanumeric())
            });
        // Of the entry itself: a link is no file here.
        let old = || {
            entry.metadata().is_ok_and(|found| {
                found.is_file()
                    && found
                        .modified()
                        .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > RULES_LEFT_BEHIND))
            })
        };
        if ours && old() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Claude Code asked a plain question: no tools, no project or user settings,
/// nothing saved, and away from any project folder, so nothing of one is
/// read. The rules (`system`) may name people, and a command line can be seen
/// from outside the app: they go in a file only this user may read, which is
/// removed when the path given back is dropped.
pub(super) fn claude_command(
    claude: &std::path::Path,
    model: &str,
    system: &str,
) -> Result<(Command, tempfile::TempPath)> {
    let mut rules = tempfile::Builder::new()
        .prefix(RULES_PREFIX)
        .rand_bytes(RULES_RANDOM)
        .tempfile()
        .context("could not make a file for Claude Code")?;
    rules
        .write_all(system.as_bytes())
        .context("could not write the file for Claude Code")?;
    let rules = rules.into_temp_path();
    let mut command = Command::new(claude);
    command.arg("-p");
    if !model.is_empty() {
        command.args(["--model", model]);
    }
    command
        .args([
            "--tools",
            "",
            "--strict-mcp-config",
            "--no-session-persistence",
        ])
        .args(["--disable-slash-commands", "--setting-sources", ""])
        .arg("--system-prompt-file")
        .arg(&rules)
        .current_dir(std::env::temp_dir());
    Ok((command, rules))
}

fn claude_cli(model: &str, request: &Request<'_>, images: &[PathBuf]) -> Result<String> {
    let claude = find_claude_cli().ok_or_else(|| anyhow!("Claude Code is not installed"))?;
    // The file is there until this returns.
    let (mut command, _rules) = claude_command(&claude, model, request.system)?;
    command.args(["--json-schema", &request.schema.to_string()]);
    let envelope: Value = if images.is_empty() {
        // Streamed, token by token: a request that stalls goes quiet, and
        // is stopped then (#227). The last record is the result.
        command.args([
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
        ]);
        let (stdout, timeline) =
            run_tool_watched(command, request.user, "Claude Code", Some(|_| true))?;
        let result = stdout
            .lines()
            .rev()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|record| record.get("type").and_then(Value::as_str) == Some("result"))
            .ok_or_else(|| anyhow!("Claude Code gave no result"))?;
        let usage = result.get("usage");
        let tokens = |key: &str| {
            usage
                .and_then(|usage| usage.get(key))
                .and_then(Value::as_u64)
                .unwrap_or(0)
        };
        count(|tally| {
            tally.tokens_in += tokens("input_tokens")
                + tokens("cache_creation_input_tokens")
                + tokens("cache_read_input_tokens");
            tally.tokens_out += tokens("output_tokens");
        });
        let first = timeline
            .iter()
            .find(|(_, line)| line.contains("content_block_delta"))
            .map_or(0.0, |(at, _)| *at);
        info!(
            "Claude Code: first words at {first:.0}s, done at {:.0}s; {} tokens read, {} written",
            timeline.last().map_or(0.0, |(at, _)| *at),
            tokens("input_tokens")
                + tokens("cache_creation_input_tokens")
                + tokens("cache_read_input_tokens"),
            tokens("output_tokens")
        );
        result
    } else {
        // Pictures go in as one message of the streamed form, and the
        // answer comes back as a stream whose last record is the result.
        use base64::Engine;
        let mut content: Vec<Value> = Vec::new();
        for image in images {
            let kind = image_type(image)
                .ok_or_else(|| anyhow!("{} is not a picture Claude reads", image.display()))?;
            let bytes = std::fs::read(image)
                .with_context(|| format!("could not read {}", image.display()))?;
            content.push(json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": kind,
                    "data": base64::engine::general_purpose::STANDARD.encode(bytes),
                },
            }));
        }
        content.push(json!({ "type": "text", "text": request.user }));
        let message = json!({
            "type": "user",
            "message": { "role": "user", "content": content },
        });
        command.args([
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
        ]);
        let stdout = run_tool(command, &format!("{message}\n"), "Claude Code")?;
        stdout
            .lines()
            .rev()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|record| record.get("type").and_then(Value::as_str) == Some("result"))
            .ok_or_else(|| anyhow!("Claude Code gave no result"))?
    };
    if envelope.get("is_error").and_then(Value::as_bool) == Some(true) {
        let reason = envelope
            .get("result")
            .and_then(Value::as_str)
            .unwrap_or("it reported an error");
        bail!("Claude Code: {reason}");
    }
    if let Some(structured) = envelope.get("structured_output").filter(|v| v.is_object()) {
        return Ok(structured.to_string());
    }
    envelope
        .get("result")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| anyhow!("Claude Code's answer has no text"))
}

/// Whether a line of `codex exec --json` shows Codex at work: any event
/// but one that says it lost the connection and is trying again.
fn codex_works(line: &str) -> bool {
    let Ok(event) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
    let item_kind = event
        .get("item")
        .and_then(|item| item.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("");
    kind != "error" && item_kind != "error"
}

/// One line for the log from the events of one Codex request: when it
/// started, when the first item and the end came, the tokens, and every
/// reconnection or error with its time, to tell where a slow request lost
/// its time (#227).
fn codex_story(timeline: &Timeline) -> (String, u64, u64) {
    let mut steps: Vec<String> = Vec::new();
    let mut troubles: Vec<String> = Vec::new();
    let (mut read, mut written) = (0, 0);
    let mut first_item = None;
    for (at, line) in timeline {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "thread.started" | "turn.started" | "turn.completed" | "turn.failed" => {
                steps.push(format!("{kind} {at:.0}s"));
            }
            "item.completed" if first_item.is_none() => first_item = Some(*at),
            _ => {}
        }
        let message = event
            .get("message")
            .or_else(|| event.get("error").and_then(|e| e.get("message")))
            .or_else(|| event.get("item").and_then(|i| i.get("message")))
            .and_then(Value::as_str);
        if kind == "error" || kind == "turn.failed" || message.is_some() {
            if let Some(message) = message {
                troubles.push(format!(
                    "{at:.0}s {}",
                    message.chars().take(120).collect::<String>()
                ));
            }
        }
        if let Some(usage) = event.get("usage") {
            let get = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
            read = get("input_tokens");
            written = get("output_tokens");
        }
    }
    if let Some(at) = first_item {
        steps.push(format!("first item {at:.0}s"));
    }
    let mut story = steps.join(", ");
    if read + written > 0 {
        story.push_str(&format!("; {read} tokens read, {written} written"));
    }
    if !troubles.is_empty() {
        story.push_str(&format!("; {}", troubles.join(" | ")));
    }
    (story, read, written)
}

/// Asks Codex, with its tools off ([`codex::ask`]). Its events are printed
/// as they come, so a request that stalls is seen and the log tells where
/// the time went (#227). Codex signs in from its own folder.
fn codex_cli(model: &str, request: &Request<'_>, images: &[PathBuf]) -> Result<String> {
    let path = find_codex_cli().ok_or_else(|| anyhow!("Codex is not installed"))?;
    // Requests may run side by side: each needs a folder of its own.
    static REQUESTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let scratch = std::env::temp_dir().join(format!(
        "seogi-codex-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
        REQUESTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&scratch).context("could not create a scratch folder")?;
    let schema_path = scratch.join("schema.json");
    let answer_path = scratch.join("answer.txt");
    let prompt = format!("{}\n\n{}", request.system, request.user);
    let result = (|| {
        std::fs::write(&schema_path, request.schema.to_string())?;
        let (stdout, timeline) = codex::ask(&path, |mut command| {
            command.args(["--json", "-c", "model_reasoning_summary=\"auto\""]);
            // Before another option: `--image` takes every word up to the
            // next one, the `-` at the end too.
            for image in images {
                command.arg("--image").arg(image);
            }
            command
                .arg("--output-schema")
                .arg(&schema_path)
                .arg("--output-last-message")
                .arg(&answer_path)
                .current_dir(&scratch);
            if !model.is_empty() {
                command.args(["--model", model]);
            }
            command.arg("-");
            run_tool_watched(command, &prompt, "Codex", Some(codex_works))
        })?;
        let (story, read, written) = codex_story(&timeline);
        count(|tally| {
            tally.tokens_in += read;
            tally.tokens_out += written;
        });
        info!("Codex: {story}");
        match std::fs::read_to_string(&answer_path) {
            Ok(answer) => Ok(answer),
            // What Codex said went wrong, so a plan run out or a refused
            // model is told as such.
            Err(e) => match stream_error(&stdout) {
                Some(reason) => bail!("Codex failed: {reason}"),
                None => Err(e).context("Codex left no answer"),
            },
        }
    })();
    if let Err(e) = std::fs::remove_dir_all(&scratch) {
        warn!("Could not remove {}: {e}", scratch.display());
    }
    result
}

/// The model in `list` that `model` names: itself, the first whose id or
/// name has it in it, or else the first, which is the recommended one.
fn listed(model: &str, list: &[ModelChoice]) -> String {
    let wanted = model.trim().to_lowercase();
    if list.is_empty() {
        return model.to_string();
    }
    let named = |choice: &&ModelChoice| {
        !wanted.is_empty()
            && (choice.id.to_lowercase().contains(&wanted)
                || choice.label.to_lowercase().contains(&wanted))
    };
    list.iter()
        .find(|choice| choice.id == model)
        .or_else(|| list.iter().find(named))
        .unwrap_or(&list[0])
        .id
        .clone()
}

/// The models offered for Claude Code, the recommended one first.
pub fn claude_models() -> Vec<ModelChoice> {
    [
        ("claude-opus-5-6", "Opus 5.6"),
        ("claude-sonnet-5-6", "Sonnet 5.6"),
    ]
    .into_iter()
    .map(|(id, label)| ModelChoice {
        id: id.to_string(),
        label: label.to_string(),
    })
    .collect()
}

/// A model the user can pick from a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ModelChoice {
    /// The name the tool takes.
    pub id: String,
    /// The name people know it by.
    pub label: String,
}

/// The models offered for Codex, the recommended one first: the current
/// ones of those Codex lists for the signed-in account (it keeps the list in
/// its own folder), in Codex's own order, so the recommended one is the
/// quick everyday model Codex puts first and follows Codex when it changes
/// it. The heaviest model as the recommendation used up a ChatGPT plan's
/// allowance on a single long meeting (#228). Two well-known ones, the
/// quick one first, when Codex has not listed any yet.
pub fn codex_models() -> Vec<ModelChoice> {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs_home().map(|home| home.join(".codex")));
    let listed = home
        .and_then(|home| std::fs::read_to_string(home.join("models_cache.json")).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|cache| codex_models_in(&cache))
        .unwrap_or_default();
    if !listed.is_empty() {
        return listed;
    }
    CODEX_UNLISTED
        .into_iter()
        .map(|(id, label)| ModelChoice {
            id: id.to_string(),
            label: label.to_string(),
        })
        .collect()
}

/// The models offered for Codex before it has listed any, in its order then:
/// the quick everyday one first.
const CODEX_UNLISTED: [(&str, &str); 2] = [
    ("gpt-6.2-sol", "GPT-6.2 Sol"),
    ("gpt-6.2-astra", "GPT-6.2 Astra"),
];

/// The models in Codex's list that it shows people and does not call old
/// ("Legacy", "Previous generation"), in Codex's order (`priority`, 1
/// first); one without a priority goes last, and models of the same
/// priority keep the order Codex wrote them in.
fn codex_models_in(cache: &Value) -> Vec<ModelChoice> {
    let mut listed: Vec<(i64, ModelChoice)> = cache
        .get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|model| model.get("visibility").and_then(Value::as_str) == Some("list"))
        .filter(|model| {
            let about = model
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_lowercase();
            !about.starts_with("legacy") && !about.starts_with("previous")
        })
        .filter_map(|model| {
            let id = model.get("slug").and_then(Value::as_str)?.to_string();
            let label = model
                .get("display_name")
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .replace('-', " ")
                .replacen("GPT ", "GPT-", 1);
            let priority = model
                .get("priority")
                .and_then(Value::as_i64)
                .unwrap_or(i64::MAX);
            Some((priority, ModelChoice { id, label }))
        })
        .collect();
    listed.sort_by_key(|(priority, _)| *priority);
    listed.into_iter().map(|(_, model)| model).collect()
}

/// Has Ollama download `model`. Returns when it is there, which for a model
/// of several gigabytes takes a while.
pub fn ollama_pull(base_url: &str, model: &str) -> Result<()> {
    // A cloud model is not downloaded: pulling it only links Ollama's server.
    if is_cloud_model(model) {
        bail!("{model} {NOT_ON_THIS_COMPUTER}");
    }
    let url = format!("{}/api/pull", base_url.trim_end_matches('/'));
    let body = json!({ "model": model, "stream": false });
    tauri::async_runtime::block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(3 * 60 * 60))
            .build()?;
        let response = client.post(&url).json(&body).send().await.map_err(|e| {
            if e.is_connect() {
                anyhow!("Ollama is not running at {base_url}")
            } else {
                anyhow!("the request to Ollama failed: {e}")
            }
        })?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() || text.contains("\"error\"") {
            bail!("Ollama could not download {model}: {}", text.trim());
        }
        Ok(())
    })
}

/// The models an Ollama server has, the largest first, for the settings
/// screen. Empty when it is not running, or when it runs with none yet.
pub fn ollama_models(base_url: &str) -> Vec<String> {
    ollama_listing(base_url).unwrap_or_default()
}

/// What an Ollama server lists: `None` when it does not answer, its models
/// (the largest first, possibly none) when it does. A fresh Ollama answers
/// with none, and that is when the first one is offered.
pub fn ollama_listing(base_url: &str) -> Option<Vec<String>> {
    ollama_list(base_url).map(|(local, _)| local)
}

/// Ollama's list at `base_url`: the models that run on that computer, the
/// largest first, and those it answers from a server. `None` when it does
/// not answer.
pub fn ollama_list(base_url: &str) -> Option<(Vec<String>, Vec<String>)> {
    let url = format!("{}/api/tags", base_url.trim_end_matches('/'));
    let listed: Result<Value> = tauri::async_runtime::block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()?;
        Ok(client.get(&url).send().await?.json::<Value>().await?)
    });
    let tags = listed.ok()?;
    let remote = remote_models(&tags);
    Some((listed_models(Some(tags))?, remote))
}

/// The models in Ollama's list (`/api/tags`) that answer from a server.
fn remote_models(tags: &Value) -> Vec<String> {
    tags.get("models")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|model| {
            model
                .get("name")
                .and_then(Value::as_str)
                .map(|name| (model, name))
        })
        .filter(|(model, name)| {
            model.get("remote_host").is_some()
                || model.get("remote_model").is_some()
                || is_cloud_model(name)
        })
        .map(|(_, name)| name.to_string())
        .collect()
}

/// The models in an answer from `/api/tags` that run on that computer, the
/// largest first; `None` when there was no answer, or it is not Ollama's
/// list. A cloud model, or one that names a remote host (`remote_host`,
/// `remote_model`: https://docs.ollama.com/api/tags), is left out: its
/// answer comes from a server.
fn listed_models(listed: Option<Value>) -> Option<Vec<String>> {
    let mut models: Vec<(u64, String)> = listed?
        .get("models")?
        .as_array()?
        .iter()
        .filter(|model| model.get("remote_host").is_none() && model.get("remote_model").is_none())
        .filter_map(|model| {
            let name = model.get("name").and_then(Value::as_str)?.to_string();
            let size = model.get("size").and_then(Value::as_u64).unwrap_or(0);
            Some((size, name))
        })
        .filter(|(_, name)| !is_cloud_model(name))
        .collect();
    // The largest first: on this computer it writes the best minutes.
    models.sort_by_key(|(size, _)| std::cmp::Reverse(*size));
    Some(models.into_iter().map(|(_, name)| name).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #227: a tool that takes far longer than the limit set for it is
    /// ended there, not left to run for the full quarter hour, and says so
    /// in a way the caller knows to send it again.
    #[cfg(unix)]
    #[test]
    fn a_tool_running_past_its_limit_is_stopped() {
        let started = Instant::now();
        let mut slow = Command::new("sleep");
        slow.arg("30");
        let error = within(Some(Limits::whole(Duration::from_millis(300))), || {
            run_tool(slow, "", "Codex")
        })
        .unwrap_err();
        assert!(format!("{error:#}").contains(CUT_SLOW), "{error:#}");
        assert!(started.elapsed() < Duration::from_secs(10));

        // A tool that is a wrapper around another: the one it started is
        // ended too.
        let folder = tempfile::tempdir().unwrap();
        let pid_file = folder.path().join("pid");
        let mut wrapper = Command::new("sh");
        wrapper.arg("-c").arg(format!(
            "sleep 30 & echo $! > '{}'; wait",
            pid_file.display()
        ));
        let error = within(Some(Limits::whole(Duration::from_millis(500))), || {
            run_tool(wrapper, "", "Codex")
        })
        .unwrap_err();
        assert!(format!("{error:#}").contains(CUT_SLOW), "{error:#}");
        let inner: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        // Gone, or a zombie waiting to be reaped: not running.
        let state = Command::new("ps")
            .args(["-o", "stat=", "-p", &inner.to_string()])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&state.stdout).trim().to_string();
        assert!(
            state.is_empty() || state.starts_with('Z'),
            "the process the wrapper started is still running ({state})"
        );

        // Without a limit, or after one, a tool that answers in time is
        // read as before.
        let mut quick = Command::new("cat");
        quick.arg("-");
        assert_eq!(run_tool(quick, "{}", "Codex").unwrap(), "{}");
        let mut quick = Command::new("cat");
        quick.arg("-");
        let answer = within(Some(Limits::whole(Duration::from_secs(20))), || {
            run_tool(quick, "{\"a\":1}", "Codex")
        });
        assert_eq!(answer.unwrap(), "{\"a\":1}");
        assert_eq!(CALL_LIMIT.with(std::cell::Cell::get), None);
    }

    /// #227: a tool that prints its events is stopped once it goes quiet,
    /// long before its time in all is up; one that keeps working is not,
    /// and lines that only say it is reconnecting are no sign of work.
    #[cfg(unix)]
    #[test]
    fn a_tool_that_goes_quiet_is_stopped() {
        let limits = Limits {
            quiet: Duration::from_millis(700),
            whole: Duration::from_secs(20),
        };
        let started = Instant::now();
        let mut stalls = Command::new("sh");
        stalls
            .arg("-c")
            .arg("echo '{\"type\":\"turn.started\"}'; sleep 30");
        let error = within(Some(limits), || {
            run_tool_watched(stalls, "", "Codex", Some(codex_works))
        })
        .unwrap_err();
        assert!(format!("{error:#}").contains(CUT_SLOW), "{error:#}");
        assert!(started.elapsed() < Duration::from_secs(10));

        // Only reconnecting: quiet all the same.
        let mut reconnects = Command::new("sh");
        reconnects.arg("-c").arg(
            "for i in 1 2 3 4 5 6 7 8 9 10; do echo '{\"type\":\"error\",\"message\":\"Reconnecting... 1/5\"}'; sleep 0.2; done; sleep 30",
        );
        let started = Instant::now();
        let error = within(Some(limits), || {
            run_tool_watched(reconnects, "", "Codex", Some(codex_works))
        })
        .unwrap_err();
        assert!(format!("{error:#}").contains(CUT_SLOW), "{error:#}");
        assert!(started.elapsed() < Duration::from_secs(10));

        // At work all along (a line every 0.3 s for 1.5 s): answered.
        let mut works = Command::new("sh");
        works.arg("-c").arg(
            "for i in 1 2 3 4 5; do echo '{\"type\":\"item.completed\",\"item\":{\"type\":\"reasoning\"}}'; sleep 0.3; done; echo '{\"type\":\"turn.completed\",\"usage\":{\"input_tokens\":1200,\"output_tokens\":80}}'",
        );
        let (_, timeline) = within(Some(limits), || {
            run_tool_watched(works, "", "Codex", Some(codex_works))
        })
        .unwrap();
        assert_eq!(timeline.len(), 6);
        let (story, read, written) = codex_story(&timeline);
        assert_eq!((read, written), (1200, 80));
        assert!(story.contains("turn.completed"), "{story}");
    }

    /// What others on the computer can see of a request, its command line,
    /// says nothing of the meeting.
    #[test]
    fn claude_is_given_the_rules_in_a_file_only_the_user_can_read() {
        let system = "이 이름은 적힌 그대로 둔다: 김서윤";
        let (command, rules) =
            claude_command(std::path::Path::new("claude"), "sonnet", system).unwrap();
        let shown: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(!shown.join(" ").contains("김서윤"), "{shown:?}");
        let at = shown.iter().position(|arg| arg == "--system-prompt-file");
        let file = PathBuf::from(&shown[at.unwrap() + 1]);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), system);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(rules);
        assert!(!file.exists());
    }

    #[test]
    fn only_the_rules_an_old_request_left_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let old = std::time::SystemTime::now() - RULES_LEFT_BEHIND - Duration::from_secs(60);
        let make = |name: &str, at: std::time::SystemTime| {
            let file = std::fs::File::create(dir.path().join(name)).unwrap();
            file.set_modified(at).unwrap();
        };
        make("seogi-claude-a1B2c3", old);
        let kept = [
            "a1B2c3",
            "my-seogi-claude-a1B2c3",
            "seogi-claude-a1B2c",
            "seogi-claude-a1B2c3.txt",
            "seogi-claude-notes1x",
            "seogi-claude-한글",
        ];
        for name in kept {
            make(name, old);
        }
        make("seogi-claude-Now123", std::time::SystemTime::now());
        std::fs::create_dir(dir.path().join("seogi-claude-folder")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            dir.path().join("a1B2c3"),
            dir.path().join("seogi-claude-link12"),
        )
        .unwrap();
        // What a request makes has that shape.
        let (_, rules) = claude_command(std::path::Path::new("claude"), "", "").unwrap();
        let name = rules.file_name().unwrap().to_str().unwrap().to_string();
        make(&name, old);
        let before = std::fs::read_dir(dir.path()).unwrap().count();
        remove_left_rules(dir.path());
        assert!(!dir.path().join("seogi-claude-a1B2c3").exists());
        assert!(!dir.path().join(&name).exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), before - 2);
    }

    /// #227: with its events on stdout, Codex's own words for what went
    /// wrong are what the error says, so a plan run out or a refused model
    /// is told as such.
    #[cfg(unix)]
    #[test]
    fn a_tool_that_fails_in_its_events_says_why() {
        let mut fails = Command::new("sh");
        fails.arg("-c").arg(
            "echo '{\"type\":\"turn.started\"}'; echo '{\"type\":\"turn.failed\",\"error\":{\"message\":\"You have hit your usage limit.\"}}'; exit 1",
        );
        let error = run_tool_watched(fails, "", "Codex", Some(codex_works)).unwrap_err();
        let text = format!("{error:#}");
        assert!(hit_limit(&text), "{text}");
        assert_eq!(
            stream_error("{\"type\":\"error\",\"message\":\"model is not supported\"}\n"),
            Some("model is not supported".to_string())
        );
        assert_eq!(stream_error("{\"type\":\"turn.completed\"}"), None);
    }

    #[test]
    fn only_real_work_counts_as_work() {
        assert!(!codex_works(
            "{\"type\":\"error\",\"message\":\"Reconnecting... 2/5\"}"
        ));
        assert!(codex_works("{\"type\":\"turn.started\"}"));
        assert!(!codex_works("not json"));
    }

    #[test]
    fn a_question_goes_to_the_chosen_way_then_only_to_this_computer() {
        let claude = Provider::ClaudeCli {
            model: "claude-opus-5-6".into(),
        };
        let gemma = vec!["gemma3:12b".to_string()];
        let everything = Ways {
            claude: true,
            codex: true,
            keys: vec!["anthropic".into(), "openai".into()],
            ollama: gemma.clone(),
            ollama_here: true,
            ollama_remote: Vec::new(),
        };
        // A plan chosen: that plan, then the model here; never the other
        // plan or a key, not even the same company's.
        let asking = everything.to_ask(&claude, &gemma, LOCAL_OLLAMA);
        assert_eq!(
            asking.ways(),
            vec![claude.clone(), Provider::default_ollama()]
        );
        // The chosen way cannot be used: only the model here.
        let signed_out = Ways {
            claude: false,
            ..everything.clone()
        };
        let asking = signed_out.to_ask(&claude, &gemma, LOCAL_OLLAMA);
        assert_eq!(asking.chosen, None);
        assert_eq!(asking.here, Some(Provider::default_ollama()));
        // No model here either: nothing, so the screen says so.
        let asking = signed_out.to_ask(&claude, &[], LOCAL_OLLAMA);
        assert_eq!(asking, Asking::default());
        // The model here chosen: asked once, not twice.
        let asking = everything.to_ask(&Provider::default_ollama(), &gemma, LOCAL_OLLAMA);
        assert_eq!(asking.ways(), vec![Provider::default_ollama()]);
    }

    #[test]
    fn the_model_standing_in_for_a_question_is_one_of_this_computer() {
        let key = Provider::Anthropic {
            model: "claude-opus-5-6".into(),
            key: "anthropic".into(),
        };
        let listed = vec!["gpt-oss:120b-cloud".to_string(), "qwen3:8b".to_string()];
        let ways = Ways {
            keys: vec!["anthropic".into()],
            ollama: listed.clone(),
            ..Ways::default()
        };
        // Without the recommended model, the first that runs here, not one
        // Ollama answers from its cloud.
        let (here, url) = ways.models_here(&key).unwrap();
        let qwen = Provider::Ollama {
            base_url: LOCAL_OLLAMA.into(),
            model: "qwen3:8b".into(),
        };
        assert_eq!(
            ways.to_ask(&key, here, &url).ways(),
            vec![key.clone(), qwen.clone()]
        );

        // An Ollama chosen on another computer that is off: its list says
        // nothing of this one, which is looked at apart and stands in.
        let elsewhere = Provider::Ollama {
            base_url: "http://192.168.0.20:11434".into(),
            model: "qwen3:8b".into(),
        };
        let looked_there = Ways::default();
        assert!(looked_there.models_here(&elsewhere).is_none());
        let asking = looked_there.to_ask(&elsewhere, &listed, LOCAL_OLLAMA);
        assert_eq!(asking.ways(), vec![qwen]);
    }

    #[test]
    fn the_chosen_model_here_is_not_asked_twice_by_another_spelling() {
        let chosen = Provider::Ollama {
            base_url: "http://localhost:11434/".into(),
            model: "qwen3".into(),
        };
        let listed = vec!["qwen3:latest".to_string()];
        let ways = Ways {
            ollama: listed.clone(),
            ..Ways::default()
        };
        let (here, url) = ways.models_here(&chosen).unwrap();
        assert_eq!(
            ways.to_ask(&chosen, here, &url).ways(),
            vec![chosen.clone()]
        );
        // Another model there still stands in.
        let two = vec!["qwen3:latest".to_string(), "gemma3:12b".to_string()];
        let ways = Ways {
            ollama: two.clone(),
            ..Ways::default()
        };
        let asking = ways.to_ask(&chosen, &two, "http://localhost:11434/");
        assert_eq!(asking.chosen, Some(chosen));
        assert_eq!(
            asking.here,
            Some(Provider::Ollama {
                base_url: "http://localhost:11434/".into(),
                model: "gemma3:12b".into(),
            })
        );
    }

    #[test]
    fn an_ollama_with_no_models_still_answers() {
        // A fresh Ollama: running, nothing pulled yet. The settings must
        // offer the first model rather than say Ollama is not running.
        assert_eq!(
            listed_models(Some(serde_json::json!({ "models": [] }))),
            Some(Vec::new())
        );
        assert_eq!(listed_models(None), None);
        assert_eq!(
            listed_models(Some(serde_json::json!({ "error": "x" }))),
            None
        );
        assert_eq!(
            listed_models(Some(serde_json::json!({ "models": [
                { "name": "small", "size": 1 },
                { "name": "large", "size": 9 }
            ] }))),
            Some(vec!["large".to_string(), "small".to_string()])
        );
    }

    #[test]
    fn json_is_found_inside_fences_thinking_and_prose() {
        assert_eq!(parse_json(r#"{"a": 1}"#).unwrap()["a"], 1);
        assert_eq!(parse_json("```json\n{\"a\": 2}\n```").unwrap()["a"], 2);
        assert_eq!(
            parse_json("<think>{\"a\": 0}</think>\n결과입니다: {\"a\": 3} 이상입니다.").unwrap()
                ["a"],
            3
        );
        assert!(parse_json("JSON이 없습니다").is_err());
        assert!(parse_json("[1, 2]").is_err());
    }

    #[test]
    fn the_schemas_written_out_close_every_object() {
        // `complete` closes every schema before sending it; these are written
        // closed as well, so what is read in the code is what is sent.
        for (name, schema) in [
            ("claims", super::super::claims::schema()),
            ("polish", super::super::polish::schema()),
        ] {
            assert_eq!(crate::llm_client::open_object(&schema), None, "{name}");
        }
    }

    #[test]
    fn a_request_is_sent_with_its_schema_closed() {
        let open = json!({ "type": "object", "properties": { "ok": { "type": "boolean" } } });
        let request = Request {
            system: "규칙",
            user: "글",
            schema: &open,
        };
        let sent = with_closed_schema(&request, |sent| {
            assert_eq!(sent.system, "규칙");
            assert_eq!(sent.user, "글");
            Ok(sent.schema.clone())
        })
        .unwrap();
        assert_eq!(crate::llm_client::open_object(&sent), None);
    }

    /// Answers HTTP requests on this computer, one connection each, with
    /// `answers` in turn (a status line such as `200 OK`, and a body), and
    /// hands back the body of each request.
    fn answer_each(
        answers: Vec<(&'static str, &'static str)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let mut bodies = Vec::new();
            for (status, body) in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                let body_at = loop {
                    let n = stream.read(&mut buf).unwrap();
                    got.extend_from_slice(&buf[..n]);
                    let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
                        if n == 0 {
                            break got.len();
                        }
                        continue;
                    };
                    let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if n == 0 || got.len() >= end + 4 + length {
                        break end + 4;
                    }
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).unwrap();
                bodies.push(String::from_utf8_lossy(&got[body_at.min(got.len())..]).to_string());
            }
            bodies
        });
        (url, asked)
    }

    /// Answers one HTTP request on this computer with `body`, and hands back
    /// the body of what was asked.
    fn answer_once(body: &'static str) -> (String, std::thread::JoinHandle<Vec<String>>) {
        answer_each(vec![("200 OK", body)])
    }

    #[test]
    fn an_answer_cut_off_behind_a_key_reads_as_cut_off() {
        // The minutes and the polish ask about less at a time only when the
        // error says CUT_OFF; a key provider's cut-off answer must say it too.
        let schema = json!({ "type": "object" });
        let request = Request {
            system: "규칙",
            user: "글",
            schema: &schema,
        };
        let (url, _) = answer_once(
            r#"{"type":"message","stop_reason":"max_tokens","content":[{"type":"text","text":"{\"ok\""}]}"#,
        );
        let error = anthropic_at(&url, "claude-test", "key".into(), &request).unwrap_err();
        assert!(format!("{error:#}").contains(CUT_OFF), "{error:#}");

        let (url, _) = answer_once(
            r#"{"choices":[{"message":{"content":"{\"ok\""},"finish_reason":"length"}]}"#,
        );
        let error = open_ai_compatible(&url, "test-model", "key".into(), &request).unwrap_err();
        assert!(format!("{error:#}").contains(CUT_OFF), "{error:#}");
    }

    #[test]
    fn a_key_model_has_more_room_to_answer_than_a_local_one() {
        let schema = json!({ "type": "object" });
        let request = Request {
            system: "규칙",
            user: "글",
            schema: &schema,
        };
        let (url, asked) = answer_once(
            r#"{"type":"message","stop_reason":"end_turn","content":[{"type":"text","text":"{\"ok\": true}"}]}"#,
        );
        assert!(anthropic_at(&url, "claude-test", "key".into(), &request).is_ok());
        let sent: Value = serde_json::from_str(&asked.join().unwrap()[0]).unwrap();
        let room = sent["max_tokens"].as_u64().unwrap();
        assert!(room > u64::from(ANSWER_TOKENS), "max_tokens {room}");
    }

    #[test]
    fn a_key_model_with_less_room_is_asked_again_within_its_room() {
        // A model that may answer with fewer tokens refuses the request
        // outright; asking again within the room it names gets the answer
        // instead of failing every try.
        let schema = json!({ "type": "object" });
        let request = Request {
            system: "규칙",
            user: "글",
            schema: &schema,
        };
        let ok = r#"{"type":"message","stop_reason":"end_turn","content":[{"type":"text","text":"{\"ok\": true}"}]}"#;
        let room_of = |asked: std::thread::JoinHandle<Vec<String>>| -> Vec<u64> {
            asked
                .join()
                .unwrap()
                .iter()
                .map(|body| {
                    let sent: Value = serde_json::from_str(body).unwrap();
                    sent["max_tokens"].as_u64().unwrap()
                })
                .collect()
        };

        let (url, asked) = answer_each(vec![
            (
                "400 Bad Request",
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"max_tokens: 16000 > 8192, which is the maximum allowed number of output tokens for claude-test"}}"#,
            ),
            ("200 OK", ok),
        ]);
        assert!(anthropic_at(&url, "claude-test", "key".into(), &request).is_ok());
        assert_eq!(room_of(asked), [u64::from(KEY_ANSWER_TOKENS), 8192]);

        // Without a number it can read, it asks within a room every model has.
        let (url, asked) = answer_each(vec![
            (
                "400 Bad Request",
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"max_tokens is larger than the maximum allowed for this model"}}"#,
            ),
            ("200 OK", ok),
        ]);
        assert!(anthropic_at(&url, "claude-test", "key".into(), &request).is_ok());
        assert_eq!(room_of(asked), [u64::from(KEY_ANSWER_TOKENS), 4096]);

        // Another refusal is not asked again.
        let (url, asked) = answer_each(vec![(
            "400 Bad Request",
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"messages: at least one message is required"}}"#,
        )]);
        let error = anthropic_at(&url, "claude-test", "key".into(), &request).unwrap_err();
        assert!(format!("{error:#}").contains("400"), "{error:#}");
        assert_eq!(room_of(asked).len(), 1);
    }

    #[test]
    fn context_grows_with_the_request() {
        let schema = json!({});
        let small = Request {
            system: "규칙",
            user: "짧은 글",
            schema: &schema,
        };
        assert_eq!(context_tokens(&small), 16_384);
        let long = "가".repeat(9_000);
        let large = Request {
            system: "규칙",
            user: &long,
            schema: &schema,
        };
        assert_eq!(context_tokens(&large), 32_768);
    }

    #[test]
    fn a_refused_model_is_told_apart_from_other_failures() {
        assert!(refuses_model(
            "Codex failed: ERROR: The 'Astra' model is not supported when using Codex with a ChatGPT account."
        ));
        assert!(refuses_model(
            "Claude Code: There's an issue with the selected model (nonexistent-model). It may not exist or you may not have access to it."
        ));
        assert!(refuses_model(
            "Ollama answered 404 Not Found: model \"gemma9\" not found, try pulling it first"
        ));
        assert!(!refuses_model(
            "Claude Code: You've hit your 5-hour limit · resets 4pm (Asia/Seoul)"
        ));
        assert!(!refuses_model(
            "Codex failed: ERROR: workspace routing discovery failed"
        ));
        assert!(!refuses_model(CUT_OFF));

        assert_eq!(
            trouble_code("Claude Code: You've hit your 5-hour limit · resets 4pm"),
            "summary_limit"
        );
        assert_eq!(
            trouble_code("Codex failed: ERROR: The 'Astra' model is not supported"),
            "summary_model_refused"
        );
        assert_eq!(
            trouble_code("Claude Code is not installed"),
            "summary_model"
        );
        // A cut-off answer reached the model: it is told as cut off, not as
        // a model out of reach.
        assert_eq!(trouble_code(CUT_OFF), "summary_cut_off");
        assert_eq!(
            trouble_code(&format!("Response was truncated: {CUT_OFF} (16000 tokens)")),
            "summary_cut_off"
        );
    }

    #[test]
    fn a_failed_key_says_why_in_the_users_words() {
        // What the key providers answer, as the client reports it.
        let failed =
            |status: &str, body: &str| format!("API request failed with status {status}: {body}");

        // A key that is wrong.
        for error in [
            failed(
                "401 Unauthorized",
                r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
            ),
            failed(
                "401 Unauthorized",
                r#"{"error":{"message":"Incorrect API key provided: sk-abc***.","type":"invalid_request_error","param":null,"code":"invalid_api_key"}}"#,
            ),
            failed(
                "400 Bad Request",
                r#"[{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}]"#,
            ),
        ] {
            assert_eq!(trouble_code(&error), "summary_key", "{error}");
        }

        // A key with no money or quota left.
        for error in [
            failed(
                "400 Bad Request",
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"Your credit balance is too low to access the Anthropic API. Please go to Plans & Billing to upgrade or purchase credits."}}"#,
            ),
            failed(
                "429 Too Many Requests",
                r#"{"error":{"message":"You exceeded your current quota, please check your plan and billing details.","type":"insufficient_quota","param":null,"code":"insufficient_quota"}}"#,
            ),
            failed(
                "402 Payment Required",
                r#"{"error":{"message":"Insufficient Balance"}}"#,
            ),
        ] {
            assert_eq!(trouble_code(&error), "summary_credit", "{error}");
        }

        // Too many requests for now.
        for error in [
            failed(
                "429 Too Many Requests",
                r#"{"type":"error","error":{"type":"rate_limit_error","message":"Number of request tokens has exceeded your per-minute rate limit"}}"#,
            ),
            failed(
                "429 Too Many Requests",
                r#"{"error":{"message":"Rate limit reached on tokens per min (TPM)","type":"tokens","code":"rate_limit_exceeded"}}"#,
            ),
        ] {
            assert_eq!(trouble_code(&error), "summary_rate_limit", "{error}");
        }

        // Really not connected.
        assert_eq!(
            trouble_code(
                "HTTP request failed (kind: request, connect, url: https://api.anthropic.com/v1/messages): caused by: client error (Connect) -> dns error -> failed to lookup address information: nodename nor servname provided, or not known"
            ),
            "summary_offline"
        );

        // A model the key cannot use.
        assert_eq!(
            trouble_code(&failed(
                "404 Not Found",
                r#"{"type":"error","error":{"type":"not_found_error","message":"model: claude-nonexistent"}}"#,
            )),
            "summary_model_refused"
        );

        // A plan's limit stays a plan's limit.
        assert_eq!(
            trouble_code("Claude Code: You've hit your 5-hour limit · resets 4pm"),
            "summary_limit"
        );
    }

    #[test]
    fn a_sign_in_that_lapsed_asks_to_sign_in_again_not_for_a_key() {
        // Claude Code signed out: its own words, with the API's 401 inside.
        assert_eq!(
            trouble_code(
                r#"Claude Code: Failed to authenticate. API Error: 401 {"type":"error","error":{"type":"authentication_error","message":"OAuth token has expired. Please obtain a new token or refresh your existing token."}}"#
            ),
            "summary_login"
        );
        // Claude Code with no login at all.
        assert_eq!(
            trouble_code("Claude Code: Invalid API key · Please run /login"),
            "summary_login"
        );
        // Codex signed out.
        assert_eq!(
            trouble_code(
                "Codex failed: ERROR: unexpected status 401 Unauthorized: Your authentication token has expired. Please try signing in again."
            ),
            "summary_login"
        );
        // A key provider's 401 still asks for the key.
        assert_eq!(
            trouble_code(
                r#"API request failed with status 401 Unauthorized: {"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#
            ),
            "summary_key"
        );
    }

    #[test]
    fn a_free_tier_burst_is_too_many_requests_not_an_empty_balance() {
        // Gemini's free tier answers a burst with "quota" words and a 429.
        let burst = r#"API request failed with status 429 Too Many Requests: [{"error":{"code":429,"message":"You exceeded your current quota, please check your plan and billing details. For more information on this error, head to: https://ai.google.dev/gemini-api/docs/rate-limits.","status":"RESOURCE_EXHAUSTED"}}]"#;
        assert_eq!(trouble_code(burst), "summary_rate_limit");
    }

    #[test]
    fn a_command_line_tool_falls_back_to_its_own_choice_of_model() {
        let chosen = Provider::CodexCli {
            model: "Astra".into(),
        };
        assert_eq!(
            chosen.automatic(),
            Some(Provider::CodexCli {
                model: String::new()
            })
        );
        assert_eq!(chosen.automatic().unwrap().automatic(), None);
        assert_eq!(
            Provider::ClaudeCli {
                model: "opus".into()
            }
            .automatic()
            .map(|p| p.label()),
            Some("claude".to_string())
        );
        // A model on this computer or behind a key has no tool to choose.
        assert_eq!(Provider::default_ollama().automatic(), None);

        assert!(!model_refused(&chosen));
        assert_eq!(in_use(&chosen), chosen);
        REFUSED.lock().unwrap().push(chosen.clone());
        assert!(model_refused(&chosen));
        assert_eq!(in_use(&chosen).label(), "codex");
    }

    #[test]
    fn a_saved_model_becomes_one_from_the_list() {
        let codex_list = [
            ModelChoice {
                id: "gpt-6.2-sol".into(),
                label: "GPT-6.2 Sol".into(),
            },
            ModelChoice {
                id: "gpt-6.2-astra".into(),
                label: "GPT-6.2 Astra".into(),
            },
        ];
        let codex = |model: &str| Provider::CodexCli {
            model: model.into(),
        };
        let claude = |model: &str| Provider::ClaudeCli {
            model: model.into(),
        };
        // The name people see, typed in, is the model it names, and a model
        // already chosen stays even when it is not the recommended one.
        assert_eq!(codex("Astra").tidied(&codex_list), codex("gpt-6.2-astra"));
        assert_eq!(
            codex("gpt-6.2-astra").tidied(&codex_list),
            codex("gpt-6.2-astra")
        );
        assert_eq!(
            codex("gpt-6.2-sol").tidied(&codex_list),
            codex("gpt-6.2-sol")
        );
        // Nothing, or a name no model has: the recommended one.
        assert_eq!(codex("").tidied(&codex_list), codex("gpt-6.2-sol"));
        assert_eq!(codex("o9").tidied(&codex_list), codex("gpt-6.2-sol"));
        assert_eq!(claude("sonnet").tidied(&[]), claude("claude-sonnet-5-6"));
        // One chosen before the list moved on: the same kind, never the heavier.
        assert_eq!(
            claude("claude-sonnet-5-5").tidied(&[]),
            claude("claude-sonnet-5-6")
        );
        assert_eq!(
            claude("claude-opus-5-5").tidied(&[]),
            claude("claude-opus-5-6")
        );
        assert_eq!(claude("").tidied(&[]), claude("claude-opus-5-6"));
        assert_eq!(claude("haiku").tidied(&[]), claude("claude-opus-5-6"));
        assert_eq!(
            Provider::default_ollama().tidied(&codex_list),
            Provider::default_ollama()
        );
    }

    #[test]
    fn codex_offers_its_current_models_in_its_own_order() {
        // Shaped like ~/.codex/models_cache.json, written out of order: the
        // heavy model first in the file, the quick one Codex puts first
        // (priority 1) after it.
        let cache = json!({
            "fetched_at": "2026-11-30T00:00:00Z",
            "models": [
                { "slug": "gpt-9-astra", "display_name": "GPT-9-Astra", "description": "Most capable model for hard, long tasks.", "visibility": "list", "priority": 2, "supported_reasoning_levels": [] },
                { "slug": "gpt-9-sol", "display_name": "GPT-9-Sol", "description": "Fast, go-to model for coding and everyday work.", "visibility": "list", "priority": 1, "supported_reasoning_levels": [] },
                { "slug": "gpt-9-luna", "display_name": "GPT-9-Luna", "description": "Smallest and quickest.", "visibility": "list", "priority": 3 },
                { "slug": "gpt-9-terra", "display_name": "GPT-9-Terra", "description": "No priority given.", "visibility": "list" },
                { "slug": "hidden", "display_name": "Hidden", "description": "", "visibility": "hide", "priority": 0 },
                { "slug": "gpt-8-sol", "display_name": "GPT-8-Sol", "description": "Legacy model.", "visibility": "list", "priority": 4 },
                { "slug": "gpt-8-astra", "display_name": "GPT-8-Astra", "description": "Previous generation model.", "visibility": "list", "priority": 5 },
            ]
        });
        let models = codex_models_in(&cache);
        assert_eq!(
            models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["gpt-9-sol", "gpt-9-astra", "gpt-9-luna", "gpt-9-terra"]
        );
        assert_eq!(models[0].label, "GPT-9 Sol");
        // The first is the one recommended: what an unset choice becomes.
        let unset = Provider::CodexCli {
            model: String::new(),
        };
        assert_eq!(
            unset.tidied(&models),
            Provider::CodexCli {
                model: "gpt-9-sol".into()
            }
        );
        assert!(codex_models_in(&json!({})).is_empty());
        // Before Codex lists any, the quick one is still first.
        assert_eq!(CODEX_UNLISTED[0].0, "gpt-6.2-sol");
    }

    #[test]
    fn a_model_list_keeps_the_models_that_write_text() {
        let names = [
            "gpt-6.2-astra",
            "gpt-6-luna",
            "gpt-image-2.6-flare",
            "gpt-realtime-2.1",
            "text-embedding-3-large",
            "omni-moderation-latest",
            "gpt-oss-120b",
            "gpt-5.5-pro",
            "gpt-5.1-codex",
            "gpt-daybreak-blue-latest",
            "gpt-6-rosalind",
            "gpt-6.2-astra-law",
            "gpt-6-astra-healthcare",
            "gpt-6.1-sol-healthcare",
            "models/gemini-4-carbon",
            "models/gemini-2.5-pro",
            "models/gemini-3.8-flash-tts",
            "models/text-embedding-004",
            "claude-opus-5-6",
        ]
        .map(str::to_string)
        .to_vec();
        assert_eq!(
            text_models(names),
            [
                "gpt-6.2-astra",
                "gpt-6-luna",
                "gemini-4-carbon",
                "gemini-2.5-pro",
                "claude-opus-5-6"
            ]
        );
        let none = Provider::default_ollama();
        assert!(key_models(&none, &|_| None).unwrap().is_empty());
        let no_key = Provider::Anthropic {
            model: "claude-opus-5-6".to_string(),
            key: "anthropic".to_string(),
        };
        assert!(key_models(&no_key, &|_| None).unwrap().is_empty());
    }

    #[test]
    fn only_a_local_endpoint_counts_as_local() {
        assert!(Provider::default_ollama().is_local());
        assert!(!Provider::ClaudeCli {
            model: "sonnet".into()
        }
        .is_local());
        assert!(!Provider::OpenAiCompatible {
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt".into(),
            key: "openai".into()
        }
        .is_local());
    }

    fn ollama_at(base_url: &str, model: &str) -> Provider {
        Provider::Ollama {
            base_url: base_url.into(),
            model: model.into(),
        }
    }

    #[test]
    fn local_is_decided_by_the_host_not_by_the_text() {
        for url in [
            "http://localhost:11434",
            "http://LOCALHOST:11434/",
            "http://127.0.0.1:1234/v1",
            "http://127.1.2.3:8080",
            "http://[::1]:11434",
        ] {
            assert!(ollama_at(url, "gemma3:12b").is_local(), "{url}");
        }
        for url in [
            "http://localhost.example.com:11434",
            "https://api.example.com/v1?via=localhost",
            "https://127.0.0.1.example.com",
            "https://user:localhost@api.example.com",
            "http://192.168.0.5:11434",
            "not a url localhost",
        ] {
            assert!(!ollama_at(url, "gemma3:12b").is_local(), "{url}");
        }
    }

    #[test]
    fn an_ollama_cloud_model_is_not_local_even_through_this_computer() {
        // https://docs.ollama.com/cloud/models: through a local Ollama a
        // cloud model is named with the `cloud` tag (`gemma4:cloud`), and
        // earlier ones with a `-cloud` tag (`gpt-oss:120b-cloud`).
        for model in [
            "gemma4:cloud",
            "gpt-oss:120b-cloud",
            "Qwen3-Coder:480B-CLOUD",
        ] {
            assert!(is_cloud_model(model), "{model}");
            assert!(
                !ollama_at("http://localhost:11434", model).is_local(),
                "{model}"
            );
            assert!(!Provider::OpenAiCompatible {
                base_url: "http://localhost:11434/v1".into(),
                model: model.into(),
                key: String::new(),
            }
            .is_local());
        }
        for model in ["gemma3:12b", "cloudy:7b", "qwen3:latest", "gemma3"] {
            assert!(!is_cloud_model(model), "{model}");
        }
    }

    #[test]
    fn ollama_lists_only_the_models_that_run_here() {
        // https://docs.ollama.com/api/tags: a remote model carries
        // `remote_model` and `remote_host`.
        let tags = json!({ "models": [
            { "name": "gemma3:4b", "size": 3_000_000_000u64 },
            { "name": "gemma4:cloud", "size": 400 },
            { "name": "gpt-oss:120b-cloud", "size": 400 },
            { "name": "mine:latest", "size": 400, "remote_model": "big", "remote_host": "https://ollama.com:443" },
            { "name": "gemma3:12b", "size": 8_000_000_000u64 },
        ]});
        assert_eq!(
            listed_models(Some(tags)),
            Some(vec!["gemma3:12b".to_string(), "gemma3:4b".to_string()])
        );
    }

    #[test]
    fn a_cloud_model_is_never_a_way_to_write_with() {
        let cloud = ollama_at("http://localhost:11434", "gemma4:cloud");
        // Even if an older list named it, it is not used.
        let listed = ways(false, false, &[], &["gemma4:cloud", "gemma3:12b"]);
        assert!(!listed.can_use(&cloud));
        assert!(!listed.to_try(&cloud).contains(&cloud));
        // The local model is still there to fall back to, and only it.
        assert_eq!(
            listed.to_try(&cloud),
            [ollama_at("http://localhost:11434", "gemma3:12b")]
        );
    }

    #[test]
    fn a_saved_cloud_model_is_caught_before_anything_is_sent() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let schema = json!({ "type": "object", "properties": {} });
        let request = Request {
            system: "s",
            user: "회의 내용",
            schema: &schema,
        };
        let error = complete(&ollama_at(&url, "gemma4:cloud"), &request, &|_| None)
            .unwrap_err()
            .to_string();
        assert!(error.contains(NOT_ON_THIS_COMPUTER), "{error}");
        // Nor is it fetched as if it were a model to download.
        assert!(ollama_pull(&url, "gemma4:cloud").is_err());
        assert!(listener.accept().is_err(), "nothing may reach Ollama");
    }

    fn ways(claude: bool, codex: bool, keys: &[&str], ollama: &[&str]) -> Ways {
        Ways {
            claude,
            codex,
            keys: keys.iter().map(|key| key.to_string()).collect(),
            ollama: ollama.iter().map(|model| model.to_string()).collect(),
            ollama_here: true,
            ollama_remote: Vec::new(),
        }
    }

    #[test]
    fn a_chosen_ollama_never_leaves_for_another_company() {
        let everything = |ollama: &[&str]| ways(true, true, &["anthropic", "openai"], ollama);
        let local = ollama_at("http://localhost:11434", "gemma3:12b");
        // A cloud model saved under Ollama: only a model on this computer.
        let cloud = ollama_at("http://localhost:11434", "gemma4:cloud");
        assert_eq!(
            everything(&["gemma3:12b"]).to_try(&cloud),
            vec![local.clone()]
        );
        assert_eq!(
            everything(&["qwen3:32b", "gemma3:4b"]).to_try(&cloud),
            [ollama_at("http://localhost:11434", "qwen3:32b")]
        );
        assert!(everything(&[]).to_try(&cloud).is_empty());

        // A model Ollama lists as answered from a server, under any name.
        let mut remote = everything(&["gemma3:12b"]);
        remote.ollama_remote = vec!["mine:latest".into()];
        let mine = ollama_at("http://localhost:11434", "mine");
        assert!(!remote.runs_here(&mine));
        assert!(remote.runs_here(&local));
        assert_eq!(remote.to_try(&mine), vec![local.clone()]);

        // An Ollama on another computer of the network: used when it has the
        // model, and never left for another company or for this computer.
        let lan = ollama_at("http://192.168.0.5:11434", "gemma3:12b");
        let mut there = everything(&["gemma3:12b"]);
        there.ollama_here = false;
        assert_eq!(there.to_try(&lan), vec![lan.clone()]);
        there.ollama = Vec::new();
        assert!(there.to_try(&lan).is_empty());
        assert!(!there.runs_here(&lan));
    }

    #[test]
    fn a_model_ollama_answers_from_a_server_is_caught_before_sending() {
        let (url, asked) = answer_each(vec![(
            "200 OK",
            r#"{"models":[{"name":"mine:latest","size":1,"remote_model":"big","remote_host":"https://ollama.com:443"}]}"#,
        )]);
        let schema = json!({ "type": "object", "properties": {} });
        let request = Request {
            system: "s",
            user: "회의 내용",
            schema: &schema,
        };
        let error = complete(&ollama_at(&url, "mine"), &request, &|_| None)
            .unwrap_err()
            .to_string();
        assert!(error.contains(NOT_ON_THIS_COMPUTER), "{error}");
        // Only the list was asked for; nothing of the meeting was sent.
        let bodies = asked.join().unwrap();
        assert_eq!(bodies.len(), 1);
        assert!(!bodies[0].contains("회의 내용"));
    }

    #[test]
    fn a_cloud_model_through_ollamas_openai_address_is_not_sent() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let provider = Provider::OpenAiCompatible {
            base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
            model: "gpt-oss:120b-cloud".into(),
            key: String::new(),
        };
        let schema = json!({ "type": "object", "properties": {} });
        let request = Request {
            system: "s",
            user: "회의 내용",
            schema: &schema,
        };
        let error = complete(&provider, &request, &|_| None)
            .unwrap_err()
            .to_string();
        assert!(error.contains(NOT_ON_THIS_COMPUTER), "{error}");
        assert!(listener.accept().is_err(), "nothing may be sent");
    }

    fn anthropic_key() -> Provider {
        Provider::Anthropic {
            model: "claude-opus-5-6".into(),
            key: "anthropic".into(),
        }
    }

    const LIMIT: &str = "Claude Code: You've hit your 5-hour limit · resets 4pm (Asia/Seoul)";

    /// A limit never moves the minutes to another way off this computer:
    /// not the other plan, not another company's key, not the same
    /// company's key. Only a model here may take over (ADR 0002, 4).
    #[test]
    fn a_limit_moves_only_to_a_model_on_this_computer() {
        let claude = Provider::ClaudeCli {
            model: String::new(),
        };
        let all = ways(
            true,
            true,
            &["anthropic", "openai", "gemini"],
            &["gemma3:12b"],
        );
        let list = all.to_try(&claude);
        assert!(list.len() > 2, "{list:?}");
        let local = list.iter().position(Provider::is_local).unwrap();
        assert_eq!(next_way(&list, 0, LIMIT, &claude), Some(local));

        // Without a model here there is nothing to move to.
        let away = ways(true, true, &["anthropic", "openai"], &[]).to_try(&claude);
        assert_eq!(next_way(&away, 0, LIMIT, &claude), None);

        // A key's limit or quota likewise stays with the company chosen.
        let key = anthropic_key();
        let list = all.to_try(&key);
        let local = list.iter().position(Provider::is_local).unwrap();
        assert_eq!(
            next_way(
                &list,
                0,
                "Anthropic answered 429 Too Many Requests: rate limit",
                &key
            ),
            Some(local)
        );

        // Nor does a Codex that wants updating, when it is the way chosen.
        // When it only stands in for another way, the next one is asked.
        let old = format!("{} (codex-cli 0.98.0)", codex::WRONG_VERSION);
        let codex_chosen = Provider::CodexCli {
            model: String::new(),
        };
        let from_codex = all.to_try(&codex_chosen);
        let here = from_codex.iter().position(Provider::is_local).unwrap();
        assert_eq!(next_way(&from_codex, 0, &old, &codex_chosen), Some(here));
        let signed_out = ways(false, true, &["anthropic"], &[]).to_try(&claude);
        assert!(matches!(signed_out[0], Provider::CodexCli { .. }));
        assert_eq!(next_way(&signed_out, 0, &old, &claude), Some(1));
        assert_eq!(next_way(&signed_out, 0, LIMIT, &claude), None);
        assert!(cannot_use(&old));
        assert_eq!(trouble_code(&old), "summary_codex_old");

        // Other reasons to move on are as they were: the next way.
        assert_eq!(
            next_way(
                &list,
                0,
                "Claude Code: Not logged in · Please run /login",
                &key
            ),
            Some(1)
        );
        assert_eq!(next_way(&list, 0, "connection refused", &key), None);
        assert_eq!(next_way(&list, list.len() - 1, "Not logged in", &key), None);

        // A key out of credit is like a limit: never another company.
        let broke =
            "Anthropic answered 400: Your credit balance is too low to access the Anthropic API.";
        assert_eq!(next_way(&list, 0, broke, &key), Some(local));
        let away = ways(true, true, &["anthropic", "openai"], &[]).to_try(&key);
        assert_eq!(next_way(&away, 0, broke, &key), None);
    }

    /// What is known to fail is gone past as writing the minutes would: a
    /// chosen Codex too old, or a key with no balance, only to a model here.
    #[test]
    fn the_way_that_would_write_is_the_one_writing_ends_at() {
        let codex = Provider::CodexCli {
            model: String::new(),
        };
        let claude = Provider::ClaudeCli {
            model: String::new(),
        };
        let old = |way: &Provider| {
            matches!(way, Provider::CodexCli { .. }).then_some(codex::WRONG_VERSION)
        };
        let writes = |ways: Ways, chosen: &Provider| {
            first_to_write(&ways.to_try(chosen), chosen, old).map(Provider::label)
        };
        assert_eq!(writes(ways(true, true, &["openai"], &[]), &codex), None);
        assert_eq!(
            writes(ways(true, true, &[], &["gemma3:12b"]), &codex).as_deref(),
            Some("ollama gemma3:12b")
        );
        // Signed out of Claude, an old Codex is gone past to whatever is next.
        assert_eq!(writes(ways(false, true, &[], &[]), &claude), None);
        let key = writes(ways(false, true, &["anthropic"], &[]), &claude);
        assert_eq!(key, key_way("anthropic").map(|way| way.label()));

        let empty = |way: &Provider| way.costs_per_call().then_some("credit balance");
        let key = key_way("anthropic").unwrap();
        let to_try = ways(true, true, &["anthropic"], &[]).to_try(&key);
        assert_eq!(first_to_write(&to_try, &key, empty), None);
        let to_try = ways(true, true, &["anthropic"], &["gemma3:12b"]).to_try(&key);
        assert!(first_to_write(&to_try, &key, empty).is_some_and(Provider::is_local));
    }

    /// The model on this computer that takes over after a limit is one that
    /// runs here: Ollama's list is read as #213 reads it, so a cloud model
    /// or one answered from a remote host never takes over.
    #[test]
    fn the_stand_in_after_a_limit_is_never_a_cloud_model() {
        let claude = Provider::ClaudeCli {
            model: String::new(),
        };
        let tags = serde_json::json!({ "models": [
            { "name": "gpt-oss:120b-cloud", "size": 900 },
            { "name": "kimi:cloud", "size": 800 },
            { "name": "remote-big:latest", "size": 700, "remote_host": "https://ollama.com:443" },
            { "name": "qwen3:8b", "size": 100 },
        ]});
        let mut here = ways(true, false, &["anthropic"], &[]);
        here.ollama = listed_models(Some(tags.clone())).unwrap();
        here.ollama_remote = remote_models(&tags);
        let list = here.to_try(&claude);
        let local = next_way(&list, 0, LIMIT, &claude).expect("a model here takes over");
        assert_eq!(
            list[local],
            Provider::Ollama {
                base_url: LOCAL_OLLAMA.into(),
                model: "qwen3:8b".into(),
            }
        );
        let only_cloud = serde_json::json!({ "models": [{ "name": "gpt-oss:120b-cloud" }] });
        let mut away = ways(true, false, &["anthropic"], &[]);
        away.ollama = listed_models(Some(only_cloud)).unwrap();
        assert_eq!(next_way(&away.to_try(&claude), 0, LIMIT, &claude), None);
    }

    /// When a plan says when its limit resets, that is when the minutes
    /// are written again.
    #[test]
    fn the_reset_time_is_read_from_the_plans_answer() {
        use chrono::{FixedOffset, TimeZone};
        let seoul = FixedOffset::east_opt(9 * 3600).unwrap();
        let now = seoul.with_ymd_and_hms(2026, 11, 29, 13, 20, 0).unwrap();
        let at = |y, mo, d, h, mi| {
            seoul
                .with_ymd_and_hms(y, mo, d, h, mi, 0)
                .unwrap()
                .timestamp_millis()
        };
        assert_eq!(limit_resets_at(LIMIT, now), Some(at(2026, 11, 29, 16, 0)));
        assert_eq!(
            limit_resets_at("hit your limit · resets 4:30pm", now),
            Some(at(2026, 11, 29, 16, 30))
        );
        // A time already past today is tomorrow's.
        assert_eq!(
            limit_resets_at("hit your limit · resets 9am", now),
            Some(at(2026, 11, 30, 9, 0))
        );
        assert_eq!(
            limit_resets_at(
                "hit your weekly limit · resets Dec 3, 5am (Asia/Seoul)",
                now
            ),
            Some(at(2026, 12, 3, 5, 0))
        );
        // The zone named is the one meant.
        assert_eq!(
            limit_resets_at("hit your limit · resets 4pm (UTC)", now),
            Some(at(2026, 11, 30, 1, 0))
        );
        assert_eq!(
            limit_resets_at("usage limit. Try again in 2 hours 5 minutes.", now),
            Some(at(2026, 11, 29, 15, 25))
        );
        assert_eq!(
            limit_resets_at("usage limit. Try again in 1 day 3 hours.", now),
            Some(at(2026, 11, 30, 16, 20))
        );
        assert_eq!(
            limit_resets_at("usage limit. Try again at 4:05 PM.", now),
            Some(at(2026, 11, 29, 16, 5))
        );
        assert_eq!(limit_resets_at("usage limit reached", now), None);
        assert_eq!(limit_resets_at("resets 25pm", now), None);
        // Codex's dated form, with an ordinal and the year.
        assert_eq!(
            limit_resets_at("usage limit. Try again at Dec 3rd, 2026 5:00 PM.", now),
            Some(at(2026, 12, 3, 17, 0))
        );
    }

    /// A reset just past (a clock a little fast) is soon, not a day or a
    /// year away; and no reset is ever more than about a week away, nor
    /// can a huge number break the reading.
    #[test]
    fn a_reset_is_never_far_away() {
        use chrono::{FixedOffset, TimeZone};
        let seoul = FixedOffset::east_opt(9 * 3600).unwrap();
        let now = seoul.with_ymd_and_hms(2026, 11, 29, 16, 3, 0).unwrap();
        let now_ms = now.timestamp_millis();
        let soon = |found: Option<i64>| {
            let found = found.unwrap();
            assert!(found > now_ms && found <= now_ms + 15 * 60_000, "{found}");
        };
        soon(limit_resets_at("hit your limit · resets 4pm", now));
        soon(limit_resets_at("hit your limit · resets Nov 29, 4pm", now));
        soon(limit_resets_at("Try again at Nov 29th, 2026 4:00 PM.", now));
        let cap = now_ms + MAX_RESET_AHEAD_MS;
        for far in [
            "Try again in 500 days.",
            "Try again in 100000000 days.",
            "Try again in 99999999999999 hours.",
            "hit your limit · resets Oct 1, 4pm",
            "Try again at Dec 3rd, 2031 5:00 PM.",
        ] {
            let found = limit_resets_at(far, now).unwrap();
            assert!(found > now_ms && found <= cap, "{far}: {found}");
        }
    }

    #[test]
    fn a_key_that_is_not_saved_gives_way_to_a_signed_in_plan() {
        let chosen = anthropic_key();
        let saved = chosen.clone();
        let list = ways(true, true, &[], &[]).to_try(&chosen);
        assert_eq!(
            list,
            [
                Provider::ClaudeCli {
                    model: String::new()
                },
                Provider::CodexCli {
                    model: String::new()
                },
            ]
        );
        // The setting itself stays what the user chose.
        assert_eq!(chosen, saved);
    }

    #[test]
    fn the_chosen_way_comes_first_then_plans_keys_and_this_computer() {
        let chosen = Provider::CodexCli {
            model: "gpt-6.2-astra".into(),
        };
        let list = ways(true, true, &["gemini"], &["qwen3:32b", "gemma3:12b"]).to_try(&chosen);
        let labels: Vec<String> = list.iter().map(Provider::label).collect();
        assert_eq!(
            labels,
            [
                "codex gpt-6.2-astra",
                "claude",
                "gemini-4-carbon",
                "ollama gemma3:12b"
            ]
        );
        // Signed out of Codex: Claude writes, and Codex is not tried.
        let list = ways(true, false, &[], &[]).to_try(&chosen);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].label(), "claude");
    }

    /// A limit is waited out until it resets only when nothing tried costs
    /// per call: a signed-in plan hit it, and no saved key was tried before
    /// it. A key's per-minute limit partway through a long meeting would
    /// otherwise rerun the paid calls at every reset without end (#140).
    #[test]
    fn only_a_plans_limit_is_waited_out_and_never_with_a_paid_key_tried() {
        let claude = Provider::ClaudeCli {
            model: String::new(),
        };
        let codex = Provider::CodexCli {
            model: "gpt-6.2-astra".into(),
        };
        assert!(waits_out_limit(&[claude.clone()]));
        assert!(waits_out_limit(&[codex.clone(), claude.clone()]));

        // A key was the last way tried, or one was tried before the plan.
        assert!(!waits_out_limit(&[claude.clone(), anthropic_key()]));
        assert!(!waits_out_limit(&[anthropic_key(), claude.clone()]));
        let gemini = ways(false, false, &["gemini"], &[])
            .to_try(&anthropic_key())
            .remove(0);
        assert!(gemini.costs_per_call());
        assert!(!waits_out_limit(&[claude.clone(), gemini]));

        // A model here is the last way: its error is not a plan's limit.
        assert!(!waits_out_limit(&[
            claude.clone(),
            Provider::default_ollama()
        ]));
        assert!(!waits_out_limit(&[]));

        // What costs per call: a key for a service elsewhere, nothing else.
        assert!(anthropic_key().costs_per_call());
        assert!(!claude.costs_per_call());
        assert!(!codex.costs_per_call());
        assert!(!Provider::default_ollama().costs_per_call());
        assert!(!Provider::OpenAiCompatible {
            base_url: "http://localhost:1234/v1".into(),
            model: "local".into(),
            key: String::new(),
        }
        .costs_per_call());
    }

    #[test]
    fn with_nothing_to_write_with_nothing_is_tried() {
        assert!(ways(false, false, &[], &[])
            .to_try(&anthropic_key())
            .is_empty());
    }

    #[test]
    fn a_model_on_this_computer_is_never_left_for_one_elsewhere() {
        let chosen = Provider::default_ollama();
        assert!(ways(true, true, &["anthropic"], &[])
            .to_try(&chosen)
            .is_empty());
        assert_eq!(
            ways(true, true, &[], &["gemma3:12b"]).to_try(&chosen),
            [chosen]
        );
    }

    #[test]
    fn errors_that_mean_the_way_cannot_be_used_are_told_apart() {
        assert!(cannot_use("no API key is saved for anthropic"));
        assert!(cannot_use("Claude Code: Not logged in · Please run /login"));
        assert!(cannot_use("Codex is not installed"));
        assert!(cannot_use("You've hit your usage limit"));
        assert!(cannot_use("401 Unauthorized: invalid x-api-key"));
        assert!(!cannot_use("no JSON object in the answer"));
        assert!(!cannot_use(
            "Ollama is not running at http://localhost:11434"
        ));
    }
}
