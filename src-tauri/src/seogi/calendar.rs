//! The user's calendar: what meeting a recording belongs to.
//!
//! The calendar is read from the secret iCal addresses the user gives (a
//! calendar app's "secret address in iCal format"), or from `.ics` files.
//! Nothing is written back. From an event a recording gets its title, its
//! kind of minutes (through the title rules, which are the user's own data)
//! and the names of the people in it, which also steer the speech model.
//!
//! The addresses are secrets: they are never logged.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{anyhow, Context, Result};
use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use log::warn;
use regex::Regex;
use serde::{Deserialize, Serialize};
use specta::Type;

const RULES_NAME: &str = "calendar-rules.json";
/// An event counts for a recording that starts this long before it or goes
/// on this long after it: people press record early and talk on.
const SLACK_MS: i64 = 15 * 60 * 1_000;
/// The most occurrences of one repeating event read for one question.
const MAX_OCCURRENCES: usize = 1_000;
/// The most occurrences gone through on the way to the time asked about: a
/// daily event may have begun five hundred years ago, an hourly one twenty.
const MAX_STEPS: usize = 200_000;
/// The most times a day an event may repeat: every quarter of an hour.
const MAX_A_DAY: usize = 96;
const MINUTES_A_DAY: usize = 24 * 60;
/// The most that is read of one event's rules and exceptions, in bytes:
/// about fifteen thousand dates.
const MAX_RECURRENCE_LEN: usize = 256 * 1024;
/// The most rules one event may have; calendars write one.
const MAX_RULES: usize = 4;

/// One occurrence of a calendar event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Event {
    pub uid: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub location: String,
    /// The names of those invited who have not declined.
    pub attendees: Vec<String>,
}

/// How an event's title is read. The first rule whose pattern matches wins.
///
/// `pattern` is a regular expression; its named groups can be used as
/// `{name}` in `title`, `place` and `mentions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TitleRule {
    pub pattern: String,
    /// The minutes template for such events; empty lets the content decide.
    #[serde(default)]
    pub template: String,
    /// The meeting's title; empty keeps the event's title as it is.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub place: String,
    /// Names in the title that the speech model should know: a customer, a
    /// company.
    #[serde(default)]
    pub mentions: Vec<String>,
}

/// What a title says, by the rules.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    pub template_id: String,
    pub title: String,
    pub place: String,
    pub mentions: Vec<String>,
}

/// Where the user stands on an event that has people invited to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Nobody is invited: an event the user made for themselves.
    NoPeople,
    /// The user organises it, or is invited and has not declined (an
    /// unanswered or tentative invitation counts: the meeting may still be
    /// theirs).
    Mine,
    /// The user is invited and declined.
    Declined,
    /// People are invited and the user is not among them: someone else's
    /// event in a calendar the user can see.
    NotInvited,
}

/// One person on an event, as far as telling the user apart goes.
#[derive(Debug, Clone, Default)]
pub struct Person {
    /// The address, without `mailto:`; may be empty.
    pub address: String,
    /// The calendar itself says this is the user.
    pub me: bool,
    pub declined: bool,
    pub organizer: bool,
}

/// Where the user stands on an event with these people. `me` is the user's
/// address when it is known; a person also counts as the user when the
/// calendar marks them so.
pub fn standing(people: &[Person], me: Option<&str>) -> Standing {
    if people.is_empty() {
        return Standing::NoPeople;
    }
    let is_me = |person: &&Person| {
        person.me || me.is_some_and(|me| !me.is_empty() && person.address.eq_ignore_ascii_case(me))
    };
    let mine: Vec<&Person> = people.iter().filter(is_me).collect();
    if mine.is_empty() {
        Standing::NotInvited
    } else if mine
        .iter()
        .any(|person| person.organizer || !person.declined)
    {
        Standing::Mine
    } else {
        Standing::Declined
    }
}

/// Whether an event is the user's to be reminded of and to name a
/// recording after. `knows_me` says the calendar told the user apart on at
/// least one event: without that, nobody looks invited, and every event is
/// kept rather than all of them hidden.
pub fn is_mine(standing: Standing, knows_me: bool) -> bool {
    match standing {
        Standing::NoPeople | Standing::Mine => true,
        Standing::Declined => false,
        Standing::NotInvited => !knows_me,
    }
}

/// The calendar's owner as an iCalendar file names it: a calendar app
/// names a person's main calendar after their address.
fn owner(ics: &str) -> Option<String> {
    ics.lines().find_map(|line| {
        let found = property(line.trim_end_matches('\r'))?;
        (found.name == "X-WR-CALNAME" && found.value.contains('@'))
            .then(|| found.value.trim().to_string())
    })
}

/// An address from an `ATTENDEE` or `ORGANIZER` value.
fn address(value: &str) -> String {
    let value = value.trim();
    let bare = if value.len() >= 7 && value[..7].eq_ignore_ascii_case("mailto:") {
        &value[7..]
    } else {
        value
    };
    bare.trim().to_string()
}

/// The rules a new user starts with: generic examples of a naming habit,
/// `[where] who / what`. Users replace them with their own.
pub fn default_rules() -> Vec<TitleRule> {
    let rule =
        |pattern: &str, template: &str, title: &str, place: &str, mentions: &[&str]| TitleRule {
            pattern: pattern.to_string(),
            template: template.to_string(),
            title: title.to_string(),
            place: place.to_string(),
            mentions: mentions.iter().map(|m| m.to_string()).collect(),
        };
    vec![
        // [회의] 주간 회의
        rule(r"^\[회의\]\s*(?P<topic>.+)$", "meeting", "{topic}", "", &[]),
        // [미팅] 업체 이름 / 납품 일정
        rule(
            r"^\[미팅\]\s*(?P<who>[^/]+?)\s*/\s*(?P<topic>.+)$",
            "vendor",
            "{who} {topic}",
            "",
            &["{who}"],
        ),
        // [통화] 한지안 / 견적 문의
        rule(r"^\[통화\]\s*(?P<topic>.+)$", "call", "{topic}", "", &[]),
        // [회의실A] 한지안 / 1차 상담
        rule(
            r"^\[(?P<place>[^\]]+)\]\s*(?P<who>[^/]+?)\s*/\s*(?P<topic>.+)$",
            "consult",
            "{who} {topic}",
            "{place}",
            &["{who}"],
        ),
    ]
}

/// The user's title rules from `data_dir`, or the starting ones.
pub fn load_rules(data_dir: &Path) -> Vec<TitleRule> {
    let path = data_dir.join(RULES_NAME);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
            warn!(
                "{} could not be read ({e}); using the starting rules",
                path.display()
            );
            default_rules()
        }),
        Err(_) => default_rules(),
    }
}

pub fn save_rules(data_dir: &Path, rules: &[TitleRule]) -> Result<()> {
    for rule in rules {
        Regex::new(&rule.pattern)
            .with_context(|| format!("'{}' is not a valid pattern", rule.pattern))?;
    }
    std::fs::create_dir_all(data_dir)
        .with_context(|| format!("could not create {}", data_dir.display()))?;
    let json = serde_json::to_string_pretty(rules)?;
    super::store::write_atomically(&data_dir.join(RULES_NAME), json.as_bytes())
}

/// Reads an event's title by the rules. A title no rule matches is kept as
/// the meeting's title, with nothing else known.
pub fn read_title(rules: &[TitleRule], title: &str) -> Reading {
    let title = title.trim();
    for rule in rules {
        let Ok(pattern) = Regex::new(&rule.pattern) else {
            continue;
        };
        let Some(found) = pattern.captures(title) else {
            continue;
        };
        let fill = |text: &str| -> String {
            let mut filled = text.to_string();
            for name in pattern.capture_names().flatten() {
                let value = found.name(name).map_or("", |m| m.as_str()).trim();
                filled = filled.replace(&format!("{{{name}}}"), value);
            }
            filled.trim().to_string()
        };
        let named = fill(&rule.title);
        return Reading {
            template_id: rule.template.clone(),
            title: if named.is_empty() {
                title.to_string()
            } else {
                named
            },
            place: fill(&rule.place),
            mentions: rule
                .mentions
                .iter()
                .map(|mention| fill(mention))
                .filter(|mention| !mention.is_empty())
                .collect(),
        };
    }
    Reading {
        title: title.to_string(),
        ..Default::default()
    }
}

/// The event a recording from `start_ms` to `end_ms` belongs to: the one it
/// shares the most time with, allowing for starting early and running over.
/// A recording that has only just started (`end_ms == start_ms`) belongs to
/// the event going on or about to start.
pub fn best_match(events: &[Event], start_ms: i64, end_ms: i64) -> Option<&Event> {
    let end_ms = end_ms.max(start_ms);
    let length = end_ms - start_ms;
    events
        .iter()
        .filter_map(|event| {
            let from = (event.start_ms - SLACK_MS).max(start_ms);
            let to = (event.end_ms + SLACK_MS).min(end_ms);
            let shared = to - from;
            // At least five minutes together, or half of a short recording.
            let enough = if length == 0 {
                shared >= 0
            } else {
                shared >= (length / 2).min(5 * 60 * 1_000)
            };
            enough.then_some((event, shared))
        })
        .max_by_key(|(event, shared)| (*shared, -(event.start_ms - start_ms).abs()))
        .map(|(event, _)| event)
}

/// An address as it is pasted, made into one that can be read: spaces,
/// quotes and angle brackets around it go, and `webcal://` (what a calendar
/// app's "subscribe" link starts with) becomes `https://`.
pub fn normalize(source: &str) -> String {
    let source = source
        .trim()
        .trim_matches(|c: char| c == '"' || c == '\'' || c == '<' || c == '>')
        .trim();
    let lower = source.to_ascii_lowercase();
    if lower.starts_with("webcal://") {
        format!("https://{}", &source["webcal://".len()..])
    } else {
        source.to_string()
    }
}

/// Why a calendar could not be read, as a short code the screen has words
/// for: `not_address` (neither a web address nor a file), `refused` (the
/// address answered that there is nothing there: mistyped, or reset since),
/// `unreachable` (no answer), `not_calendar` (an answer that is not a
/// calendar: a web page's address was given instead of the iCal one).
pub fn trouble(error: &str) -> &'static str {
    if error.contains("calendar file") {
        "not_address"
    } else if error.contains("answered") {
        "refused"
    } else if error.contains("not a calendar") {
        "not_calendar"
    } else {
        "unreachable"
    }
}

/// Reads a calendar from where the user said it is: a web address
/// (`https://` or `webcal://`) or an `.ics` file.
pub fn fetch(source: &str) -> Result<String> {
    let url = normalize(source);
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return std::fs::read_to_string(&url).context("could not read the calendar file");
    }
    tauri::async_runtime::block_on(async {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .user_agent(crate::brand::USER_AGENT)
            .build()?;
        // Errors are reported without the address: it is a secret.
        let response = client
            .get(&url)
            .send()
            .await
            .map_err(|e| anyhow!("the calendar could not be reached ({})", e.without_url()))?;
        if !response.status().is_success() {
            return Err(anyhow!("the calendar answered {}", response.status()));
        }
        response
            .text()
            .await
            .map_err(|e| anyhow!("the calendar could not be read ({})", e.without_url()))
    })
}

/// Events written as an iCalendar file, each occurrence on its own, so a
/// calendar read some other way (the Calendar app on macOS) is read by
/// everything else exactly as a secret address is.
pub fn to_ics(events: &[Event]) -> String {
    fn escape(text: &str) -> String {
        text.replace('\\', "\\\\")
            .replace(';', "\\;")
            .replace(',', "\\,")
            .replace('\r', "")
            .replace('\n', "\\n")
    }
    fn stamp(ms: i64) -> String {
        Utc.timestamp_millis_opt(ms)
            .single()
            .map(|time| time.format("%Y%m%dT%H%M%SZ").to_string())
            .unwrap_or_default()
    }
    let mut text = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Seogi//EN\r\n");
    for event in events {
        text.push_str("BEGIN:VEVENT\r\n");
        text.push_str(&format!("UID:{}\r\n", escape(&event.uid)));
        text.push_str(&format!("SUMMARY:{}\r\n", escape(&event.title)));
        text.push_str(&format!("DTSTART:{}\r\n", stamp(event.start_ms)));
        text.push_str(&format!("DTEND:{}\r\n", stamp(event.end_ms)));
        if !event.location.is_empty() {
            text.push_str(&format!("LOCATION:{}\r\n", escape(&event.location)));
        }
        for name in &event.attendees {
            let name = name.replace(['"', '\r', '\n'], "");
            text.push_str(&format!("ATTENDEE;CN=\"{name}\":mailto:x@invalid\r\n"));
        }
        text.push_str("END:VEVENT\r\n");
    }
    text.push_str("END:VCALENDAR\r\n");
    text
}

/// A property line of an iCalendar file: `NAME;PARAMS:VALUE`.
struct Property<'a> {
    name: String,
    params: &'a str,
    value: &'a str,
}

fn property(line: &str) -> Option<Property<'_>> {
    // The value starts at the first colon outside double quotes.
    let mut quoted = false;
    let colon = line.char_indices().find_map(|(index, c)| match c {
        '"' => {
            quoted = !quoted;
            None
        }
        ':' if !quoted => Some(index),
        _ => None,
    })?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let (name, params) = head.split_once(';').unwrap_or((head, ""));
    Some(Property {
        name: name.trim().to_ascii_uppercase(),
        params,
        value: value.trim(),
    })
}

/// The value of one parameter, without its quotes.
fn param<'a>(params: &'a str, key: &str) -> Option<&'a str> {
    let mut quoted = false;
    let mut start = 0;
    let mut parts: Vec<&str> = Vec::new();
    for (index, c) in params.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                parts.push(&params[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&params[start..]);
    parts.into_iter().find_map(|part| {
        let (name, value) = part.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case(key)
            .then(|| value.trim().trim_matches('"'))
    })
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') | Some('N') => out.push(' '),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out.trim().to_string()
}

/// A date-time value as milliseconds since 1970 UTC. `None` for a date
/// without a time (an all-day event) or a value that cannot be read.
fn time(value: &str, params: &str) -> Option<i64> {
    let value = value.trim();
    if value.len() == 8 && NaiveDate::parse_from_str(value, "%Y%m%d").is_ok() {
        return None;
    }
    let (body, utc) = match value.strip_suffix('Z') {
        Some(body) => (body, true),
        None => (value, false),
    };
    let naive = NaiveDateTime::parse_from_str(body, "%Y%m%dT%H%M%S").ok()?;
    if utc {
        return Some(Utc.from_utc_datetime(&naive).timestamp_millis());
    }
    if let Some(zone) = param(params, "TZID").and_then(|id| id.parse::<chrono_tz::Tz>().ok()) {
        return zone
            .from_local_datetime(&naive)
            .earliest()
            .map(|time| time.timestamp_millis());
    }
    // No zone given: the time on this computer's clock.
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|time| time.timestamp_millis())
}

/// One `VEVENT` as written in the file.
#[derive(Default)]
struct Raw {
    uid: String,
    title: String,
    location: String,
    attendees: Vec<String>,
    /// Everyone on the event with their address, for telling the user
    /// apart.
    people: Vec<Person>,
    cancelled: bool,
    start: Option<i64>,
    end: Option<i64>,
    /// `DTSTART`, `RRULE`, `EXDATE` and `RDATE` as written, for the
    /// recurrence reader.
    start_line: String,
    recurrence: Vec<String>,
    repeats: bool,
    /// The occurrence this event replaces, for a changed instance of a
    /// repeating event.
    replaces: Option<i64>,
}

fn raw_events(ics: &str) -> Vec<Raw> {
    // Long lines are folded: a line starting with a space or a tab
    // continues the one before.
    let mut lines: Vec<String> = Vec::new();
    for line in ics.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        match line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            Some(rest) if !lines.is_empty() => {
                if let Some(last) = lines.last_mut() {
                    last.push_str(rest);
                }
            }
            _ => lines.push(line.to_string()),
        }
    }

    let mut events: Vec<Raw> = Vec::new();
    let mut current: Option<Raw> = None;
    // Alarms and other parts inside an event have properties of their own.
    let mut nested = 0u32;
    for line in &lines {
        let Some(found) = property(line) else {
            continue;
        };
        match (
            found.name.as_str(),
            found.value.to_ascii_uppercase().as_str(),
        ) {
            ("BEGIN", "VEVENT") => {
                current = Some(Raw::default());
                nested = 0;
                continue;
            }
            ("END", "VEVENT") => {
                if let Some(event) = current.take() {
                    events.push(event);
                }
                continue;
            }
            ("BEGIN", _) => {
                nested += 1;
                continue;
            }
            ("END", _) => {
                nested = nested.saturating_sub(1);
                continue;
            }
            _ => {}
        }
        let Some(event) = current.as_mut().filter(|_| nested == 0) else {
            continue;
        };
        match found.name.as_str() {
            "UID" => event.uid = found.value.to_string(),
            "SUMMARY" => event.title = unescape(found.value),
            "LOCATION" => event.location = unescape(found.value),
            "STATUS" => event.cancelled = found.value.eq_ignore_ascii_case("CANCELLED"),
            "DTSTART" => {
                event.start = time(found.value, found.params);
                event.start_line = line.clone();
            }
            "DTEND" => event.end = time(found.value, found.params),
            "RRULE" => {
                event.repeats = true;
                event.recurrence.push(line.clone());
            }
            "EXDATE" | "RDATE" => event.recurrence.push(line.clone()),
            "RECURRENCE-ID" => event.replaces = time(found.value, found.params),
            "ATTENDEE" => {
                let declined = param(found.params, "PARTSTAT")
                    .is_some_and(|status| status.eq_ignore_ascii_case("DECLINED"));
                // Only a name is of use; an address alone is not one.
                let name = param(found.params, "CN").map(unescape).unwrap_or_default();
                if !declined && !name.is_empty() && !name.contains('@') {
                    event.attendees.push(name);
                }
                event.people.push(Person {
                    address: address(found.value),
                    declined,
                    ..Person::default()
                });
            }
            "ORGANIZER" => event.people.push(Person {
                address: address(found.value),
                organizer: true,
                ..Person::default()
            }),
            _ => {}
        }
    }
    events
}

/// Whether a repeat rule can be gone through in little time, whatever else
/// it says. The rules come from anyone who can send the user an invitation,
/// and one that repeats every second since 1970 takes minutes to read, or,
/// when it never matches, longer still. No meeting repeats like that.
fn is_reasonable(rule: &rrule::RRule) -> bool {
    use rrule::Frequency;
    // The parts a rule leaves out are filled in from the event's start,
    // except the hours of an hourly rule: those are all of them.
    let minutes = rule.get_by_minute().len().max(1);
    let times = match rule.get_freq() {
        Frequency::Secondly => return false,
        // "The second of each hour's one time" is never found, and is
        // looked for hour by hour.
        Frequency::Hourly | Frequency::Minutely if !rule.get_by_set_pos().is_empty() => {
            return false
        }
        Frequency::Minutely => {
            let every = usize::from(rule.get_interval()).max(1);
            // The hours and minutes such a rule names only leave times out,
            // and are looked for until the times of day come round again.
            let named = !(rule.get_by_hour().is_empty() && rule.get_by_minute().is_empty());
            let come_round = (1..=MINUTES_A_DAY).find(|n| n * every % MINUTES_A_DAY == 0);
            if named && come_round.is_none_or(|n| n > MAX_A_DAY) {
                return false;
            }
            MINUTES_A_DAY.div_ceil(every)
        }
        Frequency::Hourly if rule.get_by_hour().is_empty() => 24 * minutes,
        _ => rule.get_by_hour().len() * minutes,
    };
    times * rule.get_by_second().len().max(1) <= MAX_A_DAY
}

/// The starts of a repeating event between `from_ms` and `to_ms`. An error
/// for one whose rule cannot be read, or would take too long to go through.
fn occurrences(raw: &Raw, from_ms: i64, to_ms: i64) -> Result<Vec<i64>> {
    if raw.recurrence.iter().map(String::len).sum::<usize>() > MAX_RECURRENCE_LEN {
        return Err(anyhow!("the repeat rule is too long"));
    }
    let mut text = raw.start_line.clone();
    for line in &raw.recurrence {
        text.push('\n');
        text.push_str(line);
    }
    let set: rrule::RRuleSet = text
        .parse()
        .map_err(|e| anyhow!("the repeat rule could not be read ({e})"))?;
    let at = |ms: i64| {
        Utc.timestamp_millis_opt(ms)
            .single()
            .map(|time| time.with_timezone(&rrule::Tz::UTC))
            .ok_or_else(|| anyhow!("a time out of range"))
    };
    if set.get_rrule().len() > MAX_RULES || !set.get_rrule().iter().all(is_reasonable) {
        return Err(anyhow!("it repeats too often"));
    }
    let (from, to) = (at(from_ms)?, at(to_ms)?);
    let mut found = Vec::new();
    // `limit` ends the search for a date that never comes.
    for (step, time) in set.limit().into_iter().enumerate() {
        if time > to || found.len() == MAX_OCCURRENCES {
            break;
        }
        if step == MAX_STEPS {
            return Err(anyhow!("it has repeated too many times"));
        }
        if time >= from {
            found.push(time.timestamp_millis());
        }
    }
    Ok(found)
}

/// The events of an iCalendar text that take place, in part, between
/// `from_ms` and `to_ms`, earliest first. Repeating events are expanded,
/// with their exceptions and changed instances. All-day and cancelled
/// events are left out: nobody records those. So are events that are not
/// the user's (see [`is_mine`]), when the file names its owner.
pub fn events_between(ics: &str, from_ms: i64, to_ms: i64) -> Vec<Event> {
    let me = owner(ics);
    let raws = raw_events(ics);
    let standings: Vec<Standing> = raws
        .iter()
        .map(|raw| standing(&raw.people, me.as_deref()))
        .collect();
    let knows_me = standings
        .iter()
        .any(|found| matches!(found, Standing::Mine | Standing::Declined));
    // Instances of repeating events that were changed or cancelled.
    let replaced: HashSet<(&str, i64)> = raws
        .iter()
        .filter_map(|raw| raw.replaces.map(|at| (raw.uid.as_str(), at)))
        .collect();

    let mut events: Vec<Event> = Vec::new();
    for (raw, found) in raws.iter().zip(standings) {
        let Some(start) = raw.start else {
            continue;
        };
        // A declined instance of a repeating event still replaces its
        // occurrence (above), so the occurrence does not come back.
        if raw.cancelled || !is_mine(found, knows_me) {
            continue;
        }
        let length = raw.end.map_or(60 * 60 * 1_000, |end| (end - start).max(0));
        let starts = if raw.repeats && raw.replaces.is_none() {
            match occurrences(raw, from_ms - length, to_ms) {
                Ok(starts) => starts
                    .into_iter()
                    .filter(|at| !replaced.contains(&(raw.uid.as_str(), *at)))
                    .collect(),
                Err(e) => {
                    warn!("A repeating calendar event was read as a single one: {e:#}");
                    vec![start]
                }
            }
        } else {
            vec![start]
        };
        for at in starts {
            if at + length < from_ms || at > to_ms {
                continue;
            }
            events.push(Event {
                uid: raw.uid.clone(),
                title: raw.title.clone(),
                start_ms: at,
                end_ms: at + length,
                location: raw.location.clone(),
                attendees: raw.attendees.clone(),
            });
        }
    }
    events.sort_by(|a, b| (a.start_ms, &a.uid).cmp(&(b.start_ms, &b.uid)));
    events.dedup_by(|a, b| a.uid == b.uid && a.start_ms == b.start_ms);
    events
}

/// The events of several calendars together, each event once.
pub fn events_of(calendars: &[String], from_ms: i64, to_ms: i64) -> Vec<Event> {
    let mut seen: HashMap<(String, i64), ()> = HashMap::new();
    let mut events: Vec<Event> = calendars
        .iter()
        .flat_map(|ics| events_between(ics, from_ms, to_ms))
        .filter(|event| {
            seen.insert((event.uid.clone(), event.start_ms), ())
                .is_none()
        })
        .collect();
    events.sort_by_key(|event| event.start_ms);
    events
}

/// How far around the time they are read the events of [`Calendars`] are
/// picked out: from a little over a day before (a recording that starts is
/// matched to its event from a day before) to eight days after (the week the
/// home looks ahead, and a day to spare). Who asks from now on gets none
/// that is over.
const NEAR_BEFORE_MS: i64 = 25 * 3_600_000;
const NEAR_AFTER_MS: i64 = 8 * 24 * 3_600_000;

/// The calendars as they were last read, with the events around that time
/// already picked out. The reminders look every twenty seconds, and going
/// through every repeat rule each time adds up: a calendar may hold any
/// number of events that are slow to go through, and they may not hold up
/// or push out the ordinary ones.
#[derive(Debug, Default)]
pub struct Calendars {
    texts: Vec<String>,
    near: Vec<Event>,
    /// The time `near` covers, in milliseconds.
    covers: std::ops::Range<i64>,
}

impl Calendars {
    /// `texts` as read at `now_ms`. This is where the time goes; call it
    /// from a thread nothing waits for.
    pub fn read(texts: Vec<String>, now_ms: i64) -> Self {
        let covers = now_ms - NEAR_BEFORE_MS..now_ms + NEAR_AFTER_MS;
        Self {
            near: events_of(&texts, covers.start, covers.end),
            texts,
            covers,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    /// The events that take place, in part, between `from_ms` and `to_ms`,
    /// earliest first.
    pub fn events(&self, from_ms: i64, to_ms: i64) -> Vec<Event> {
        if !(self.covers.contains(&from_ms) && self.covers.contains(&to_ms)) {
            return events_of(&self.texts, from_ms, to_ms);
        }
        self.near
            .iter()
            .filter(|event| event.end_ms >= from_ms && event.start_ms <= to_ms)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Asia::Seoul;

    const CALENDAR: &str = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
BEGIN:VEVENT\r\n\
UID:weekly\r\n\
SUMMARY:[회의] 주간 회의\r\n\
DTSTART;TZID=Asia/Seoul:20261102T100000\r\n\
DTEND;TZID=Asia/Seoul:20261102T110000\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO\r\n\
EXDATE;TZID=Asia/Seoul:20261116T100000\r\n\
BEGIN:VALARM\r\n\
TRIGGER:-PT10M\r\n\
SUMMARY:알림\r\n\
END:VALARM\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:weekly\r\n\
RECURRENCE-ID;TZID=Asia/Seoul:20261123T100000\r\n\
SUMMARY:[회의] 주간 회의\r\n\
DTSTART;TZID=Asia/Seoul:20261123T140000\r\n\
DTEND;TZID=Asia/Seoul:20261123T150000\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:consult\r\n\
SUMMARY:[회의실A] 김서윤 /\r\n  1차 상담\\, 견적\r\n\
DTSTART:20261124T050000Z\r\n\
DTEND:20261124T060000Z\r\n\
LOCATION:회의실A\r\n\
ATTENDEE;CN=박도현;PARTSTAT=ACCEPTED:mailto:a@example.com\r\n\
ATTENDEE;CN=\"정다은\";PARTSTAT=DECLINED:mailto:b@example.com\r\n\
ATTENDEE;PARTSTAT=ACCEPTED:mailto:c@example.com\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:allday\r\n\
SUMMARY:종일 행사\r\n\
DTSTART;VALUE=DATE:20261124\r\n\
DTEND;VALUE=DATE:20261125\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:off\r\n\
SUMMARY:취소된 회의\r\n\
STATUS:CANCELLED\r\n\
DTSTART:20261124T070000Z\r\n\
DTEND:20261124T080000Z\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    fn seoul(month: u32, day: u32, hour: u32, minute: u32) -> i64 {
        Seoul
            .with_ymd_and_hms(2026, month, day, hour, minute, 0)
            .unwrap()
            .timestamp_millis()
    }

    #[test]
    fn repeating_events_are_expanded_with_exceptions_and_changes() {
        let events = events_between(CALENDAR, seoul(11, 1, 0, 0), seoul(12, 1, 0, 0));
        let weekly: Vec<i64> = events
            .iter()
            .filter(|event| event.uid == "weekly")
            .map(|event| event.start_ms)
            .collect();
        assert_eq!(
            weekly,
            vec![
                seoul(11, 2, 10, 0),
                seoul(11, 9, 10, 0),
                // 11/16 is excluded, 11/23 was moved to the afternoon.
                seoul(11, 23, 14, 0),
                seoul(11, 30, 10, 0),
            ]
        );
        assert!(events
            .iter()
            .all(|event| event.end_ms - event.start_ms == 3_600_000));
    }

    fn repeating(start_line: &str, recurrence: &[&str]) -> Raw {
        Raw {
            start_line: start_line.to_string(),
            recurrence: recurrence.iter().map(|line| line.to_string()).collect(),
            repeats: true,
            ..Raw::default()
        }
    }

    /// Ordinary events, begun years ago, are read as the recurrence reader
    /// alone reads them.
    #[test]
    fn ordinary_repeating_events_are_read_as_before() {
        let (from, to) = (seoul(11, 1, 0, 0), seoul(12, 31, 23, 0));
        let at = |ms: i64| {
            Utc.timestamp_millis_opt(ms)
                .unwrap()
                .with_timezone(&rrule::Tz::UTC)
        };
        let seoul_2006 = "DTSTART;TZID=Asia/Seoul:20060102T100000";
        for (start, rules) in [
            (seoul_2006, vec!["RRULE:FREQ=DAILY"]),
            (seoul_2006, vec!["RRULE:FREQ=DAILY;INTERVAL=3"]),
            (
                seoul_2006,
                vec!["RRULE:FREQ=DAILY;BYHOUR=9,13,18;BYMINUTE=0,30"],
            ),
            ("DTSTART:19700101T000000Z", vec!["RRULE:FREQ=DAILY"]),
            (seoul_2006, vec!["RRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR"]),
            (seoul_2006, vec!["RRULE:FREQ=WEEKLY;INTERVAL=2;WKST=SU"]),
            (
                "DTSTART;TZID=America/New_York:20060102T100000",
                vec![
                    "RRULE:FREQ=WEEKLY;BYDAY=TU",
                    "EXDATE;TZID=America/New_York:20261117T100000",
                ],
            ),
            (seoul_2006, vec!["RRULE:FREQ=MONTHLY;BYDAY=-1FR"]),
            (
                seoul_2006,
                vec!["RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1"],
            ),
            (
                "DTSTART;TZID=Asia/Seoul:20060131T100000",
                vec!["RRULE:FREQ=MONTHLY;BYMONTHDAY=31"],
            ),
            (
                "DTSTART;TZID=Asia/Seoul:20061125T100000",
                vec!["RRULE:FREQ=YEARLY", "RDATE;TZID=Asia/Seoul:20261203T150000"],
            ),
            (seoul_2006, vec!["RRULE:FREQ=WEEKLY;COUNT=1090"]),
            (seoul_2006, vec!["RRULE:FREQ=DAILY;UNTIL=20261115T010000Z"]),
            (
                "DTSTART;TZID=Asia/Seoul:20200101T000000",
                vec!["RRULE:FREQ=HOURLY;INTERVAL=2"],
            ),
            (
                "DTSTART;TZID=Asia/Seoul:20250101T090000",
                vec!["RRULE:FREQ=MINUTELY;INTERVAL=30;BYHOUR=9,10,11"],
            ),
            (
                "DTSTART;TZID=Asia/Seoul:20250101T090000",
                vec!["RRULE:FREQ=MINUTELY;INTERVAL=1440"],
            ),
            (
                "DTSTART;TZID=Asia/Seoul:20261101T000000",
                vec!["RRULE:FREQ=MINUTELY;INTERVAL=15;UNTIL=20261103T000000Z"],
            ),
        ] {
            let raw = repeating(start, &rules);
            let whole: rrule::RRuleSet = format!("{start}\n{}", rules.join("\n")).parse().unwrap();
            let expected: Vec<i64> = whole
                .after(at(from))
                .before(at(to))
                .all(1_000)
                .dates
                .iter()
                .map(|time| time.timestamp_millis())
                .collect();
            assert!(!expected.is_empty(), "{rules:?}");
            assert_eq!(occurrences(&raw, from, to).unwrap(), expected, "{rules:?}");
        }
    }

    /// An invitation may carry any rule. None holds the app up: one that
    /// repeats too often is read as the single event it starts with.
    #[test]
    fn no_repeat_rule_takes_long_to_read() {
        let (from, to) = (seoul(11, 1, 0, 0), seoul(12, 31, 0, 0));
        let list = |n: u32| (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        let every_second = format!(
            "RRULE:FREQ=YEARLY;BYDAY=MO,TU,WE,TH,FR,SA,SU;BYHOUR={};BYMINUTE={};BYSECOND={}",
            list(24),
            list(60),
            list(60)
        );
        let dates = |name: &str| {
            let dates: Vec<String> = (0..300_000)
                .map(|i| {
                    let time = Utc.timestamp_opt(i * 3_600, 0).unwrap();
                    time.format("%Y%m%dT%H%M%SZ").to_string()
                })
                .collect();
            format!("{name}:{}", dates.join(","))
        };
        let epoch = "DTSTART:19700101T000000Z";
        for (start, rules) in [
            (epoch, vec!["RRULE:FREQ=SECONDLY".to_string()]),
            (epoch, vec!["RRULE:FREQ=MINUTELY".to_string()]),
            (epoch, vec!["RRULE:FREQ=MINUTELY;INTERVAL=14".to_string()]),
            (epoch, vec!["RRULE:FREQ=MINUTELY;INTERVAL=15".to_string()]),
            (
                epoch,
                vec!["RRULE:FREQ=MINUTELY;INTERVAL=30;BYHOUR=5;BYSETPOS=2".to_string()],
            ),
            (
                epoch,
                vec!["RRULE:FREQ=MINUTELY;INTERVAL=1439;BYHOUR=3;BYMINUTE=7".to_string()],
            ),
            (
                epoch,
                vec!["RRULE:FREQ=SECONDLY;BYHOUR=3;BYMINUTE=0;BYSECOND=0".to_string()],
            ),
            (epoch, vec!["RRULE:FREQ=HOURLY".to_string()]),
            (
                epoch,
                vec!["RRULE:FREQ=HOURLY;BYHOUR=5;BYSETPOS=2".to_string()],
            ),
            (epoch, vec![every_second]),
            (epoch, vec!["RRULE:FREQ=DAILY".to_string(); 50]),
            (epoch, vec![dates("RDATE")]),
            (epoch, vec!["RRULE:FREQ=DAILY".to_string(), dates("EXDATE")]),
            (
                "DTSTART:00010101T000000Z",
                vec!["RRULE:FREQ=DAILY".to_string()],
            ),
        ] {
            let rules: Vec<&str> = rules.iter().map(String::as_str).collect();
            let started = std::time::Instant::now();
            let read = occurrences(&repeating(start, &rules), from, to);
            let took = started.elapsed();
            let said: String = rules[0].chars().take(60).collect();
            println!("{said}: {took:?}");
            assert!(read.is_err(), "{said}");
            assert!(
                took < std::time::Duration::from_secs(10),
                "{said}: {took:?}"
            );
        }
        // Rules that never match end by themselves, with nothing found.
        for freq in [
            "MINUTELY;INTERVAL=15",
            "MINUTELY;INTERVAL=17",
            "MINUTELY;INTERVAL=45;BYHOUR=3",
            "HOURLY",
            "DAILY",
            "WEEKLY",
            "MONTHLY",
            "YEARLY",
        ] {
            let rule = format!("RRULE:FREQ={freq};BYMONTH=2;BYMONTHDAY=30");
            let raw = if freq == "WEEKLY" {
                repeating(epoch, &["RRULE:FREQ=WEEKLY;BYMONTH=2;BYDAY=MO;BYSETPOS=50"])
            } else {
                repeating(epoch, &[&rule])
            };
            let started = std::time::Instant::now();
            let read = occurrences(&raw, from, to);
            let took = started.elapsed();
            println!("{freq}, never: {took:?}");
            assert_eq!(read.unwrap(), Vec::<i64>::new());
            assert!(
                took < std::time::Duration::from_secs(10),
                "{freq}: {took:?}"
            );
        }

        let ics = owned(
            "BEGIN:VEVENT\r\nUID:odd\r\nSUMMARY:odd\r\n\
DTSTART:20261124T050000Z\r\nDTEND:20261124T060000Z\r\n\
RRULE:FREQ=SECONDLY\r\nEND:VEVENT\r\n",
        );
        let read = events_between(&ics, from, to);
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].start_ms, seoul(11, 24, 14, 0));
    }

    /// The events around now are picked out once, when the calendars are
    /// read, and are the ones going through the rules again would give.
    /// Many slow rules cost once, and an ordinary event stays among them.
    #[test]
    fn slow_events_cost_once_and_push_nothing_out() {
        const DAY_MS: i64 = 24 * 3_600_000;
        let slow: String = (0..30)
            .map(|i| {
                format!(
                    "BEGIN:VEVENT\r\nUID:slow{i}\r\nSUMMARY:slow\r\n\
DTSTART:19700101T000000Z\r\nDTEND:19700101T010000Z\r\n\
RRULE:FREQ=DAILY;BYMONTH=2;BYMONTHDAY=30\r\nEND:VEVENT\r\n"
                )
            })
            .collect();
        let texts = vec![
            format!("BEGIN:VCALENDAR\r\n{slow}END:VCALENDAR\r\n"),
            CALENDAR.into(),
        ];
        let now = seoul(11, 23, 9, 0);
        let started = std::time::Instant::now();
        let calendars = Calendars::read(texts.clone(), now);
        println!("read: {:?}", started.elapsed());

        let started = std::time::Instant::now();
        for _ in 0..1_000 {
            let near = calendars.events(now, now + 7 * DAY_MS);
            assert!(near.iter().any(|event| event.uid == "weekly"));
            // What a recording that starts now asks.
            let started = calendars.events(now - DAY_MS, now + DAY_MS);
            assert!(started.iter().any(|event| event.uid == "weekly"));
        }
        let took = started.elapsed();
        println!("a thousand looks: {took:?}");
        assert!(took < std::time::Duration::from_secs(1), "{took:?}");

        for (from, to) in [
            (now, now + 7 * DAY_MS),
            (now - 5 * 60_000, now + 10 * 60_000),
            (now - DAY_MS, now + DAY_MS),
            (seoul(11, 23, 14, 30), seoul(11, 23, 14, 40)),
            // Further than what was picked out: read from the rules.
            (now - 20 * DAY_MS, now + 20 * DAY_MS),
        ] {
            assert_eq!(calendars.events(from, to), events_of(&texts, from, to));
        }
        assert!(Calendars::default().events(now, now).is_empty());
    }

    #[test]
    fn an_event_is_read_with_its_people_and_without_what_nobody_records() {
        let events = events_between(CALENDAR, seoul(11, 24, 0, 0), seoul(11, 25, 0, 0));
        assert_eq!(events.len(), 1);
        let event = &events[0];
        // The folded line is joined and the escaped comma restored.
        assert_eq!(event.title, "[회의실A] 김서윤 / 1차 상담, 견적");
        assert_eq!(event.start_ms, seoul(11, 24, 14, 0));
        assert_eq!(event.location, "회의실A");
        // Whoever declined, or has only an address, is not listed.
        assert_eq!(event.attendees, vec!["박도현"]);
    }

    fn owned(events: &str) -> String {
        format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:me@example.com\r\n{events}END:VCALENDAR\r\n"
        )
    }

    fn event_at(uid: &str, hour: u32, people: &str) -> String {
        format!(
            "BEGIN:VEVENT\r\nUID:{uid}\r\nSUMMARY:{uid}\r\n\
DTSTART;TZID=Asia/Seoul:20261125T{hour:02}0000\r\n\
DTEND;TZID=Asia/Seoul:20261125T{hour:02}3000\r\n{people}END:VEVENT\r\n"
        )
    }

    #[test]
    fn only_the_users_own_events_are_kept() {
        let ics = owned(
            &[
                event_at(
                    "declined",
                    10,
                    "ORGANIZER:mailto:x@example.com\r\n\
ATTENDEE;PARTSTAT=DECLINED:mailto:ME@example.com\r\n",
                ),
                event_at(
                    "others",
                    11,
                    "ORGANIZER:mailto:x@example.com\r\n\
ATTENDEE;PARTSTAT=ACCEPTED:mailto:y@example.com\r\n",
                ),
                event_at(
                    "unanswered",
                    12,
                    "ORGANIZER:mailto:x@example.com\r\n\
ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@example.com\r\n",
                ),
                event_at(
                    "tentative",
                    13,
                    "ATTENDEE;PARTSTAT=TENTATIVE:mailto:me@example.com\r\n",
                ),
                event_at(
                    "organised",
                    14,
                    "ORGANIZER:mailto:me@example.com\r\n\
ATTENDEE;PARTSTAT=ACCEPTED:mailto:y@example.com\r\n",
                ),
                event_at("alone", 15, ""),
            ]
            .concat(),
        );
        let kept: Vec<String> = events_between(&ics, seoul(11, 25, 0, 0), seoul(11, 26, 0, 0))
            .into_iter()
            .map(|event| event.uid)
            .collect();
        assert_eq!(kept, vec!["unanswered", "tentative", "organised", "alone"]);
    }

    #[test]
    fn a_calendar_that_does_not_name_its_owner_keeps_every_event() {
        let ics = owned(&event_at(
            "others",
            11,
            "ATTENDEE;PARTSTAT=ACCEPTED:mailto:y@example.com\r\n",
        ))
        .replace("X-WR-CALNAME:me@example.com", "X-WR-CALNAME:팀 일정");
        assert_eq!(
            events_between(&ics, seoul(11, 25, 0, 0), seoul(11, 26, 0, 0)).len(),
            1
        );
        // Named, but the user is on no event: nobody can be told apart.
        let unknown = owned(&event_at(
            "others",
            11,
            "ATTENDEE;PARTSTAT=ACCEPTED:mailto:y@example.com\r\n",
        ));
        assert_eq!(
            events_between(&unknown, seoul(11, 25, 0, 0), seoul(11, 26, 0, 0)).len(),
            1
        );
    }

    #[test]
    fn a_declined_occurrence_of_a_repeating_event_stays_away() {
        let ics = owned(
            "BEGIN:VEVENT\r\nUID:daily\r\nSUMMARY:daily\r\n\
DTSTART;TZID=Asia/Seoul:20261124T090000\r\n\
DTEND;TZID=Asia/Seoul:20261124T093000\r\n\
RRULE:FREQ=DAILY;COUNT=3\r\n\
ATTENDEE;PARTSTAT=ACCEPTED:mailto:me@example.com\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:daily\r\nSUMMARY:daily\r\n\
RECURRENCE-ID;TZID=Asia/Seoul:20261125T090000\r\n\
DTSTART;TZID=Asia/Seoul:20261125T090000\r\n\
DTEND;TZID=Asia/Seoul:20261125T093000\r\n\
ATTENDEE;PARTSTAT=DECLINED:mailto:me@example.com\r\n\
END:VEVENT\r\n",
        );
        let starts: Vec<i64> = events_between(&ics, seoul(11, 24, 0, 0), seoul(11, 27, 0, 0))
            .into_iter()
            .map(|event| event.start_ms)
            .collect();
        assert_eq!(starts, vec![seoul(11, 24, 9, 0), seoul(11, 26, 9, 0)]);
    }

    #[test]
    fn the_calendar_app_marking_the_user_is_enough() {
        let me = Person {
            me: true,
            declined: true,
            ..Person::default()
        };
        let other = Person {
            address: "y@example.com".into(),
            ..Person::default()
        };
        assert_eq!(standing(&[other.clone(), me], None), Standing::Declined);
        assert_eq!(standing(&[other.clone()], None), Standing::NotInvited);
        assert_eq!(standing(&[], Some("me@example.com")), Standing::NoPeople);
        assert!(is_mine(Standing::NotInvited, false));
        assert!(!is_mine(Standing::NotInvited, true));
        assert!(!is_mine(Standing::Declined, true));
    }

    #[test]
    fn titles_are_read_by_the_rules_and_kept_when_none_fits() {
        let rules = default_rules();
        let consult = read_title(&rules, "[회의실A] 김서윤 / 1차 상담");
        assert_eq!(consult.template_id, "consult");
        assert_eq!(consult.title, "김서윤 1차 상담");
        assert_eq!(consult.place, "회의실A");
        assert_eq!(consult.mentions, vec!["김서윤"]);

        let internal = read_title(&rules, "[회의] 주간 회의");
        assert_eq!(
            (internal.template_id.as_str(), internal.title.as_str()),
            ("meeting", "주간 회의")
        );
        let vendor = read_title(&rules, "[미팅] 새봄타일 / 납품 일정");
        assert_eq!(
            (vendor.template_id.as_str(), vendor.title.as_str()),
            ("vendor", "새봄타일 납품 일정")
        );
        assert_eq!(vendor.mentions, vec!["새봄타일"]);

        let plain = read_title(&rules, "점심");
        assert_eq!(plain.title, "점심");
        assert!(plain.template_id.is_empty() && plain.mentions.is_empty());
        // A rule that is not a valid pattern is skipped, not fatal.
        let broken = vec![TitleRule {
            pattern: "([".into(),
            template: "x".into(),
            title: String::new(),
            place: String::new(),
            mentions: Vec::new(),
        }];
        assert_eq!(read_title(&broken, "점심").title, "점심");
    }

    #[test]
    fn rules_are_saved_only_when_their_patterns_are_valid() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_rules(dir.path()), default_rules());
        let mut rules = default_rules();
        rules.truncate(1);
        save_rules(dir.path(), &rules).unwrap();
        assert_eq!(load_rules(dir.path()), rules);
        rules[0].pattern = "([".into();
        assert!(save_rules(dir.path(), &rules).is_err());
    }

    #[test]
    fn a_recording_belongs_to_the_event_it_shares_the_most_time_with() {
        let events = events_between(CALENDAR, seoul(11, 23, 0, 0), seoul(11, 25, 0, 0));
        let title_at =
            |start: i64, end: i64| best_match(&events, start, end).map(|e| e.uid.as_str());
        // Started ten minutes early, ran five minutes over.
        assert_eq!(
            title_at(seoul(11, 24, 13, 50), seoul(11, 24, 15, 5)),
            Some("consult")
        );
        // A recording that has only just begun, a little before the hour.
        assert_eq!(
            title_at(seoul(11, 24, 13, 55), seoul(11, 24, 13, 55)),
            Some("consult")
        );
        // Hours away from anything.
        assert_eq!(title_at(seoul(11, 24, 9, 0), seoul(11, 24, 9, 30)), None);
        // The moved weekly meeting is found at its new time, not its old one.
        assert_eq!(
            title_at(seoul(11, 23, 14, 5), seoul(11, 23, 14, 50)),
            Some("weekly")
        );
        assert_eq!(title_at(seoul(11, 23, 10, 5), seoul(11, 23, 10, 50)), None);
    }

    #[test]
    fn events_read_another_way_are_read_back_the_same() {
        let events = vec![
            Event {
                uid: "weekly".into(),
                title: "[회의] 주간 회의, 1차; 정리".into(),
                start_ms: seoul(11, 24, 10, 0),
                end_ms: seoul(11, 24, 11, 0),
                location: "회의실A".into(),
                attendees: vec!["박도현".into()],
            },
            Event {
                uid: "weekly".into(),
                title: "[회의] 주간 회의, 1차; 정리".into(),
                start_ms: seoul(12, 1, 10, 0),
                end_ms: seoul(12, 1, 11, 0),
                location: String::new(),
                attendees: Vec::new(),
            },
        ];
        let text = to_ics(&events);
        let read = events_of(&[text], seoul(11, 1, 0, 0), seoul(12, 31, 0, 0));
        assert_eq!(read, events);
    }

    #[test]
    fn a_pasted_address_is_made_readable() {
        let google =
            "https://calendar.google.com/calendar/ical/me%40example.com/private-0123/basic.ics";
        assert_eq!(normalize(&format!("  {google}\n")), google);
        assert_eq!(normalize(&format!("\"{google}\"")), google);
        assert_eq!(
            normalize("webcal://calendar.google.com/calendar/ical/x/private-1/basic.ics"),
            "https://calendar.google.com/calendar/ical/x/private-1/basic.ics"
        );
        assert_eq!(
            normalize("WEBCAL://example.com/a.ics"),
            "https://example.com/a.ics"
        );
        assert_eq!(trouble("could not read the calendar file"), "not_address");
        assert_eq!(trouble("the calendar answered 404 Not Found"), "refused");
        assert_eq!(trouble("not a calendar"), "not_calendar");
        assert_eq!(
            trouble("the calendar could not be reached (timed out)"),
            "unreachable"
        );
    }

    #[test]
    fn a_calendar_is_read_from_a_file_and_a_missing_one_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("달력.ics");
        std::fs::write(&path, CALENDAR).unwrap();
        assert_eq!(fetch(&path.display().to_string()).unwrap(), CALENDAR);
        assert!(fetch(&dir.path().join("없음.ics").display().to_string()).is_err());
        // Two copies of a calendar give each event once.
        let both = vec![CALENDAR.to_string(), CALENDAR.to_string()];
        assert_eq!(
            events_of(&both, seoul(11, 24, 0, 0), seoul(11, 25, 0, 0)).len(),
            1
        );
    }
}
