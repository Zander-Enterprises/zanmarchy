//! The commands of the Git page's Changes view: what changed, the lines of one
//! file, staging, committing, and amending or undoing the last commit. It keeps
//! what the page was shown, so an action works on exactly that. The rules are in
//! docs/rook-git.md.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

use super::commit::last::{self, Amend, LastCommit, LastError};
use super::commit::{self, CommitError, Committed, Message, ToCommit};
use super::diff::{CommittedDiff, FileDiff};
use super::discard::{self, Asked};
use super::exchange::QuestionView;
use super::lines::{self, LineAt, Pick, Shown};
use super::log;
use super::read::{Name, Reader, hex};
use super::replace;
use super::repos::is_protected;
use super::run::{Args, Cancel, GitError};
use super::screen::{Desk, Problem, ProblemKind, Tools, off_main, shown};
use super::stage::{self, StageError};
use super::stash::{self, Contents, Deleted, Left, PutAside, Restored, Stash, StashError};
use super::status::{Area, Change, Status};
use super::trash::Copied;
use super::watch::Watch;
use super::works::{Work, stop_and_wait, take_off};
use crate::confirm::Confirmations;

/// The event that tells the page to look again.
pub const CHANGES_EVENT: &str = "rook://git-changes";

/// Something may have changed in this repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Changed {
    pub repository: String,
}

/// In Tauri's state: the repository on the page, and the actions under way.
pub struct Changes {
    tell: Arc<dyn Fn(Changed) + Send + Sync>,
    now: Mutex<Now>,
    ended: Condvar,
    /// The questions before an amend or an undo.
    confirmations: Confirmations,
}

#[derive(Default)]
struct Now {
    /// The last number given out. No number is given twice.
    count: u64,
    open: Option<Open>,
    works: Vec<Work<Action>>,
    is_closing: bool,
}

/// The repository on the page. Its `Watch` ends with it.
struct Open {
    view: u64,
    repository: String,
    watch: Watch,
    look: Option<Kept<Look>>,
    file: Option<Kept<File>>,
}

/// What the page was shown, under a number the page sends back.
pub(super) struct Kept<T> {
    number: u64,
    shown: T,
}

#[derive(Clone, PartialEq)]
struct Look {
    status: Status,
    to_commit: Result<ToCommit, CommitError>,
    on_default_branch: bool,
    last: Option<LastCommit>,
}

#[derive(Clone, PartialEq)]
struct File {
    change: Change,
    unstaged: Option<FileDiff>,
    staged: Option<FileDiff>,
}

/// An action that changes the repository. Only one that runs hooks, a commit or
/// an amend, can be asked to stop.
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Quick,
    Commit,
}

/// Takes its `Work` off the list when it goes, also after a panic.
struct Working {
    changes: Arc<Changes>,
    number: u64,
    cancel: Cancel,
}

#[derive(Debug, Serialize)]
pub struct LookView {
    pub number: u64,
    pub status: Status,
    pub to_commit: Option<ToCommit>,
    /// Why nothing can be committed now, if `to_commit` is None.
    pub refused: Option<String>,
    /// As far as this PC knows: no server is asked.
    pub on_default_branch: bool,
    /// None before the first commit.
    pub last: Option<LastCommit>,
}

#[derive(Debug, Serialize)]
pub struct FileView {
    pub number: u64,
    pub change: Change,
    pub unstaged: Option<DiffView>,
    pub staged: Option<DiffView>,
}

#[derive(Debug, Serialize)]
pub struct DiffView {
    #[serde(flatten)]
    pub diff: FileDiff,
    /// Why it can't be staged or unstaged as a whole.
    pub no_file: Option<String>,
    /// Why no hunk or line of it can be.
    pub no_lines: Option<String>,
}

/// What the owner chose to discard. The page sends the same one with the
/// question and with the yes.
#[derive(Clone, Debug, Deserialize)]
pub struct DiscardTarget {
    /// The number of the open file. None for one from the list.
    pub shown: Option<u64>,
    pub file: String,
    pub area: Area,
    pub pick: Picked,
}

/// `Pick`, as the page sends it.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Picked {
    File,
    Hunk { hunk: usize },
    Lines { lines: Vec<LineAt> },
}

impl Picked {
    fn pick(&self) -> Pick<'_> {
        match self {
            Picked::File => Pick::File,
            Picked::Hunk { hunk } => Pick::Hunk(*hunk),
            Picked::Lines { lines } => Pick::Lines(lines),
        }
    }
}

/// What the owner is asked before a discard. `files` is all of them; the words
/// name only the first few.
#[derive(Debug, Serialize)]
pub struct DiscardQuestionView {
    pub description: String,
    pub token: String,
    pub files: Vec<Asked>,
    /// How many changed lines a whole file loses. None for a part or lines,
    /// which the description counts, and where there are no lines to count.
    pub lines: Option<usize>,
}

/// The added and removed lines of a diff that is shown in full.
fn changed_lines(seen: &FileDiff) -> Option<usize> {
    match lines::shown(seen) {
        Ok(Shown::Hunks(hunks)) => Some(lines::changes(hunks).len()),
        Ok(Shown::New(new)) => Some(new.len()),
        Err(_) => None,
    }
}

/// What came of putting all changes aside. `stayed` and `still_staged` are set
/// when the stash is there but the folder or the index is not clean.
#[derive(Debug, Serialize)]
pub struct PutResult {
    pub stash: Stash,
    pub copies: Vec<Copied>,
    pub private: Vec<Name>,
    pub stayed: Vec<String>,
    pub still_staged: Option<String>,
}

impl PutResult {
    fn done(done: PutAside) -> PutResult {
        PutResult {
            stash: done.stash,
            copies: done.copies,
            private: done.private,
            stayed: Vec::new(),
            still_staged: None,
        }
    }

    fn left(left: Left) -> PutResult {
        let Left {
            done,
            stayed,
            still_staged,
        } = left;
        PutResult {
            stash: done.stash,
            copies: done.copies,
            private: done.private,
            stayed,
            still_staged: still_staged.map(|why| why.to_string()),
        }
    }
}

impl From<StageError> for Problem {
    fn from(error: StageError) -> Problem {
        match error {
            StageError::Git(error) => error.into(),
            error => Problem::other(error),
        }
    }
}

impl From<CommitError> for Problem {
    fn from(error: CommitError) -> Problem {
        match error {
            CommitError::Git(error) => error.into(),
            error => Problem::other(error),
        }
    }
}

impl From<LastError> for Problem {
    fn from(error: LastError) -> Problem {
        // Not through a `CommitError`, whose words are a commit's.
        match error {
            LastError::Git(error) | LastError::Commit(CommitError::Git(error)) => error.into(),
            error => Problem::other(error),
        }
    }
}

impl From<discard::DiscardError> for Problem {
    fn from(error: discard::DiscardError) -> Problem {
        match error {
            discard::DiscardError::Git(error) => error.into(),
            // The file is not what the owner saw, so read it and ask again.
            stale @ discard::DiscardError::Stale(_) => {
                Problem::new(ProblemKind::AskAgain, stale.to_string())
            }
            trash @ discard::DiscardError::Trash(_) => {
                Problem::other(format!("Nothing was discarded. {trash}"))
            }
            error => Problem::other(error),
        }
    }
}

impl From<StashError> for Problem {
    fn from(error: StashError) -> Problem {
        match error {
            StashError::Git(error) => error.into(),
            error => Problem::other(error),
        }
    }
}

pub(super) fn stale() -> Problem {
    Problem::other(
        "What you see is out of date, so nothing was done. Rook has looked again: check it, and try again.",
    )
}

/// What is open, if it is the repository with this ID.
fn opened<'a>(open: &'a mut Option<Open>, repository: &str) -> Result<&'a mut Open, Problem> {
    let open = open.as_mut().filter(|open| open.repository == repository);
    open.ok_or_else(stale)
}

/// What the page was shown under this number, if that is still the newest.
pub(super) fn shown_as<T>(kept: Option<&Kept<T>>, number: u64) -> Result<&T, Problem> {
    let kept = kept.filter(|kept| kept.number == number);
    Ok(&kept.ok_or_else(stale)?.shown)
}

/// Keeps `shown` under a new number. The same thing again keeps its old one, so
/// the page can tell whether anything changed.
pub(super) fn keep<T: PartialEq>(count: &mut u64, place: &mut Option<Kept<T>>, shown: T) -> u64 {
    if let Some(kept) = place
        && kept.shown == shown
    {
        return kept.number;
    }
    *count += 1;
    let number = *count;
    *place = Some(Kept { number, shown });
    number
}

impl Changes {
    fn new(tell: impl Fn(Changed) + Send + Sync + 'static) -> Changes {
        Changes {
            tell: Arc::new(tell),
            now: Mutex::default(),
            ended: Condvar::new(),
            confirmations: Confirmations::new(),
        }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Watches this repository instead of the one before, and returns a number
    /// for `close`.
    fn open(&self, tools: &Tools, repository: String) -> Result<u64, Problem> {
        let path = tools.repository(&repository)?;
        let (tell, changed) = (Arc::clone(&self.tell), repository.clone());
        let mut now = self.now();
        if now.is_closing {
            return Err(stale());
        }
        now.count += 1;
        let view = now.count;
        // The page looks for itself, and gets any problem from that.
        let watch = Watch::start(Arc::clone(&tools.git), path, move |_| {
            tell(Changed {
                repository: changed.clone(),
            });
        });
        now.open = Some(Open {
            view,
            repository,
            watch,
            look: None,
            file: None,
        });
        Ok(view)
    }

    /// Ends the watching, unless another view has opened a repository since.
    fn close(&self, view: u64) {
        let mut now = self.now();
        if now.open.as_ref().is_some_and(|open| open.view == view) {
            now.open = None;
        }
    }

    /// Makes the open view of this repository look again, if there is one.
    pub(super) fn refresh(&self, repository: &str) {
        // A page that has gone needs no answer.
        if let Ok(open) = opened(&mut self.now().open, repository) {
            open.watch.refresh();
        }
    }

    fn look(&self, tools: &Tools, repository: &str) -> Result<LookView, Problem> {
        let path = tools.repository(repository)?;
        let reader = Reader::new(&tools.git, &path);
        let (status, to_commit) = commit::look(&reader)?;
        let look = Look {
            on_default_branch: is_on_default_branch(&reader, &status)?,
            last: last::last_commit(&reader, &status, &to_commit)?,
            status,
            to_commit,
        };
        let number = self.keep_look(repository, look.clone())?;
        let (to_commit, refused) = match look.to_commit {
            Ok(to_commit) => (Some(to_commit), None),
            Err(why) => (None, Some(why.to_string())),
        };
        Ok(LookView {
            number,
            status: look.status,
            to_commit,
            refused,
            on_default_branch: look.on_default_branch,
            last: look.last,
        })
    }

    fn keep_look(&self, repository: &str, look: Look) -> Result<u64, Problem> {
        let now = &mut *self.now();
        let open = opened(&mut now.open, repository)?;
        Ok(keep(&mut now.count, &mut open.look, look))
    }

    /// Both sides of the file with this ID, read now. None when it has no
    /// changes any more.
    fn file(&self, tools: &Tools, repository: &str, id: &str) -> Result<Option<FileView>, Problem> {
        let path = tools.repository(repository)?;
        let reader = Reader::new(&tools.git, &path);
        // The page names a file only by a status that may be old by now.
        let changes = reader.status()?.changes;
        let found = changes.into_iter().find(|c| hex(c.path.bytes()) == id);
        let Some(change) = found else {
            return Ok(None);
        };
        let file = File {
            unstaged: reader.diff(&change, Area::Unstaged)?,
            staged: reader.diff(&change, Area::Staged)?,
            change,
        };
        let number = {
            let now = &mut *self.now();
            let open = opened(&mut now.open, repository)?;
            keep(&mut now.count, &mut open.file, file.clone())
        };
        Ok(Some(FileView {
            number,
            change: file.change,
            unstaged: file.unstaged.map(diff_view),
            staged: file.staged.map(diff_view),
        }))
    }

    /// Stages what was picked of the file shown under `shown`, or unstages it.
    fn stage(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        shown: u64,
        area: Area,
        picked: &Picked,
    ) -> Result<(), Problem> {
        let path = tools.repository(repository)?;
        let file = self.shown_file(repository, shown)?;
        let seen = match area {
            Area::Staged => file.staged,
            Area::Unstaged => file.unstaged,
        };
        let seen = seen.ok_or_else(stale)?;
        let pick = picked.pick();
        let working = self.begin(repository, Action::Quick);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        Ok(stage::carry_over(&reader, &seen, pick)?)
    }

    /// `shown` is the number of the open file, if there is one. Returns the
    /// files it left out, as `stage::stage_all` says.
    fn stage_all(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        look: u64,
        shown: Option<u64>,
    ) -> Result<Vec<Name>, Problem> {
        let path = tools.repository(repository)?;
        let seen = self.shown_look(repository, look)?.status.changes;
        let file = shown.map(|shown| self.shown_file(repository, shown));
        let file = file.transpose()?;
        let open: Vec<FileDiff> = file
            .into_iter()
            .flat_map(|file| [file.unstaged, file.staged])
            .flatten()
            .collect();
        let working = self.begin(repository, Action::Quick);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        Ok(stage::stage_all(&reader, &seen, &open)?)
    }

    /// Unstages every file in the list, by the list and the open file as shown.
    fn unstage_all(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        look: u64,
        number: Option<u64>,
    ) -> Result<Vec<Name>, Problem> {
        let path = tools.repository(repository)?;
        let seen = self.shown_look(repository, look)?.status.changes;
        let file = number.map(|number| self.shown_file(repository, number));
        let file = file.transpose()?;
        let open: Vec<FileDiff> = file
            .into_iter()
            .flat_map(|file| [file.unstaged, file.staged])
            .flatten()
            .collect();
        let working = self.begin(repository, Action::Quick);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        Ok(stage::unstage_all(&reader, &seen, &open)?)
    }

    /// The side of the file that a discard is about: the open one under
    /// `number`, or else read now. None when that is not there any more.
    fn seen_diff(
        &self,
        reader: &Reader<'_>,
        repository: &str,
        number: Option<u64>,
        file: &str,
        area: Area,
    ) -> Result<Option<FileDiff>, Problem> {
        if let Some(number) = number {
            let Ok(kept) = self.shown_file(repository, number) else {
                return Ok(None);
            };
            if hex(kept.change.path.bytes()) != file {
                return Ok(None);
            }
            return Ok(match area {
                Area::Staged => kept.staged,
                Area::Unstaged => kept.unstaged,
            });
        }
        let changes = reader.status()?.changes;
        let change = changes
            .into_iter()
            .find(|change| hex(change.path.bytes()) == file);
        match change {
            Some(change) => Ok(reader.diff(&change, area)?),
            None => Ok(None),
        }
    }

    /// Reads the whole file for a discard from the list, or the open one.
    fn ask_discard(
        &self,
        tools: &Tools,
        repository: &str,
        target: &DiscardTarget,
    ) -> Result<DiscardQuestionView, Problem> {
        let path = tools.repository(repository)?;
        let reader = Reader::new(&tools.git, &path);
        let seen = self.seen_diff(&reader, repository, target.shown, &target.file, target.area)?;
        let seen = seen.ok_or_else(stale)?;
        let lines = match target.pick {
            Picked::File => changed_lines(&seen),
            Picked::Hunk { .. } | Picked::Lines { .. } => None,
        };
        let asked = discard::ask_to_discard(
            &reader,
            &self.confirmations,
            &[discard::Choice {
                seen: &seen,
                pick: target.pick.pick(),
            }],
        )?;
        Ok(DiscardQuestionView {
            description: shown(asked.question.description),
            token: asked.question.token,
            files: asked.files,
            lines,
        })
    }

    /// Discards the chosen side, with the token of the question asked before.
    fn discard(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        target: &DiscardTarget,
        token: &str,
    ) -> Result<discard::Discarded, Problem> {
        let path = tools.repository(repository)?;
        let working = self.begin(repository, Action::Quick);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        let seen = self.seen_diff(&reader, repository, target.shown, &target.file, target.area)?;
        let seen = seen.ok_or_else(|| {
            Problem::new(
                ProblemKind::AskAgain,
                "The file has changed since it was shown, so nothing was discarded.",
            )
        })?;
        let trash = tools.trash();
        Ok(discard::discard(
            &reader,
            &trash,
            &self.confirmations,
            Some(token),
            &[discard::Choice {
                seen: &seen,
                pick: target.pick.pick(),
            }],
        )?)
    }

    /// Files a stopped Rook left behind. None while a change by Rook runs: ask
    /// again after it.
    fn leftovers(&self, tools: &Tools, repository: &str) -> Result<Option<Vec<Name>>, Problem> {
        let path = tools.repository(repository)?;
        match replace::leftovers(&Reader::new(&tools.git, &path)) {
            Ok(files) => Ok(Some(files)),
            Err(GitError::Busy) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Every stash, the newest first.
    fn stashes(&self, tools: &Tools, repository: &str) -> Result<Vec<Stash>, Problem> {
        let path = tools.repository(repository)?;
        let reader = Reader::new(&tools.git, &path);
        Ok(stash::stashes(&reader)?)
    }

    /// What is in one stash.
    fn stash_contents(
        &self,
        tools: &Tools,
        repository: &str,
        commit: &str,
    ) -> Result<Contents, Problem> {
        let path = tools.repository(repository)?;
        let reader = Reader::new(&tools.git, &path);
        Ok(stash::contents(&reader, commit)?)
    }

    /// The lines of one file in a stash.
    fn stash_file(
        &self,
        tools: &Tools,
        repository: &str,
        commit: &str,
        file: &str,
    ) -> Result<Option<CommittedDiff>, Problem> {
        let path = tools.repository(repository)?;
        let reader = Reader::new(&tools.git, &path);
        let contents = stash::contents(&reader, commit)?;
        // Files that were new are in a commit of their own.
        let mut commits = std::iter::once(&contents.changed).chain(&contents.new);
        let found = commits.find_map(|commit| {
            let wanted = commit.files.iter().find(|f| hex(f.path.bytes()) == file)?;
            Some((commit, wanted))
        });
        match found {
            Some((commit, wanted)) => Ok(log::commit_diff(&reader, commit, wanted)?),
            None => Ok(None),
        }
    }

    /// Puts all changes aside under a name.
    fn put_aside(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        name: &str,
    ) -> Result<PutResult, Problem> {
        let path = tools.repository(repository)?;
        let working = self.begin(repository, Action::Quick);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        let trash = tools.trash();
        match stash::put_aside(&reader, &trash, name) {
            Ok(done) => Ok(PutResult::done(done)),
            Err(StashError::NotCleared(left)) => Ok(PutResult::left(*left)),
            Err(StashError::StillStaged(left)) => {
                let mut result = PutResult::left(*left);
                if result.still_staged.is_none() {
                    result.still_staged = Some("What was staged still shows as staged.".into());
                }
                Ok(result)
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Brings a stash back into a folder without changes. The stash stays.
    fn restore(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        commit: &str,
    ) -> Result<Restored, Problem> {
        let path = tools.repository(repository)?;
        let working = self.begin(repository, Action::Quick);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        Ok(stash::restore(&reader, commit)?)
    }

    /// The question before deleting a stash.
    fn ask_delete_stash(
        &self,
        tools: &Tools,
        repository: &str,
        commit: &str,
    ) -> Result<QuestionView, Problem> {
        let path = tools.repository(repository)?;
        let reader = Reader::new(&tools.git, &path);
        let asked = stash::ask_to_delete(&reader, &self.confirmations, commit)?;
        Ok(QuestionView::new(asked.question, 0))
    }

    /// Deletes a stash, with the token of the question asked before.
    fn delete_stash(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        commit: &str,
        token: &str,
    ) -> Result<Deleted, Problem> {
        let path = tools.repository(repository)?;
        let working = self.begin(repository, Action::Quick);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        Ok(stash::delete(
            &reader,
            &self.confirmations,
            Some(token),
            commit,
        )?)
    }

    /// Commits what the look with this number said is staged, or refuses.
    fn commit(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        look: u64,
        message: &Message,
    ) -> Result<Committed, Problem> {
        let path = tools.repository(repository)?;
        let to_commit = self.shown_look(repository, look)?.to_commit?;
        let working = self.begin(repository, Action::Commit);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        Ok(commit::commit(&reader, &to_commit, message, None)?)
    }

    /// The look with this number, and its last commit.
    fn shown_last(&self, repository: &str, look: u64) -> Result<(Look, LastCommit), Problem> {
        let look = self.shown_look(repository, look)?;
        let last = look.last.clone().ok_or_else(stale)?;
        Ok((look, last))
    }

    /// The question before `amend`, about what the look with this number showed.
    fn ask_amend(
        &self,
        tools: &Tools,
        repository: &str,
        look: u64,
        message: &Message,
    ) -> Result<QuestionView, Problem> {
        let path = tools.repository(repository)?;
        let (look, last) = self.shown_last(repository, look)?;
        let amend = Amend {
            seen: &last,
            staged: &look.to_commit?,
            message,
        };
        let reader = Reader::new(&tools.git, &path);
        let question = last::ask_to_amend(&reader, &self.confirmations, &amend)?;
        Ok(QuestionView::new(question, 0))
    }

    /// Replaces the last commit as the look with this number showed it, or
    /// refuses.
    fn amend(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        look: u64,
        message: &Message,
        token: &str,
    ) -> Result<Committed, Problem> {
        let path = tools.repository(repository)?;
        let (look, last) = self.shown_last(repository, look)?;
        let amend = Amend {
            seen: &last,
            staged: &look.to_commit?,
            message,
        };
        let working = self.begin(repository, Action::Commit);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        Ok(last::amend(
            &reader,
            &self.confirmations,
            Some(token),
            &amend,
        )?)
    }

    fn ask_undo(
        &self,
        tools: &Tools,
        repository: &str,
        look: u64,
    ) -> Result<QuestionView, Problem> {
        let path = tools.repository(repository)?;
        let (_, last) = self.shown_last(repository, look)?;
        let reader = Reader::new(&tools.git, &path);
        let question = last::ask_to_undo(&reader, &self.confirmations, &last)?;
        Ok(QuestionView::new(question, 0))
    }

    fn undo(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        look: u64,
        token: &str,
    ) -> Result<(), Problem> {
        let path = tools.repository(repository)?;
        let (_, last) = self.shown_last(repository, look)?;
        let working = self.begin(repository, Action::Quick);
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        Ok(last::undo(
            &reader,
            &self.confirmations,
            Some(token),
            &last,
        )?)
    }

    fn shown_look(&self, repository: &str, look: u64) -> Result<Look, Problem> {
        let now = &mut *self.now();
        let open = opened(&mut now.open, repository)?;
        shown_as(open.look.as_ref(), look).cloned()
    }

    fn shown_file(&self, repository: &str, file: u64) -> Result<File, Problem> {
        let now = &mut *self.now();
        let open = opened(&mut now.open, repository)?;
        shown_as(open.file.as_ref(), file).cloned()
    }

    /// Asks the commit under way in this repository to stop. False if there is
    /// none.
    fn stop(&self, repository: &str) -> bool {
        let now = self.now();
        let is_meant =
            |work: &&Work<Action>| work.task == Action::Commit && work.repository == repository;
        let commit = now.works.iter().find(is_meant);
        if let Some(cancel) = commit.and_then(|work| work.cancel.as_ref()) {
            cancel.cancel();
        }
        commit.is_some()
    }

    fn begin(self: &Arc<Self>, repository: &str, action: Action) -> Working {
        let mut now = self.now();
        now.count += 1;
        let (number, cancel) = (now.count, Cancel::new());
        if now.is_closing {
            cancel.cancel();
        }
        now.works.push(Work {
            number,
            repository: repository.into(),
            task: action,
            cancel: Some(cancel.clone()),
        });
        Working {
            changes: Arc::clone(self),
            number,
            cancel,
        }
    }

    /// Rook closes: stops everything, and waits until Git has cleaned up, or it
    /// would leave a lock that keeps the owner's own Git out.
    fn shut(&self) {
        let mut now = self.now();
        now.is_closing = true;
        now.open = None;
        stop_and_wait(now, &self.ended, |now| &now.works);
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        let mut now = self.changes.now();
        take_off(&mut now.works, &self.changes.ended, self.number);
    }
}

fn diff_view(diff: FileDiff) -> DiffView {
    DiffView {
        no_file: stage::no_file(&diff).map(|why| why.to_string()),
        no_lines: stage::no_lines(&diff).map(|why| why.to_string()),
        diff,
    }
}

/// Goes by the default branches this repository noted when it was cloned. A
/// name such as `main` counts when there are none.
fn is_on_default_branch(reader: &Reader<'_>, status: &Status) -> Result<bool, GitError> {
    let Some(branch) = &status.branch else {
        return Ok(false);
    };
    let noted = Args::new("for-each-ref")
        .opt_value("--format", "%(refname) %(symref)")
        .opt("refs/remotes/**/HEAD");
    let answer = reader.read(&noted)?;
    let answer = String::from_utf8_lossy(&answer);
    // Such as `refs/remotes/origin/HEAD refs/remotes/origin/main`.
    let defaults: Vec<&str> = answer
        .lines()
        .filter_map(|line| {
            let (name, target) = line.split_once(' ')?;
            target.strip_prefix(name.strip_suffix("HEAD")?)
        })
        .collect();
    let branch = String::from_utf8_lossy(branch.bytes());
    if defaults.is_empty() {
        return Ok(is_protected(&branch, None));
    }
    Ok(defaults
        .iter()
        .any(|name| is_protected(&branch, Some(name))))
}

/// `Changes::refresh`, for a module that changed the repository by itself.
pub(super) fn refresh_view<R: tauri::Runtime>(app: &AppHandle<R>, repository: &str) {
    if let Some(changes) = app.try_state::<Arc<Changes>>() {
        changes.refresh(repository);
    }
}

/// Holds `Changes` in Tauri's state, and ends its work when Rook closes.
pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-git-changes")
        .setup(|app, _| {
            let app_for_events: AppHandle<R> = app.clone();
            // Fails only while the window closes, when nobody looks.
            let tell = move |event: Changed| drop(app_for_events.emit(CHANGES_EVENT, event));
            app.manage(Arc::new(Changes::new(tell)));
            Ok(())
        })
        .on_event(|app, event| {
            if let RunEvent::Exit = event
                && let Some(changes) = app.try_state::<Arc<Changes>>()
            {
                changes.shut();
            }
        })
        .build()
}

/// `off_main` for an action: the page is told to look again however it ended,
/// since a refusal too can mean that something changed.
async fn act<T: Send + 'static>(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    work: impl FnOnce(&Arc<Changes>, &Tools, &str) -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| {
        let done = work(&changes, tools, &repository);
        changes.refresh(&repository);
        done
    })
    .await
}

/// `Changes::open`.
#[tauri::command]
pub async fn git_changes_open(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
) -> Result<u64, Problem> {
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| changes.open(tools, repository)).await
}

/// `Changes::close`.
#[tauri::command]
pub fn git_changes_close(changes: State<'_, Arc<Changes>>, view: u64) {
    changes.close(view);
}

/// `Changes::refresh`.
#[tauri::command]
pub fn git_changes_refresh(changes: State<'_, Arc<Changes>>, repository: String) {
    changes.refresh(&repository);
}

/// `Changes::look`.
#[tauri::command]
pub async fn git_changes_look(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
) -> Result<LookView, Problem> {
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| changes.look(tools, &repository)).await
}

/// `Changes::file`.
#[tauri::command]
pub async fn git_changes_file(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    file: String,
) -> Result<Option<FileView>, Problem> {
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| changes.file(tools, &repository, &file)).await
}

/// `Changes::leftovers`.
#[tauri::command]
pub async fn git_changes_leftovers(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
) -> Result<Option<Vec<Name>>, Problem> {
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| changes.leftovers(tools, &repository)).await
}

/// `Changes::stage`.
#[tauri::command]
pub async fn git_changes_stage(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    shown: u64,
    area: Area,
    pick: Picked,
) -> Result<(), Problem> {
    act(desk, changes, repository, move |changes, tools, id| {
        changes.stage(tools, id, shown, area, &pick)
    })
    .await
}

/// `Changes::stage_all`.
#[tauri::command]
pub async fn git_changes_stage_all(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    look: u64,
    shown: Option<u64>,
) -> Result<Vec<Name>, Problem> {
    act(desk, changes, repository, move |changes, tools, id| {
        changes.stage_all(tools, id, look, shown)
    })
    .await
}

/// `Changes::unstage_all`.
#[tauri::command]
pub async fn git_changes_unstage_all(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    look: u64,
    shown: Option<u64>,
) -> Result<Vec<Name>, Problem> {
    act(desk, changes, repository, move |changes, tools, id| {
        changes.unstage_all(tools, id, look, shown)
    })
    .await
}

/// `Changes::ask_discard`.
#[tauri::command]
pub async fn git_changes_discard_ask(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    target: DiscardTarget,
) -> Result<DiscardQuestionView, Problem> {
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| {
        changes.ask_discard(tools, &repository, &target)
    })
    .await
}

/// `Changes::discard`.
#[tauri::command]
pub async fn git_changes_discard(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    target: DiscardTarget,
    token: String,
) -> Result<discard::Discarded, Problem> {
    act(desk, changes, repository, move |changes, tools, id| {
        changes.discard(tools, id, &target, &token)
    })
    .await
}

/// `Changes::stashes`.
#[tauri::command]
pub async fn git_stash_list(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
) -> Result<Vec<Stash>, Problem> {
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| changes.stashes(tools, &repository)).await
}

/// `Changes::stash_contents`.
#[tauri::command]
pub async fn git_stash_contents(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    commit: String,
) -> Result<Contents, Problem> {
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| {
        changes.stash_contents(tools, &repository, &commit)
    })
    .await
}

/// `Changes::stash_file`.
#[tauri::command]
pub async fn git_stash_file(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    commit: String,
    file: String,
) -> Result<Option<CommittedDiff>, Problem> {
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| {
        changes.stash_file(tools, &repository, &commit, &file)
    })
    .await
}

/// `Changes::put_aside`.
#[tauri::command]
pub async fn git_stash_put_aside(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    name: String,
) -> Result<PutResult, Problem> {
    act(desk, changes, repository, move |changes, tools, id| {
        changes.put_aside(tools, id, &name)
    })
    .await
}

/// `Changes::restore`.
#[tauri::command]
pub async fn git_stash_restore(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    commit: String,
) -> Result<Restored, Problem> {
    act(desk, changes, repository, move |changes, tools, id| {
        changes.restore(tools, id, &commit)
    })
    .await
}

/// `Changes::ask_delete_stash`.
#[tauri::command]
pub async fn git_stash_ask_delete(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    commit: String,
) -> Result<QuestionView, Problem> {
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| {
        changes.ask_delete_stash(tools, &repository, &commit)
    })
    .await
}

/// `Changes::delete_stash`.
#[tauri::command]
pub async fn git_stash_delete(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    commit: String,
    token: String,
) -> Result<Deleted, Problem> {
    act(desk, changes, repository, move |changes, tools, id| {
        changes.delete_stash(tools, id, &commit, &token)
    })
    .await
}

/// `Changes::commit`.
#[tauri::command]
pub async fn git_commit(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    look: u64,
    title: String,
    description: String,
) -> Result<Committed, Problem> {
    let message = Message { title, description };
    act(desk, changes, repository, move |changes, tools, id| {
        changes.commit(tools, id, look, &message)
    })
    .await
}

/// `Changes::ask_amend`.
#[tauri::command]
pub async fn git_amend_ask(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    look: u64,
    title: String,
    description: String,
) -> Result<QuestionView, Problem> {
    let message = Message { title, description };
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| {
        changes.ask_amend(tools, &repository, look, &message)
    })
    .await
}

/// `Changes::amend`.
#[tauri::command]
pub async fn git_amend(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    look: u64,
    title: String,
    description: String,
    token: String,
) -> Result<Committed, Problem> {
    let message = Message { title, description };
    act(desk, changes, repository, move |changes, tools, id| {
        changes.amend(tools, id, look, &message, &token)
    })
    .await
}

/// `Changes::ask_undo`.
#[tauri::command]
pub async fn git_undo_ask(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    look: u64,
) -> Result<QuestionView, Problem> {
    let changes = Arc::clone(&changes);
    off_main(desk, move |tools| {
        changes.ask_undo(tools, &repository, look)
    })
    .await
}

/// `Changes::undo`.
#[tauri::command]
pub async fn git_undo(
    desk: State<'_, Arc<Desk>>,
    changes: State<'_, Arc<Changes>>,
    repository: String,
    look: u64,
    token: String,
) -> Result<(), Problem> {
    act(desk, changes, repository, move |changes, tools, id| {
        changes.undo(tools, id, look, &token)
    })
    .await
}

/// `Changes::stop`.
#[tauri::command]
pub fn git_commit_stop(changes: State<'_, Arc<Changes>>, repository: String) -> bool {
    changes.stop(&repository)
}

#[cfg(test)]
pub(crate) mod tests;
