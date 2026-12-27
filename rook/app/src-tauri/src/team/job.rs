//! The manager's loop: hands the tasks of a plan to every free source at once,
//! has each result checked, and gives a coder its findings for a second try.
//! What a source and a check really are is the `Crew`'s business.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use serde::Serialize;

use super::orientation::Work;
use super::plan::{Plan, Size, Task};

/// How often a task is tried before the manager or the owner must look at it.
pub const MAX_TRIES: usize = 2;

/// A model that can do tasks: one on this PC, on another PC or in the cloud.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub name: String,
    /// The largest tasks it suits.
    pub suits: Size,
}

/// Why a coder has no finished work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The source can't be reached any more. That is no fault of the task's.
    SourceGone(String),
    /// The coder gave up, or what it did can't be used.
    Failed(String),
    /// Something of Rook's or the project's own is wrong, so that no other try
    /// can help.
    Broken(String),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trouble::SourceGone(why) | Trouble::Failed(why) | Trouble::Broken(why) => {
                f.write_str(why)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    /// What is wrong, for the coder.
    Findings(String),
}

/// Those who do the work. Several threads call it at once.
pub trait Crew: Sync {
    /// Has `source` do the task in a copy of its own. `findings` are those of
    /// the tries before. It ends early once `control` is stopped.
    fn code(
        &self,
        source: &Source,
        task: &Task,
        findings: &[String],
        control: &Control,
    ) -> Result<Work, Trouble>;

    /// Has another session than the coder's check the work against its brief.
    fn review(&self, task: &Task, work: &Work, control: &Control) -> Result<Verdict, String>;

    /// Adds the passed work to the job's branch. Never called twice at once.
    fn keep(&self, task: &Task) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    Waiting,
    Coding {
        source: String,
    },
    Checking,
    Done {
        source: String,
    },
    /// Tried `MAX_TRIES` times, or it can't be kept. What went wrong last.
    Stuck {
        why: String,
    },
}

/// A source that could not be reached any more, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Lost {
    pub source: String,
    pub why: String,
}

/// How a job ended.
#[derive(Debug)]
pub struct End {
    /// Each task, in the plan's order. One that is still `Waiting` was stopped,
    /// had no source left, or waits for a stuck one.
    pub tasks: Vec<State>,
    pub lost: Vec<Lost>,
}

/// Pauses and stops a running job, from any thread.
#[derive(Default)]
pub struct Control {
    now: Mutex<Wish>,
    changed: Condvar,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Wish {
    #[default]
    Run,
    /// What runs goes on to its end. Nothing new begins.
    Pause,
    Stop,
}

impl Control {
    pub fn pause(&self) {
        self.wish(Wish::Pause);
    }

    pub fn go_on(&self) {
        self.wish(Wish::Run);
    }

    pub fn stop(&self) {
        self.wish(Wish::Stop);
    }

    pub fn is_stopped(&self) -> bool {
        *lock(&self.now) == Wish::Stop
    }

    /// A stop is for good.
    fn wish(&self, wish: Wish) {
        let mut now = lock(&self.now);
        if *now != Wish::Stop {
            *now = wish;
        }
        self.changed.notify_all();
    }

    /// Waits while the job is paused. False once it is stopped.
    fn may_begin(&self) -> bool {
        let mut now = lock(&self.now);
        while *now == Wish::Pause {
            now = self
                .changed
                .wait(now)
                .unwrap_or_else(PoisonError::into_inner);
        }
        *now == Wish::Run
    }
}

/// A lock that a thread which panicked can't take from the others.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How far a job is.
struct Board {
    states: Vec<State>,
    /// What was found wrong in each task's tries. One entry is one try.
    findings: Vec<Vec<String>>,
    /// Whether each source can still be reached.
    here: Vec<bool>,
    lost: Vec<Lost>,
}

struct Job<'a> {
    plan: &'a Plan,
    sources: &'a [Source],
    crew: &'a dyn Crew,
    control: &'a Control,
    tell: &'a (dyn Fn(usize, &State) + Sync),
    board: Mutex<Board>,
    moved: Condvar,
    keeping: Mutex<()>,
}

/// Runs the whole plan, and returns how it ended. `tell` hears of each change, by the task's place in the plan.
pub fn run(
    plan: &Plan,
    sources: &[Source],
    crew: &dyn Crew,
    control: &Control,
    tell: &(dyn Fn(usize, &State) + Sync),
) -> End {
    let job = Job {
        plan,
        sources,
        crew,
        control,
        tell,
        board: Mutex::new(Board {
            states: vec![State::Waiting; plan.tasks.len()],
            findings: vec![Vec::new(); plan.tasks.len()],
            here: vec![true; sources.len()],
            lost: Vec::new(),
        }),
        moved: Condvar::new(),
        keeping: Mutex::new(()),
    };
    thread::scope(|scope| {
        for source in 0..sources.len() {
            let job = &job;
            scope.spawn(move || job.work_as(source));
        }
    });
    let board = job.board.into_inner();
    let board = board.unwrap_or_else(PoisonError::into_inner);
    End {
        tasks: board.states,
        lost: board.lost,
    }
}

impl Job<'_> {
    /// One source's thread: takes tasks until there are none for it.
    fn work_as(&self, source: usize) {
        while let Some(task) = self.take(source) {
            // A crash in one task may not leave the others waiting for it.
            let done = catch_unwind(AssertUnwindSafe(|| self.do_task(source, task)));
            let next =
                done.unwrap_or_else(|_| self.failed(task, "Rook failed on this task".into()));
            self.set(task, next);
        }
        // Another source may wait for a task that this one would have taken.
        drop(lock(&self.board));
        self.moved.notify_all();
    }

    /// Waits for a task that this source may begin. None once there can be none.
    fn take(&self, source: usize) -> Option<usize> {
        loop {
            if !self.control.may_begin() {
                return None;
            }
            let mut board = lock(&self.board);
            // Asked again under the lock, or the last wake-up could be missed.
            if !board.here[source] || self.control.is_stopped() {
                return None;
            }
            if let Some(task) = self.pick(&board, source) {
                let name = self.sources[source].name.clone();
                let state = State::Coding { source: name };
                board.states[task] = state.clone();
                drop(board);
                (self.tell)(task, &state);
                return Some(task);
            }
            // One that is ready but not for this source can still come to it.
            let is_ready = (0..board.states.len()).any(|at| self.is_ready(&board, at));
            if !is_ready && !board.states.iter().any(is_running) {
                return None;
            }
            drop(self.moved.wait(board));
        }
    }

    /// The task for this source: one of its own size first. A large one goes to
    /// a small source only when no source for large ones is left.
    fn pick(&self, board: &Board, source: usize) -> Option<usize> {
        let ready = |size: Size| {
            (0..self.plan.tasks.len())
                .find(|at| self.plan.tasks[*at].size == size && self.is_ready(board, *at))
        };
        if self.sources[source].suits == Size::Large {
            return ready(Size::Large).or_else(|| ready(Size::Small));
        }
        let mut sources = self.sources.iter().zip(&board.here);
        let has_large = sources.any(|(one, here)| *here && one.suits == Size::Large);
        ready(Size::Small).or_else(|| ready(Size::Large).filter(|_| !has_large))
    }

    fn is_ready(&self, board: &Board, task: usize) -> bool {
        let is_done = |at: &usize| matches!(board.states[*at], State::Done { .. });
        board.states[task] == State::Waiting && self.plan.tasks[task].after.iter().all(is_done)
    }

    /// Codes and checks a task once, and says where it stands then.
    fn do_task(&self, source: usize, at: usize) -> State {
        let task = &self.plan.tasks[at];
        let from = &self.sources[source];
        let findings = lock(&self.board).findings[at].clone();
        let work = match self.crew.code(from, task, &findings, self.control) {
            Ok(work) => work,
            Err(Trouble::SourceGone(why)) => {
                let mut board = lock(&self.board);
                board.here[source] = false;
                board.lost.push(Lost {
                    source: from.name.clone(),
                    why,
                });
                return State::Waiting;
            }
            Err(Trouble::Failed(why)) => return self.failed(at, why),
            Err(Trouble::Broken(why)) => return State::Stuck { why },
        };
        self.set(at, State::Checking);
        let verdict = self.crew.review(task, &work, self.control);
        // Nothing is kept after a stop, not even work that passed.
        if self.control.is_stopped() {
            return State::Waiting;
        }
        match verdict {
            Ok(Verdict::Pass) => self.keep(from, task),
            Ok(Verdict::Findings(what)) => self.failed(at, what),
            // Work that nobody could check is never taken for good.
            Err(why) => State::Stuck {
                why: format!("it could not be checked: {why}"),
            },
        }
    }

    fn keep(&self, source: &Source, task: &Task) -> State {
        let _one_at_a_time = lock(&self.keeping);
        match self.crew.keep(task) {
            Ok(()) => State::Done {
                source: source.name.clone(),
            },
            Err(why) => State::Stuck { why },
        }
    }

    /// Counts a try that failed. After the last one the task is stuck.
    fn failed(&self, task: usize, why: String) -> State {
        // A coder that was stopped has not failed.
        if self.control.is_stopped() {
            return State::Waiting;
        }
        let mut board = lock(&self.board);
        let tries = &mut board.findings[task];
        tries.push(why.clone());
        match tries.len() < MAX_TRIES {
            true => State::Waiting,
            false => State::Stuck { why },
        }
    }

    fn set(&self, task: usize, state: State) {
        lock(&self.board).states[task] = state.clone();
        self.moved.notify_all();
        (self.tell)(task, &state);
    }
}

fn is_running(state: &State) -> bool {
    matches!(state, State::Coding { .. } | State::Checking)
}

#[cfg(test)]
mod tests;
