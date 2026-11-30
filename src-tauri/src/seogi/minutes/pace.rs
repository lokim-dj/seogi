//! How long the requests take, and what is done about one that takes far
//! longer than the rest (#227).
//!
//! A signed-in tool mostly answers in half a minute, but now and then one
//! request waits ten, and a long meeting makes dozens. Such a request is
//! stopped once it has taken several times what the others took, and sent
//! again: the second one is rarely slow too. Each time that happens, one
//! fewer request is sent at once for the rest of the job, since the slow
//! ones came mostly when several ran together. The requests are handed out
//! one by one as earlier ones come back, so one slow request no longer
//! holds the others still.

use std::sync::atomic::AtomicUsize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;

/// What a request is for: the draft is one large request that takes as
/// long as it takes to read the whole meeting; the rest are alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Draft,
    Usual,
}

/// How many requests' times are known before the limit follows them.
const KNOWN_AFTER: usize = 3;
/// A request is stopped after this many times the usual (middle) time...
const TIMES_USUAL: u32 = 4;
/// ...but never before this, so a quick tool's limit is not too tight...
const LEAST_LIMIT: Duration = Duration::from_secs(90);
/// ...and never later than this.
const MOST_LIMIT: Duration = Duration::from_secs(8 * 60);
/// The limit while too few times are known: the slow requests in the log
/// took four to ten minutes, the others well under one.
const FIRST_LIMIT: Duration = Duration::from_secs(4 * 60);
/// The draft's limit, for the first try and the one after: past it the
/// draft is left out and the full minutes go on.
const DRAFT_LIMIT: Duration = Duration::from_secs(4 * 60);

/// The times of a job's requests, shared by the requests running at once.
#[derive(Default)]
pub struct Pace {
    /// How long the usual requests that were answered took.
    took: Mutex<Vec<Duration>>,
    /// Requests stopped for taking too long.
    cut: AtomicUsize,
    /// How many may run at once now; 0 until a request was stopped.
    lowered: AtomicUsize,
}

impl Pace {
    /// How many requests may be in flight at once for `provider` now.
    pub(super) fn at_once(&self, provider: &Provider) -> usize {
        match self.lowered.load(Ordering::Acquire) {
            0 => provider.at_once().max(1),
            lowered => lowered,
        }
    }

    /// The time after which a request of `kind` is stopped and sent again;
    /// `None` when it is left to run (see [`llm::within`]).
    pub(super) fn limit(&self, kind: Kind, provider: &Provider) -> Option<Duration> {
        if !stops_slow_requests(provider) {
            return None;
        }
        if kind == Kind::Draft {
            return Some(DRAFT_LIMIT);
        }
        let took = self.took.lock().unwrap_or_else(|e| e.into_inner());
        if took.len() < KNOWN_AFTER {
            return Some(FIRST_LIMIT);
        }
        let mut sorted = took.clone();
        sorted.sort();
        let usual = sorted[sorted.len() / 2];
        Some((usual * TIMES_USUAL).clamp(LEAST_LIMIT, MOST_LIMIT))
    }

    fn answered(&self, kind: Kind, took: Duration) {
        if kind == Kind::Usual {
            self.took
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(took);
        }
    }

    fn was_cut(&self, provider: &Provider) {
        self.cut.fetch_add(1, Ordering::AcqRel);
        let fewer = self.at_once(provider).saturating_sub(1).max(1);
        self.lowered.store(fewer, Ordering::Release);
    }

    /// Sends a request with `send`, which is given the time limit to send
    /// it within. One stopped for taking far longer than usual is sent once
    /// more: without a limit, or for the draft within the same limit.
    pub(super) fn timed<T>(
        &self,
        kind: Kind,
        provider: &Provider,
        mut send: impl FnMut(Option<Duration>) -> Result<T>,
    ) -> Result<T> {
        let limit = self.limit(kind, provider);
        let started = Instant::now();
        let error = match send(limit) {
            Ok(answer) => {
                self.answered(kind, started.elapsed());
                return Ok(answer);
            }
            Err(error) => error,
        };
        if !format!("{error:#}").contains(llm::CUT_SLOW) {
            return Err(error);
        }
        self.was_cut(provider);
        warn!(
            "A request {} ({error:#}); sending it again, {} at once from now on",
            llm::CUT_SLOW,
            self.at_once(provider)
        );
        let again = match kind {
            Kind::Draft => limit,
            Kind::Usual => None,
        };
        let started = Instant::now();
        let answer = send(again);
        if answer.is_ok() {
            self.answered(kind, started.elapsed());
        }
        answer
    }

    /// One line for the log: how the job's requests went, for setting the
    /// limits and how many run at once from what was measured.
    pub(super) fn told(&self, provider: &Provider) -> String {
        let mut took = self.took.lock().unwrap_or_else(|e| e.into_inner()).clone();
        took.sort();
        let middle = took.get(took.len() / 2).copied().unwrap_or_default();
        let slowest = took.last().copied().unwrap_or_default();
        format!(
            "{} requests answered, usually in {:.0}s, the slowest in {:.0}s; {} stopped and sent again; {} at once at the end",
            took.len(),
            middle.as_secs_f32(),
            slowest.as_secs_f32(),
            self.cut.load(Ordering::Acquire),
            self.at_once(provider)
        )
    }
}

/// Whether a slow request of `provider` can be stopped: only a signed-in
/// command-line tool's (see [`llm::within`]).
fn stops_slow_requests(provider: &Provider) -> bool {
    matches!(
        llm::in_use(provider),
        Provider::ClaudeCli { .. } | Provider::CodexCli { .. }
    )
}

/// Runs `job` on each of `things`, at most `at_once()` at a time, handing
/// out the next as soon as one is done, and gives the results in the order
/// of `things`. `at_once` is asked again before each one, so it may go down
/// along the way. `go_on` sees each result as it comes, with how many are
/// done, and says whether to hand out more. Returns what was done, in order,
/// and whether that was all of it. One at a time runs on the caller's
/// thread.
pub(super) fn in_turns<T: Sync, R: Send>(
    things: &[T],
    at_once: &(dyn Fn() -> usize + Sync),
    job: &(dyn Fn(usize, &T) -> R + Sync),
    go_on: &dyn Fn(usize, &R) -> bool,
) -> (Vec<R>, bool) {
    let workers = at_once().clamp(1, things.len().max(1));
    let mut done: Vec<Option<R>> = things.iter().map(|_| None).collect();
    let mut stopped = false;
    if workers == 1 {
        for (at, thing) in things.iter().enumerate() {
            let result = job(at, thing);
            let more = go_on(at + 1, &result);
            done[at] = Some(result);
            if !more {
                stopped = true;
                break;
            }
        }
    } else {
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let (send, results) = std::sync::mpsc::channel::<(usize, R)>();
        std::thread::scope(|scope| {
            for worker in 0..workers {
                let send = send.clone();
                let (next, stop) = (&next, &stop);
                scope.spawn(move || loop {
                    // A worker past the number allowed now finishes.
                    if stop.load(Ordering::Acquire) || worker >= at_once().max(1) {
                        break;
                    }
                    let at = next.fetch_add(1, Ordering::AcqRel);
                    let Some(thing) = things.get(at) else {
                        break;
                    };
                    if send.send((at, job(at, thing))).is_err() {
                        break;
                    }
                });
            }
            drop(send);
            let mut count = 0;
            for (at, result) in results {
                count += 1;
                if !stopped && !go_on(count, &result) {
                    stopped = true;
                    stop.store(true, Ordering::Release);
                }
                done[at] = Some(result);
            }
        });
    }
    let finished = !stopped && done.iter().all(Option::is_some);
    (done.into_iter().flatten().collect(), finished)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codex() -> Provider {
        Provider::CodexCli {
            model: String::new(),
        }
    }

    #[test]
    fn the_limit_follows_what_the_requests_took() {
        let pace = Pace::default();
        let codex = codex();
        // Too little known: the first limit.
        assert_eq!(pace.limit(Kind::Usual, &codex), Some(FIRST_LIMIT));
        for secs in [30, 28, 35, 31] {
            pace.answered(Kind::Usual, Duration::from_secs(secs));
        }
        // Four times the middle time, but never under the least.
        assert_eq!(
            pace.limit(Kind::Usual, &codex),
            Some(Duration::from_secs(31 * 4))
        );
        let slow_model = Pace::default();
        for secs in [200, 300, 250] {
            slow_model.answered(Kind::Usual, Duration::from_secs(secs));
        }
        assert_eq!(slow_model.limit(Kind::Usual, &codex), Some(MOST_LIMIT));
        let quick = Pace::default();
        for secs in [5, 6, 4] {
            quick.answered(Kind::Usual, Duration::from_secs(secs));
        }
        assert_eq!(quick.limit(Kind::Usual, &codex), Some(LEAST_LIMIT));
        // The draft is not measured against the small requests.
        assert_eq!(pace.limit(Kind::Draft, &codex), Some(DRAFT_LIMIT));
        // A key's request or a model here is not stopped.
        let ollama = Provider::default_ollama();
        assert_eq!(pace.limit(Kind::Usual, &ollama), None);
    }

    /// #227: a request stopped for being slow is sent once more, without a
    /// limit, and fewer go at once after it.
    #[test]
    fn a_slow_request_is_stopped_and_sent_again() {
        let pace = Pace::default();
        let codex = codex();
        assert_eq!(pace.at_once(&codex), 3);
        let limits = std::cell::RefCell::new(Vec::new());
        let answer = pace.timed(Kind::Usual, &codex, |limit| {
            limits.borrow_mut().push(limit);
            if limits.borrow().len() == 1 {
                Err(anyhow!("Codex {} after 240s", llm::CUT_SLOW))
            } else {
                Ok("answered")
            }
        });
        assert_eq!(answer.unwrap(), "answered");
        assert_eq!(*limits.borrow(), vec![Some(FIRST_LIMIT), None]);
        assert_eq!(pace.at_once(&codex), 2);
        assert!(pace.told(&codex).contains("1 stopped and sent again"));

        // Never fewer than one at once.
        pace.was_cut(&codex);
        pace.was_cut(&codex);
        assert_eq!(pace.at_once(&codex), 1);

        // The draft is sent again within its limit, and only once.
        let calls = std::cell::Cell::new(0);
        let answer: Result<()> = pace.timed(Kind::Draft, &codex, |limit| {
            calls.set(calls.get() + 1);
            assert_eq!(limit, Some(DRAFT_LIMIT));
            Err(anyhow!("Codex {}", llm::CUT_SLOW))
        });
        assert!(answer.is_err());
        assert_eq!(calls.get(), 2);

        // Any other failure is not sent again here.
        let calls = std::cell::Cell::new(0);
        let answer: Result<()> = pace.timed(Kind::Usual, &codex, |_| {
            calls.set(calls.get() + 1);
            Err(anyhow!("Codex failed: overloaded"))
        });
        assert!(answer.is_err());
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn requests_run_a_few_at_a_time_and_keep_their_order() {
        let things: Vec<usize> = (0..10).collect();
        let running = AtomicUsize::new(0);
        let most = AtomicUsize::new(0);
        let (results, finished) = in_turns(
            &things,
            &|| 3,
            &|at, thing: &usize| {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(15));
                running.fetch_sub(1, Ordering::SeqCst);
                (at, thing * 2)
            },
            &|_, _| true,
        );
        assert!(finished);
        assert_eq!(results.len(), 10);
        assert!(results
            .iter()
            .enumerate()
            .all(|(at, &(index, doubled))| index == at && doubled == at * 2));
        // Never more than three at once, and really side by side.
        assert_eq!(most.load(Ordering::SeqCst), 3);

        // One at a time runs on the caller's own thread.
        let here = std::thread::current().id();
        let (same, _) = in_turns(
            &things,
            &|| 1,
            &|_, _| std::thread::current().id() == here,
            &|_, _| true,
        );
        assert!(same.iter().all(|same| *same));

        // Saying stop hands out no more; what was done is given back.
        let (some, finished) = in_turns(&things, &|| 1, &|at, _| at, &|done, _| done < 6);
        assert!(!finished);
        assert_eq!(some, vec![0, 1, 2, 3, 4, 5]);
    }

    /// #227: one slow request does not hold the others: the rest are
    /// handed to whoever is free, where rounds of three used to wait for
    /// the slowest of each.
    #[test]
    fn a_slow_request_does_not_hold_the_others() {
        let things: Vec<u64> = vec![600, 100, 100, 100, 100, 100, 100, 100, 100];
        let started = Instant::now();
        let (results, finished) = in_turns(
            &things,
            &|| 3,
            &|_, &ms: &u64| {
                std::thread::sleep(Duration::from_millis(ms));
                ms
            },
            &|_, _| true,
        );
        assert!(finished);
        assert_eq!(results, things);
        // The slow one and the eight quick ones beside it (600 ms), not a
        // round held by the slow one and then two more rounds (800 ms).
        assert!(started.elapsed() < Duration::from_millis(750));

        // Fewer at once along the way: the extra workers stop taking more.
        let allowed = AtomicUsize::new(3);
        let running = AtomicUsize::new(0);
        let most_after = AtomicUsize::new(0);
        let (results, finished) = in_turns(
            &(0..12).collect::<Vec<usize>>(),
            &|| allowed.load(Ordering::SeqCst),
            &|at, _| {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                if at >= 8 {
                    most_after.fetch_max(now, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(10));
                running.fetch_sub(1, Ordering::SeqCst);
                at
            },
            &|done, _| {
                if done == 1 {
                    allowed.store(1, Ordering::SeqCst);
                }
                true
            },
        );
        assert!(finished);
        assert_eq!(results, (0..12).collect::<Vec<usize>>());
        assert_eq!(most_after.load(Ordering::SeqCst), 1);
    }
}
