//! The commands of the Git page's History view: the commits of the current
//! branch in pages, which of them are not pushed, and what one of them changed.
//! They only read, and contact no server. The rules are in docs/rook-git.md.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tauri::plugin::TauriPlugin;
use tauri::{Manager, State};

use super::diff::CommittedDiff;
use super::log::{self, Commit, Entry, Page};
use super::read::{Name, Reader, hex, text};
use super::rule::Side;
use super::run::{Args, redact};
use super::screen::{Desk, Problem, Tools, off_main};
use super::sync::{Server, SyncError};

/// How many commits the page gets at a time.
const PAGE: usize = 100;

/// The most commits that are marked as not pushed.
const NOT_PUSHED_LIMIT: usize = 10_000;

/// In Tauri's state: what the page was shown of each history.
#[derive(Default)]
pub struct Histories {
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    /// The last number given out. No number is given twice.
    count: u64,
    shown: HashMap<Key, Shown>,
}

/// A repository's ID, and the host its commits are compared with.
type Key = (String, &'static str);

struct Shown {
    /// The page sends it back to go on with this very look.
    number: u64,
    look: Arc<Look>,
    /// How many commits of the look the page has.
    reached: usize,
    /// The ids of all commits the page was given, also by earlier looks. A
    /// commit never changes, so an old one may still be opened.
    commits: HashSet<String>,
    /// The commit that was opened last.
    open: Option<Arc<Commit>>,
}

#[derive(PartialEq)]
struct Look {
    branch: Option<Name>,
    /// The newest commit, where every page starts. None without commits.
    start: Option<String>,
    first: Page,
    /// None without commits.
    not_pushed: Option<NotPushed>,
}

/// The commits here that the server lacks, as far as this copy knows.
#[derive(PartialEq)]
struct NotPushed {
    against: Against,
    commits: HashSet<String>,
    /// There are more than `NOT_PUSHED_LIMIT`.
    more: bool,
}

/// What the commits are compared with, as of the last fetch or push.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Against {
    /// All of the server's branches that this copy knows. `has_this`: one of
    /// them has the name of the current branch.
    Branches { has_this: bool },
    /// Nothing, so no commit is marked.
    Nothing { why: String },
}

#[derive(Debug, Serialize)]
pub struct HistoryView {
    pub number: u64,
    /// None when no branch is checked out.
    pub branch: Option<Name>,
    #[serde(flatten)]
    pub page: PageView,
    pub not_pushed: Option<NotPushedView>,
}

#[derive(Debug, Serialize)]
pub struct NotPushedView {
    pub against: Against,
    pub count: usize,
    /// There are more, and those are not marked.
    pub more: bool,
}

#[derive(Debug, Serialize)]
pub struct PageView {
    pub commits: Vec<EntryView>,
    /// There are older ones.
    pub more: bool,
}

#[derive(Debug, Serialize)]
pub struct EntryView {
    #[serde(flatten)]
    pub entry: Entry,
    pub not_pushed: bool,
}

#[derive(Debug, Serialize)]
pub struct CommitView {
    #[serde(flatten)]
    pub commit: Commit,
    /// By the newest look, whose list may no longer have the commit.
    pub not_pushed: bool,
}

fn stale() -> Problem {
    Problem::other("The history has changed since it was shown. Rook looks again.")
}

fn not_shown() -> Problem {
    Problem::other("Rook has not shown this here, so it does not open it. Choose a commit again.")
}

fn key(repository: &str, side: Side) -> Key {
    (repository.into(), side.word())
}

impl Look {
    fn read(tools: &Tools, reader: &Reader<'_>, side: Side) -> Result<Look, Problem> {
        // The branch and its commit in one answer, so that they fit together.
        let status = reader.tracked_status()?;
        let Some(start) = status.commit else {
            return Ok(Look {
                branch: status.branch,
                start: None,
                first: Page::default(),
                not_pushed: None,
            });
        };
        let not_pushed = NotPushed::read(tools, reader, side, status.branch.as_ref(), &start);
        Ok(Look {
            first: log::page(reader, &start, 0, PAGE)?,
            branch: status.branch,
            start: Some(start),
            not_pushed: Some(not_pushed),
        })
    }

    fn marks(&self, id: &str) -> bool {
        let not_pushed = self.not_pushed.as_ref();
        not_pushed.is_some_and(|not_pushed| not_pushed.commits.contains(id))
    }

    fn view(&self, page: Page) -> PageView {
        let commits = page.commits.into_iter().map(|entry| EntryView {
            not_pushed: self.marks(&entry.id),
            entry,
        });
        PageView {
            commits: commits.collect(),
            more: page.more,
        }
    }
}

impl NotPushed {
    /// The history is worth showing without this, so a failure is only said.
    fn read(
        tools: &Tools,
        reader: &Reader<'_>,
        side: Side,
        branch: Option<&Name>,
        start: &str,
    ) -> NotPushed {
        let found = NotPushed::find(tools, reader, side, branch, start);
        found.unwrap_or_else(|why| NotPushed::unknown(&why.to_string()))
    }

    fn unknown(why: &str) -> NotPushed {
        NotPushed {
            against: Against::Nothing { why: redact(why) },
            commits: HashSet::new(),
            more: false,
        }
    }

    fn find(
        tools: &Tools,
        reader: &Reader<'_>,
        side: Side,
        branch: Option<&Name>,
        start: &str,
    ) -> Result<NotPushed, SyncError> {
        let server = Server::find(*reader, &tools.rule, side)?;
        if server.was_elsewhere() {
            return Ok(NotPushed::unknown(
                "When Rook last fetched, this remote had another address, so the branches this copy knows may be those of another server. After the next fetch in Rook it can tell.",
            ));
        }
        if !knows_a_branch(reader, server.remote())? {
            return Ok(NotPushed::unknown(
                "This copy has not seen any branch of that server yet. After the first fetch it can tell.",
            ));
        }
        let has_this = match branch {
            Some(branch) => server.seen(branch)?.is_some(),
            None => false,
        };
        // All of them: what a merge brought in from another one is there too.
        let args = Args::new("rev-list")
            .opt_value("--max-count", (NOT_PUSHED_LIMIT + 1).to_string())
            .name(start)
            .opt("--not")
            .opt_value("--remotes", server.remote())
            .opt("--");
        let answer = text(&reader.stored().read(&args)?)?;
        let mut ids = answer.lines().map(String::from);
        Ok(NotPushed {
            against: Against::Branches { has_this },
            commits: ids.by_ref().take(NOT_PUSHED_LIMIT).collect(),
            more: ids.next().is_some(),
        })
    }

    fn view(&self) -> NotPushedView {
        NotPushedView {
            against: self.against.clone(),
            count: self.commits.len(),
            more: self.more,
        }
    }
}

fn knows_a_branch(reader: &Reader<'_>, remote: &str) -> Result<bool, SyncError> {
    let args = Args::new("for-each-ref")
        .opt("--count=1")
        .opt_value("--format", "%(refname)")
        .name(format!("refs/remotes/{remote}"));
    Ok(!reader.read(&args)?.is_empty())
}

impl Histories {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The newest commits of what is checked out. If nothing has changed since
    /// the last look, it keeps its number.
    fn look(&self, tools: &Tools, repository: &str, side: Side) -> Result<HistoryView, Problem> {
        let path = tools.repository(repository)?;
        let look = Look::read(tools, &Reader::new(&tools.git, &path), side)?;
        let look = Arc::new(look);
        Ok(HistoryView {
            number: self.keep(key(repository, side), &look),
            branch: look.branch.clone(),
            page: look.view(look.first.clone()),
            not_pushed: look.not_pushed.as_ref().map(NotPushed::view),
        })
    }

    fn keep(&self, key: Key, look: &Arc<Look>) -> u64 {
        let now = &mut *self.now();
        let same = now.shown.get(&key).filter(|shown| shown.look == *look);
        if let Some(shown) = same {
            return shown.number;
        }
        now.count += 1;
        let before = now.shown.remove(&key);
        let (mut commits, open) = before
            .map(|shown| (shown.commits, shown.open))
            .unwrap_or_default();
        commits.extend(look.first.commits.iter().map(|entry| entry.id.clone()));
        let shown = Shown {
            number: now.count,
            look: Arc::clone(look),
            reached: look.first.commits.len(),
            commits,
            open,
        };
        now.shown.insert(key, shown);
        now.count
    }

    /// The commits of the look with this number that come after the first
    /// `after`, which the page has already.
    fn page(
        &self,
        tools: &Tools,
        repository: &str,
        side: Side,
        number: u64,
        after: usize,
    ) -> Result<PageView, Problem> {
        let path = tools.repository(repository)?;
        let key = key(repository, side);
        let look = {
            let now = self.now();
            let shown = now.shown.get(&key);
            let shown = shown.filter(|shown| shown.number == number && after <= shown.reached);
            let shown = shown.ok_or_else(stale)?;
            Arc::clone(&shown.look)
        };
        let start = look.start.as_ref().ok_or_else(stale)?;
        let page = log::page(&Reader::new(&tools.git, &path), start, after, PAGE)?;

        let mut now = self.now();
        let shown = now.shown.get_mut(&key);
        let shown = shown.filter(|shown| shown.number == number);
        let shown = shown.ok_or_else(stale)?;
        shown.reached = shown.reached.max(after + page.commits.len());
        let ids = page.commits.iter().map(|entry| entry.id.clone());
        shown.commits.extend(ids);
        drop(now);
        Ok(look.view(page))
    }

    /// One commit that the page was shown, with the files it changed.
    fn commit(
        &self,
        tools: &Tools,
        repository: &str,
        side: Side,
        id: &str,
    ) -> Result<Arc<Commit>, Problem> {
        let path = tools.repository(repository)?;
        let key = key(repository, side);
        {
            let now = self.now();
            let shown = now.shown.get(&key);
            let shown = shown.filter(|shown| shown.commits.contains(id));
            let open = shown.ok_or_else(not_shown)?.open.as_ref();
            if let Some(open) = open.filter(|open| open.entry.id == id) {
                return Ok(Arc::clone(open));
            }
        }
        let commit = Arc::new(log::commit(&Reader::new(&tools.git, &path), id)?);
        if let Some(shown) = self.now().shown.get_mut(&key) {
            shown.open = Some(Arc::clone(&commit));
        }
        Ok(commit)
    }

    /// `commit`, with its mark by the newest look.
    fn opened(
        &self,
        tools: &Tools,
        repository: &str,
        side: Side,
        id: &str,
    ) -> Result<CommitView, Problem> {
        let commit = self.commit(tools, repository, side, id)?;
        let now = self.now();
        let shown = now.shown.get(&key(repository, side));
        Ok(CommitView {
            commit: Commit::clone(&commit),
            not_pushed: shown.is_some_and(|shown| shown.look.marks(id)),
        })
    }

    /// What that commit changed in the file with this ID. None when Git finds
    /// no change in it.
    fn diff(
        &self,
        tools: &Tools,
        repository: &str,
        side: Side,
        id: &str,
        file: &str,
    ) -> Result<Option<CommittedDiff>, Problem> {
        let commit = self.commit(tools, repository, side, id)?;
        let path = tools.repository(repository)?;
        let found = commit.files.iter().find(|f| hex(f.path.bytes()) == file);
        let file = found.ok_or_else(not_shown)?;
        let reader = Reader::new(&tools.git, &path);
        Ok(log::commit_diff(&reader, &commit, file)?)
    }
}

/// Holds `Histories` in Tauri's state.
pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-git-history")
        .setup(|app, _| {
            app.manage(Arc::new(Histories::default()));
            Ok(())
        })
        .build()
}

/// `Histories::look`.
#[tauri::command]
pub async fn git_history_look(
    desk: State<'_, Arc<Desk>>,
    histories: State<'_, Arc<Histories>>,
    repository: String,
    host: Side,
) -> Result<HistoryView, Problem> {
    let histories = Arc::clone(&histories);
    off_main(desk, move |tools| histories.look(tools, &repository, host)).await
}

/// `Histories::page`.
#[tauri::command]
pub async fn git_history_page(
    desk: State<'_, Arc<Desk>>,
    histories: State<'_, Arc<Histories>>,
    repository: String,
    host: Side,
    look: u64,
    after: usize,
) -> Result<PageView, Problem> {
    let histories = Arc::clone(&histories);
    off_main(desk, move |tools| {
        histories.page(tools, &repository, host, look, after)
    })
    .await
}

/// `Histories::opened`.
#[tauri::command]
pub async fn git_history_commit(
    desk: State<'_, Arc<Desk>>,
    histories: State<'_, Arc<Histories>>,
    repository: String,
    host: Side,
    commit: String,
) -> Result<CommitView, Problem> {
    let histories = Arc::clone(&histories);
    off_main(desk, move |tools| {
        histories.opened(tools, &repository, host, &commit)
    })
    .await
}

/// `Histories::diff`.
#[tauri::command]
pub async fn git_history_diff(
    desk: State<'_, Arc<Desk>>,
    histories: State<'_, Arc<Histories>>,
    repository: String,
    host: Side,
    commit: String,
    file: String,
) -> Result<Option<CommittedDiff>, Problem> {
    let histories = Arc::clone(&histories);
    off_main(desk, move |tools| {
        histories.diff(tools, &repository, host, &commit, &file)
    })
    .await
}

#[cfg(test)]
mod tests;
