//! The sessions with their folders: the list, a new session, and the relink of
//! one whose folder has gone. A session works in Home, in a project (a folder
//! directly in `~/Documents/Projects`, or one in the home folder that the owner
//! chose with the system's folder chooser) or in a worktree of a project of the
//! projects folder. The window only names a choice, by names or a number and
//! never by a path, and everything about it is checked here.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::claim::overlap;
use super::view::{ChatError, ErrorKind, FolderView, Private};
use super::{Chats, Inner};
use crate::git::repos::common_dir;
use crate::git::run::Git;
use crate::git::worktrees;
use crate::policy::{self, Policy, shared_by_worktree};
use crate::store::projects::ProjectId;
use crate::store::{Folder, SessionId};

/// Where the projects are, in the home folder.
const PROJECTS: &str = "Documents/Projects";
/// The longest title, and the longest name the owner can give, in characters.
const MAX_TITLE: usize = 80;
/// How much of the first question is read for a title. More than the title, as
/// line breaks and rows of spaces are taken out.
pub(super) const TITLE_SOURCE: u32 = 400;

/// What the owner picked for a new session. Home has to be said, so that a
/// request with a mistake in it can't get broad access.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FolderPick {
    Home,
    /// The name of a folder directly in `~/Documents/Projects`.
    Project {
        name: String,
    },
    /// The number of a folder the owner chose with the system's folder chooser.
    Picked {
        project: i64,
    },
    /// A project's worktree that is there.
    Worktree {
        project: String,
        name: String,
    },
    /// A worktree to make, named after `task`, the owner's words.
    NewWorktree {
        project: String,
        task: String,
    },
}

/// The folder in the projects folder that holds the chats' worktrees.
pub(crate) const WORKTREES: &str = ".rook-worktrees";

/// The project and name of a worktree's folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Worktree {
    pub project: String,
    pub name: String,
}

/// What a folder from the system's folder chooser is: what `FolderPick` names
/// it by, and for a chosen one its real path, to show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Chosen {
    /// It is a folder directly in `~/Documents/Projects`, a project already.
    Project {
        name: String,
    },
    Picked {
        project: i64,
        path: String,
    },
}

/// What a session does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    Nothing,
    /// An answer is being written.
    Answering,
    /// Its answer waits for a permission.
    Asking,
}

/// One session in the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SessionView {
    pub session: i64,
    /// The owner's name for it, or else the start of the first question, on one
    /// line; empty before there is either.
    pub title: Private<String>,
    pub folder: FolderView,
    pub doing: Doing,
    /// When it was last used, in milliseconds since 1970.
    pub used_ms: i64,
}

/// The folders a session can be bound to, besides Home.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Projects {
    /// `~/Documents/Projects`, written out. A session's folder is stored like this.
    pub path: String,
    /// Where that is really: another path if it is a link.
    pub real: String,
    pub names: Vec<String>,
    /// How many links, folders that can't be read and folders with a name that
    /// can't be shown there are. Hidden folders and files don't count.
    pub left_out: usize,
    /// The folders the owner chose elsewhere that are still there, each
    /// `Chosen::Picked`, the one chosen first first.
    pub picked: Vec<Chosen>,
}

impl Chats {
    /// Every session, the one used last first.
    pub fn sessions(&self) -> Result<Vec<SessionView>, ChatError> {
        let inner = &self.inner;
        let mut now = inner.lock();
        let listed = now
            .store(&inner.desk)?
            .sessions_with_questions(TITLE_SOURCE)?;
        let doing: Vec<_> = listed
            .iter()
            .map(|(session, _)| {
                let live = now.live.get(&session.id);
                match live.and_then(|live| live.writing.as_ref()) {
                    None => Doing::Nothing,
                    Some(writing) if writing.card.is_some() => Doing::Asking,
                    Some(_) => Doing::Answering,
                }
            })
            .collect();
        // Looking at the folders may be slow, so without the lock, and at each
        // folder once.
        drop(now);
        let mut folders: HashMap<Folder, FolderView> = HashMap::new();
        let mut views = Vec::with_capacity(listed.len());
        for ((session, question), doing) in listed.into_iter().zip(doing) {
            let folder = folders
                .entry(session.folder)
                .or_insert_with_key(|folder| inner.folder_view(folder));
            views.push(SessionView {
                session: session.id.0,
                title: Private(title(&session.title, question.as_deref())),
                folder: folder.clone(),
                doing,
                used_ms: session.updated_ms,
            });
        }
        Ok(views)
    }

    /// The real folders directly in `~/Documents/Projects`.
    pub fn projects(&self) -> Result<Projects, ChatError> {
        let (path, real) = self.inner.projects_folder()?;
        let unreadable = |error: io::Error| {
            let message = format!("{} can't be read: {error}", path.display());
            ChatError::new(ErrorKind::Refused, message)
        };
        let mut names = Vec::new();
        let mut left_out = 0;
        for entry in fs::read_dir(&path).map_err(unreadable)? {
            let Ok(entry) = entry else {
                left_out += 1;
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            if is_file || name.starts_with('.') {
                continue;
            }
            // A name that isn't UTF-8 has U+FFFD in it here, which is refused.
            if check_name(&name).is_ok() && is_real_folder(&entry.path()) {
                names.push(name);
            } else {
                left_out += 1;
            }
        }
        names.sort_by_key(|name| (name.to_lowercase(), name.clone()));
        let chosen = self.inner.lock().store(&self.inner.desk)?.projects()?;
        // Looking at the folders may be slow, so without the lock.
        let picked = chosen
            .into_iter()
            .filter(|(_, path)| is_real_folder(path))
            .map(|(id, path)| Chosen::Picked {
                project: id.0,
                path: path.display().to_string(),
            })
            .collect();
        Ok(Projects {
            path: path.display().to_string(),
            real: real.display().to_string(),
            names,
            left_out,
            picked,
        })
    }

    /// Makes the folder the owner chose with the system's folder chooser a
    /// project, if a session may work there, and says what to name it by.
    /// `picked` comes from that chooser, never from the window.
    pub fn add_project(&self, picked: &Path) -> Result<Chosen, ChatError> {
        let inner = &self.inner;
        let policy = inner.policy()?;
        // A folder a session may be bound to at all, by the policy's own rule.
        let real = policy
            .session_folder(picked)
            .map_err(|why| ChatError::new(ErrorKind::Refused, why.for_owner()))?;
        // A folder directly in the projects folder is a project by its name,
        // also where that folder is a link to a place outside the home folder.
        if let Ok((_, projects)) = inner.projects_folder()
            && real.parent() == Some(projects.as_path())
            && let Some(name) = real.file_name().and_then(|name| name.to_str())
            && check_name(name).is_ok()
        {
            let name = name.to_string();
            return Ok(Chosen::Project { name });
        }
        may_be_chosen(&policy, &real)?;
        let mut now = inner.lock();
        if now.closing {
            return Err(ChatError::new(ErrorKind::Closing, "Rook is closing"));
        }
        let id = now.store(&inner.desk)?.add_project(&real)?;
        Ok(Chosen::Picked {
            project: id.0,
            path: real.display().to_string(),
        })
    }

    /// Starts a session in exactly the picked folder and returns its ID. One there
    /// that nothing was done with is taken again, so that unused ones don't pile
    /// up, but not one of `with_draft`: those hold unsent text in the window.
    /// A new worktree is made first, and is new to every session.
    pub fn create(&self, pick: &FolderPick, with_draft: &[i64]) -> Result<i64, ChatError> {
        let folder = match pick {
            FolderPick::Home => self.inner.home()?,
            FolderPick::Project { .. } | FolderPick::Picked { .. } => {
                self.inner.project_pick(pick)?
            }
            FolderPick::Worktree { project, name } => self.inner.worktree(project, name)?,
            FolderPick::NewWorktree { project, task } => {
                return self.create_in_new_worktree(project, task);
            }
        };
        let except: Vec<_> = with_draft.iter().copied().map(SessionId).collect();
        self.save_session(&folder, Some(&except))
    }

    /// Saves a new session in `folder`, or takes an unused one again, but never
    /// one of `except`. With no `except`, it is always a new one.
    fn save_session(
        &self,
        folder: &Folder,
        except: Option<&[SessionId]>,
    ) -> Result<i64, ChatError> {
        let mut now = self.inner.lock();
        if now.closing {
            return Err(ChatError::new(ErrorKind::Closing, "Rook is closing"));
        }
        let store = now.store(&self.inner.desk)?;
        let unused = match except {
            Some(except) => store.take_unused(folder, except)?,
            None => None,
        };
        let id = match unused {
            Some(unused) => unused,
            None => store.create_session(folder, "")?,
        };
        // One that is taken again is a new chat too.
        now.forget_mode(id);
        Ok(id.0)
    }

    /// Makes a worktree and a session in it. Without the session, neither stays.
    /// Git may take long, so this is not done under the chats' lock.
    fn create_in_new_worktree(&self, project: &str, task: &str) -> Result<i64, ChatError> {
        self.inner.project(project)?;
        let (git, home) = self.inner.git_and_home()?;
        let (projects, real) = self.inner.projects_folder()?;
        let made = worktrees::make(&git, &home, &real, project, task)
            .map_err(|why| ChatError::new(ErrorKind::Refused, why))?;
        let folder = Folder::Project(projects.join(WORKTREES).join(project).join(&made.name));
        let saved = self
            .inner
            .usable(&folder)
            .and_then(|_| self.save_session(&folder, None));
        saved.map_err(|mut error| {
            if let Err(kept) = made.undo(&git) {
                error.message = format!("{}. {kept}", error.message);
            }
            error
        })
    }

    /// What a new worktree of this project would start from.
    pub fn worktree_start(&self, project: &str) -> Result<worktrees::Start, ChatError> {
        self.inner.project(project)?;
        let (git, home) = self.inner.git_and_home()?;
        let (_, projects) = self.inner.projects_folder()?;
        worktrees::start(&git, &home, &projects.join(project))
            .map_err(|why| ChatError::new(ErrorKind::Refused, why))
    }

    /// The folder of the project of this name, for a job in it.
    pub(crate) fn folder_of_project(&self, name: &str) -> Result<PathBuf, ChatError> {
        Ok(self.inner.project(name)?.path().to_path_buf())
    }

    /// Whether a chat is being answered or waits at a card.
    pub(crate) fn is_answering(&self) -> bool {
        let now = self.inner.lock();
        now.live.values().any(|live| live.writing.is_some())
    }

    /// Gives a chat the owner's name for it, on one line. With none it is named
    /// after its first question again.
    pub fn rename(&self, id: i64, name: &str) -> Result<(), ChatError> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.chars().count() > MAX_TITLE {
            let message = format!("a chat's name has at most {MAX_TITLE} characters");
            return Err(ChatError::new(ErrorKind::TooLong, message));
        }
        let mut now = self.inner.lock();
        if now.closing {
            return Err(ChatError::new(ErrorKind::Closing, "Rook is closing"));
        }
        let store = now.store(&self.inner.desk)?;
        if !store.rename(SessionId(id), &name)? {
            return Err(ChatError::no_session(SessionId(id)));
        }
        Ok(())
    }

    /// Whether an answer is being written, or waits at a card, in this folder,
    /// in one above it or in one below it. `folder` is a real path, as each
    /// answer's own is, so links don't hide one.
    pub fn works_in(&self, folder: &Path) -> bool {
        let now = self.inner.lock();
        let mut working = now.live.values().filter_map(|live| live.writing.as_ref());
        working.any(|writing| overlap(folder, &writing.folder))
    }

    /// The real folder of a project chat, if it can be used.
    pub fn project_folder(&self, id: i64) -> Result<PathBuf, ChatError> {
        let (inner, id) = (&self.inner, SessionId(id));
        let session = inner.lock().store(&inner.desk)?.session(id)?;
        let session = session.ok_or(ChatError::no_session(id))?;
        if let Folder::Home(_) = session.folder {
            let message = "a Home chat has no repository of its own";
            return Err(ChatError::new(ErrorKind::Refused, message));
        }
        inner.usable(&session.folder)
    }

    /// The project chat used last whose folder is really `folder`.
    pub fn newest_in(&self, folder: &Path) -> Result<Option<i64>, ChatError> {
        let is_there = |chat: &SessionView| {
            chat.folder.kind == "project"
                && !chat.folder.missing
                && Path::new(&chat.folder.path)
                    .canonicalize()
                    .is_ok_and(|real| real == folder)
        };
        let newest = self.sessions()?.into_iter().find(is_there);
        Ok(newest.map(|chat| chat.session))
    }

    /// Binds a project session whose folder can't be used any more to the picked
    /// project, named or chosen. `from` is the old path as the owner saw it. The
    /// history stays.
    pub fn relink(&self, id: i64, from: &str, pick: &FolderPick) -> Result<(), ChatError> {
        let refused = |why: &str| Err(ChatError::new(ErrorKind::Refused, why));
        let (inner, id) = (&self.inner, SessionId(id));
        let session = inner.lock().may_ask(&inner.desk, id)?;
        let Folder::Project(old) = &session.folder else {
            return refused("a Home session always works in your home folder");
        };
        let changed = "this conversation has another folder now, so nothing was changed";
        if old.display().to_string() != from {
            return refused(changed);
        }
        // Only for a folder that has gone: a relink is no way to take a
        // conversation from one project to another.
        if !inner.folder_view(&session.folder).missing {
            return refused("this conversation's folder is there, so it keeps it");
        }
        // The same checks as for a new session there.
        let new = inner.project_pick(pick)?;

        let mut now = inner.lock();
        // An answer may have begun since, or another relink been quicker.
        now.may_ask(&inner.desk, id)?;
        let store = now.store(&inner.desk)?;
        // What was said of the old project doesn't go under the new one's yes.
        store.set_session_cloud(id, false)?;
        if !store.relink(id, old, new.path())? {
            return refused(changed);
        }
        // The owner picked the mode for the old folder.
        now.forget_mode(id);
        // The engine's own memory is of the old folder. A new conversation gets
        // the history from the store. Ending the old one may take a while.
        let kept = now.kept.take_if(|kept| kept.session == id);
        drop(now);
        drop(kept);
        Ok(())
    }
}

impl Inner {
    /// A session's folder as it is now.
    pub(super) fn folder_view(&self, folder: &Folder) -> FolderView {
        let problem = match (folder, folder.path().canonicalize()) {
            (_, Ok(real)) if real.is_dir() => self.check_place(folder, &real).err(),
            // An old home folder that is gone: putting it back would not help.
            (Folder::Home(old), _) => self.check_home(old, old).err(),
            _ => None,
        };
        let mut view = FolderView::of(folder, problem.map(|problem| problem.message));
        if let Folder::Project(path) = folder {
            view.worktree = worktree_of(path);
            view.picked = self.chosen_number(path);
        }
        view
    }

    /// The number of the chosen project that is exactly `path`. None too if the
    /// store can't be read: what needs the store says so itself.
    fn chosen_number(&self, path: &Path) -> Option<i64> {
        let mut now = self.lock();
        let store = now.store(&self.desk).ok()?;
        store.project_at(path).ok()?.map(|id| id.0)
    }

    /// Git, and the home folder it needs for a worktree.
    fn git_and_home(&self) -> Result<(Arc<Git>, PathBuf), ChatError> {
        let git = (self.desk.git)().map_err(|why| ChatError::new(ErrorKind::Refused, why))?;
        Ok((git, self.home()?.path().to_path_buf()))
    }

    /// The folder of this worktree, if a session can work there.
    fn worktree(&self, project: &str, name: &str) -> Result<Folder, ChatError> {
        for part in [project, name] {
            check_name(part).map_err(|why| ChatError::new(ErrorKind::Refused, why))?;
        }
        let (projects, _) = self.projects_folder()?;
        self.opened(projects.join(WORKTREES).join(project).join(name))
    }

    /// Refuses a folder that isn't the one the session is bound to: `real`, its
    /// real path, must be today's home folder, or the project of that very name in
    /// the projects folder, or a folder the owner chose. One that was replaced by
    /// a link is none of them, also if the link leads to another project. It
    /// takes the lock for a moment, so call it without.
    pub(super) fn check_place(&self, folder: &Folder, real: &Path) -> Result<(), ChatError> {
        let path = match folder {
            Folder::Home(old) => return self.check_home(old, real),
            Folder::Project(path) => path,
        };
        let is_chosen = self.lock().store(&self.desk)?.is_project(path)?;
        check_folder(&self.policy()?, path, real, is_chosen)
    }

    /// The policy for today's home folder.
    fn policy(&self) -> Result<Policy, ChatError> {
        Policy::new(&self.desk.var)
            .map_err(|why| ChatError::new(ErrorKind::Refused, why.for_owner()))
    }

    /// The chosen project with this number, if a session can work there.
    fn picked(&self, id: ProjectId) -> Result<Folder, ChatError> {
        let path = self.lock().store(&self.desk)?.project(id)?;
        let Some(path) = path else {
            let message = "that folder is not one of your projects, or not any more";
            return Err(ChatError::new(ErrorKind::FolderMissing, message));
        };
        self.opened(path)
    }

    /// Refuses a Home session from when the home folder was another one.
    fn check_home(&self, old: &Path, real: &Path) -> Result<(), ChatError> {
        let home = self.home()?.path().to_path_buf();
        if home == old || home.canonicalize().is_ok_and(|home| home == real) {
            return Ok(());
        }
        let message = format!(
            "this conversation works in {}, but your home folder is {} now, so it is not used",
            old.display(),
            home.display()
        );
        Err(ChatError::new(ErrorKind::Refused, message))
    }

    /// See `projects_folder` below, for today's home folder.
    fn projects_folder(&self) -> Result<(PathBuf, PathBuf), ChatError> {
        projects_folder(self.home()?.path())
    }

    /// The project folder of this name, if a session can work there.
    fn project(&self, name: &str) -> Result<Folder, ChatError> {
        check_name(name).map_err(|why| ChatError::new(ErrorKind::Refused, why))?;
        let (projects, _) = self.projects_folder()?;
        self.opened(projects.join(name))
    }

    /// The folder of a project, named or chosen. A new session and a relink ask
    /// this; only a relink can bring another kind, which is refused.
    fn project_pick(&self, pick: &FolderPick) -> Result<Folder, ChatError> {
        match pick {
            FolderPick::Project { name } => self.project(name),
            FolderPick::Picked { project } => self.picked(ProjectId(*project)),
            _ => {
                let message = "a conversation can be relinked only to a project";
                Err(ChatError::new(ErrorKind::Refused, message))
            }
        }
    }

    /// The session folder `path`, if it can be opened and used.
    fn opened(&self, path: PathBuf) -> Result<Folder, ChatError> {
        if !is_real_folder(&path) {
            let message = format!(
                "{} is not a folder Rook can open, or not any more",
                path.display()
            );
            return Err(ChatError::new(ErrorKind::FolderMissing, message));
        }
        let folder = Folder::Project(path);
        self.usable(&folder)?;
        Ok(folder)
    }
}

/// Which worktree `path` is, going by its shape alone:
/// `.rook-worktrees/<project>/<name>`. None for any other folder. Whether it
/// really is one is for `check_project`.
pub(crate) fn worktree_of(path: &Path) -> Option<Worktree> {
    let of_project = path.parent()?;
    if of_project.parent()?.file_name()? != WORKTREES {
        return None;
    }
    let part = |path: &Path| {
        let name = path.file_name()?.to_str()?;
        check_name(name).is_ok().then(|| name.to_string())
    };
    Some(Worktree {
        project: part(of_project)?,
        name: part(path)?,
    })
}

/// The project folder that a chat in `path` belongs to, whose notes it shares: a
/// worktree's project, or else `path` itself.
pub(crate) fn project_of_folder(path: &Path) -> PathBuf {
    let worktree = worktree_of(path);
    match (worktree, path.ancestors().nth(3)) {
        (Some(worktree), Some(projects)) => projects.join(worktree.project),
        _ => path.to_path_buf(),
    }
}

/// The project of a chat in `folder`, for its notes and its yes to the cloud:
/// none for Home.
pub(crate) fn project_of_chat(folder: &Folder) -> Option<PathBuf> {
    match folder {
        Folder::Project(path) => Some(project_of_folder(path)),
        Folder::Home(_) => None,
    }
}

/// A project chat's folder by name: `<project> / <name>` for a worktree.
pub(crate) fn folder_label(path: &Path) -> String {
    match worktree_of(path) {
        Some(Worktree { project, name }) => format!("{project} / {name}"),
        None => path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    }
}

/// Refuses the session folder `path`, whose real path is `real`, unless it is
/// one a project session may work in: a folder the owner chose (`is_chosen`:
/// the store has exactly `path`), by `check_chosen`, or else one of the
/// projects folder, by `check_project`. A folder with a worktree's shape is
/// never taken as a chosen one, so the rule that a worktree and its project name
/// each other can't be passed by. The chat and the editor ask this.
pub(crate) fn check_folder(
    policy: &Policy,
    path: &Path,
    real: &Path,
    is_chosen: bool,
) -> Result<(), ChatError> {
    if is_chosen && worktree_of(path).is_none() {
        return check_chosen(policy, path, real);
    }
    check_project(policy.home(), path, real)
}

/// Refuses the chosen folder `path` unless it leads to itself and may still be
/// chosen. It is kept by its real path, so a link put in its place leads
/// elsewhere. What may be chosen is asked again at every use: the home folder
/// can move, and the store is no proof that the rules held.
fn check_chosen(policy: &Policy, path: &Path, real: &Path) -> Result<(), ChatError> {
    if real != path {
        return Err(leads_elsewhere(real, path));
    }
    may_be_chosen(policy, real)
}

fn leads_elsewhere(real: &Path, wanted: &Path) -> ChatError {
    let message = format!(
        "this project's folder leads to {} and not to {}, so it is not used",
        real.display(),
        wanted.display()
    );
    ChatError::new(ErrorKind::Refused, message)
}

/// Refuses the project folder `path` unless `real`, its real path, is the project
/// of that very name in the projects folder of `home`, or a worktree of that
/// name and project which shares that project's Git directory. No link may be
/// on the way. A project goes by its name only if `path` is the one of that name
/// in the projects folder: a folder of the same name kept elsewhere does not.
pub(crate) fn check_project(home: &Path, path: &Path, real: &Path) -> Result<(), ChatError> {
    let (named, projects) = projects_folder(home)?;
    let worktree = worktree_of(path);
    let expected = match &worktree {
        Some(it) => projects.join(WORKTREES).join(&it.project).join(&it.name),
        None => {
            let name = path.file_name().unwrap_or_default();
            check_name(&name.to_string_lossy())
                .map_err(|why| ChatError::new(ErrorKind::Refused, why))?;
            if path != named.join(name) {
                return Err(not_a_project(path, real));
            }
            projects.join(name)
        }
    };
    if real != expected {
        return Err(leads_elsewhere(real, &expected));
    }
    match worktree {
        Some(it) => check_shared(&projects.join(it.project), real),
        None => Ok(()),
    }
}

/// Why a folder kept outside the projects folder, which the owner did not
/// choose or has forgotten, is not used.
fn not_a_project(path: &Path, real: &Path) -> ChatError {
    if real != path {
        return leads_elsewhere(real, path);
    }
    let message = format!(
        "{} is not in your projects folder and is not a folder you allow for chats, or not \
         any more, so it is not used",
        path.display()
    );
    ChatError::new(ErrorKind::Refused, message)
}

/// Refuses `worktree` unless it and `project` name each other: see
/// `shared_by_worktree`. It reads a few small files and runs no Git.
fn check_shared(project: &Path, worktree: &Path) -> Result<(), ChatError> {
    let shared = shared_by_worktree(worktree).ok().flatten();
    if is_real_folder(project) && shared.is_some() && shared == common_dir(project) {
        return Ok(());
    }
    let message = format!(
        "{} is no worktree of {}, or not any more, so it is not used",
        worktree.display(),
        project.display()
    );
    Err(ChatError::new(ErrorKind::Refused, message))
}

/// Refuses `real`, a real path, as a chosen project unless it is in the home
/// folder and not the home folder itself or one that holds it, with no hidden
/// folder and no name that can't be shown on the way to it.
fn may_be_chosen(policy: &Policy, real: &Path) -> Result<(), ChatError> {
    let refused = |why: String| ChatError::new(ErrorKind::Refused, why);
    if policy.holds_home(real) {
        return Err(refused(format!(
            "{} is your home folder or holds it. Start a Home session to work there",
            real.display()
        )));
    }
    let home = policy.home();
    let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let Ok(inside) = real.strip_prefix(&home) else {
        return Err(refused(format!(
            "{} is not in your home folder, so it can't be a project",
            real.display()
        )));
    };
    for part in inside.components() {
        // A name that isn't UTF-8 has U+FFFD in it here, which is refused.
        check_name(&part.as_os_str().to_string_lossy())
            .map_err(|why| refused(format!("{} can't be a project: {why}", real.display())))?;
    }
    Ok(())
}

/// `~/Documents/Projects` as named, and its real path. It may be a link, but
/// not to the home folder or above: then a project could hold all of Home.
fn projects_folder(home: &Path) -> Result<(PathBuf, PathBuf), ChatError> {
    let named = home.join(PROJECTS);
    let opened = |path: &Path| {
        let real = path.canonicalize();
        real.map_err(|error| {
            let message = format!("{} can't be opened: {error}", path.display());
            ChatError::new(ErrorKind::FolderMissing, message)
        })
    };
    let (real, home) = (opened(&named)?, opened(home)?);
    if home.starts_with(&real) {
        let message = format!(
            "{} leads to your home folder or one above it, so its folders are not used as \
             projects",
            named.display()
        );
        return Err(ChatError::new(ErrorKind::Refused, message));
    }
    Ok((named, real))
}

/// Refuses anything but the plain, visible name of one folder.
fn check_name(name: &str) -> Result<(), String> {
    policy::vet(name).map_err(|why| why.to_string())?;
    // This takes out `.` and `..` too.
    if name.starts_with('.') || name.contains('/') {
        return Err(format!("{name:?} is not the name of a project folder"));
    }
    Ok(())
}

/// Whether `path` itself is a folder that can be read, and no link to one.
fn is_real_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.is_dir()) && fs::read_dir(path).is_ok()
}

/// A session's title: its own, or else its first question, on one line and cut
/// short. It can hold anything the owner pasted, so the window shows it as text.
pub(super) fn title(own: &str, question: Option<&str>) -> String {
    let source = if own.is_empty() {
        question.unwrap_or_default()
    } else {
        own
    };
    let line = source.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(MAX_TITLE) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_the_first_question_on_one_short_line() {
        assert_eq!(title("", None), "");
        assert_eq!(title("", Some(" fix\n\n\tthe\u{2028}bar ")), "fix the bar");
        assert_eq!(title("Own", Some("question")), "Own");
        let exact = "ü".repeat(MAX_TITLE);
        assert_eq!(title("", Some(&exact)), exact);
        assert_eq!(title("", Some(&format!("{exact}ü"))), format!("{exact}…"));
    }

    #[test]
    fn only_the_plain_name_of_one_folder_is_a_name() {
        for name in ["app", "My App", "grüße", "a.b", "-x"] {
            assert_eq!(check_name(name), Ok(()), "{name:?}");
        }
        for name in [
            "",
            ".",
            "..",
            ".git",
            "a/b",
            "/etc",
            "../x",
            "app/",
            " app",
            "a\nb",
            "a\u{202e}b",
            "a\u{e0041}",
            "a\u{fffd}",
            "~",
        ] {
            assert!(check_name(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn home_has_to_be_said() {
        let pick = |text: &str| serde_json::from_str::<FolderPick>(text);
        assert_eq!(pick(r#"{"kind":"home"}"#).unwrap(), FolderPick::Home);
        let name = "app".to_string();
        assert_eq!(
            pick(r#"{"kind":"project","name":"app"}"#).unwrap(),
            FolderPick::Project { name }
        );
        for wrong in ["{}", "null", r#"{"kind":"project"}"#, r#"{"name":"app"}"#] {
            assert!(pick(wrong).is_err(), "{wrong}");
        }
    }
}
