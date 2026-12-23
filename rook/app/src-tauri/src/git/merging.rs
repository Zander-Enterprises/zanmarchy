//! The commands of the Git page's merge view. It keeps what the page was shown, so
//! an action works on exactly that. The rules are in docs/rook-git.md.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use tauri::plugin::TauriPlugin;
use tauri::{Manager, RunEvent, State};

use super::branch::Place;
use super::changes::{self, Kept};
use super::commit::{self, Committed, Message, ToCommit};
use super::confirm::Confirmations;
use super::exchange::{QuestionView, name_of};
use super::log::Page;
use super::merge::abort::{self, Aborted};
use super::merge::edit::{self, Editor};
use super::merge::now::{self, Now};
use super::merge::settle::{self, Doubt, Keep};
use super::merge::{self, MergeError, Merged, ToMerge};
use super::read::Reader;
use super::run::{Cancel, GitError};
use super::screen::{Desk, Problem, Tools, off_main, shown};
use super::trash::{Trash, TrashError};
use super::works::{Work, stop_and_wait, take_off};

/// What a merge needs of the owner's PC beside Git. Tests give stand-ins.
pub(super) struct Means {
    pub(super) trash: Result<Trash, TrashError>,
    pub(super) editor: Result<Editor, MergeError>,
}

/// In Tauri's state: what the page was shown, and the steps under way.
pub struct Merges {
    confirmations: Confirmations,
    means: Means,
    /// Makes the other views of this repository look again.
    refresh_view: Box<dyn Fn(&str) + Send + Sync>,
    steps: Mutex<Steps>,
    ended: Condvar,
}

#[derive(Default)]
struct Steps {
    /// The last number given out. No number is given twice.
    count: u64,
    /// By the repository's ID.
    shown: HashMap<String, Shown>,
    works: Vec<Work<()>>,
    is_closing: bool,
}

/// What the page was last shown of one repository.
#[derive(Default)]
struct Shown {
    look: Option<Kept<ToMerge>>,
    doubt: Option<Kept<Doubt>>,
    finish: Option<Kept<ToCommit>>,
}

/// Takes its `Work` off the list when it goes, also after a panic.
struct Working {
    all: Arc<Merges>,
    number: u64,
    repository: String,
    /// Only a merge and its commit go by it: stopped, they leave the merge to
    /// go on with. A file is never left half swapped.
    cancel: Cancel,
}

/// The unfinished merge the page was shown, by the commits of its two sides.
/// The page sends it with every step, so that a step meant for one merge is
/// never done to another.
#[derive(Clone, Debug, Deserialize)]
pub struct Sides {
    pub ours: String,
    pub theirs: String,
}

#[derive(Debug, Serialize)]
pub struct StateView {
    pub now: Now,
    /// The number of the commit that finishes the merge, once nothing is in
    /// conflict.
    pub finish: Option<u64>,
    /// Why it can't be finished, although nothing is in conflict.
    pub refused: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct LookView {
    pub number: u64,
    #[serde(flatten)]
    pub seen: ToMerge,
    /// What comes in, the newest first.
    pub incoming: Page,
}

#[derive(Debug, Serialize)]
pub struct KeepQuestion {
    /// The kept side does not have the file, so it goes.
    pub goes: bool,
    pub question: QuestionView,
}

#[derive(Debug, Serialize)]
pub struct DoubtView {
    pub number: u64,
    /// The question, in words.
    pub message: String,
}

impl From<MergeError> for Problem {
    fn from(error: MergeError) -> Problem {
        match error {
            MergeError::Git(error) => error.into(),
            error => Problem::other(shown(error)),
        }
    }
}

impl Merges {
    fn new(means: Means, refresh_view: impl Fn(&str) + Send + Sync + 'static) -> Merges {
        Merges {
            confirmations: Confirmations::new(),
            means,
            refresh_view: Box::new(refresh_view),
            steps: Mutex::default(),
            ended: Condvar::new(),
        }
    }

    fn steps(&self) -> MutexGuard<'_, Steps> {
        self.steps.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `seen` as what the page was shown of this repository.
    fn number<T: PartialEq>(
        &self,
        repository: &str,
        place: fn(&mut Shown) -> &mut Option<Kept<T>>,
        seen: T,
    ) -> u64 {
        let steps = &mut *self.steps();
        let shown = steps.shown.entry(repository.into()).or_default();
        changes::keep(&mut steps.count, place(shown), seen)
    }

    /// What the page was shown of this repository under `number`, if that is
    /// still the newest.
    fn seen<T: Clone>(
        &self,
        repository: &str,
        place: fn(&mut Shown) -> &mut Option<Kept<T>>,
        number: u64,
    ) -> Result<T, Problem> {
        let mut steps = self.steps();
        let shown = steps.shown.get_mut(repository).ok_or_else(changes::stale)?;
        changes::shown_as(place(shown).as_ref(), number).cloned()
    }

    /// What is half finished, read from Git each time.
    fn state(&self, tools: &Tools, repository: &str) -> Result<StateView, Problem> {
        let path = tools.repository(repository)?;
        let reader = Reader::new(&tools.git, &path);
        let now = now::now(&reader)?;
        let is_settled =
            matches!(&now, Now::Merging(merge) if merge.files.is_empty() && !merge.more);
        let (mut finish, mut refused) = (None, None);
        if is_settled {
            match commit::look_at_merge(&reader)?.1 {
                Ok(seen) => finish = Some(self.number(repository, |shown| &mut shown.finish, seen)),
                Err(why) => refused = Some(shown(why)),
            }
        }
        Ok(StateView {
            now,
            finish,
            refused,
        })
    }

    /// What merging the branch with this ID would do.
    fn look(
        &self,
        tools: &Tools,
        repository: &str,
        branch: &str,
        is_remote: bool,
    ) -> Result<LookView, Problem> {
        let path = tools.repository(repository)?;
        let name = name_of(branch)?;
        let from = if is_remote {
            Place::Remote(name)
        } else {
            Place::Local(name)
        };
        let reader = Reader::new(&tools.git, &path);
        let seen = merge::look(&reader, &from)?;
        let incoming = merge::incoming(&reader, &seen)?;
        let number = self.number(repository, |shown| &mut shown.look, seen.clone());
        Ok(LookView {
            number,
            seen,
            incoming,
        })
    }

    /// The question before the merge shown under `look`, if it needs one.
    fn ask(
        &self,
        tools: &Tools,
        repository: &str,
        look: u64,
    ) -> Result<Option<QuestionView>, Problem> {
        let path = tools.repository(repository)?;
        let seen = self.seen(repository, |shown| &mut shown.look, look)?;
        let reader = Reader::new(&tools.git, &path);
        let question = merge::ask_to_merge(&reader, &self.confirmations, &seen)?;
        Ok(question.map(|question| QuestionView::new(question, 0)))
    }

    /// Does the merge shown under `look`, or refuses.
    fn start(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        look: u64,
        token: Option<&str>,
    ) -> Result<Merged, Problem> {
        let path = tools.repository(repository)?;
        let seen = self.seen(repository, |shown| &mut shown.look, look)?;
        let working = self.begin(repository)?;
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        Ok(merge::merge(&reader, &self.confirmations, token, &seen)?)
    }

    /// The repository, if the merge the page was shown is still the one under
    /// way.
    fn under_way(
        &self,
        tools: &Tools,
        repository: &str,
        sides: &Sides,
    ) -> Result<PathBuf, Problem> {
        let path = tools.repository(repository)?;
        match now::now(&Reader::new(&tools.git, &path))? {
            Now::Merging(merge)
                if merge.ours.commit == sides.ours && merge.theirs.commit == sides.theirs =>
            {
                Ok(path)
            }
            _ => Err(changes::stale()),
        }
    }

    fn ask_keep(
        &self,
        tools: &Tools,
        repository: &str,
        sides: &Sides,
        file: &str,
        side: Keep,
    ) -> Result<KeepQuestion, Problem> {
        let path = self.under_way(tools, repository, sides)?;
        let reader = Reader::new(&tools.git, &path);
        let asked = settle::ask_to_keep(&reader, &self.confirmations, &name_of(file)?, side)?;
        Ok(KeepQuestion {
            goes: asked.goes,
            question: QuestionView::new(asked.question, 0),
        })
    }

    fn keep(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        sides: &Sides,
        file: &str,
        side: Keep,
        token: &str,
    ) -> Result<settle::Kept, Problem> {
        let path = self.under_way(tools, repository, sides)?;
        let name = name_of(file)?;
        let trash = self.trash()?;
        let _working = self.begin(repository)?;
        Ok(settle::keep(
            &Reader::new(&tools.git, &path),
            trash,
            &self.confirmations,
            Some(token),
            &name,
            side,
        )?)
    }

    fn open(
        &self,
        tools: &Tools,
        repository: &str,
        sides: &Sides,
        file: &str,
    ) -> Result<(), Problem> {
        let path = self.under_way(tools, repository, sides)?;
        let editor = self.means.editor.as_ref().map_err(|e| e.clone())?;
        let reader = Reader::new(&tools.git, &path);
        Ok(edit::open(&reader, editor, &name_of(file)?)?)
    }

    /// Marks a file as settled. An answer means that nothing was marked, and
    /// that the owner has to say yes first: send its number as `accepted`.
    fn settle(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        sides: &Sides,
        file: &str,
        accepted: Option<u64>,
    ) -> Result<Option<DoubtView>, Problem> {
        let path = self.under_way(tools, repository, sides)?;
        let name = name_of(file)?;
        let accepted = accepted
            .map(|number| self.seen(repository, |shown| &mut shown.doubt, number))
            .transpose()?;
        let _working = self.begin(repository)?;
        match settle::settle(&Reader::new(&tools.git, &path), &name, accepted.as_ref()) {
            Ok(()) => Ok(None),
            Err(MergeError::Doubtful(doubt)) => {
                let message = shown(&doubt);
                let number = self.number(repository, |shown| &mut shown.doubt, *doubt);
                Ok(Some(DoubtView { number, message }))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// The question before an abort. None when nothing can be lost.
    fn ask_abort(
        &self,
        tools: &Tools,
        repository: &str,
        sides: &Sides,
    ) -> Result<Option<QuestionView>, Problem> {
        let path = self.under_way(tools, repository, sides)?;
        let asked = abort::ask_to_abort(&Reader::new(&tools.git, &path), &self.confirmations)?;
        Ok(asked
            .question
            .map(|question| QuestionView::new(question, 0)))
    }

    fn abort(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        sides: &Sides,
        token: Option<&str>,
    ) -> Result<Aborted, Problem> {
        let path = self.under_way(tools, repository, sides)?;
        let trash = self.trash()?;
        let _working = self.begin(repository)?;
        let reader = Reader::new(&tools.git, &path);
        Ok(abort::abort(&reader, trash, &self.confirmations, token)?)
    }

    /// The question before the finish numbered `finish`, if it needs one.
    fn ask_finish(
        &self,
        tools: &Tools,
        repository: &str,
        finish: u64,
    ) -> Result<Option<QuestionView>, Problem> {
        let path = tools.repository(repository)?;
        let seen = self.seen(repository, |shown| &mut shown.finish, finish)?;
        let reader = Reader::new(&tools.git, &path);
        let question = merge::ask_to_finish(&reader, &self.confirmations, &seen)?;
        Ok(question.map(|question| QuestionView::new(question, 0)))
    }

    /// Commits the settled merge that the state numbered `finish` showed.
    fn finish(
        self: &Arc<Self>,
        tools: &Tools,
        repository: &str,
        finish: u64,
        message: &Message,
        token: Option<&str>,
    ) -> Result<Committed, Problem> {
        let path = tools.repository(repository)?;
        let seen = self.seen(repository, |shown| &mut shown.finish, finish)?;
        let working = self.begin(repository)?;
        let reader = Reader::new(&tools.git, &path).cancel(&working.cancel);
        merge::check_finish(&reader, &self.confirmations, token, &seen)?;
        Ok(commit::commit(&reader, &seen, message, None)?)
    }

    fn trash(&self) -> Result<&Trash, Problem> {
        let trash = self.means.trash.as_ref();
        Ok(trash.map_err(|e| MergeError::from(e.clone()))?)
    }

    /// One step at a time in a repository, so a second click does nothing.
    fn begin(self: &Arc<Self>, repository: &str) -> Result<Working, Problem> {
        let mut steps = self.steps();
        if steps.is_closing {
            return Err(Problem::other("Rook is closing, so nothing was done."));
        }
        if steps.works.iter().any(|work| work.repository == repository) {
            return Err(GitError::Busy.into());
        }
        steps.count += 1;
        let (number, cancel) = (steps.count, Cancel::new());
        steps.works.push(Work {
            number,
            repository: repository.into(),
            task: (),
            cancel: Some(cancel.clone()),
        });
        Ok(Working {
            all: Arc::clone(self),
            number,
            repository: repository.into(),
            cancel,
        })
    }

    /// Rook closes: stops a merge and its commit, and waits until every step
    /// has ended, or a file could be left half swapped.
    fn shut(&self) {
        let mut steps = self.steps();
        steps.is_closing = true;
        stop_and_wait(steps, &self.ended, |steps| &steps.works);
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        let mut steps = self.all.steps();
        take_off(&mut steps.works, &self.all.ended, self.number);
        drop(steps);
        (self.all.refresh_view)(&self.repository);
    }
}

/// Holds `Merges` in Tauri's state, and ends its steps when Rook closes.
pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    // Tests can't start the owner's editor: there is none to be had there.
    #[cfg(not(test))]
    let editor = Editor::of_the_owner();
    #[cfg(test)]
    let editor = Err(MergeError::NotOpened("tests start no editor".into()));
    plugin_with(Means {
        trash: Trash::of_the_owner(),
        editor,
    })
}

pub(super) fn plugin_with<R: tauri::Runtime>(means: Means) -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-git-merge")
        .setup(move |app, _| {
            let app_for_views = app.clone();
            let refresh_view =
                move |repository: &str| changes::refresh_view(&app_for_views, repository);
            app.manage(Arc::new(Merges::new(means, refresh_view)));
            Ok(())
        })
        .on_event(|app, event| {
            if let RunEvent::Exit = event
                && let Some(merges) = app.try_state::<Arc<Merges>>()
            {
                merges.shut();
            }
        })
        .build()
}

/// `Merges::state`.
#[tauri::command]
pub async fn git_merge_state(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
) -> Result<StateView, Problem> {
    let merges = Arc::clone(&merges);
    off_main(desk, move |tools| merges.state(tools, &repository)).await
}

/// `Merges::look`.
#[tauri::command]
pub async fn git_merge_look(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
    branch: String,
    remote: bool,
) -> Result<LookView, Problem> {
    let merges = Arc::clone(&merges);
    off_main(desk, move |tools| {
        merges.look(tools, &repository, &branch, remote)
    })
    .await
}

/// `Merges::ask`.
#[tauri::command]
pub async fn git_merge_ask(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
    look: u64,
) -> Result<Option<QuestionView>, Problem> {
    let merges = Arc::clone(&merges);
    off_main(desk, move |tools| merges.ask(tools, &repository, look)).await
}

/// `Merges::start`.
#[tauri::command]
pub async fn git_merge_start(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
    look: u64,
    token: Option<String>,
) -> Result<Merged, Problem> {
    let merges = Arc::clone(&merges);
    off_main(desk, move |tools| {
        merges.start(tools, &repository, look, token.as_deref())
    })
    .await
}

/// `Merges::ask_keep`.
#[tauri::command]
pub async fn git_merge_ask_keep(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
    sides: Sides,
    file: String,
    side: Keep,
) -> Result<KeepQuestion, Problem> {
    let merges = Arc::clone(&merges);
    off_main(desk, move |tools| {
        merges.ask_keep(tools, &repository, &sides, &file, side)
    })
    .await
}

/// `Merges::keep`.
#[tauri::command]
pub async fn git_merge_keep(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
    sides: Sides,
    file: String,
    side: Keep,
    token: String,
) -> Result<settle::Kept, Problem> {
    let merges = Arc::clone(&merges);
    off_main(desk, move |tools| {
        merges.keep(tools, &repository, &sides, &file, side, &token)
    })
    .await
}

/// `Merges::open`.
#[tauri::command]
pub async fn git_merge_open(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
    sides: Sides,
    file: String,
) -> Result<(), Problem> {
    let merges = Arc::clone(&merges);
    off_main(desk, move |tools| {
        merges.open(tools, &repository, &sides, &file)
    })
    .await
}

/// `Merges::settle`.
#[tauri::command]
pub async fn git_merge_settle(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
    sides: Sides,
    file: String,
    accepted: Option<u64>,
) -> Result<Option<DoubtView>, Problem> {
    let merges = Arc::clone(&merges);
    off_main(desk, move |tools| {
        merges.settle(tools, &repository, &sides, &file, accepted)
    })
    .await
}

/// `Merges::ask_abort`.
#[tauri::command]
pub async fn git_merge_ask_abort(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
    sides: Sides,
) -> Result<Option<QuestionView>, Problem> {
    let merges = Arc::clone(&merges);
    off_main(desk, move |tools| {
        merges.ask_abort(tools, &repository, &sides)
    })
    .await
}

/// `Merges::abort`.
#[tauri::command]
pub async fn git_merge_abort(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
    sides: Sides,
    token: Option<String>,
) -> Result<Aborted, Problem> {
    let merges = Arc::clone(&merges);
    off_main(desk, move |tools| {
        merges.abort(tools, &repository, &sides, token.as_deref())
    })
    .await
}

/// `Merges::ask_finish`.
#[tauri::command]
pub async fn git_merge_ask_finish(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
    finish: u64,
) -> Result<Option<QuestionView>, Problem> {
    let merges = Arc::clone(&merges);
    off_main(desk, move |tools| {
        merges.ask_finish(tools, &repository, finish)
    })
    .await
}

/// `Merges::finish`.
#[tauri::command]
pub async fn git_merge_finish(
    desk: State<'_, Arc<Desk>>,
    merges: State<'_, Arc<Merges>>,
    repository: String,
    finish: u64,
    title: String,
    description: String,
    token: Option<String>,
) -> Result<Committed, Problem> {
    let merges = Arc::clone(&merges);
    let message = Message { title, description };
    off_main(desk, move |tools| {
        merges.finish(tools, &repository, finish, &message, token.as_deref())
    })
    .await
}

#[cfg(test)]
mod tests;
