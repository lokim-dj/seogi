//! How long the requests take, what is done about one that stalls, and how
//! many a job may make (#227).
//!
//! A signed-in tool mostly answers in half a minute, but now and then a
//! request waits ten, with nothing coming back. Such a request is stopped
//! and sent once more: the second one is rarely slow too. The large reads
//! and the finishing request of a server model are stopped once the tool
//! has shown no sign of work for [`QUIET`]; the small requests of a model
//! on this computer once they took several times what the others took.
//! A job of a server model has a budget of requests, resends and a model
//! changed on the way included, so a three-hour meeting never costs a
//! plan's allowance dozens of requests again.

use std::sync::atomic::AtomicUsize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;

/// What a request is for: a read of a large part of the transcript, the
/// one request that finishes the minutes, or one of the many small ones of
/// the window by window way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Read,
    Finish,
    Usual,
}

/// How long a tool may show no sign of work before its request is stopped
/// and sent again: the maintainer's log had answers in 7 to 30 s and stalls
/// that sat silent for ten minutes.
pub(super) const QUIET: Duration = Duration::from_secs(90);
/// The most a read of a part of the transcript, or the finishing request,
/// may take in all, working or not.
pub(super) const READ_WHOLE: Duration = Duration::from_secs(8 * 60);
pub(super) const FINISH_WHOLE: Duration = Duration::from_secs(6 * 60);
/// Requests a job may make beyond those it plans: one resend, or one model
/// changed on the way.
pub(super) const SPARE: usize = 1;
/// What the error says when a job has used its requests.
pub(super) const OUT_OF_BUDGET: &str = "the minutes have used the requests they may make";

/// How many requests' times are known before the limit follows them.
const KNOWN_AFTER: usize = 3;
/// A small request is stopped after this many times the usual (middle)
/// time...
const TIMES_USUAL: u32 = 4;
/// ...but never before this, so a quick tool's limit is not too tight...
const LEAST_LIMIT: Duration = Duration::from_secs(90);
/// ...and never later than this.
const MOST_LIMIT: Duration = Duration::from_secs(8 * 60);
/// The limit while too few times are known.
const FIRST_LIMIT: Duration = Duration::from_secs(4 * 60);
/// How long to wait before sending again a request that failed in passing.
const PAUSE: Duration = Duration::from_secs(5);

/// The times of a job's requests, shared by the requests running at once.
#[derive(Default)]
pub struct Pace {
    /// How long the usual requests that were answered took.
    took: Mutex<Vec<Duration>>,
    /// Requests stopped for taking too long, or going quiet.
    cut: AtomicUsize,
    /// How many may run at once now; 0 until a request was stopped.
    lowered: AtomicUsize,
    /// The most requests the job may send; 0 for no limit.
    budget: AtomicUsize,
    /// Requests of the budget kept for what comes after the request being
    /// sent: it is not sent again when that would leave fewer.
    kept: AtomicUsize,
    /// What was sent and answered.
    tally: Mutex<llm::Tally>,
    /// Pauses before a request is sent again; [`PAUSE`] unless a test
    /// says otherwise.
    #[cfg(test)]
    no_pause: bool,
}

impl Pace {
    /// How many requests may be in flight at once for `provider` now.
    pub(super) fn at_once(&self, provider: &Provider) -> usize {
        match self.lowered.load(Ordering::Acquire) {
            0 => provider.at_once().max(1),
            lowered => lowered,
        }
    }

    /// Lets the job make `calls` requests and [`SPARE`] more.
    pub(super) fn plan(&self, calls: usize) {
        self.budget.store(calls + SPARE, Ordering::Release);
    }

    /// Keeps `calls` requests of the budget for what comes after the next
    /// one: the parts still to read and the finishing request, so a part
    /// that fails twice does not leave them nothing (#227).
    pub(super) fn keep(&self, calls: usize) {
        self.kept.store(calls, Ordering::Release);
    }

    /// How many requests were sent so far.
    pub(super) fn calls_sent(&self) -> usize {
        self.tally.lock().unwrap_or_else(|e| e.into_inner()).calls
    }

    /// How many more may be sent; `usize::MAX` without a budget.
    pub(super) fn left(&self) -> usize {
        match self.budget.load(Ordering::Acquire) {
            0 => usize::MAX,
            budget => budget.saturating_sub(self.calls_sent()),
        }
    }

    /// When a request of `kind` is stopped and sent again; `None` when it
    /// is left to run (see [`llm::within`]).
    pub(super) fn limit(&self, kind: Kind, provider: &Provider) -> Option<llm::Limits> {
        if !stops_slow_requests(provider) {
            return None;
        }
        match kind {
            Kind::Read => {
                return Some(llm::Limits {
                    quiet: QUIET,
                    whole: READ_WHOLE,
                })
            }
            Kind::Finish => {
                return Some(llm::Limits {
                    quiet: QUIET,
                    whole: FINISH_WHOLE,
                })
            }
            Kind::Usual => {}
        }
        let took = self.took.lock().unwrap_or_else(|e| e.into_inner());
        if took.len() < KNOWN_AFTER {
            return Some(llm::Limits::whole(FIRST_LIMIT));
        }
        let mut sorted = took.clone();
        sorted.sort();
        let usual = sorted[sorted.len() / 2];
        Some(llm::Limits::whole(
            (usual * TIMES_USUAL).clamp(LEAST_LIMIT, MOST_LIMIT),
        ))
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

    /// Counts what this thread's requests sent since it was last counted.
    fn count_sent(&self) {
        let sent = llm::take_tally();
        self.tally
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .add(sent);
    }

    /// Sends a request with `send`, which is given the limits to send it
    /// within, and sends it once more, within the same limits, when it was
    /// stopped for stalling. A read or the finishing request is sent once
    /// more too when its answer could not be read or it failed in passing.
    /// Nothing is sent once the job's budget is used.
    pub(super) fn timed<T>(
        &self,
        kind: Kind,
        provider: &Provider,
        mut send: impl FnMut(Option<llm::Limits>) -> Result<T>,
    ) -> Result<T> {
        let limit = self.limit(kind, provider);
        // What an earlier request on this thread sent outside a job.
        let _ = llm::take_tally();
        let mut last = None;
        for attempt in 0..2 {
            if self.left() == 0 {
                return Err(last.unwrap_or_else(|| anyhow!("{OUT_OF_BUDGET}")));
            }
            let started = Instant::now();
            let answer = send(limit);
            self.count_sent();
            let error = match answer {
                Ok(answer) => {
                    self.answered(kind, started.elapsed());
                    return Ok(answer);
                }
                Err(error) => error,
            };
            let text = format!("{error:#}");
            let stalled = text.contains(llm::CUT_SLOW);
            if stalled {
                self.was_cut(provider);
            }
            let again = attempt == 0
                && (stalled || (kind != Kind::Usual && worth_sending_again(&text)))
                && self.left() > self.kept.load(Ordering::Acquire);
            if !again {
                return Err(error);
            }
            warn!(
                "A request failed ({text}); sending it once more, {} at once from now on",
                self.at_once(provider)
            );
            if !stalled {
                self.pause();
            }
            last = Some(error);
        }
        Err(last.unwrap_or_else(|| anyhow!("the request failed")))
    }

    fn pause(&self) {
        #[cfg(test)]
        if self.no_pause {
            return;
        }
        std::thread::sleep(PAUSE);
    }

    /// One line for the log: how the job's requests went, for setting the
    /// limits from what was measured, and what they cost.
    pub(super) fn told(&self, provider: &Provider) -> String {
        let mut took = self.took.lock().unwrap_or_else(|e| e.into_inner()).clone();
        took.sort();
        let tally = *self.tally.lock().unwrap_or_else(|e| e.into_inner());
        let mut line = format!(
            "{} sent ({} characters out, {} back",
            tally.calls, tally.sent, tally.answered
        );
        if tally.tokens_in + tally.tokens_out > 0 {
            line.push_str(&format!(
                "; {} tokens read, {} written",
                tally.tokens_in, tally.tokens_out
            ));
        }
        line.push_str(&format!(
            "); {} stopped and sent again; {} at once at the end",
            self.cut.load(Ordering::Acquire),
            self.at_once(provider)
        ));
        if !took.is_empty() {
            let middle = took[took.len() / 2];
            let slowest = took[took.len() - 1];
            line.push_str(&format!(
                "; small ones usually in {:.0}s, the slowest in {:.0}s",
                middle.as_secs_f32(),
                slowest.as_secs_f32()
            ));
        }
        line
    }
}

/// Whether a failed read is worth sending once more: its answer could not
/// be read, or it failed in a way that may pass. Not when the tool is not
/// there, the key is missing, the answer was too long to write, or the
/// budget is used.
fn worth_sending_again(error: &str) -> bool {
    let hopeless = [
        llm::CUT_OFF,
        OUT_OF_BUDGET,
        "is not installed",
        "no API key",
        "did not answer within",
    ];
    !hopeless.iter().any(|sign| error.contains(sign))
        // A plan that ran out, a tool signed out, a key refused, a model
        // refused: the same answer again, and a request spent.
        && !llm::cannot_use(error)
        && !llm::refuses_model(error)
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
        assert_eq!(
            pace.limit(Kind::Usual, &codex),
            Some(llm::Limits::whole(FIRST_LIMIT))
        );
        for secs in [30, 28, 35, 31] {
            pace.answered(Kind::Usual, Duration::from_secs(secs));
        }
        // Four times the middle time, but never under the least.
        assert_eq!(
            pace.limit(Kind::Usual, &codex),
            Some(llm::Limits::whole(Duration::from_secs(31 * 4)))
        );
        let slow_model = Pace::default();
        for secs in [200, 300, 250] {
            slow_model.answered(Kind::Usual, Duration::from_secs(secs));
        }
        assert_eq!(
            slow_model.limit(Kind::Usual, &codex),
            Some(llm::Limits::whole(MOST_LIMIT))
        );
        let quick = Pace::default();
        for secs in [5, 6, 4] {
            quick.answered(Kind::Usual, Duration::from_secs(secs));
        }
        assert_eq!(
            quick.limit(Kind::Usual, &codex),
            Some(llm::Limits::whole(LEAST_LIMIT))
        );
        // A read is stopped when the tool goes quiet, not measured against
        // the small requests.
        assert_eq!(
            pace.limit(Kind::Read, &codex),
            Some(llm::Limits {
                quiet: QUIET,
                whole: READ_WHOLE
            })
        );
        // A key's request or a model here is not stopped.
        let ollama = Provider::default_ollama();
        assert_eq!(pace.limit(Kind::Usual, &ollama), None);
    }

    /// #227: a request stopped for stalling is sent once more, within the
    /// same limits (a second stall does not wait a quarter hour), and fewer
    /// go at once after it.
    #[test]
    fn a_slow_request_is_stopped_and_sent_again_once() {
        let mut pace = Pace::default();
        pace.lowered.store(3, Ordering::Release);
        pace.no_pause = true;
        let codex = codex();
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
        let first = Some(llm::Limits::whole(FIRST_LIMIT));
        assert_eq!(*limits.borrow(), vec![first, first]);
        assert_eq!(pace.at_once(&codex), 2);
        assert!(pace.told(&codex).contains("1 stopped and sent again"));

        // Never fewer than one at once.
        pace.was_cut(&codex);
        pace.was_cut(&codex);
        assert_eq!(pace.at_once(&codex), 1);

        // A read that stalls twice is given up after the second.
        let calls = std::cell::Cell::new(0);
        let answer: Result<()> = pace.timed(Kind::Read, &codex, |limit| {
            calls.set(calls.get() + 1);
            assert_eq!(limit.map(|l| l.quiet), Some(QUIET));
            Err(anyhow!("Codex {}", llm::CUT_SLOW))
        });
        assert!(answer.is_err());
        assert_eq!(calls.get(), 2);

        // A small request's other failures are not sent again here; a
        // read's are, once, unless sending again cannot help.
        for (kind, error, tries) in [
            (Kind::Usual, "Codex failed: overloaded", 1),
            (Kind::Read, "Codex failed: overloaded", 2),
            (Kind::Read, "codex did not answer with JSON", 2),
            (Kind::Finish, "Codex is not installed", 1),
            (Kind::Read, "Codex failed: You've hit your usage limit", 1),
            (Kind::Read, "Codex failed: not logged in", 1),
        ] {
            let calls = std::cell::Cell::new(0);
            let answer: Result<()> = pace.timed(kind, &codex, |_| {
                calls.set(calls.get() + 1);
                Err(anyhow!("{error}"))
            });
            assert!(answer.is_err());
            assert_eq!(calls.get(), tries, "{kind:?} {error}");
        }
    }

    /// #227: a job sends no more than its budget, resends included; what
    /// is left is said by the error.
    #[test]
    fn a_job_keeps_to_its_budget() {
        let pace = Pace {
            no_pause: true,
            ..Pace::default()
        };
        let codex = codex();
        pace.plan(2);
        assert_eq!(pace.left(), 3);
        // A request that counts itself as sent, as `llm::complete` does.
        let send = |fail: bool| {
            pace.timed(Kind::Read, &codex, |_| {
                llm::tests_count_call();
                if fail {
                    Err(anyhow!("Codex {}", llm::CUT_SLOW))
                } else {
                    Ok(())
                }
            })
        };
        assert!(send(false).is_ok());
        // Stalls, is sent again, stalls again: two more spent.
        assert!(send(true).is_err());
        assert_eq!(pace.calls_sent(), 3);
        assert_eq!(pace.left(), 0);
        let error = send(false).unwrap_err();
        assert!(format!("{error:#}").contains(OUT_OF_BUDGET));
        assert_eq!(pace.calls_sent(), 3);
        assert!(pace.told(&codex).starts_with("3 sent"));

        // Three parts and the finishing request: two parts that fail
        // twice leave the third part and the finishing request their turn.
        let pace = Pace {
            no_pause: true,
            ..Pace::default()
        };
        pace.plan(4);
        let read = |fail: bool, after: usize| {
            pace.keep(after);
            pace.timed(Kind::Read, &codex, |_| {
                llm::tests_count_call();
                if fail {
                    Err(anyhow!("Codex {}", llm::CUT_SLOW))
                } else {
                    Ok(())
                }
            })
        };
        assert!(read(true, 3).is_err());
        assert_eq!(pace.calls_sent(), 2);
        // Sent once only: a second try would leave the rest short.
        assert!(read(true, 2).is_err());
        assert_eq!(pace.calls_sent(), 3);
        assert!(read(false, 1).is_ok());
        assert!(read(false, 0).is_ok());
        assert_eq!(pace.calls_sent(), 5);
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
        let things: Vec<u64> = vec![1000, 100, 100, 100, 100, 100, 100, 100, 100];
        let order = std::sync::Mutex::new(Vec::new());
        let (results, finished) = in_turns(
            &things,
            &|| 3,
            &|at, &ms: &u64| {
                std::thread::sleep(Duration::from_millis(ms));
                order.lock().unwrap().push(at);
                ms
            },
            &|_, _| true,
        );
        assert!(finished);
        assert_eq!(results, things);
        // The eight quick ones go on beside the slow one (done in about
        // 400 ms of its 1000), so the slow one finishes last. Rounds of three
        // held by the slow one would leave six quick ones after it. Order,
        // not a stopwatch: a busy CI machine made a 750 ms limit fail.
        assert_eq!(order.into_inner().unwrap().last(), Some(&0));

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
