//! The Doctor page's backend: one line for each program Rook drives, from the
//! runtime's own status, Git's own findings and a look for each program's file.
//! It looks without running what it looks for, downloads and changes nothing,
//! and gives each check its own time limit and line.

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::State as Held;

use crate::git::forgejo::Trouble;
use crate::git::rule::Rule;
use crate::git::run::{Git, GitError};
use crate::git::screen::{Desk, ProblemKind};
use crate::git::{self, commit};
use crate::runtime::children::Name;
use crate::runtime::{Runtime, Service};

#[cfg(test)]
mod tests;

/// How long a runtime, Git or host check may take together with its own lookups.
const PROGRAM_LIMIT: Duration = Duration::from_secs(25);
/// How long a look at the search path may take.
const LOOKUP_LIMIT: Duration = Duration::from_secs(5);
/// How long Git's identity check may take.
const IDENTITY_LIMIT: Duration = Duration::from_secs(10);

/// One program the Doctor reports on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Program {
    Ollama,
    #[serde(rename = "opencode")]
    OpenCode,
    #[serde(rename = "comfyui")]
    ComfyUi,
    Git,
    Gh,
    #[serde(rename = "forgejo_api")]
    ForgejoApi,
    Claude,
    Codex,
    #[serde(rename = "clamav")]
    ClamAv,
}

/// What one program's check found. Strings that a program printed are never
/// part of it: only these states are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CheckState {
    /// A runtime that answers. `version` can come from the program.
    Running {
        version: String,
        started_by_rook: bool,
    },
    NotRunning,
    /// A runtime set for another machine; its address is left out.
    LeavesMachine,
    /// A runtime that could not be asked. What it said is left out.
    RuntimeError,
    /// Git is installed and knows a name and an email, or not.
    GitInstalled {
        version: String,
        name_set: bool,
        email_set: bool,
    },
    /// Git is installed but older than Rook needs.
    GitTooOld {
        version: String,
    },
    GitMissing,
    /// A host program has answered; or was never asked; or said what is wrong.
    Ready,
    NotAsked,
    NotInstalled,
    NotSetUp,
    NotSignedIn,
    NoAnswer,
    BadAnswer,
    Stopped,
    NotSaved,
    /// A simple program found on the search path.
    Installed,
    /// A simple program not found there.
    Absent,
    /// The check itself took too long.
    TimedOut,
    /// The check itself failed.
    Failed,
}

/// One line of the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub program: Program,
    pub state: CheckState,
}

/// A check runs on its own thread, so a hanging one holds up no other.
struct Job {
    programs: Vec<Program>,
    limit: Duration,
    work: Box<dyn FnOnce() -> Result<Vec<CheckState>, ()> + Send>,
}

fn one(
    program: Program,
    limit: Duration,
    work: impl FnOnce() -> CheckState + Send + 'static,
) -> Job {
    Job {
        programs: vec![program],
        limit,
        work: Box::new(move || Ok(vec![work()])),
    }
}

fn group(
    programs: Vec<Program>,
    limit: Duration,
    work: impl FnOnce() -> Result<Vec<CheckState>, ()> + Send + 'static,
) -> Job {
    Job {
        programs,
        limit,
        work: Box::new(work),
    }
}

/// Runs every check at the same time, waits no longer than each one's own
/// limit, and keeps the order the jobs were given.
fn run_jobs(jobs: Vec<Job>) -> Vec<Check> {
    let started = Instant::now();
    let mut waiting = Vec::with_capacity(jobs.len());
    for job in jobs {
        let Job {
            programs,
            limit,
            work,
        } = job;
        let count = programs.len();
        let (sender, answer) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("rook-doctor".into())
            .spawn(move || {
                let ran = catch_unwind(AssertUnwindSafe(work));
                let result = match ran {
                    Ok(Ok(states)) if states.len() == count => Ok(states),
                    _ => Err(()),
                };
                let _ = sender.send(result);
            });
        // A thread that could not start is its own line, like a failing check.
        waiting.push((programs, limit, spawned.is_ok().then_some(answer)));
    }

    let mut checks = Vec::new();
    for (programs, limit, answer) in waiting {
        let found = match answer {
            None => Err(CheckState::Failed),
            Some(answer) => match answer.recv_timeout(limit.saturating_sub(started.elapsed())) {
                Ok(Ok(states)) => Ok(states),
                Ok(Err(())) | Err(RecvTimeoutError::Disconnected) => Err(CheckState::Failed),
                Err(RecvTimeoutError::Timeout) => Err(CheckState::TimedOut),
            },
        };
        let states = found.unwrap_or_else(|state| vec![state; programs.len()]);
        for (program, state) in programs.into_iter().zip(states) {
            checks.push(Check { program, state });
        }
    }
    checks
}

/// What the runtime's own status says about a service, without the words a
/// program printed.
fn runtime_state(service: Service) -> CheckState {
    match service {
        Service::Running {
            version,
            started_by_rook,
        } => CheckState::Running {
            version,
            started_by_rook,
        },
        Service::NotRunning => CheckState::NotRunning,
        Service::LeavesMachine { .. } => CheckState::LeavesMachine,
        Service::Error { .. } => CheckState::RuntimeError,
    }
}

/// What Git's own `Trouble` means for the Doctor.
fn trouble_state(trouble: Trouble) -> CheckState {
    match trouble {
        Trouble::NotAsked => CheckState::NotAsked,
        Trouble::NotInstalled => CheckState::NotInstalled,
        Trouble::NotSetUp => CheckState::NotSetUp,
        Trouble::NotSignedIn => CheckState::NotSignedIn,
        Trouble::NoAnswer => CheckState::NoAnswer,
        Trouble::BadAnswer => CheckState::BadAnswer,
        Trouble::Stopped => CheckState::Stopped,
        Trouble::NotSaved => CheckState::NotSaved,
    }
}

/// Whether `program` is an executable file in one of the folders on `path`.
/// Nothing is run and no file is opened.
fn executable_on_path(program: &str, path: &OsStr) -> bool {
    std::env::split_paths(path).any(|folder| {
        if folder.as_os_str().is_empty() {
            return false;
        }
        let candidate = folder.join(program);
        let Ok(metadata) = std::fs::metadata(&candidate) else {
            return false;
        };
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    })
}

/// Rook's own search path, which `claude`, `gh` and the others are run from.
fn search_path() -> OsString {
    std::env::var_os("PATH").unwrap_or_default()
}

/// "Not asked" and "not running" say less than a program that is not there.
fn or_missing(state: CheckState, is_there: impl FnOnce() -> bool) -> CheckState {
    let says_little = matches!(state, CheckState::NotAsked | CheckState::NotRunning);
    if says_little && !is_there() {
        CheckState::NotInstalled
    } else {
        state
    }
}

/// Ollama, OpenCode and ComfyUI, in that order.
fn runtime_states(runtime: &Runtime) -> Vec<CheckState> {
    let status = runtime.status();
    [
        (Name::Ollama, status.ollama),
        (Name::OpenCode, status.opencode),
        (Name::ComfyUi, status.comfyui),
    ]
    .map(|(name, service)| or_missing(runtime_state(service), || runtime.has_program(name)))
    .into()
}

/// Git installed, its version and whether a name and an email are set.
fn installed_state(git: &Git, folder: &Path) -> CheckState {
    let version = git.version().to_string();
    match commit::identity_configured(git, folder, IDENTITY_LIMIT) {
        Ok((name_set, email_set)) => CheckState::GitInstalled {
            version,
            name_set,
            email_set,
        },
        Err(_) => CheckState::Failed,
    }
}

/// The state for a Git that `Git::find` could not deliver.
fn git_error_state(error: &GitError) -> CheckState {
    match error {
        GitError::Missing => CheckState::GitMissing,
        GitError::TooOld(version) => CheckState::GitTooOld {
            version: version.to_string(),
        },
        _ => CheckState::Failed,
    }
}

/// gh from what the Git part's newest read from GitHub found, or whether it is
/// on `path` at all.
fn github_state(last: Option<Result<(), Trouble>>, path: &OsStr) -> CheckState {
    let known = match last {
        None => CheckState::NotAsked,
        Some(Ok(())) => CheckState::Ready,
        Some(Err(trouble)) => trouble_state(trouble),
    };
    or_missing(known, || executable_on_path("gh", path))
}

/// forgejo-api from what the push rule knows of Forgejo.
fn rule_state(rule: &Rule) -> CheckState {
    match rule.forgejo() {
        (_, Some(failure)) => trouble_state(failure.kind),
        (true, None) => CheckState::Ready,
        (false, None) => CheckState::NotAsked,
    }
}

/// Asks no host. Opening the Git part's tools asks only for Git's version.
fn forgejo_state(desk: &Desk, path: &OsStr) -> CheckState {
    let known = match desk.tools() {
        Ok(tools) => rule_state(&tools.rule),
        // Without Git the Git part has asked no host.
        Err(problem) if problem.kind == ProblemKind::NoGit => CheckState::NotAsked,
        Err(_) => CheckState::Failed,
    };
    or_missing(known, || executable_on_path("forgejo-api", path))
}

/// Every program and how its state is found, with each check on its own.
fn jobs(runtime: Arc<Runtime>, desk: Arc<Desk>) -> Vec<Job> {
    let runtime_job = group(
        vec![Program::Ollama, Program::OpenCode, Program::ComfyUi],
        PROGRAM_LIMIT,
        move || Ok(runtime_states(&runtime)),
    );
    let git_job = one(Program::Git, PROGRAM_LIMIT, || match Git::find() {
        Ok(git) => installed_state(&git, Path::new("/")),
        Err(error) => git_error_state(&error),
    });
    let gh_job = one(Program::Gh, LOOKUP_LIMIT, || {
        github_state(git::github_last(), &search_path())
    });
    let forgejo_job = one(Program::ForgejoApi, PROGRAM_LIMIT, move || {
        forgejo_state(&desk, &search_path())
    });
    let simple = [
        (Program::Claude, "claude"),
        (Program::Codex, "codex"),
        (Program::ClamAv, "clamscan"),
    ]
    .map(|(program, name)| {
        one(program, LOOKUP_LIMIT, move || {
            if executable_on_path(name, &search_path()) {
                CheckState::Installed
            } else {
                CheckState::Absent
            }
        })
    });

    let mut all = vec![runtime_job, git_job, gh_job, forgejo_job];
    all.extend(simple);
    all
}

/// Every program Rook relies on, and how it stands now. It may wait, so it
/// runs off the main thread; a check that fails is one line, not the page.
#[tauri::command]
pub async fn doctor_check(
    runtime: Held<'_, Arc<Runtime>>,
    desk: Held<'_, Arc<Desk>>,
) -> Result<Vec<Check>, String> {
    let runtime = Arc::clone(&runtime);
    let desk = Arc::clone(&desk);
    tauri::async_runtime::spawn_blocking(move || run_jobs(jobs(runtime, desk)))
        .await
        .map_err(|_| "Rook could not run the checks".to_string())
}
