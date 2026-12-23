//! What the clone dialog asks for: a host's repositories, a choice among them,
//! the clone and its stop. The page names a repository only by numbers of what
//! it was shown, never by a path or an address. See docs/rook-git.md.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use tauri::plugin::TauriPlugin;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

use super::super::changes::{self, Kept, keep, shown_as};
use super::super::forge::{Forge, List, RepoName, Repository, Text};
use super::super::forgejo::Failure;
use super::super::host_api::{github_clones_over_ssh, host_name};
use super::super::hosts::{self, Host, literal_host};
use super::super::rule::Side;
use super::super::run::{Cancel, Deadline};
use super::super::screen::{Desk, LOOK_AT_ONCE, Problem, ProblemKind, Tools, id_of, off_main};
use super::super::sync::{Progress, progress_of};
use super::super::works::{Work, stop_and_wait, take_off};
use super::{CloneError, Source, check, into_projects, shown_folder};

/// Carries the progress of the clone that is running.
pub const CLONE_EVENT: &str = "rook://git-clone";

/// How long a host may take to list its repositories.
const LIST_LIMIT: Duration = Duration::from_secs(60);

/// How long finding the listed repositories on this PC may take. One it leaves
/// no time for is not marked.
const LOOK_LIMIT: Duration = Duration::from_secs(20);

/// The repositories on this PC that a host lists, by `owner/name` in lower
/// case, each with its ID on the Git screen.
type Here = HashMap<String, String>;

#[derive(Debug, Serialize)]
pub struct EntryView {
    pub full_name: String,
    pub description: Text,
    pub private: bool,
    /// The ID of the repository on this PC that is this one.
    pub here: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Listed {
    Repositories {
        number: u64,
        repositories: Vec<EntryView>,
        /// False: the host may have more than Rook read.
        whole: bool,
    },
    Unavailable {
        problem: Failure,
    },
}

/// One way to have the chosen repository.
#[derive(Debug, Serialize)]
pub struct Offer {
    pub host: Side,
    pub full_name: String,
    /// The folder a clone would make.
    pub target: String,
    pub here: Option<String>,
    /// Why it can't be cloned.
    pub refused: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Choice {
    /// What `git_clone_start` takes, with the host of the offer.
    pub number: u64,
    /// Forgejo's first, when it has the chosen GitHub repository too.
    pub offers: Vec<Offer>,
    /// Why Rook can't tell whether Forgejo has it too.
    pub unsure: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Done {
    pub repository: String,
    pub has_submodules: bool,
}

#[derive(Default)]
struct Now {
    count: u64,
    /// Each host's list as the page was shown it, at `side as usize`.
    lists: [Option<Kept<Vec<Repository>>>; 2],
    /// What the page was offered to clone.
    offered: Option<Kept<Vec<Source>>>,
    /// The number of the latest question about a choice.
    asked: u64,
    /// The clone under way, by the page's number for it. There is only ever one.
    works: Vec<Work<u64>>,
    /// The one the page stopped last, which may not have begun yet.
    stopped: Option<u64>,
    is_closing: bool,
}

/// In Tauri's state.
pub struct Clones {
    tell: Box<dyn Fn(Progress) + Send + Sync>,
    now: Mutex<Now>,
    ended: Condvar,
}

/// A clone under way, until it is dropped.
struct Working {
    all: Arc<Clones>,
    number: u64,
    cancel: Cancel,
}

impl Drop for Working {
    fn drop(&mut self) {
        take_off(&mut self.all.now().works, &self.all.ended, self.number);
    }
}

impl Clones {
    fn new(tell: impl Fn(Progress) + Send + Sync + 'static) -> Clones {
        Clones {
            tell: Box::new(tell),
            now: Mutex::default(),
            ended: Condvar::new(),
        }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The repositories of `side`, or why it can't be asked now.
    fn list(&self, tools: &Tools, side: Side) -> Result<Listed, Problem> {
        let list = match ask(tools, side) {
            Ok(list) => list,
            Err(problem) => return Ok(Listed::Unavailable { problem }),
        };
        let here = on_this_pc(tools, side, &list.items)?;
        let repositories = list.items.iter().map(|repo| EntryView {
            full_name: repo.name.to_string(),
            description: repo.description.clone(),
            private: repo.private,
            here: here.get(&named(&repo.name)).cloned(),
        });
        let repositories = repositories.collect();
        let now = &mut *self.now();
        let number = keep(&mut now.count, &mut now.lists[side as usize], list.items);
        Ok(Listed::Repositories {
            number,
            repositories,
            whole: list.whole,
        })
    }

    /// What can be done with the repository at `index` of the list `number`.
    fn choose(
        &self,
        tools: &Tools,
        side: Side,
        number: u64,
        index: usize,
    ) -> Result<Choice, Problem> {
        let (asked, repo) = {
            let now = &mut *self.now();
            let list = shown_as(now.lists[side as usize].as_ref(), number)?;
            let repo = list.get(index).cloned().ok_or_else(changes::stale)?;
            now.asked += 1;
            (now.asked, repo)
        };
        let mut found = Vec::new();
        let mut unsure = None;
        // Forgejo first.
        if side == Side::GitHub {
            match forgejo_twin(tools, &repo.name) {
                Ok(twin) => found.extend(twin.map(|twin| (Side::Forgejo, twin))),
                Err(why) => unsure = Some(why),
            }
        }
        found.push((side, repo));
        let mut offers = Vec::new();
        let mut sources = Vec::new();
        for (side, repo) in &found {
            let (offer, source) = offer_of(tools, *side, repo)?;
            offers.push(offer);
            sources.extend(source);
        }
        let now = &mut *self.now();
        // The page asked about another one meanwhile, and that offer must stay good.
        if asked != now.asked {
            return Err(changes::stale());
        }
        let number = keep(&mut now.count, &mut now.offered, sources);
        Ok(Choice {
            number,
            offers,
            unsure,
        })
    }

    fn begin(self: &Arc<Self>, attempt: u64) -> Result<Working, Problem> {
        let mut now = self.now();
        if now.is_closing {
            return Err(Problem::other("Rook is closing, so nothing was done."));
        }
        if !now.works.is_empty() {
            let why = "Rook is still cloning another repository. Try again when that has ended.";
            return Err(Problem::other(why));
        }
        if now.stopped == Some(attempt) {
            return Err(problem(CloneError::Stopped));
        }
        now.count += 1;
        let (number, cancel) = (now.count, Cancel::new());
        now.works.push(Work {
            number,
            repository: String::new(),
            task: attempt,
            cancel: Some(cancel.clone()),
        });
        Ok(Working {
            all: Arc::clone(self),
            number,
            cancel,
        })
    }

    /// Clones what was offered under `number` for `host`.
    fn start(
        self: &Arc<Self>,
        tools: &Tools,
        number: u64,
        host: Side,
        attempt: u64,
    ) -> Result<Done, Problem> {
        let working = self.begin(attempt)?;
        let source = {
            let now = self.now();
            let offered = shown_as(now.offered.as_ref(), number)?;
            let found = offered.iter().find(|source| source.side == host);
            found.cloned().ok_or_else(changes::stale)?
        };
        let mut report = |line: &str| {
            if let Some(progress) = progress_of(line) {
                (self.tell)(progress);
            }
        };
        let cancel = &working.cancel;
        let cloned = into_projects(&tools.git, tools.home(), &source, cancel, &mut report)
            .map_err(problem)?;
        Ok(Done {
            repository: id_of(&cloned.path),
            has_submodules: cloned.has_submodules,
        })
    }

    /// Also before the clone has begun: a stop can overtake the start.
    fn stop(&self, attempt: u64) {
        let now = &mut *self.now();
        now.stopped = Some(attempt);
        for work in now.works.iter().filter(|work| work.task == attempt) {
            if let Some(cancel) = &work.cancel {
                cancel.cancel();
            }
        }
    }

    /// A page that loads again has forgotten the clone, so nobody could stop it.
    /// A start that the old page sent and that is still under way finds no offer.
    fn page_lost(&self) {
        let now = &mut *self.now();
        now.offered = None;
        for cancel in now.works.iter().filter_map(|work| work.cancel.as_ref()) {
            cancel.cancel();
        }
    }

    /// Rook closes: stops the clone, and waits until its folder is gone.
    fn shut(&self) {
        let mut now = self.now();
        now.is_closing = true;
        stop_and_wait(now, &self.ended, |now| &now.works);
    }
}

fn problem(error: CloneError) -> Problem {
    let is_stopped = match &error {
        CloneError::Left { why, .. } | CloneError::Lost { why, .. } => **why == CloneError::Stopped,
        why => *why == CloneError::Stopped,
    };
    let kind = if is_stopped {
        ProblemKind::Stopped
    } else {
        ProblemKind::Other
    };
    Problem::new(kind, error.to_string())
}

fn ask(tools: &Tools, side: Side) -> Result<List<Repository>, Failure> {
    let within = Deadline::new(LIST_LIMIT, None);
    Forge::new(&tools.git, side, &within).repositories()
}

/// The name as hosts compare it: without regard to case.
fn named(name: &RepoName) -> String {
    name.to_string().to_lowercase()
}

/// Forgejo's repository for GitHub's `name`, if it has one, or why Rook can't
/// tell.
fn forgejo_twin(tools: &Tools, name: &RepoName) -> Result<Option<Repository>, String> {
    let forgejo = ask(tools, Side::Forgejo).map_err(|failure| failure.why)?;
    match twin(&forgejo.items, name) {
        Some(found) => Ok(Some(found.clone())),
        None if !forgejo.whole => Err("Forgejo has more repositories than Rook read.".into()),
        None => Ok(None),
    }
}

/// One way to have `repo` of `side`, and what a clone of it would be of.
fn offer_of(
    tools: &Tools,
    side: Side,
    repo: &Repository,
) -> Result<(Offer, Option<Source>), Problem> {
    let here = on_this_pc(tools, side, std::slice::from_ref(repo))?;
    let here = here.get(&named(&repo.name)).cloned();
    let source = source(tools, side, repo);
    let refused = match &source {
        _ if here.is_some() => None,
        Ok(source) => check(tools.home(), source).err().map(|no| no.to_string()),
        Err(why) => Some(why.clone()),
    };
    let offer = Offer {
        host: side,
        full_name: repo.name.to_string(),
        target: shown_folder(repo.name.name()),
        here,
        refused,
    };
    Ok((offer, source.ok()))
}

/// Forgejo's repository of the same name as GitHub's, as the push rule would
/// match them: the owner may differ. One with the same owner comes first.
fn twin<'a>(forgejo: &'a [Repository], github: &RepoName) -> Option<&'a Repository> {
    let same_owner = forgejo
        .iter()
        .find(|repo| named(&repo.name) == named(github));
    same_owner.or_else(|| {
        let mut found = forgejo.iter();
        found.find(|repo| repo.name.name().eq_ignore_ascii_case(github.name()))
    })
}

/// Where a clone of `repo` comes from: over SSH from Forgejo, and from GitHub
/// the way `gh` is set up on this PC.
fn source(tools: &Tools, side: Side, repo: &Repository) -> Result<Source, String> {
    let over_ssh = match side {
        Side::Forgejo => true,
        Side::GitHub => {
            let within = Deadline::new(LIST_LIMIT, None);
            github_clones_over_ssh(&tools.git, &within).map_err(|no| no.why)?
        }
    };
    let (url, kind) = if over_ssh {
        (&repo.ssh, "SSH")
    } else {
        (&repo.https, "HTTPS")
    };
    let host = host_name(side);
    let url = url
        .clone()
        .ok_or_else(|| format!("{host} gave no {kind} address for it, so Rook can't clone it."))?;
    Ok(Source {
        side,
        name: repo.name.name().into(),
        url,
    })
}

/// Which of `listed` are already on this PC, by where their remotes lead. A
/// folder of the same name alone does not count.
fn on_this_pc(tools: &Tools, side: Side, listed: &[Repository]) -> Result<Here, Problem> {
    let paths = tools.repositories()?;
    // Any host that is not GitHub could pass for Forgejo, so only its own.
    let mut forgejo: BTreeSet<String> = tools.rule.forgejo_hosts();
    let urls = listed.iter().flat_map(|repo| [&repo.ssh, &repo.https]);
    forgejo.extend(urls.flatten().filter_map(|url| match literal_host(url) {
        Host::Named(host) => Some(host),
        _ => None,
    }));
    let is_forgejo = |host: &Host| matches!(host, Host::Named(host) if forgejo.contains(host));
    let within = &Deadline::new(LOOK_LIMIT, None);
    let names = |path: &PathBuf| -> Vec<String> {
        let remotes = hosts::remotes(&tools.git, path, within).unwrap_or_default();
        let addresses = remotes.iter().flat_map(|remote| &remote.fetch);
        let there = addresses.filter(|a| side == Side::GitHub || is_forgejo(&a.host));
        there
            .filter_map(|address| RepoName::of(side, address))
            .map(|name| named(&name))
            .collect()
    };
    let names = &names;
    let mut here = Here::new();
    for some in paths.chunks(LOOK_AT_ONCE) {
        std::thread::scope(|scope| {
            let looks: Vec<_> = some.iter().map(|p| scope.spawn(move || names(p))).collect();
            for (path, look) in some.iter().zip(looks) {
                for name in look.join().unwrap_or_default() {
                    here.entry(name).or_insert_with(|| id_of(path));
                }
            }
        });
    }
    Ok(here)
}

/// A page that starts to load takes the place of the one that could stop the clone.
fn page_load<R: tauri::Runtime>(app: &impl Manager<R>, event: PageLoadEvent) {
    if event == PageLoadEvent::Started
        && let Some(clones) = app.try_state::<Arc<Clones>>()
    {
        clones.page_lost();
    }
}

/// Holds `Clones` in Tauri's state, and ends a clone when Rook closes or its
/// page loads again.
pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-git-clone")
        .setup(|app, _| {
            let app_for_events: AppHandle<R> = app.clone();
            // Fails only while the window closes, when nobody looks.
            let tell = move |progress| drop(app_for_events.emit(CLONE_EVENT, progress));
            app.manage(Arc::new(Clones::new(tell)));
            Ok(())
        })
        .on_page_load(|webview, payload| page_load(webview, payload.event()))
        .on_event(|app, event| {
            if let RunEvent::Exit = event
                && let Some(clones) = app.try_state::<Arc<Clones>>()
            {
                clones.shut();
            }
        })
        .build()
}

/// `Clones::list`.
#[tauri::command]
pub async fn git_clone_list(
    desk: State<'_, Arc<Desk>>,
    clones: State<'_, Arc<Clones>>,
    host: Side,
) -> Result<Listed, Problem> {
    let clones = Arc::clone(&clones);
    off_main(desk, move |tools| clones.list(tools, host)).await
}

/// `Clones::choose`.
#[tauri::command]
pub async fn git_clone_choose(
    desk: State<'_, Arc<Desk>>,
    clones: State<'_, Arc<Clones>>,
    host: Side,
    list: u64,
    index: usize,
) -> Result<Choice, Problem> {
    let clones = Arc::clone(&clones);
    off_main(desk, move |tools| clones.choose(tools, host, list, index)).await
}

/// `Clones::start`.
#[tauri::command]
pub async fn git_clone_start(
    desk: State<'_, Arc<Desk>>,
    clones: State<'_, Arc<Clones>>,
    number: u64,
    host: Side,
    attempt: u64,
) -> Result<Done, Problem> {
    let clones = Arc::clone(&clones);
    off_main(desk, move |tools| {
        clones.start(tools, number, host, attempt)
    })
    .await
}

/// `Clones::stop`.
#[tauri::command]
pub fn git_clone_stop(clones: State<'_, Arc<Clones>>, attempt: u64) {
    clones.stop(attempt);
}

#[cfg(test)]
mod tests;
