//! Repositories, pull requests and their checks as Forgejo and GitHub show
//! them, in one form for both, and the opening and merging of pull requests
//! (`forge/write.rs`). `forgejo-api` and `gh` keep the sign-ins; Rook sees no
//! token. See docs/rook-git.md.
//!
//! Everything a `Text` holds was written by others: show it as plain text, and
//! never use it in a command or as the name of a host or repository.

mod answer;
pub mod browser;
pub mod commands;
mod question;
pub mod view;
mod write;

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::forgejo::{Failure, Trouble};
use super::host_api::{self, NoAnswer, host_name};
use super::hosts::{Address, Host, is_github, path_on_server};
use super::read::is_whole_id;
use super::rule::Side;
use super::run::{Deadline, Git};
use answer::{Page, one_line};
use question::Question;

/// How many pages of a list are read. A longer list says that it isn't whole.
const MAX_PAGES: usize = 40;

/// The same for closed pull requests: only the newest are of use.
const CLOSED_PAGES: usize = 2;

/// GitHub lists no more commits of one pull request, and doesn't say so.
const GITHUB_COMMITS: usize = 250;

/// How many characters of an error are shown.
const WHY: usize = 300;

/// One host, for questions that share a time limit and a cancel.
pub struct Forge<'a> {
    git: &'a Git,
    side: Side,
    within: &'a Deadline,
}

/// A repository on a host, as `owner/name`. It holds nothing but letters,
/// digits, `-`, `_` and `.`, so it can't lead elsewhere in a path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RepoName {
    owner: String,
    name: String,
}

/// The whole ID of a commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CommitId(String);

/// Untrusted text, with control characters and those that reorder text written
/// as escapes. So it may differ from the original, also when it isn't `cut`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Text {
    pub text: String,
    /// The rest was left out.
    pub cut: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct List<T> {
    pub items: Vec<T>,
    /// False: there may be more than Rook read.
    pub whole: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Repository {
    pub name: RepoName,
    pub description: Text,
    pub private: bool,
    /// Its addresses for a clone. None if the host gives none that leads to
    /// this repository.
    pub ssh: Option<String>,
    pub https: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Open,
    /// Closed or merged.
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PullState {
    Open,
    Closed,
    Merged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Pull {
    pub number: u64,
    pub title: Text,
    pub description: Text,
    /// None for a deleted account.
    pub author: Option<Text>,
    /// The branch to be merged. With `from_fork`, a branch of that name in
    /// this repository is another one.
    pub source: Text,
    pub from_fork: bool,
    pub target: Text,
    /// The commit all of this is about. An open one always has it.
    pub head: Option<CommitId>,
    pub state: PullState,
    pub draft: bool,
    /// What the host says now. None: it is not open, or the host has not said.
    /// GitHub says it only for a single pull request, and only once it has
    /// worked it out.
    pub mergeable: Option<bool>,
    /// Its page on the host, for the browser.
    pub page: Option<String>,
    /// The two branches' names exactly as the host wrote them, to compare and
    /// never to show.
    #[serde(skip)]
    pub(super) exact_source: String,
    #[serde(skip)]
    pub(super) exact_target: String,
    /// `owner/name` of the repository it is in, in lower case.
    #[serde(skip)]
    pub(super) repository: String,
    /// GitHub's `mergeable_state`, which it gives only for a single one.
    #[serde(skip)]
    pub(super) merge_state: Option<String>,
}

/// A way to merge a pull request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// A merge commit.
    Merge,
    /// All commits joined into one.
    Squash,
    Rebase,
    /// Forgejo's rebase followed by a merge commit.
    RebaseMerge,
    /// Forgejo's, without a new commit.
    FastForward,
}

/// What a repository says about merging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merging {
    /// Only those it allows.
    pub methods: Vec<Method>,
    pub default_branch: String,
    /// The host deletes a merged branch by itself. GitHub only: Rook tells
    /// Forgejo to keep it.
    pub deletes_branch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub id: CommitId,
    pub title: Text,
    pub author: Option<Text>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Passed,
    Failed,
    /// Or waiting to start.
    Running,
    /// Skipped, or neither good nor bad.
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: Text,
    pub state: CheckState,
    /// The host's own word for it, such as `timed_out`.
    pub word: String,
}

/// All checks of a commit in one word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Overall {
    /// At least one passed, and the others passed or were skipped.
    Passed,
    /// At least one failed; others may still be running.
    Failed,
    Running,
    /// All were skipped.
    Skipped,
    /// Nothing has reported yet, or nothing ever will.
    NoneReported,
    /// Rook did not get to read them all, and those it read don't settle it.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Checks {
    /// The commit they are about.
    pub commit: CommitId,
    pub overall: Overall,
    pub checks: List<Check>,
}

impl RepoName {
    /// The repository an address of a remote names on `side`. None if it is on
    /// another host, or if Rook can't read the name for certain.
    pub fn of(side: Side, address: &Address) -> Option<RepoName> {
        if address.lfs || !is_on(side, &address.host) {
            return None;
        }
        RepoName::in_address(side, &address.shown)
    }

    /// Without the owner, such as for the folder of a clone.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Reads `owner/name`.
    fn parse(text: &str) -> Option<RepoName> {
        let (owner, name) = text.split_once('/')?;
        (is_plain(owner) && is_plain(name)).then(|| RepoName {
            owner: owner.into(),
            name: name.into(),
        })
    }

    fn in_address(side: Side, url: &str) -> Option<RepoName> {
        let path = path_on_server(url)?.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        // Forgejo itself may be in a folder of its server.
        match (side, path.rmatch_indices('/').nth(1)) {
            (Side::Forgejo, Some((folder_end, _))) => RepoName::parse(&path[folder_end + 1..]),
            _ => RepoName::parse(path),
        }
    }
}

impl fmt::Display for RepoName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

pub(super) fn is_plain(name: &str) -> bool {
    let is_allowed = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    !matches!(name, "" | "." | "..") && name.chars().all(is_allowed)
}

/// Whether a repository's address can be on `side`. For Forgejo the caller
/// knows its host names (`Rule`); here, GitHub is never Forgejo.
pub(super) fn is_on(side: Side, host: &Host) -> bool {
    let Host::Named(host) = host else {
        return false;
    };
    match side {
        Side::Forgejo => !is_github(host),
        Side::GitHub => host == "github.com" || host == "ssh.github.com",
    }
}

impl CommitId {
    pub fn parse(text: &str) -> Option<CommitId> {
        is_whole_id(text).then(|| CommitId(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CommitId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Checks {
    fn new(commit: CommitId, checks: List<Check>) -> Checks {
        let any = |state| checks.items.iter().any(|check| check.state == state);
        let overall = if any(CheckState::Failed) {
            Overall::Failed
        } else if any(CheckState::Running) {
            Overall::Running
        } else if !checks.whole {
            Overall::Unknown
        } else if any(CheckState::Passed) {
            Overall::Passed
        } else if any(CheckState::Skipped) {
            Overall::Skipped
        } else {
            Overall::NoneReported
        };
        Checks {
            commit,
            overall,
            checks,
        }
    }
}

impl<'a> Forge<'a> {
    pub fn new(git: &'a Git, side: Side, within: &'a Deadline) -> Forge<'a> {
        Forge { git, side, within }
    }

    /// Whether the host can be asked now. If not, the reason says what the
    /// owner does next.
    pub fn connection(&self) -> Result<(), Failure> {
        let answer = self.ask(Question::Connection, 1)?;
        self.usable(answer::connection(&answer, self.side))
    }

    /// Every repository the host lists for this account.
    pub fn repositories(&self) -> Result<List<Repository>, Failure> {
        self.pages(Question::Repositories, MAX_PAGES, |answer| {
            answer::repositories(answer, self.side)
        })
    }

    /// The newest first. Of the closed ones only the newest are read.
    pub fn pulls(&self, repo: &RepoName, which: Which) -> Result<List<Pull>, Failure> {
        let most = match which {
            Which::Open => MAX_PAGES,
            Which::Closed => CLOSED_PAGES,
        };
        self.pages(Question::Pulls(repo, which), most, |answer| {
            answer::pulls(answer, self.side)
        })
    }

    pub fn pull(&self, repo: &RepoName, number: u64) -> Result<Pull, Failure> {
        let answer = self.ask(Question::Pull(repo, number), 1)?;
        let pull = self.usable(answer::pull(&answer, self.side))?;
        if pull.number != number {
            return Err(self.unusable("it is about another pull request"));
        }
        Ok(pull)
    }

    /// Which merge methods the repository allows, and its default branch.
    pub fn merging(&self, repo: &RepoName) -> Result<Merging, Failure> {
        let answer = self.ask(Question::Repository(repo), 1)?;
        if self.side == Side::GitHub && answer::hides_merging(&answer) {
            let why = "GitHub shows how a repository is merged only to an account that may push to it, so merging it here needs push access.";
            return Err(Failure::new(Trouble::BadAnswer, why));
        }
        self.usable(answer::merging(&answer, self.side))
    }

    /// The commits of `pull`, the newest first. Fails if the pull request has
    /// another head than `pull` once they are read, or if the whole list lacks
    /// that head.
    pub fn commits(&self, repo: &RepoName, pull: &Pull) -> Result<List<Commit>, Failure> {
        let question = Question::PullCommits(repo, pull.number);
        let mut commits = self.pages(question, MAX_PAGES, answer::commits)?;
        if self.side == Side::GitHub {
            // GitHub lists the oldest first.
            commits.items.reverse();
            commits.whole &= commits.items.len() < GITHUB_COMMITS;
        }
        if self.pull(repo, pull.number)?.head != pull.head {
            let why = "The pull request changed meanwhile. Read it again.";
            return Err(Failure::new(Trouble::BadAnswer, why));
        }
        let is_head = |commit: &Commit| pull.head.as_ref() == Some(&commit.id);
        let should_hold_head = commits.whole && !commits.items.is_empty() && pull.head.is_some();
        if should_hold_head && !commits.items.iter().any(is_head) {
            let host = host_name(self.side);
            let why = format!(
                "{host}'s list of commits does not hold the newest one yet. Read it again in a moment."
            );
            return Err(Failure::new(Trouble::BadAnswer, why));
        }
        Ok(commits)
    }

    /// What has been reported about exactly this commit.
    pub fn checks(&self, repo: &RepoName, commit: &CommitId) -> Result<Checks, Failure> {
        let mut checks = self.pages(Question::Statuses(repo, commit), MAX_PAGES, |answer| {
            answer::statuses(answer, self.side, commit)
        })?;
        if self.side == Side::GitHub {
            let runs = self.pages(Question::CheckRuns(repo, commit), MAX_PAGES, |answer| {
                answer::check_runs(answer, commit)
            })?;
            checks.items.extend(runs.items);
            checks.whole &= runs.whole;
        }
        Ok(Checks::new(commit.clone(), checks))
    }

    /// Reads a list until a page is empty: a server may give fewer items than
    /// asked for on a full page. A page that fails, fails the whole list.
    fn pages<T>(
        &self,
        question: Question<'_>,
        most: usize,
        read: impl Fn(&Value) -> Result<Page<T>, String>,
    ) -> Result<List<T>, Failure> {
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        let mut total = 0;
        for page in 1..=most {
            let found = self.usable(read(&self.ask(question, page)?))?;
            total = total.max(found.total);
            if found.items.is_empty() {
                let whole = items.len() >= total;
                return Ok(List { items, whole });
            }
            for (id, item) in found.items {
                if seen.insert(id) {
                    items.push(item);
                }
            }
        }
        Ok(List {
            items,
            whole: false,
        })
    }

    fn ask(&self, question: Question<'_>, page: usize) -> Result<Value, Failure> {
        let path = question.path(self.side, page);
        let answer = host_api::get(self.git, self.side, &path, self.within)
            .map_err(|no| self.explain(question, &no))?;
        serde_json::from_slice(&answer)
            .map_err(|_| self.unusable("it is not JSON, or longer than Rook reads"))
    }

    fn usable<T>(&self, read: Result<T, String>) -> Result<T, Failure> {
        read.map_err(|why| self.unusable(&why))
    }

    fn unusable(&self, why: &str) -> Failure {
        let host = host_name(self.side);
        let why = format!(
            "{host}'s answer can't be used: {why}. Try again; if it stays, look at it on {host} in a browser."
        );
        Failure::new(Trouble::BadAnswer, why)
    }

    /// Says what is wrong and what the owner does next.
    fn explain(&self, question: Question<'_>, no: &NoAnswer) -> Failure {
        if no.kind == Trouble::Stopped {
            return Failure::new(no.kind, &*no.why);
        }
        if let Some(why) = no.status.and_then(|s| self.not_there(question, s)) {
            return Failure::new(no.kind, why);
        }
        let next = match (no.kind, self.side) {
            (Trouble::NotInstalled, Side::Forgejo) => {
                "If it is missing, copy `agents/bin/forgejo-api` from the Zanmarchy repository to a folder on your PATH, such as `~/.local/bin`; its first lines say how to set it up."
            }
            (Trouble::NotInstalled, Side::GitHub) => {
                "If it is missing, install it with `sudo pacman -S github-cli`, then run `gh auth login`."
            }
            (Trouble::NotSetUp, _) => {
                "Set up `forgejo-api` in a terminal; its first lines say how."
            }
            (Trouble::NotSignedIn, Side::Forgejo) => {
                "Give `forgejo-api` a new token, in a terminal."
            }
            (Trouble::NotSignedIn, Side::GitHub) => "Run `gh auth login` in a terminal.",
            (Trouble::NoAnswer, _) => "Check the connection, then try again.",
            _ => "Try again in a while.",
        };
        // Part of it can come from the server.
        let why = one_line(&no.why, WHY).text;
        let why = why.trim_end_matches('.');
        Failure::new(no.kind, format!("{why}. {next}"))
    }

    /// What a status that says "not there" means for this question.
    fn not_there(&self, question: Question<'_>, status: u16) -> Option<String> {
        let host = host_name(self.side);
        Some(match (status, question, self.side) {
            (404, Question::Connection | Question::Repositories, Side::Forgejo) => {
                "Forgejo's API is not at the address set for `forgejo-api` (HTTP 404), so that address may be wrong. It is in `~/.config/forgejo/url`, or in the variable `FORGEJO_URL`.".into()
            }
            // Rook names the host itself, so there is no address to correct.
            (404, Question::Connection | Question::Repositories, Side::GitHub) => {
                "The answer to `gh` was that nothing is at GitHub's address (HTTP 404). Rook always asks github.com, so something in between may have answered, such as a proxy. Try `gh api user` in a terminal.".into()
            }
            (404, ..) => format!(
                "{host} shows this account no such repository, pull request or commit. Check that it still exists and that this account may see it."
            ),
            (422, Question::CheckRuns(repo, id) | Question::Statuses(repo, id), Side::GitHub) => {
                format!("GitHub has no commit {id} in {repo}. Push it first, or read the pull request again.")
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests;
