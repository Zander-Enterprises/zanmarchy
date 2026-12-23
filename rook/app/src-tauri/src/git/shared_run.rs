//! One run of a job at a time, and at most one more after it that everybody
//! who asked meanwhile shares, so that asking often can't pile up work. A job
//! that hangs, as on a folder that never answers, holds up nobody for good.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub struct SharedRun<T> {
    state: Arc<State<T>>,
    /// How long a caller waits for its result.
    limit: Duration,
}

struct State<T> {
    runs: Mutex<Runs<T>>,
    ended: Condvar,
}

struct Runs<T> {
    started: u64,
    ended: u64,
    /// What the latest run gave; None if it panicked.
    last: Option<T>,
}

/// Why a caller gets no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoResult {
    StillRunning,
    Panicked,
}

impl<T: Clone + Send + 'static> SharedRun<T> {
    pub fn new(limit: Duration) -> SharedRun<T> {
        let runs = Runs {
            started: 0,
            ended: 0,
            last: None,
        };
        let state = State {
            runs: Mutex::new(runs),
            ended: Condvar::new(),
        };
        SharedRun {
            state: Arc::new(state),
            limit,
        }
    }

    /// The result of a run that started after this call.
    pub fn run(&self, job: impl FnOnce() -> T + Send + 'static) -> Result<T, NoResult> {
        let next = self.next();
        self.run_as(next, job)
    }

    /// The number of the next run to start.
    fn next(&self) -> u64 {
        self.state.lock().started + 1
    }

    /// The result of run `wanted` or a later one, started here if nobody has.
    fn run_as(&self, wanted: u64, job: impl FnOnce() -> T + Send + 'static) -> Result<T, NoResult> {
        let until = Instant::now() + self.limit;
        let mut runs = self.state.wait(self.state.lock(), wanted, until);
        if runs.ended < wanted && runs.started == runs.ended {
            let state = Arc::clone(&self.state);
            // On a thread of its own, so that this caller can stop waiting too.
            std::thread::spawn(move || {
                let mut running = Running {
                    state,
                    result: None,
                };
                running.result = Some(job());
            });
            runs.started += 1;
            runs = self.state.wait(runs, wanted, until);
        }
        if runs.ended < wanted {
            return Err(NoResult::StillRunning);
        }
        runs.last.clone().ok_or(NoResult::Panicked)
    }
}

impl<T> State<T> {
    fn lock(&self) -> MutexGuard<'_, Runs<T>> {
        self.runs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits for run `wanted` to end, for a moment when none is on, or `until`.
    fn wait<'a>(
        &self,
        runs: MutexGuard<'a, Runs<T>>,
        wanted: u64,
        until: Instant,
    ) -> MutexGuard<'a, Runs<T>> {
        let left = until.saturating_duration_since(Instant::now());
        let is_waiting = |runs: &mut Runs<T>| runs.ended < wanted && runs.started > runs.ended;
        let waited = self.ended.wait_timeout_while(runs, left, is_waiting);
        waited.unwrap_or_else(|e| e.into_inner()).0
    }
}

/// Ends the run when dropped, so a job that panics leaves nobody waiting.
struct Running<T> {
    state: Arc<State<T>>,
    result: Option<T>,
}

impl<T> Drop for Running<T> {
    fn drop(&mut self) {
        let mut runs = self.state.lock();
        runs.ended = runs.started;
        runs.last = self.result.take();
        drop(runs);
        self.state.ended.notify_all();
    }
}

#[cfg(test)]
impl<T> SharedRun<T> {
    pub fn count(&self) -> u64 {
        self.state.lock().ended
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    #[test]
    fn everybody_who_asks_during_a_run_shares_one_more() {
        let shared = SharedRun::new(LONG);
        let further = Arc::new(AtomicUsize::new(0));
        let (go, wait) = mpsc::channel::<()>();
        let (started, has_started) = mpsc::channel();
        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                shared.run(move || {
                    started.send(()).unwrap();
                    wait.recv().unwrap();
                    1
                })
            });
            has_started.recv().unwrap();
            // They have asked before the first run ends, however late their
            // threads get to go.
            let asked: Vec<_> = (0..20).map(|_| shared.next()).collect();
            let later: Vec<_> = asked
                .into_iter()
                .map(|wanted| {
                    let (shared, further) = (&shared, Arc::clone(&further));
                    let job = move || {
                        further.fetch_add(1, Ordering::SeqCst);
                        2
                    };
                    scope.spawn(move || shared.run_as(wanted, job))
                })
                .collect();
            go.send(()).unwrap();
            // Its own run or a later one: the next can end before it looks again.
            let first = first.join().unwrap();
            assert!(matches!(first, Ok(1 | 2)), "{first:?}");
            for one in later {
                assert_eq!(one.join().unwrap(), Ok(2));
            }
        });
        assert_eq!(further.load(Ordering::SeqCst), 1);
        assert_eq!(shared.count(), 2);
        // Nothing runs now, so an answer from before is not enough.
        assert_eq!(shared.run(|| 3), Ok(3));
    }

    #[test]
    fn a_job_that_hangs_holds_up_no_caller_and_the_next_one_can_run() {
        let shared = SharedRun::new(Duration::from_millis(100));
        let (go, wait) = mpsc::channel::<()>();
        let hangs = move || {
            wait.recv().unwrap();
            1
        };
        // The caller that started it, and one that waits for it to end.
        assert_eq!(shared.run(hangs), Err(NoResult::StillRunning));
        assert_eq!(shared.run(|| 2), Err(NoResult::StillRunning));
        go.send(()).unwrap();
        let shared = SharedRun {
            limit: LONG,
            ..shared
        };
        assert_eq!(shared.run(|| 3), Ok(3));
        assert_eq!(shared.count(), 2);
    }

    #[test]
    fn a_job_that_panics_leaves_nobody_waiting() {
        let shared = SharedRun::new(LONG);
        assert_eq!(shared.run(|| panic!("a mistake")), Err(NoResult::Panicked));
        assert_eq!(shared.run(|| 1), Ok(1));
    }
}
