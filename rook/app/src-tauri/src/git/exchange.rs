//! The commands of the Git page's control for fetch, pull and push, and of its
//! branch menu. The next step, and what may be pushed, are worked out here and
//! never on the page. The rules are in docs/rook-git.md.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

use super::branch::{self, BranchError, Branches, Deleted, Place};
use super::changes;
use super::closing::{self, Closing};
use super::read::{Name, Reader};
use super::repos::{ASK_LIMIT, default_branch_now, noted_default};
use super::rule::{HostKind, Look, No, Outlook, Side, Why};
use super::run::{Cancel, Deadline, GitError};
use super::screen::{self, Desk, Problem, ProblemKind, Tools, off_main, shown};
use super::shared_run::{NoResult, SharedRun};
use super::status::{Distance, Operation, Status};
use super::switch::{self, SwitchError, Switched};
use super::sync::{
    Between, Progress, Pulled, Pushed, Rejected, Server, Shown, Source, SyncError, between_hosts,
    progress_of,
};
use super::works::{Work, stop_and_wait, take_off};
use super::worktrees::remove::{self, Asked, Removed};
use crate::chat::Chats;
use crate::confirm::{Confirmations, Question};

/// The event with the progress of a fetch, pull or push, and its end.
pub const SYNC_EVENT: &str = "rook://git-sync";

/// How long one look may take, without the reads that hang.
const LOOK_LIMIT: Duration = Duration::from_secs(30);

/// Where `promote` is on the server that Forgejo runs on.
const PROMOTE: &str = "~/apps/promote/promote";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    Fetch,
    Pull,
    /// Also a force-push.
    Push,
    /// Gets the facts for a question to the owner, and changes nothing.
    Ask,
}

/// What a `Work` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Task {
    Exchange(Side, Doing),
    /// Asks the servers about a branch before it is deleted.
    AskAboutBranch,
    ChangeBranches,
}

impl Task {
    fn is_exchange(self) -> bool {
        matches!(self, Task::Exchange(..))
    }

    /// A stop while branches change could leave the files half changed.
    fn can_stop(self) -> bool {
        self != Task::ChangeBranches
    }
}

/// How far a fetch, pull or push is. `doing` is None once it has ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Moving {
    pub repository: String,
    pub host: Side,
    pub doing: Option<Doing>,
    pub can_stop: bool,
    pub progress: Option<Progress>,
}

/// In Tauri's state: what is under way, and what Rook has to remember between
/// two steps of the owner.
pub struct Exchange {
    tell: Box<dyn Fn(Moving) + Send + Sync>,
    /// Makes an open view of this repository look again.
    refresh_view: Box<dyn Fn(&str) + Send + Sync>,
    confirmations: Confirmations,
    looks: Mutex<HashMap<Spot, Arc<SharedLook>>>,
    now: Mutex<Now>,
    ended: Condvar,
    pub(super) closing: Closing,
}

type SharedLook = SharedRun<Result<LookView, Problem>>;

/// A repository's ID and a host.
type Spot = (String, &'static str);

fn spot(repository: &str, side: Side) -> Spot {
    (repository.into(), side.word())
}

#[derive(Default)]
struct Now {
    count: u64,
    works: Vec<Work<Task>>,
    /// Fetched since Rook started, with nothing after it that the counts could
    /// miss, such as a push that was cut off.
    fresh: HashMap<Spot, Source>,
    refused: HashMap<Spot, Refusal>,
    /// The default branches of servers that this copy has not noted itself.
    defaults: HashMap<Spot, (Source, String)>,
    is_closing: bool,
}

impl Now {
    /// Not when the remote has another name or address by now.
    fn is_fresh(&self, place: &Spot, server: &Server<'_>) -> bool {
        self.fresh.get(place) == Some(&server.source())
    }

    /// The push that this server refused, if it was this one.
    fn refusal(&self, place: &Spot, server: &Server<'_>) -> Option<&Refusal> {
        let refused = self.refused.get(place);
        refused.filter(|refused| refused.source == server.source())
    }
}

/// A normal push that the server refused.
#[derive(Clone)]
struct Refusal {
    push: Rejected,
    /// The server that refused it.
    source: Source,
    never_forced: Option<String>,
}

/// Takes its `Work` off the list when it goes, also after a panic.
struct Working {
    all: Arc<Exchange>,
    number: u64,
    repository: String,
    task: Task,
    cancel: Cancel,
}

/// The one next step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    /// Nothing can be exchanged with this host.
    NoServer {
        reason: String,
    },
    NoCommits,
    /// Such as a merge or a rebase, which comes before everything else.
    Unfinished {
        operation: String,
    },
    /// HEAD is on no branch.
    NoBranch,
    /// Look at the server first: without that, no count is shown.
    Fetch,
    NothingToDo,
    /// `commits` is None when the server has no branch of this name yet.
    Push {
        commits: Option<u32>,
    },
    Pull {
        commits: u32,
    },
    BothSides {
        here: u32,
        there: u32,
        /// Why the push rule says no, also once they are merged.
        no_push: Option<String>,
    },
    /// There may be commits to push, but the push rule says no.
    NotAllowed {
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LookView {
    pub branch: Option<Name>,
    /// The page sends it and the branch back with a pull or push.
    pub commit: Option<String>,
    pub step: Step,
    /// With `BothSides`: the server's branch, for the merge view to merge.
    pub theirs: Option<Name>,
    /// The push starts with the one-time "GitHub only" question.
    pub asks_first: bool,
    /// In seconds since 1970.
    pub last_fetch: Option<i64>,
    /// Only after the server refused a normal push of just this commit.
    pub force: Option<ForceView>,
    pub promote: Option<Promote>,
    /// What runs in this repository now, also from another view of it.
    pub running: Option<Running>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ForceView {
    /// Why Rook never replaces this branch.
    pub never: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Running {
    pub host: Side,
    pub doing: Doing,
    pub can_stop: bool,
}

/// How far GitHub is behind Forgejo, for a repository that is on both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Promote {
    pub branch: Option<Name>,
    /// Both hosts were fetched since Rook started.
    pub is_fetched: bool,
    /// None before that, and when one of the two has no such branch.
    pub between: Option<Between>,
    pub forgejo_fetch: Option<i64>,
    pub github_fetch: Option<i64>,
    /// To run on the server. None when the repository's name is not plain.
    pub command: Option<String>,
}

/// What came of making a branch. It exists, whether the switch to it was
/// refused or not.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Created {
    Switched(Switched),
    NotSwitched(Problem),
}

/// `Question`, with how many commits are at stake.
#[derive(Debug, Serialize)]
pub struct QuestionView {
    pub description: String,
    pub token: String,
    pub lost: u64,
}

impl QuestionView {
    pub(super) fn new(question: Question, lost: u64) -> QuestionView {
        QuestionView {
            description: shown(question.description),
            token: question.token,
            lost,
        }
    }
}

impl From<SyncError> for Problem {
    fn from(error: SyncError) -> Problem {
        let kind = match &error {
            SyncError::Git(e) => Problem::from(e.clone()).kind,
            SyncError::ConfirmGitHubOnly => ProblemKind::ConfirmGithubOnly,
            SyncError::Unpushed(_) => ProblemKind::NotPushed,
            SyncError::NotPulled(why) => kind_of_switch(why),
            _ => ProblemKind::Other,
        };
        Problem::new(kind, shown(error))
    }
}

impl From<SwitchError> for Problem {
    fn from(error: SwitchError) -> Problem {
        Problem::new(kind_of_switch(&error), shown(error))
    }
}

impl From<BranchError> for Problem {
    fn from(error: BranchError) -> Problem {
        Problem::new(kind_of_branch(&error), shown(error))
    }
}

fn kind_of_switch(error: &SwitchError) -> ProblemKind {
    match error {
        SwitchError::Branch(e) => kind_of_branch(e),
        SwitchError::LocalChanges(_) | SwitchError::TooManyChanges => ProblemKind::LocalChanges,
        SwitchError::InTheWay(_) => ProblemKind::InTheWay,
        _ => ProblemKind::Other,
    }
}

fn kind_of_branch(error: &BranchError) -> ProblemKind {
    match error {
        BranchError::Git(e) => Problem::from(e.clone()).kind,
        _ => ProblemKind::Other,
    }
}

/// What the next step depends on.
struct Facts {
    has_commits: bool,
    unfinished: Option<Operation>,
    has_branch: bool,
    is_fresh: bool,
    /// The GitHub side of a repository that belongs to Forgejo.
    is_mirror: bool,
    /// Why a push is not allowed, by what is known now.
    no_push: Option<String>,
    /// None when the server has no branch of this name.
    distance: Option<Distance>,
}

fn next_step(facts: Facts) -> Step {
    if !facts.has_commits {
        return Step::NoCommits;
    }
    if let Some(operation) = facts.unfinished {
        return Step::Unfinished {
            operation: operation.to_string(),
        };
    }
    if !facts.has_branch {
        return Step::NoBranch;
    }
    if !facts.is_fresh {
        return Step::Fetch;
    }
    let commits = facts.distance.map(|distance| distance.ahead);
    let no_push = facts.no_push;
    let push = match no_push.clone() {
        None => Step::Push { commits },
        Some(reason) => Step::NotAllowed { reason },
    };
    if facts.is_mirror {
        return push;
    }
    let Some(Distance { ahead, behind }) = facts.distance else {
        return push;
    };
    match (ahead, behind) {
        (0, 0) => Step::NothingToDo,
        (_, 0) => push,
        (0, commits) => Step::Pull { commits },
        (here, there) => Step::BothSides {
            here,
            there,
            no_push,
        },
    }
}

fn is_mirror(look: &Look, side: Side) -> bool {
    side == Side::GitHub && look.kind == HostKind::ForgejoFirst
}

fn side_of(look: Look, side: Side) -> Outlook {
    match side {
        Side::Forgejo => look.forgejo,
        Side::GitHub => look.github,
    }
}

/// The name whose exact bytes in hex are `id`.
pub(super) fn name_of(id: &str) -> Result<Name, Problem> {
    let (pairs, rest) = id.as_bytes().as_chunks::<2>();
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let bytes: Option<Vec<u8>> = pairs
        .iter()
        .map(|&[high, low]| u8::try_from(digit(high)? * 16 + digit(low)?).ok())
        .collect();
    let bytes = bytes.filter(|bytes| rest.is_empty() && !bytes.is_empty());
    let bytes = bytes.ok_or(BranchError::NoSuchBranch)?;
    Ok(Name::new(&bytes))
}

/// What the owner copies. A name with other characters could mean something to
/// the shell.
fn promote_command(name: &str) -> Option<String> {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let is_safe = !name.is_empty() && !name.starts_with('-') && name.chars().all(is_plain);
    is_safe.then(|| format!("{PROMOTE} {name}"))
}

impl Exchange {
    fn new(
        tell: impl Fn(Moving) + Send + Sync + 'static,
        refresh_view: impl Fn(&str) + Send + Sync + 'static,
        closing: Closing,
    ) -> Exchange {
        Exchange {
            tell: Box::new(tell),
            refresh_view: Box::new(refresh_view),
            closing,
            confirmations: Confirmations::new(),
            looks: Mutex::default(),
            now: Mutex::default(),
            ended: Condvar::new(),
        }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next step, by what is known on this PC. It contacts no server.
    fn look(
        self: &Arc<Self>,
        tools: &Arc<Tools>,
        repository: &str,
        side: Side,
    ) -> Result<LookView, Problem> {
        let path = tools.repository(repository)?;
        let run = {
            let mut looks = self.looks.lock().unwrap_or_else(PoisonError::into_inner);
            let run = looks
                .entry(spot(repository, side))
                .or_insert_with(|| Arc::new(SharedRun::new(LOOK_LIMIT)));
            Arc::clone(run)
        };
        let (all, tools, repository) = (Arc::clone(self), Arc::clone(tools), repository.to_owned());
        let looked = run.run(move || all.look_now(&tools, &repository, &path, side));
        looked.unwrap_or_else(|no| {
            Err(Problem::other(match no {
                NoResult::StillRunning => {
                    "Rook is still reading this repository, and its folder may not be answering. Try again in a while."
                }
                NoResult::Panicked => "Rook made a mistake; try it again",
            }))
        })
    }

    fn look_now(
        &self,
        tools: &Tools,
        repository: &str,
        path: &Path,
        side: Side,
    ) -> Result<LookView, Problem> {
        let within = Deadline::new(LOOK_LIMIT, None);
        let look = tools.rule.look(&tools.git, path, &within)?;
        let reader = Reader::new(&tools.git, path);
        let status = reader.tracked_status()?;
        let promote = self.promote(tools, repository, &reader, &look)?;
        let running = self.running(repository);
        let is_mirror = is_mirror(&look, side);
        let push = side_of(look, side).push;
        let asks_first = matches!(push, Err(No::NotConfirmed));
        let mut view = LookView {
            branch: status.branch.clone(),
            commit: status.commit.clone(),
            step: Step::NoCommits,
            theirs: None,
            asks_first,
            last_fetch: None,
            force: None,
            promote,
            running,
        };
        let server = match Server::find(reader, &tools.rule, side) {
            Ok(server) => server,
            Err(why) => {
                view.step = Step::NoServer { reason: shown(why) };
                return Ok(view);
            }
        };
        let distance = match server.distance() {
            // The step says these before any distance.
            Err(SyncError::NoBranch | SyncError::NoCommits) => None,
            distance => distance?,
        };
        view.last_fetch = server.last_fetch();
        view.step = next_step(Facts {
            has_commits: status.commit.is_some(),
            unfinished: status.operation,
            has_branch: status.branch.is_some(),
            is_fresh: self.now().is_fresh(&spot(repository, side), &server),
            is_mirror,
            no_push: push.err().filter(|_| !asks_first).map(shown),
            distance,
        });
        if let (Step::BothSides { no_push, .. }, Some(branch)) = (&view.step, &status.branch) {
            view.theirs = Some(server.theirs(branch).short());
            if no_push.is_none() {
                view.force = self.force_view(&spot(repository, side), &server, &status);
            }
        }
        Ok(view)
    }

    fn running(&self, repository: &str) -> Option<Running> {
        let now = self.now();
        let mut works = now
            .works
            .iter()
            .filter(|work| work.repository == repository);
        works.find_map(|work| match work.task {
            Task::Exchange(host, doing) => Some(Running {
                host,
                doing,
                can_stop: work.cancel.is_some(),
            }),
            _ => None,
        })
    }

    /// Whether a push runs, in any repository.
    pub(super) fn is_pushing(&self) -> bool {
        let is_push = |work: &Work<Task>| matches!(work.task, Task::Exchange(_, Doing::Push));
        self.now().works.iter().any(is_push)
    }

    fn force_view(&self, place: &Spot, server: &Server<'_>, status: &Status) -> Option<ForceView> {
        let now = self.now();
        let refused = now.refusal(place, server)?;
        refused.push.still_holds(status).then(|| ForceView {
            never: refused.never_forced.clone(),
        })
    }

    /// None unless the repository belongs to Forgejo and has a GitHub remote.
    fn promote(
        &self,
        tools: &Tools,
        repository: &str,
        reader: &Reader<'_>,
        look: &Look,
    ) -> Result<Option<Promote>, Problem> {
        if !is_mirror(look, Side::GitHub) || look.github.remote.is_none() {
            return Ok(None);
        }
        let find = |side| match Server::find(*reader, &tools.rule, side) {
            Ok(server) => Ok(Some(server)),
            Err(SyncError::NoRemote(_) | SyncError::Unknown(_)) => Ok(None),
            Err(why) => Err(why),
        };
        let (Some(forgejo), Some(github)) = (find(Side::Forgejo)?, find(Side::GitHub)?) else {
            return Ok(None);
        };
        let place = spot(repository, Side::Forgejo);
        let branch = self.default_of(reader, &place, &forgejo);
        let branch = branch.map(|name| Name::new(name.as_bytes()));
        let is_fetched = {
            let now = self.now();
            now.is_fresh(&place, &forgejo) && now.is_fresh(&spot(repository, Side::GitHub), &github)
        };
        let between = match &branch {
            Some(branch) if is_fetched => between_hosts(reader, &tools.rule, branch)?,
            _ => None,
        };
        Ok(Some(Promote {
            branch,
            is_fetched,
            between,
            forgejo_fetch: forgejo.last_fetch(),
            github_fetch: github.last_fetch(),
            command: forgejo.repo_name().and_then(promote_command),
        }))
    }

    /// The server's default branch, as far as this PC knows.
    fn default_of(&self, reader: &Reader<'_>, place: &Spot, server: &Server<'_>) -> Option<String> {
        let asked = self.now().defaults.get(place).cloned();
        asked
            .filter(|(source, _)| *source == server.source())
            .map(|(_, name)| name)
            .or_else(|| noted_default(reader.git, reader.path, server.remote()))
    }

    /// Looks at what the host has. For the GitHub side of a repository that
    /// belongs to Forgejo it looks at both, to compare them.
    fn fetch(self: &Arc<Self>, tools: &Tools, repository: &str, side: Side) -> Result<(), Problem> {
        let path = tools.repository(repository)?;
        let working = self.begin(repository, Task::Exchange(side, Doing::Fetch))?;
        let within = Deadline::new(LOOK_LIMIT, Some(working.cancel.clone()));
        let look = tools.rule.look(&tools.git, &path, &within)?;
        self.fetch_one(tools, &working, &path, side)?;
        // A clone that still has to be converted has no Forgejo remote yet.
        if is_mirror(&look, side) && look.forgejo.remote.is_some() {
            self.fetch_one(tools, &working, &path, Side::Forgejo)?;
        }
        Ok(())
    }

    fn fetch_one(
        &self,
        tools: &Tools,
        working: &Working,
        path: &Path,
        side: Side,
    ) -> Result<(), Problem> {
        let report = |line: &str| working.report(line);
        let reader = Reader::new(&tools.git, path).cancel(&working.cancel);
        let server = Server::find(reader, &tools.rule, side)?.progress(&report);
        server.fetch()?;
        let place = spot(&working.repository, side);
        if self.default_of(&reader, &place, &server).is_none() {
            let within = Deadline::new(ASK_LIMIT, Some(working.cancel.clone()));
            let default = default_branch_now(&tools.git, path, server.remote(), &within);
            let mut now = self.now();
            now.defaults
                .extend(default.map(|name| (place.clone(), (server.source(), name))));
        }
        self.now().fresh.insert(place, server.source());
        Ok(())
    }

    /// Asks Forgejo again whether it has this repository, and refuses to pull
    /// GitHub's copy of one that it has. True if Forgejo gives no answer, but the
    /// owner has confirmed before that the repository is only on GitHub.
    fn is_unchecked(&self, tools: &Tools, working: &Working, path: &Path) -> Result<bool, Problem> {
        let limit = || Some(working.cancel.clone());
        // The failure is in the look after it, and an old answer says nothing
        // of now.
        let _ = tools
            .rule
            .refresh(&tools.git, &Deadline::new(ASK_LIMIT, limit()));
        if working.cancel.is_cancelled() {
            return Err(GitError::Cancelled.into());
        }
        let within = Deadline::new(LOOK_LIMIT, limit());
        let look = tools.rule.look(&tools.git, path, &within)?;
        if is_mirror(&look, Side::GitHub) {
            return Err(Problem::new(
                ProblemKind::Refused,
                "This repository belongs to Forgejo, so Rook pulls it only from there.",
            ));
        }
        let has_answer = !matches!(
            look.kind,
            HostKind::Unknown(Why::NeverReached | Why::NoAnswer(_))
        );
        if has_answer {
            return Ok(false);
        }
        if tools.rule.is_confirmed(&tools.git, path, &within)? {
            return Ok(true);
        }
        let message = format!(
            "{}. Rook therefore can't check now whether this repository is on Forgejo too, and pulled nothing: GitHub may have older commits. Pull again once Forgejo answers.",
            tools.rule.no_answer()
        );
        Err(Problem::new(ProblemKind::Refused, shown(message)))
    }

    /// `token` is the owner's yes to `ask_pull`. Without one, a pull from GitHub
    /// is refused with `ProblemKind::AskAgain` while Forgejo gives no answer.
    fn pull(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        side: Side,
        shown: &Shown,
        token: Option<&str>,
    ) -> Result<Pulled, Problem> {
        let path = tools.repository(repository)?;
        let working = self.begin(repository, Task::Exchange(side, Doing::Pull))?;
        let is_unchecked = side == Side::GitHub && self.is_unchecked(tools, &working, &path)?;
        let report = |line: &str| working.report(line);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        let server = Server::find(reader, &tools.rule, side)?.progress(&report);
        if is_unchecked {
            server.check_yes_to_pull(&self.confirmations, token, shown)?;
        }
        let pulled = server.pull(shown, || working.begin_files());
        // For these the fetch before them had worked.
        let has_fetched = matches!(
            pulled,
            Ok(_)
                | Err(SyncError::BothSides { .. }
                    | SyncError::NotAsShown
                    | SyncError::NotPulled(_)
                    | SyncError::NotOnServer(_)
                    | SyncError::MissingContent { .. })
        );
        if has_fetched {
            let place = spot(repository, side);
            self.now().fresh.insert(place, server.source());
        }
        Ok(pulled?)
    }

    fn ask_pull(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        side: Side,
        shown: &Shown,
    ) -> Result<QuestionView, Problem> {
        let path = tools.repository(repository)?;
        let working = self.begin(repository, Task::Exchange(side, Doing::Ask))?;
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        let server = Server::find(reader, &tools.rule, side)?;
        let question = server.ask_to_pull(&self.confirmations, shown)?;
        Ok(QuestionView::new(question, 0))
    }

    fn push(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        side: Side,
        shown: &Shown,
    ) -> Result<Pushed, Problem> {
        let path = tools.repository(repository)?;
        let working = self.begin(repository, Task::Exchange(side, Doing::Push))?;
        let report = |line: &str| working.report(line);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        let server = Server::find(reader, &tools.rule, side)?.progress(&report);
        let pushed = server.push(shown);
        let refused = match &pushed {
            Err(SyncError::Rejected(push)) => Some(Refusal {
                push: push.clone(),
                source: server.source(),
                never_forced: server.never_forced(push).map(screen::shown),
            }),
            _ => None,
        };
        let place = spot(repository, side);
        self.note_push(&place, &pushed);
        self.now()
            .refused
            .extend(refused.map(|refused| (place, refused)));
        Ok(pushed?)
    }

    /// What a push says about the server's branch, whether it was forced or not.
    fn note_push(&self, place: &Spot, pushed: &Result<Pushed, SyncError>) {
        let mut now = self.now();
        match pushed {
            Ok(_) => {
                now.refused.remove(place);
            }
            // The server has, or may have, something else than was last seen.
            Err(
                SyncError::Rejected(_)
                | SyncError::Moved
                | SyncError::FetchFirst
                | SyncError::MayHaveArrived(_)
                | SyncError::AddressesChanged(_),
            ) => {
                now.fresh.remove(place);
            }
            Err(_) => {}
        }
    }

    fn ask_force(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        side: Side,
    ) -> Result<QuestionView, Problem> {
        let path = tools.repository(repository)?;
        let working = self.begin(repository, Task::Exchange(side, Doing::Ask))?;
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        let server = Server::find(reader, &tools.rule, side)?;
        let refused = self.refused_push(&spot(repository, side), &server)?;
        let asked = server.ask_to_force(&self.confirmations, &refused)?;
        Ok(QuestionView::new(asked.question, asked.lost.into()))
    }

    fn force_push(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        side: Side,
        token: &str,
    ) -> Result<Pushed, Problem> {
        let path = tools.repository(repository)?;
        let working = self.begin(repository, Task::Exchange(side, Doing::Push))?;
        let report = |line: &str| working.report(line);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        let server = Server::find(reader, &tools.rule, side)?.progress(&report);
        let place = spot(repository, side);
        // The remote can have been changed in a terminal since the question.
        self.refused_push(&place, &server)?;
        let pushed = server.force_push(&self.confirmations, Some(token));
        self.note_push(&place, &pushed);
        Ok(pushed?)
    }

    /// The push that this server refused. A force-push is only for one, and only
    /// while the remote has the name and the address it had then.
    fn refused_push(&self, place: &Spot, server: &Server<'_>) -> Result<Rejected, SyncError> {
        let refused = self
            .now()
            .refusal(place, server)
            .map(|one| one.push.clone());
        refused.ok_or(SyncError::PushFirst)
    }

    fn branches(&self, tools: &Tools, repository: &str, side: Side) -> Result<Branches, Problem> {
        let path = tools.repository(repository)?;
        let reader = Reader::new(&tools.git, &path);
        let default = match Server::find(reader, &tools.rule, side) {
            Ok(server) => self.default_of(&reader, &spot(repository, side), &server),
            // The branches are here, whatever the remotes are.
            Err(_) => None,
        };
        Ok(branch::branches(&reader, default.as_deref())?)
    }

    fn switch(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        branch: &str,
    ) -> Result<Switched, Problem> {
        let path = tools.repository(repository)?;
        let name = name_of(branch)?;
        let _working = self.begin(repository, Task::ChangeBranches)?;
        Ok(switch::switch(&Reader::new(&tools.git, &path), &name)?)
    }

    /// Makes a branch and switches to it. `start` is a remote branch. None stands
    /// for the commit checked out.
    fn create(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        name: &str,
        start: Option<&str>,
    ) -> Result<Created, Problem> {
        let path = tools.repository(repository)?;
        let start = match start {
            Some(id) => Place::Remote(name_of(id)?),
            None => Place::Current,
        };
        let _working = self.begin(repository, Task::ChangeBranches)?;
        let reader = Reader::new(&tools.git, &path);
        branch::create(&reader, name, &start)?;
        Ok(match switch::switch(&reader, &Name::new(name.as_bytes())) {
            Ok(files) => Created::Switched(files),
            Err(why) => Created::NotSwitched(why.into()),
        })
    }

    fn ask_delete(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        branch: &str,
    ) -> Result<QuestionView, Problem> {
        let path = tools.repository(repository)?;
        let name = name_of(branch)?;
        let working = self.begin(repository, Task::AskAboutBranch)?;
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        let asked = branch::ask_to_delete(&reader, &self.confirmations, &name);
        // Stopped while a server was asked, which reads as "not known".
        if working.cancel.is_cancelled() {
            return Err(GitError::Cancelled.into());
        }
        let asked = asked?;
        Ok(QuestionView::new(asked.question, asked.only_here))
    }

    fn delete(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        branch: &str,
        token: &str,
    ) -> Result<Deleted, Problem> {
        let path = tools.repository(repository)?;
        let name = name_of(branch)?;
        let _working = self.begin(repository, Task::ChangeBranches)?;
        let reader = Reader::new(&tools.git, &path);
        Ok(branch::delete(
            &reader,
            &self.confirmations,
            Some(token),
            &name,
        )?)
    }

    fn ask_remove_worktree(
        self: &Arc<Self>,
        tools: &Tools,
        chats: &Chats,
        repository: &str,
    ) -> Result<Asked, Problem> {
        let tree = remove::tree_of(tools.home(), &tools.repository(repository)?)?;
        let _working = self.begin(repository, Task::ChangeBranches)?;
        remove::ask(&tools.git, &self.confirmations, chats, &tree)
    }

    fn remove_worktree(
        self: &Arc<Self>,
        tools: &Tools,
        chats: &Chats,
        repository: &str,
        token: &str,
    ) -> Result<Removed, Problem> {
        let tree = remove::tree_of(tools.home(), &tools.repository(repository)?)?;
        let _working = self.begin(repository, Task::ChangeBranches)?;
        remove::remove(&tools.git, &self.confirmations, chats, &tree, token)
    }

    /// Asks the fetch, pull or push in this repository to stop, or else the
    /// question to the servers before a branch is deleted. False if there is
    /// none, or if it can't be stopped any more. It signals only the Git that
    /// Rook started for it.
    fn stop(&self, repository: &str, is_exchange: bool) -> bool {
        let now = self.now();
        let mut works = now
            .works
            .iter()
            .filter(|work| work.repository == repository && work.task.is_exchange() == is_exchange);
        let cancel = works.find_map(|work| work.cancel.as_ref());
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
        cancel.is_some()
    }

    /// One exchange and one work on branches at a time. Between the two, and
    /// with other views, Git's own locks and `Git::hold` decide: a branch can be
    /// switched while a fetch runs.
    fn begin(self: &Arc<Self>, repository: &str, task: Task) -> Result<Working, Problem> {
        let mut now = self.now();
        if now.is_closing {
            return Err(Problem::other("Rook is closing, so nothing was done."));
        }
        let is_alike = |work: &Work<Task>| {
            work.repository == repository && work.task.is_exchange() == task.is_exchange()
        };
        if now.works.iter().any(is_alike) {
            return Err(GitError::Busy.into());
        }
        now.count += 1;
        let (number, cancel) = (now.count, Cancel::new());
        now.works.push(Work {
            number,
            repository: repository.into(),
            task,
            cancel: task.can_stop().then(|| cancel.clone()),
        });
        Ok(Working {
            all: Arc::clone(self),
            number,
            repository: repository.into(),
            task,
            cancel,
        })
    }

    /// Rook closes: stops every fetch, pull and push, and waits until Git has
    /// cleaned up, or it would leave a lock that keeps the owner's own Git out.
    /// A switch, and a pull that replaces files, are only waited for: stopped,
    /// they could leave files half changed.
    fn shut(&self) {
        let mut now = self.now();
        now.is_closing = true;
        stop_and_wait(now, &self.ended, |now| &now.works);
    }
}

impl Working {
    /// Tells the page of a line of Git's progress, and drops every other line.
    fn report(&self, line: &str) {
        if let Some(progress) = progress_of(line) {
            self.tell(true, true, Some(progress));
        }
    }

    /// For a pull that is about to replace files. From here on it can't be
    /// stopped. A stop that came before ends it.
    fn begin_files(&self) -> Result<(), GitError> {
        let mut now = self.all.now();
        // `stop` holds the same lock, so none is lost in between.
        if self.cancel.is_cancelled() {
            return Err(GitError::Cancelled);
        }
        let mut works = now.works.iter_mut();
        if let Some(work) = works.find(|work| work.number == self.number) {
            work.cancel = None;
        }
        drop(now);
        self.tell(true, false, None);
        Ok(())
    }

    /// Nothing for work on branches, which the page that began it waits for.
    fn tell(&self, is_running: bool, can_stop: bool, progress: Option<Progress>) {
        if let Task::Exchange(host, doing) = self.task {
            (self.all.tell)(Moving {
                repository: self.repository.clone(),
                host,
                doing: is_running.then_some(doing),
                can_stop,
                progress,
            });
        }
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        let mut now = self.all.now();
        take_off(&mut now.works, &self.all.ended, self.number);
        drop(now);
        // For a view that was opened while it ran.
        self.tell(false, false, None);
        // Its watch sees only what `git status` says, and a fetch can change
        // less than that. A refused action can have changed something too.
        (self.all.refresh_view)(&self.repository);
    }
}

/// Holds `Exchange` in Tauri's state, and ends its work when Rook closes.
pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    plugin_with(Closing::new(Instant::now))
}

fn plugin_with<R: tauri::Runtime>(closing: Closing) -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-git-exchange")
        .setup(|app, _| {
            let app_for_events: AppHandle<R> = app.clone();
            // Fails only while the window closes, when nobody looks.
            let tell = move |event: Moving| drop(app_for_events.emit(SYNC_EVENT, event));
            let app_for_views = app.clone();
            let refresh_view =
                move |repository: &str| changes::refresh_view(&app_for_views, repository);
            app.manage(Arc::new(Exchange::new(tell, refresh_view, closing)));
            Ok(())
        })
        .on_event(|app, event| {
            let Some(exchange) = app.try_state::<Arc<Exchange>>() else {
                return;
            };
            match event {
                RunEvent::WindowEvent { event, .. } => closing::ask_first(app, &exchange, event),
                RunEvent::Exit => exchange.shut(),
                _ => {}
            }
        })
        .build()
}

pub(super) type Held<'a> = State<'a, Arc<Exchange>>;

/// What the page sends back of its look: the branch's ID and the commit.
fn shown_as(branch: &str, commit: String) -> Result<Shown, Problem> {
    let branch = name_of(branch)?;
    Ok(Shown { branch, commit })
}

/// `Exchange::look`.
#[tauri::command]
pub async fn git_sync_look(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    host: Side,
) -> Result<LookView, Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| exchange.look(tools, &repository, host)).await
}

/// `Exchange::fetch`.
#[tauri::command]
pub async fn git_sync_fetch(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    host: Side,
) -> Result<(), Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| exchange.fetch(tools, &repository, host)).await
}

/// `Exchange::pull`.
#[tauri::command]
pub async fn git_sync_pull(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    host: Side,
    branch: String,
    commit: String,
    token: Option<String>,
) -> Result<Pulled, Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| {
        let shown = shown_as(&branch, commit)?;
        exchange.pull(tools, &repository, host, &shown, token.as_deref())
    })
    .await
}

/// `Exchange::ask_pull`.
#[tauri::command]
pub async fn git_sync_ask_pull(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    host: Side,
    branch: String,
    commit: String,
) -> Result<QuestionView, Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| {
        let shown = shown_as(&branch, commit)?;
        exchange.ask_pull(tools, &repository, host, &shown)
    })
    .await
}

/// `Exchange::push`.
#[tauri::command]
pub async fn git_sync_push(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    host: Side,
    branch: String,
    commit: String,
) -> Result<Pushed, Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| {
        let shown = shown_as(&branch, commit)?;
        exchange.push(tools, &repository, host, &shown)
    })
    .await
}

/// `Exchange::ask_force`.
#[tauri::command]
pub async fn git_sync_ask_force(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    host: Side,
) -> Result<QuestionView, Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| {
        exchange.ask_force(tools, &repository, host)
    })
    .await
}

/// `Exchange::force_push`.
#[tauri::command]
pub async fn git_sync_force_push(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    host: Side,
    token: String,
) -> Result<Pushed, Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| {
        exchange.force_push(tools, &repository, host, &token)
    })
    .await
}

/// `Exchange::stop`, for a fetch, pull or push.
#[tauri::command]
pub fn git_sync_stop(exchange: Held<'_>, repository: String) -> bool {
    exchange.stop(&repository, true)
}

/// `Exchange::branches`.
#[tauri::command]
pub async fn git_branches(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    host: Side,
) -> Result<Branches, Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| {
        exchange.branches(tools, &repository, host)
    })
    .await
}

/// `Exchange::switch`.
#[tauri::command]
pub async fn git_branch_switch(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    branch: String,
) -> Result<Switched, Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| {
        exchange.switch(tools, &repository, &branch)
    })
    .await
}

/// `Exchange::create`.
#[tauri::command]
pub async fn git_branch_create(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    name: String,
    start: Option<String>,
) -> Result<Created, Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| {
        exchange.create(tools, &repository, &name, start.as_deref())
    })
    .await
}

/// `Exchange::ask_delete`.
#[tauri::command]
pub async fn git_branch_ask_delete(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    branch: String,
) -> Result<QuestionView, Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| {
        exchange.ask_delete(tools, &repository, &branch)
    })
    .await
}

/// `Exchange::delete`.
#[tauri::command]
pub async fn git_branch_delete(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    repository: String,
    branch: String,
    token: String,
) -> Result<Deleted, Problem> {
    let exchange = Arc::clone(&exchange);
    off_main(desk, move |tools| {
        exchange.delete(tools, &repository, &branch, &token)
    })
    .await
}

/// `Exchange::ask_remove_worktree`.
#[tauri::command]
pub async fn git_worktree_ask_remove(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    chats: State<'_, Arc<Chats>>,
    repository: String,
) -> Result<Asked, Problem> {
    let (exchange, chats) = (Arc::clone(&exchange), Arc::clone(&chats));
    off_main(desk, move |tools| {
        exchange.ask_remove_worktree(tools, &chats, &repository)
    })
    .await
}

/// `Exchange::remove_worktree`.
#[tauri::command]
pub async fn git_worktree_remove(
    desk: State<'_, Arc<Desk>>,
    exchange: Held<'_>,
    chats: State<'_, Arc<Chats>>,
    repository: String,
    token: String,
) -> Result<Removed, Problem> {
    let (exchange, chats) = (Arc::clone(&exchange), Arc::clone(&chats));
    off_main(desk, move |tools| {
        exchange.remove_worktree(tools, &chats, &repository, &token)
    })
    .await
}

/// `Exchange::stop`, for the question before a branch is deleted.
#[tauri::command]
pub fn git_branch_stop(exchange: Held<'_>, repository: String) -> bool {
    exchange.stop(&repository, false)
}

#[cfg(test)]
mod tests;
