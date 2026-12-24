//! The commands for opening and merging pull requests. What may be written, and
//! what the owner is asked, is decided here; `write.rs` sends it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Emitter, Manager, Runtime, State as Held};

use super::super::confirm::{Action, Confirmations, Dangerous, Refused, State};
use super::super::exchange::name_of;
use super::super::host_api::host_name;
use super::super::read::Reader;
use super::super::rule::{No, Side, Write};
use super::super::run::Deadline;
use super::super::screen::{Desk, Problem, ProblemKind, Tools, off_main, shown};
use super::super::sync::{Server, Shown};
use super::write::{NewPull, NotDone, Target, repo_on};
use super::{
    CheckState, Checks, CommitId, Forge, Merging, Method, Overall, Pull, PullState, RepoName, Which,
};

/// How long Rook waits for one step: a push-rule check, a round of reads, the
/// write with its last look, or a look-up. A command has several, and each gets
/// its own.
pub(super) const LIMIT: Duration = Duration::from_secs(90);

/// How many characters both hosts take.
const TITLE_LIMIT: usize = 255;
const DESCRIPTION_LIMIT: usize = 65_536;

/// How many characters of another's name a question shows.
const NAME_SHOWN: usize = 100;
/// How many checks of one kind it names. The rest are counted.
const CHECKS_NAMED: usize = 10;

const NOT_OPENED: &str = "Nothing was opened";
const NOT_MERGED: &str = "Nothing was merged now";
const OUTDATED: &str = "a newer merge question was asked for this repository, so this one no longer counts. Ask again.";

/// Sent when a write has ended, for the question before closing.
pub const PULLS_EVENT: &str = "rook://git-pulls";

/// What is being sent to a host, which closing Rook would cut off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sending {
    Merge,
    Opening,
}

/// In Tauri's state.
#[derive(Default)]
pub struct Pulls {
    confirmations: Confirmations,
    /// One write at a time, so that two clicks never open or merge twice.
    writing: Mutex<()>,
    /// What the write under way is, from the owner's yes until it has ended.
    sending: Mutex<Option<Sending>>,
    /// Each folder's newest merge question. No older one counts.
    newest: Mutex<HashMap<PathBuf, Newest>>,
}

#[derive(Default)]
struct Newest {
    /// How many questions were asked for.
    number: u64,
    /// None when the newest got none: no method is chosen yet, or it failed.
    token: Option<String>,
}

/// The turn to write. What it is for is known while it lasts.
struct Turn<'a> {
    pulls: &'a Pulls,
    _writing: MutexGuard<'a, ()>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.pulls.sending_now() = None;
    }
}

/// A pull request the owner wants to open.
#[derive(Debug, Deserialize)]
pub struct Wanted {
    /// The current branch's ID and its commit, as the sync control shows them.
    pub branch: String,
    pub commit: String,
    /// The ID of a remote branch of that host, as the branch list shows it.
    pub target: String,
    pub title: String,
    pub description: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Opened {
    Opened {
        pull: Box<Pull>,
    },
    /// One is open for the branch, so no second one was made.
    Existing {
        pull: Box<Pull>,
    },
    /// The host gave no answer and lists none. Nothing was tried twice.
    Unknown {
        message: String,
    },
}

/// What a merge would do, and the token that a yes to it sends back.
#[derive(Debug, Serialize)]
pub struct MergeQuestion {
    pub pull: Pull,
    pub into_default: bool,
    /// The methods the repository allows.
    pub methods: Vec<Method>,
    /// The one this is about. None: the owner has to choose, and ask again.
    pub method: Option<Method>,
    /// None when they could not be read. `description` says why.
    pub checks: Option<Checks>,
    /// The host deletes the source branch by itself after the merge.
    pub deletes_branch: bool,
    pub description: String,
    pub token: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Merged {
    Merged {
        message: String,
    },
    /// Nobody knows yet. Nothing was tried twice.
    Unknown {
        message: String,
    },
}

/// What a merge question and the yes to it are about, read now.
struct Facts {
    side: Side,
    repo: RepoName,
    pull: Pull,
    head: CommitId,
    merging: Merging,
    checks: Result<Checks, String>,
}

impl Facts {
    /// Only for an open pull request of the repository the remote names.
    fn read(tools: &Tools, folder: &Path, side: Side, number: u64) -> Result<Facts, Problem> {
        let within = Deadline::new(LIMIT, None);
        let repo = repository_on(tools, folder, side, &within)?;
        let forge = Forge::new(&tools.git, side, &within);
        let pull = forge.pull(&repo, number).map_err(Problem::other)?;
        if pull.repository != repo.to_string().to_lowercase() {
            let host = host_name(side);
            return Err(Problem::other(format!(
                "{host} answers for a repository with another name than the one in the remote's address. If it was renamed, give the remote its new address."
            )));
        }
        still_open(&pull).map_err(Problem::other)?;
        let head = pull.head.clone();
        let head = head.ok_or_else(|| Problem::other("The host names no commit for it."))?;
        let merging = forge.merging(&repo).map_err(Problem::other)?;
        let checks = forge.checks(&repo, &head).map_err(shown);
        Ok(Facts {
            side,
            repo,
            pull,
            head,
            merging,
            checks,
        })
    }

    fn merges_into_default(&self) -> bool {
        self.pull.exact_target == self.merging.default_branch
    }

    /// Why the host is not to be asked to merge `pull`.
    fn hurdle(&self, pull: &Pull, method: Option<Method>) -> Option<&'static str> {
        if method.is_some_and(|method| !self.merging.methods.contains(&method)) {
            return Some("the repository does not allow that way of merging");
        }
        standing_hurdle(self.side, pull)
    }

    /// Why the pull request, read once more just before the merge goes out, is
    /// not to be merged after all. The hosts themselves compare only the commit.
    fn still_so(&self, now: &Pull, method: Method) -> Result<(), String> {
        still_open(now)?;
        let shown = State::new(&pull_parts(&self.pull));
        let now_parts = State::new(&pull_parts(now));
        let changed = shown.changed(&now_parts);
        if !changed.is_empty() {
            return Err(changed_since(&changed));
        }
        match self.hurdle(now, Some(method)) {
            Some(why) => Err(format!("{why}.")),
            None => Ok(()),
        }
    }

    /// Everything a yes is bound to. A refusal names the parts that changed.
    fn state(&self, method: Method) -> State {
        let [title, source, target, commit] = pull_parts(&self.pull);
        State::new(&[
            ("the host", self.side.word()),
            ("the repository", &self.repo.to_string()),
            ("the pull request", &self.pull.number.to_string()),
            title,
            source,
            target,
            (
                "the default branch",
                &self.merges_into_default().to_string(),
            ),
            ("the method", method.word()),
            commit,
            ("the checks", &self.checks_as_one()),
            (
                "what happens to the source branch",
                &self.merging.deletes_branch.to_string(),
            ),
        ])
    }

    /// The checks as one text, whatever order the host lists them in.
    fn checks_as_one(&self) -> String {
        let Ok(checks) = &self.checks else {
            return "not read".into();
        };
        let items = checks.checks.items.iter();
        let mut each: Vec<String> = items
            .map(|check| format!("{:?} {:?}", check.name.text, check.state))
            .collect();
        each.sort();
        // Their overall word follows from these.
        format!("{} {each:?}", checks.checks.whole)
    }

    /// The question, in lines. The title is anyone's text, so it comes last,
    /// on its own line, where it can't pass for the rest.
    fn describe(&self, method: Option<Method>) -> String {
        let source = quoted(&self.pull.source.text);
        let target = &quoted(&self.pull.target.text);
        let fork = if self.pull.from_fork { "a fork's " } else { "" };
        let mut lines = vec![
            format!(
                "Merge pull request #{} of {} on {}.",
                self.pull.number,
                self.repo,
                host_name(self.side),
            ),
            format!("Branch: {fork}{source} → {target}"),
        ];
        if self.merges_into_default() {
            lines.push(format!(
                "{target} is the default branch: this changes it for everyone, and may start a deployment."
            ));
        }
        lines.push(explained(method, target));
        lines.push(format!("Commit: {}", &self.head.as_str()[..12]));
        lines.push(checks_in_words(&self.checks));
        if self.merging.deletes_branch {
            lines.push("GitHub is set to delete the source branch after a merge.".into());
        }
        lines.push(format!("Its title: {}", self.pull.title.text));
        lines.join("\n")
    }
}

impl Pulls {
    fn turn(&self, sending: Sending) -> Turn<'_> {
        let writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        *self.sending_now() = Some(sending);
        Turn {
            pulls: self,
            _writing: writing,
        }
    }

    /// What is being sent to a host now.
    pub(in crate::git) fn sending(&self) -> Option<Sending> {
        *self.sending_now()
    }

    fn sending_now(&self) -> MutexGuard<'_, Option<Sending>> {
        self.sending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Opens a pull request from the current branch, which the server must
    /// have already. It never pushes.
    fn open(
        &self,
        tools: &Tools,
        repository: &str,
        side: Side,
        wanted: &Wanted,
    ) -> Result<Opened, Problem> {
        let title = wanted.title.trim();
        check_texts(title, &wanted.description)?;
        let folder = tools.repository(repository)?;
        // Held from the look for an open one until this one is sent.
        let _turn = self.turn(Sending::Opening);
        may_write(tools, &folder, side, NOT_OPENED)?;

        let shown = Shown {
            branch: name_of(&wanted.branch)?,
            commit: wanted.commit.clone(),
        };
        let server = Server::find(Reader::new(&tools.git, &folder), &tools.rule, side)?;
        let source = server.on_server(&shown)?;
        let source = std::str::from_utf8(source.bytes()).map_err(|_| {
            Problem::other("Nothing was opened: the branch's name is not readable text.")
        })?;
        let target = target_of(&server, side, &wanted.target)?;
        if target == source {
            let why = "Nothing was opened: choose another branch to merge into.";
            return Err(Problem::other(why));
        }

        let within = Deadline::new(LIMIT, None);
        let repo = repository_on(tools, &folder, side, &within)?;
        let found = find_open(tools, side, &repo, source);
        let found = found.map_err(|why| Problem::other(format!("{NOT_OPENED}: {why}")))?;
        if let Some(pull) = found {
            return Ok(Opened::Existing {
                pull: Box::new(pull),
            });
        }

        let new = NewPull {
            source,
            target: &target,
            title,
            description: &wanted.description,
        };
        let at = Target {
            rule: &tools.rule,
            folder: &folder,
            repo: &repo,
        };
        let within = Deadline::new(LIMIT, None);
        let forge = Forge::new(&tools.git, side, &within);
        match forge.open_pull(&at, &new) {
            Ok(pull) => Ok(Opened::Opened {
                pull: Box::new(pull),
            }),
            Err(NotDone::Unanswered(why)) => {
                let found = find_open(tools, side, &repo, source);
                Ok(after_lost_opening(found, host_name(side), &why))
            }
            // Someone else may have opened one in the meantime.
            Err(NotDone::Refused(why)) => match find_open(tools, side, &repo, source) {
                Ok(Some(pull)) => Ok(Opened::Existing {
                    pull: Box::new(pull),
                }),
                _ => Err(not_done(NOT_OPENED, NotDone::Refused(why))),
            },
            Err(no) => Err(not_done(NOT_OPENED, no)),
        }
    }

    /// Reads what a merge would do now, and asks the owner about exactly that.
    /// Every merge is asked about, into the default branch or not.
    fn ask_merge(
        &self,
        tools: &Tools,
        repository: &str,
        side: Side,
        number: u64,
        method: Option<Method>,
    ) -> Result<MergeQuestion, Problem> {
        let folder = tools.repository(repository)?;
        // First, so that no older question outlives this one, whatever comes of it.
        let asked = self.begin_question(&folder);
        may_write(tools, &folder, side, NOT_MERGED)?;
        let facts = Facts::read(tools, &folder, side, number).map_err(not_merged)?;
        let methods = facts.merging.methods.clone();
        if methods.is_empty() {
            let why = "this repository allows no way of merging.";
            return Err(Problem::other(format!("{NOT_MERGED}: {why}")));
        }
        let method = method.or_else(|| preselected(&methods, side));
        if let Some(why) = facts.hurdle(&facts.pull, method) {
            return Err(Problem::other(format!("{NOT_MERGED}: {why}.")));
        }
        let description = facts.describe(method);
        let keep = |method| {
            let state = facts.state(method);
            self.keep_question(&folder, asked, state, description.clone())
        };
        let token = method.map(keep).transpose()?;
        Ok(MergeQuestion {
            into_default: facts.merges_into_default(),
            methods,
            method,
            checks: facts.checks.clone().ok(),
            deletes_branch: facts.merging.deletes_branch,
            description,
            token,
            pull: facts.pull,
        })
    }

    /// Ends the folder's merge question, and gives the new one its number.
    fn begin_question(&self, folder: &Path) -> u64 {
        let mut all = self.newest();
        let newest = all.entry(folder.to_path_buf()).or_default();
        newest.number += 1;
        newest.token = None;
        self.confirmations.forget(folder, &merge_action());
        newest.number
    }

    /// The token of question `number`, unless a newer one was asked for while
    /// this one was read.
    fn keep_question(
        &self,
        folder: &Path,
        number: u64,
        state: State,
        description: String,
    ) -> Result<String, Problem> {
        let mut all = self.newest();
        let newest = all.get_mut(folder).filter(|newest| newest.number == number);
        let newest = newest.ok_or_else(|| {
            Problem::new(ProblemKind::AskAgain, format!("{NOT_MERGED}: {OUTDATED}"))
        })?;
        let question = self
            .confirmations
            .ask(folder, merge_action(), state, description);
        let token = question.map_err(Problem::other)?.token;
        newest.token = Some(token.clone());
        Ok(token)
    }

    /// Merges what the owner said yes to, if it is all still so.
    fn merge(
        &self,
        tools: &Tools,
        repository: &str,
        side: Side,
        number: u64,
        method: Method,
        token: &str,
    ) -> Result<Merged, Problem> {
        let folder = tools.repository(repository)?;
        let _turn = self.turn(Sending::Merge);
        let facts = Facts::read(tools, &folder, side, number).map_err(not_merged)?;
        self.confirmed(&folder, token, &facts.state(method))?;
        if let Some(why) = facts.hurdle(&facts.pull, Some(method)) {
            return Err(Problem::other(format!("{NOT_MERGED}: {why}.")));
        }

        let at = Target {
            rule: &tools.rule,
            folder: &folder,
            repo: &facts.repo,
        };
        let within = Deadline::new(LIMIT, None);
        let forge = Forge::new(&tools.git, side, &within);
        let still_so = |now: &Pull| facts.still_so(now, method);
        match forge.merge_pull(&at, number, method, &facts.head, &still_so) {
            Ok(()) => {
                let message = format!("Pull request #{number} is merged.");
                Ok(Merged::Merged { message })
            }
            Err(NotDone::Unanswered(why)) => Ok(after_lost_merge(tools, &facts, &why)),
            Err(NotDone::Refused(why)) => after_refused_merge(tools, &facts, &why),
            Err(no) => Err(not_done(NOT_MERGED, no)),
        }
    }

    /// Uses up the token. Any difference from what was asked about is named.
    fn confirmed(&self, folder: &Path, token: &str, now: &State) -> Result<(), Problem> {
        let asked = self.confirmations.state_of(token);
        let checked = self
            .confirmations
            .check(Some(token), folder, &merge_action(), now);
        checked.map_err(|refused| {
            let why = match (refused, &asked) {
                (Refused::StateChanged, Some(asked)) => changed_since(&asked.changed(now)),
                (Refused::Unknown, _) if self.is_outdated(folder, token) => OUTDATED.into(),
                _ => refused.to_string(),
            };
            Problem::new(ProblemKind::AskAgain, format!("{NOT_MERGED}: {why}"))
        })
    }

    fn newest(&self) -> MutexGuard<'_, HashMap<PathBuf, Newest>> {
        self.newest.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_outdated(&self, folder: &Path, token: &str) -> bool {
        self.newest()
            .get(folder)
            .is_some_and(|newest| newest.token.as_deref() != Some(token))
    }
}

/// One merge question at a time for a folder. What it is about is in its state.
fn merge_action() -> Action {
    Action {
        kind: Dangerous::MergePullRequest,
        target: "pull request".into(),
    }
}

/// Why there is nothing left to merge.
fn still_open(pull: &Pull) -> Result<(), String> {
    let is = match pull.state {
        PullState::Open => return Ok(()),
        PullState::Merged => "already merged",
        PullState::Closed => "closed",
    };
    Err(format!("Pull request #{} is {is}.", pull.number))
}

/// The parts of a yes that the pull request itself gives.
fn pull_parts(pull: &Pull) -> [(&'static str, &str); 4] {
    let commit = pull.head.as_ref().map_or("", CommitId::as_str);
    [
        ("its title", &pull.title.text),
        ("the source branch", &pull.exact_source),
        ("the target branch", &pull.exact_target),
        ("the commit", commit),
    ]
}

/// Another's name in quotes, so that it can't pass for Rook's own words: a run
/// of space, also of one that only looks like it, becomes one, and a long name
/// is cut.
fn quoted(name: &str) -> String {
    // Not space to Unicode, but drawn as it: an empty Braille cell and the fillers.
    let blank = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '\u{2800}' | '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}'
            )
    };
    let words: Vec<&str> = name.split(blank).filter(|word| !word.is_empty()).collect();
    let name = words.join(" ").replace(['“', '”'], "\"");
    let mut letters = name.chars();
    let kept: String = letters.by_ref().take(NAME_SHOWN).collect();
    let cut = if letters.next().is_some() { "…" } else { "" };
    format!("“{kept}{cut}”")
}

/// The method the question starts with.
fn preselected(methods: &[Method], side: Side) -> Option<Method> {
    if let &[only] = methods {
        return Some(only);
    }
    let squashes = side == Side::Forgejo && methods.contains(&Method::Squash);
    squashes.then_some(Method::Squash)
}

/// Why a host is not to be asked to merge `pull` as it stands.
pub(super) fn standing_hurdle(side: Side, pull: &Pull) -> Option<&'static str> {
    if pull.draft {
        return Some("it is a draft");
    }
    match side {
        Side::Forgejo => None,
        Side::GitHub => github_hurdle(pull.merge_state.as_deref()),
    }
}

/// GitHub lets an administrator's merge go past a branch's protection, so only
/// a state in which anyone may merge is passed on.
fn github_hurdle(state: Option<&str>) -> Option<&'static str> {
    match state {
        Some("clean" | "unstable" | "has_hooks") => None,
        Some("blocked") => Some("GitHub blocks it: a required check or review is missing"),
        Some("behind") => {
            Some("GitHub wants the target branch merged into the source branch first")
        }
        Some("dirty") => Some("it has conflicts with the target branch"),
        _ => Some(
            "GitHub has not said that it can be merged. Try again in a moment, or look at it on GitHub",
        ),
    }
}

/// What the method does to the target branch.
fn explained(method: Option<Method>, target: &str) -> String {
    match method {
        Some(Method::Merge) => format!(
            "With a merge commit: its commits are kept, and one more joins them to {target}."
        ),
        Some(Method::Squash) => format!("Squashed: all its commits become one on {target}."),
        Some(Method::Rebase) => {
            format!("Rebased: its commits are copied onto {target} one by one.")
        }
        Some(Method::RebaseMerge) => format!(
            "Rebased, with a merge commit: its commits are copied onto {target} one by one, followed by a merge commit."
        ),
        Some(Method::FastForward) => format!(
            "Fast-forwarded: {target} moves to its newest commit, and no new commit is made."
        ),
        None => "You still choose how to merge it.".into(),
    }
}

/// Everything but success is a warning.
fn checks_in_words(checks: &Result<Checks, String>) -> String {
    let checks = match checks {
        Ok(checks) => checks,
        Err(why) => {
            return format!(
                "Warning: Rook could not read the checks, so their result is not known. {why}"
            );
        }
    };
    let named = |state: CheckState| {
        let of = checks.checks.items.iter();
        let of = of.filter(|check| check.state == state);
        let mut names: Vec<String> = of.map(|check| quoted(&check.name.text)).collect();
        let more = names.len().saturating_sub(CHECKS_NAMED);
        names.truncate(CHECKS_NAMED);
        let names = names.join(", ");
        match more {
            0 => names,
            _ => format!("{names} and {more} more"),
        }
    };
    let skipped = named(CheckState::Skipped);
    let mut words: String = match checks.overall {
        Overall::Passed if skipped.is_empty() => "Checks: all passed.".into(),
        Overall::Passed => format!(
            "Warning: some checks were skipped, so they say nothing: {skipped}. The others passed."
        ),
        Overall::Failed => format!("Warning: checks failed: {}.", named(CheckState::Failed)),
        Overall::Running => "Warning: the checks are not finished.".into(),
        Overall::Skipped => "Warning: every check was skipped.".into(),
        Overall::NoneReported => "Warning: no check has reported on this commit.".into(),
        Overall::Unknown => "Warning: the result of the checks is not known.".into(),
    };
    let running = named(CheckState::Running);
    if !running.is_empty() {
        words += &format!(" Still running: {running}.");
    }
    if !checks.checks.whole {
        words += " Rook could not read all of them.";
    }
    words
}

fn check_texts(title: &str, description: &str) -> Result<(), Problem> {
    let why = if title.is_empty() {
        "a pull request needs a title"
    } else if title.chars().count() > TITLE_LIMIT {
        &format!("the title is longer than {TITLE_LIMIT} characters")
    } else if description.chars().count() > DESCRIPTION_LIMIT {
        &format!("the description is longer than {DESCRIPTION_LIMIT} characters")
    } else {
        return Ok(());
    };
    Err(Problem::other(format!("{NOT_OPENED}: {why}.")))
}

/// Asks the push rule before anything is read or asked. `Forge::send` asks it
/// again at the write itself.
fn may_write(tools: &Tools, folder: &Path, side: Side, nothing: &str) -> Result<(), Problem> {
    let within = Deadline::new(LIMIT, None);
    let write = Write::PullRequest(side);
    let may = tools.rule.check(&tools.git, folder, write, &within);
    may.map_err(|no| not_done(nothing, NotDone::Rule(no)))
}

pub(super) fn repository_on(
    tools: &Tools,
    folder: &Path,
    side: Side,
    within: &Deadline,
) -> Result<RepoName, Problem> {
    let repo = repo_on(&tools.git, &tools.rule, folder, side, within)?;
    repo.ok_or_else(|| {
        let host = host_name(side);
        Problem::other(format!(
            "This repository has no remote on {host} with an address that Rook can read."
        ))
    })
}

/// The name on the server of the branch the owner chose to merge into.
fn target_of(server: &Server<'_>, side: Side, listed: &str) -> Result<String, Problem> {
    let listed = name_of(listed).ok();
    let name = listed.as_ref().and_then(|listed| server.name_there(listed));
    let name = name.and_then(|name| std::str::from_utf8(name).ok());
    name.map(str::to_owned).ok_or_else(|| {
        let host = host_name(side);
        Problem::other(format!(
            "{NOT_OPENED}: choose a branch on {host} to merge into."
        ))
    })
}

/// The open pull request from this branch of this repository, into any branch.
fn find_open(
    tools: &Tools,
    side: Side,
    repo: &RepoName,
    branch: &str,
) -> Result<Option<Pull>, String> {
    let within = Deadline::new(LIMIT, None);
    let forge = Forge::new(&tools.git, side, &within);
    let open = forge.pulls(repo, Which::Open).map_err(shown)?;
    let mut pulls = open.items.into_iter();
    let found = pulls.find(|pull| !pull.from_fork && pull.exact_source == branch);
    if found.is_none() && !open.whole {
        return Err("there are too many open pull requests to check them all.".into());
    }
    Ok(found)
}

/// No answer to an opening: says what the host lists now.
fn after_lost_opening(found: Result<Option<Pull>, String>, host: &str, why: &str) -> Opened {
    let message = match found {
        Ok(Some(pull)) => {
            return Opened::Existing {
                pull: Box::new(pull),
            };
        }
        Ok(None) => format!(
            "{host} did not say whether it opened the pull request ({why}), and lists no open one for this branch yet. It may still appear. Rook did not try again: look again in a moment."
        ),
        Err(_) => format!(
            "{host} did not say whether it opened the pull request ({why}), so it may or may not be open. Rook did not try again: look on {host}."
        ),
    };
    Opened::Unknown {
        message: shown(message),
    }
}

/// The pull request as the host has it now.
fn look_up(tools: &Tools, facts: &Facts) -> Option<Pull> {
    let within = Deadline::new(LIMIT, None);
    let forge = Forge::new(&tools.git, facts.side, &within);
    forge.pull(&facts.repo, facts.pull.number).ok()
}

/// No answer to a merge: says what the host says now, and never tries again.
fn after_lost_merge(tools: &Tools, facts: &Facts, why: &str) -> Merged {
    let (host, number) = (host_name(facts.side), facts.pull.number);
    let lost = format!("{host} did not say whether it merged pull request #{number} ({why})");
    let message = match look_up(tools, facts).map(|pull| pull.state) {
        Some(PullState::Merged) => {
            let message = format!(
                "{host} says pull request #{number} is merged. Its answer to the merge was lost."
            );
            return Merged::Merged { message };
        }
        Some(PullState::Open) => format!(
            "{lost}. It says the pull request is still open, and may still be merging it. Rook did not try again: look again in a moment."
        ),
        Some(PullState::Closed) => format!(
            "{lost}. It says the pull request is closed. Rook did not try again: look at it on {host}."
        ),
        None => format!(
            "{lost}, so it may or may not be merged. Rook did not try again: look at it on {host}."
        ),
    };
    Merged::Unknown {
        message: shown(message),
    }
}

/// The host said no. Someone else may have merged it, or pushed to it.
fn after_refused_merge(tools: &Tools, facts: &Facts, why: &str) -> Result<Merged, Problem> {
    let now = look_up(tools, facts);
    if now
        .as_ref()
        .is_some_and(|pull| pull.state == PullState::Merged)
    {
        let (host, number) = (host_name(facts.side), facts.pull.number);
        let message = format!("{host} says pull request #{number} was merged already.");
        return Ok(Merged::Merged { message });
    }
    let has_moved = now.is_some_and(|pull| pull.head.as_ref() != Some(&facts.head));
    if has_moved {
        let message = format!(
            "{NOT_MERGED}: {why}. The branch has a new commit since you were asked. Check it and confirm again."
        );
        return Err(Problem::new(ProblemKind::AskAgain, message));
    }
    Err(Problem::other(format!("{NOT_MERGED}: {why}.")))
}

fn changed_since(parts: &[&str]) -> String {
    let parts = parts.join(", ");
    format!("since you were asked, this changed: {parts}. Check it and confirm again.")
}

fn not_merged(problem: Problem) -> Problem {
    Problem::new(problem.kind, format!("{NOT_MERGED}. {}", problem.message))
}

/// For a write that did not happen.
fn not_done(nothing: &str, no: NotDone) -> Problem {
    let (kind, why) = match no {
        NotDone::Rule(no) => {
            let kind = match no {
                No::NotConfirmed => ProblemKind::ConfirmGithubOnly,
                _ => ProblemKind::Refused,
            };
            (kind, no.to_string())
        }
        NotDone::Moved => {
            let why = "the remote leads to another repository than before. Look again.";
            (ProblemKind::AskAgain, why.into())
        }
        NotDone::Changed(why) => (ProblemKind::AskAgain, why),
        NotDone::NotSent(why) | NotDone::Refused(why) | NotDone::Unanswered(why) => {
            (ProblemKind::Other, why)
        }
    };
    Problem::new(kind, shown(format!("{nothing}: {why}")))
}

pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-git-pulls")
        .setup(|app, _| {
            app.manage(Arc::new(Pulls::default()));
            Ok(())
        })
        .build()
}

/// What closing Rook would cut off, for the question before it closes.
#[tauri::command]
pub fn git_pull_sending(pulls: Held<'_, Arc<Pulls>>) -> Option<Sending> {
    pulls.sending()
}

/// `Pulls::open`.
#[tauri::command]
pub async fn git_pull_open<R: Runtime>(
    app: AppHandle<R>,
    desk: Held<'_, Arc<Desk>>,
    pulls: Held<'_, Arc<Pulls>>,
    repository: String,
    host: Side,
    wanted: Wanted,
) -> Result<Opened, Problem> {
    let pulls = Arc::clone(&pulls);
    let opened = off_main(desk, move |tools| {
        pulls.open(tools, &repository, host, &wanted)
    })
    .await;
    // Fails only while the window closes, when nobody looks.
    let _ = app.emit(PULLS_EVENT, ());
    opened
}

/// `Pulls::ask_merge`.
#[tauri::command]
pub async fn git_pull_merge_ask(
    desk: Held<'_, Arc<Desk>>,
    pulls: Held<'_, Arc<Pulls>>,
    repository: String,
    host: Side,
    number: u64,
    method: Option<Method>,
) -> Result<MergeQuestion, Problem> {
    let pulls = Arc::clone(&pulls);
    off_main(desk, move |tools| {
        pulls.ask_merge(tools, &repository, host, number, method)
    })
    .await
}

/// `Pulls::merge`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn git_pull_merge<R: Runtime>(
    app: AppHandle<R>,
    desk: Held<'_, Arc<Desk>>,
    pulls: Held<'_, Arc<Pulls>>,
    repository: String,
    host: Side,
    number: u64,
    method: Method,
    token: String,
) -> Result<Merged, Problem> {
    let pulls = Arc::clone(&pulls);
    let merged = off_main(desk, move |tools| {
        pulls.merge(tools, &repository, host, number, method, &token)
    })
    .await;
    let _ = app.emit(PULLS_EVENT, ());
    merged
}

#[cfg(test)]
mod tests;
