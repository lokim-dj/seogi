//! Unread (mac_calendar.rs:39-53), Look::usable (161-168) and verdict
//! (172-208) verbatim at 43a9f95. STUBS: MacCalendar/Look without serde
//! derives, Event as a unit struct.
#![allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct MacCalendar { pub id: String, pub title: String, pub account: String }
#[derive(Debug, Clone)] pub struct Event;
#[derive(Debug, Clone, Default)]
pub struct Look { pub calendars: Vec<MacCalendar>, pub sources: usize, pub events: Vec<Event> }
/// Why the Calendar app's calendars could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unread {
    /// macOS does not let Seogi read calendars.
    Denied,
    /// The Calendar app has calendars, but none of the chosen ones: they
    /// were deleted or their account was taken out. Choosing again helps.
    Missing,
    /// Seogi may read calendars, yet none came back, even after asking
    /// EventKit to refresh and over a fresh connection, while calendars were
    /// chosen from it before or it has accounts. Restarting Seogi helps.
    Empty,
    /// Calendars were chosen from the Calendar app, but a fresh connection
    /// sees no account in it at all: it was taken out. Adding it helps.
    NoAccount,
}
impl Look {
    /// Whether this look can be used: it has calendars, and one of the
    /// chosen ones among them when some are chosen.
    fn usable(&self, ids: &[String]) -> bool {
        !self.calendars.is_empty()
            && (ids.is_empty() || self.calendars.iter().any(|c| ids.contains(&c.id)))
    }
}

/// What the looks at the Calendar app add up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// The look at this place in the list is good.
    Use(usize),
    /// The Calendar app really has no calendars: a fresh connection saw no
    /// account either.
    NoCalendars,
    Unread(Unread),
}

/// Weighs the looks in the order they were taken: in this process, again
/// after asking EventKit to refresh, and over a fresh connection when one
/// could be made (`fresh`).
fn verdict(looks: &[Look], ids: &[String], fresh: bool) -> Verdict {
    if let Some(index) = looks.iter().position(|look| look.usable(ids)) {
        return Verdict::Use(index);
    }
    if looks.iter().any(|look| !look.calendars.is_empty()) {
        // Calendars came back, only not the chosen ones.
        return Verdict::Unread(Unread::Missing);
    }
    if fresh && looks.iter().all(|look| look.sources == 0) {
        // A fresh connection saw no account at all: there is none, even
        // if calendars were chosen from one before.
        return if ids.is_empty() {
            Verdict::NoCalendars
        } else {
            Verdict::Unread(Unread::NoAccount)
        };
    }
    // Calendars were chosen from this app before, or it has accounts, or
    // no fresh connection could be made: no calendar coming back means the
    // connection is stuck, not that they are gone.
    Verdict::Unread(Unread::Empty)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cal(id: &str) -> MacCalendar { MacCalendar { id: id.into(), ..Default::default() } }
    /// A stale in-process connection that still lists a local calendar
    /// (On My Mac / Birthdays) but not the chosen account's, twice, and the
    /// fresh worker timed out (8 s) so no fresh look exists: nothing shows
    /// the chosen calendar is gone, yet the verdict is Missing, which
    /// schedule.rs:271-292 does not raise as a notice.
    #[test]
    fn a_stale_partial_answer_without_a_fresh_look_is_not_called_missing() {
        let stale = Look { calendars: vec![cal("local")], sources: 2, events: vec![] };
        let ids = vec!["work-account-calendar".to_string()];
        let v = verdict(&[stale.clone(), stale], &ids, false);
        assert_eq!(v, Verdict::Unread(Unread::Empty));
    }
}
