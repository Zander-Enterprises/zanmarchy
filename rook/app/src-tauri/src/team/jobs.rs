//! The one job that Rook runs at a time: begins it on a thread of its own, keeps
//! what the window shows of it, and leaves its branch and copies tidy at the end.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::agent;
use super::crew::{self, Team, Words};
use super::job::{self, Control, Lost, Source, State};
use super::plan::{Plan, Size};
use crate::git::copies::Copies;
use crate::git::run::Git;

/// The longest text that describes a job, in bytes.
const MAX_ASKED: usize = 16 * 1024;
/// The most coders in one job.
const MAX_CODERS: usize = 8;

type Give<T> = Box<dyn Fn() -> Result<T, String> + Send + Sync>;

/// What jobs work with.
pub struct Desk {
    pub agents: agent::Desk,
    /// The one `Git` of Rook, so that a job and the Git screen take turns.
    pub git: Give<Arc<Git>>,
    pub words: Give<Words>,
    /// Hears of each change.
    pub tell: Box<dyn Fn(&JobView) + Send + Sync>,
}

/// Which model does what.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Models {
    pub manager: String,
    pub reviewer: String,
    pub coders: Vec<Coder>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coder {
    pub model: String,
    /// The largest tasks it gets.
    pub suits: Size,
}

/// A job as the owner orders it.
pub struct Order {
    /// The project's name, for the window.
    pub project: String,
    pub repo: PathBuf,
    pub asked: String,
    pub models: Models,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Phase {
    Planning,
    Working,
    Ended,
    Failed { why: String },
}

/// The job as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JobView {
    pub project: String,
    pub asked: String,
    #[serde(flatten)]
    pub phase: Phase,
    pub is_paused: bool,
    pub is_stopped: bool,
    /// The branch with the finished tasks. None while it holds nothing.
    pub branch: Option<String>,
    pub tasks: Vec<TaskView>,
    pub lost: Vec<Lost>,
    /// Where the unfinished work is, once the job has ended.
    pub left: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskView {
    pub name: String,
    pub change: String,
    pub files: Vec<String>,
    #[serde(flatten)]
    pub state: State,
}

struct Current {
    view: JobView,
    control: Arc<Control>,
}

struct Inner {
    desk: Desk,
    now: Mutex<Option<Current>>,
}

pub struct Jobs {
    inner: Arc<Inner>,
}

impl Jobs {
    pub fn new(desk: Desk) -> Jobs {
        let now = Mutex::new(None);
        Jobs {
            inner: Arc::new(Inner { desk, now }),
        }
    }

    /// The job that runs, or the last one.
    pub fn look(&self) -> Option<JobView> {
        self.inner.lock().as_ref().map(|now| now.view.clone())
    }

    /// Begins a job. This is the owner's yes to all that it does by itself.
    pub fn start(&self, order: Order) -> Result<(), String> {
        check(&order)?;
        let mut now = self.inner.lock();
        if now.as_ref().is_some_and(|now| now.view.runs()) {
            return Err("a job is running already; stop it or wait for its end".into());
        }
        let control = Arc::new(Control::default());
        let (inner, its_control) = (Arc::clone(&self.inner), Arc::clone(&control));
        let view = JobView::new(&order);
        let began = thread::Builder::new()
            .name("rook-job".into())
            .spawn(move || inner.work(&order, &its_control));
        began.map_err(|error| format!("the job can't begin: {error}"))?;
        *now = Some(Current { view, control });
        Ok(())
    }

    /// Pauses the job, or has it go on. What is being done goes on to its end.
    pub fn pause(&self, is_paused: bool) {
        self.inner.change(|now| {
            match is_paused {
                true => now.control.pause(),
                false => now.control.go_on(),
            }
            now.view.is_paused = is_paused;
        });
    }

    /// Ends the job. What it has kept so far stays on its branch.
    pub fn stop(&self) {
        self.inner.change(|now| {
            now.control.stop();
            now.view.is_stopped = true;
        });
    }
}

/// Refuses an order that can't become a job.
fn check(order: &Order) -> Result<(), String> {
    if order.asked.trim().is_empty() {
        return Err("say what the job is first".into());
    }
    if order.asked.len() > MAX_ASKED {
        let limit = MAX_ASKED / 1024;
        return Err(format!(
            "the job's text is too long; it can have {limit} KiB"
        ));
    }
    let coders = &order.models.coders;
    if coders.is_empty() || coders.len() > MAX_CODERS {
        return Err(format!("choose between one and {MAX_CODERS} coders"));
    }
    let names: HashSet<_> = coders.iter().map(|coder| &coder.model).collect();
    if names.len() < coders.len() {
        return Err("a model can be a coder only once".into());
    }
    Ok(())
}

impl JobView {
    fn new(order: &Order) -> JobView {
        JobView {
            project: order.project.clone(),
            asked: order.asked.clone(),
            phase: Phase::Planning,
            is_paused: false,
            is_stopped: false,
            branch: None,
            tasks: Vec::new(),
            lost: Vec::new(),
            left: None,
        }
    }

    fn runs(&self) -> bool {
        matches!(self.phase, Phase::Planning | Phase::Working)
    }
}

impl Inner {
    /// A lock that a thread which panicked can't take from the others.
    fn lock(&self) -> MutexGuard<'_, Option<Current>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the job that runs, and tells the window. Told under the lock, so
    /// that the window hears of the changes in their order.
    fn change(&self, change: impl FnOnce(&mut Current)) {
        let mut now = self.lock();
        if let Some(now) = now.as_mut().filter(|now| now.view.runs()) {
            change(now);
            (self.desk.tell)(&now.view);
        }
    }

    /// The whole job, on its own thread.
    fn work(&self, order: &Order, control: &Control) {
        let done = catch_unwind(AssertUnwindSafe(|| self.do_job(order, control)));
        let done = done.unwrap_or_else(|_| Err("Rook made a mistake".into()));
        self.change(|now| {
            now.view.phase = match done {
                Ok(()) => Phase::Ended,
                // What a stop broke off is no failure.
                Err(_) if control.is_stopped() => Phase::Ended,
                Err(why) => Phase::Failed { why },
            }
        });
    }

    /// Makes the job's branch and copies, and tidies them up again whatever
    /// comes of the job.
    fn do_job(&self, order: &Order, control: &Control) -> Result<(), String> {
        let git = (self.desk.git)()?;
        let place = crew::place(&self.desk.agents.var).ok_or("Rook finds no cache folder")?;
        Copies::sweep(&git, &order.repo, &place);
        let copies = Copies::begin(&git, &order.repo, &place, &name());
        let copies = copies.map_err(|error| error.to_string())?;
        let done = self.plan_and_run(order, control, &git, &copies);
        let left = copies.finish(&git);
        self.change(|now| {
            now.view.branch = left.branch;
            now.view.left = left.folder.map(|folder| folder.display().to_string());
        });
        done
    }

    fn plan_and_run(
        &self,
        order: &Order,
        control: &Control,
        git: &Git,
        copies: &Copies,
    ) -> Result<(), String> {
        let (agents, models) = (&self.desk.agents, &order.models);
        let words = (self.desk.words)()?;
        // In the job's own copy, so that the manager sees what the coders will.
        let (manager, whole) = (&models.manager, copies.whole());
        let plan = crew::plan(agents, &words, manager, &whole, &order.asked, control);
        let plan = plan.map_err(|trouble| trouble.to_string())?;
        self.change(|now| {
            now.view.tasks = tasks(&plan);
            now.view.phase = Phase::Working;
        });
        let team = Team {
            desk: agents,
            git,
            copies,
            words: &words,
            reviewer: models.reviewer.clone(),
            taken: Mutex::default(),
        };
        let sources: Vec<_> = models.coders.iter().map(Source::from).collect();
        let end = job::run(&plan, &sources, &team, control, &|at, state| {
            self.change(|now| {
                now.view.tasks[at].state = state.clone();
                if let State::Done { .. } = state {
                    now.view.branch = Some(copies.branch().into());
                }
            });
        });
        self.change(|now| now.view.lost = end.lost);
        Ok(())
    }
}

impl From<&Coder> for Source {
    fn from(coder: &Coder) -> Source {
        Source {
            name: coder.model.clone(),
            suits: coder.suits,
        }
    }
}

fn tasks(plan: &Plan) -> Vec<TaskView> {
    let view = |task: &super::plan::Task| TaskView {
        name: task.name.clone(),
        change: task.brief.change.clone(),
        files: task.brief.files.clone(),
        state: State::Waiting,
    };
    plan.tasks.iter().map(view).collect()
}

/// A name that no earlier job has: jobs run one at a time.
fn name() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    format!("job-{}", now.unwrap_or_default().as_millis())
}

#[cfg(test)]
mod tests;
