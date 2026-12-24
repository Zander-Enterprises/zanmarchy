//! What the pull request page reads. Nothing here writes, and a host is asked
//! only when the page asks.

use std::sync::Arc;

use serde::Serialize;
use tauri::State as Held;

use super::super::forgejo::Failure;
use super::super::rule::Side;
use super::super::run::Deadline;
use super::super::screen::{Desk, Problem, Tools, off_main, shown};
use super::commands::{LIMIT, repository_on, standing_hurdle};
use super::{Checks, Commit, CommitId, Forge, List, Pull, PullState, RepoName, Which};

/// What a host answered, or why it gave nothing.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Asked<T> {
    Answer(T),
    Unavailable { problem: Failure },
}

#[derive(Debug, Serialize)]
pub struct Listing {
    pub open: List<Pull>,
    /// Closed and merged ones, the newest only.
    pub closed: List<Pull>,
}

/// One pull request. What could not be read is None, with the reason.
#[derive(Debug, Serialize)]
pub struct PullView {
    pub pull: Pull,
    /// Why Rook would not merge it as it is.
    pub hurdle: Option<&'static str>,
    pub commits: Option<List<Commit>>,
    pub commits_problem: Option<String>,
    pub checks: Option<Checks>,
    pub checks_problem: Option<String>,
}

impl<T> From<Result<T, Failure>> for Asked<T> {
    fn from(answer: Result<T, Failure>) -> Asked<T> {
        match answer {
            Ok(answer) => Asked::Answer(answer),
            Err(problem) => Asked::Unavailable { problem },
        }
    }
}

/// Asks about the repository that the folder's remote on `side` leads to.
fn ask<T>(
    tools: &Tools,
    repository: &str,
    side: Side,
    question: impl FnOnce(&Forge<'_>, &RepoName) -> Result<T, Failure>,
) -> Result<Asked<T>, Problem> {
    let folder = tools.repository(repository)?;
    let within = Deadline::new(LIMIT, None);
    let repo = repository_on(tools, &folder, side, &within)?;
    let forge = Forge::new(&tools.git, side, &within);
    Ok(question(&forge, &repo).into())
}

fn listing(forge: &Forge<'_>, repo: &RepoName) -> Result<Listing, Failure> {
    let open = forge.pulls(repo, Which::Open)?;
    let closed = forge.pulls(repo, Which::Closed)?;
    Ok(Listing { open, closed })
}

fn pull_view(
    forge: &Forge<'_>,
    repo: &RepoName,
    side: Side,
    number: u64,
) -> Result<PullView, Failure> {
    let pull = forge.pull(repo, number)?;
    let is_open = pull.state == PullState::Open;
    let hurdle = is_open.then(|| standing_hurdle(side, &pull)).flatten();
    let commits = forge.commits(repo, &pull);
    let checks = pull.head.as_ref().map(|head| forge.checks(repo, head));
    let (commits, commits_problem) = apart(Some(commits));
    let (checks, checks_problem) = apart(checks);
    Ok(PullView {
        pull,
        hurdle,
        commits,
        commits_problem,
        checks,
        checks_problem,
    })
}

/// An answer and a reason, of which there is at most one.
fn apart<T>(answer: Option<Result<T, Failure>>) -> (Option<T>, Option<String>) {
    match answer {
        Some(Ok(answer)) => (Some(answer), None),
        Some(Err(why)) => (None, Some(shown(why))),
        None => (None, None),
    }
}

/// The open and the newest closed pull requests.
#[tauri::command]
pub async fn git_pull_list(
    desk: Held<'_, Arc<Desk>>,
    repository: String,
    host: Side,
) -> Result<Asked<Listing>, Problem> {
    off_main(desk, move |tools| ask(tools, &repository, host, listing)).await
}

/// One pull request with its commits and checks.
#[tauri::command]
pub async fn git_pull_show(
    desk: Held<'_, Arc<Desk>>,
    repository: String,
    host: Side,
    number: u64,
) -> Result<Asked<PullView>, Problem> {
    off_main(desk, move |tools| {
        ask(tools, &repository, host, |forge, repo| {
            pull_view(forge, repo, host, number)
        })
    })
    .await
}

/// The checks of one commit, for the list.
#[tauri::command]
pub async fn git_pull_checks(
    desk: Held<'_, Arc<Desk>>,
    repository: String,
    host: Side,
    commit: String,
) -> Result<Asked<Checks>, Problem> {
    let commit = CommitId::parse(&commit);
    let commit = commit.ok_or_else(|| Problem::other("That is not a commit."))?;
    off_main(desk, move |tools| {
        ask(tools, &repository, host, |forge, repo| {
            forge.checks(repo, &commit)
        })
    })
    .await
}
