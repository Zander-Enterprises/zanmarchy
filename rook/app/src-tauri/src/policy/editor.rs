//! The editor's entry into the policy: the same link resolution and deny list
//! as the engines' reads, with a question first for files that may hold a
//! sign-in.

use std::ffi::OsStr;
use std::fs::{self, File, Metadata, ReadDir};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use super::changes::is_named_as_rooks;
use super::git_side::GitSide;
use super::login::LoginFiles;
use super::paths::{self, ASK_AGAIN, Budget, Found, Id};
use super::secrets::Secrets;
use super::{Policy, Refusal, Target, may_leak};

/// What the policy says about a path the editor named.
pub(crate) enum EditorVerdict {
    Allowed(EditorTarget),
    /// The file may hold a sign-in, so the owner must confirm first.
    AskFirst(EditorTarget),
    /// No answer of the owner changes this.
    Refused(Refusal),
}

/// A path in a project folder, as it was judged.
#[derive(Debug)]
pub(crate) struct EditorTarget {
    target: Target,
}

impl EditorTarget {
    /// Whether something was there when it was judged, and whether it was a
    /// folder.
    pub(crate) fn is_folder(&self) -> Option<bool> {
        self.target.is_folder()
    }

    /// The real path that was judged.
    pub(crate) fn path(&self) -> &Path {
        &self.target.path
    }

    /// Names this very file, whatever its path leads to later.
    pub(crate) fn identity(&self) -> String {
        self.target
            .node
            .as_ref()
            .map_or_else(String::new, |node| named_by(node.id))
    }

    /// Opens the judged file to read, without following a link or waiting on a
    /// pipe. None if nothing was there, and still nothing is.
    pub(crate) fn open(&self) -> Result<Option<File>, Refusal> {
        self.target.open()
    }
}

/// A folder in a project, judged once. Its deny list is kept so that the
/// entries directly inside it can be checked without building it again.
pub(crate) struct EditorFolder {
    project: PathBuf,
    real: PathBuf,
    /// The folder that was judged, held so that nothing put in its place is listed.
    handle: File,
    secrets: Rc<Secrets>,
}

/// The deny list of the last folder judged, with the credential files Git's
/// settings named there. A walk over many folders builds it again only when
/// those differ, since they are all that changes it from folder to folder.
#[derive(Default)]
pub(crate) struct DenyList(Option<(Vec<PathBuf>, Rc<Secrets>)>);

/// What the listing needs to know about one entry in an `EditorFolder`.
pub(crate) struct EditorEntry {
    pub(crate) is_folder: bool,
    pub(crate) refused: bool,
}

impl EditorFolder {
    /// What is directly in the judged folder.
    pub(crate) fn read(&self) -> io::Result<ReadDir> {
        fs::read_dir(format!("/proc/self/fd/{}", self.handle.as_raw_fd()))
    }

    /// Checks one entry directly inside this folder. The name comes from the
    /// folder's own listing, so it has no `/` and no `..`.
    pub(crate) fn check(&self, name: &OsStr) -> EditorEntry {
        let named = self.real.join(name);
        // Nothing outside is looked at, so not even its kind is told.
        if paths::leaves(&self.project, &named).is_some() {
            return EditorEntry {
                is_folder: false,
                refused: true,
            };
        }
        let plain = paths::plain(&named);
        let found = match paths::resolve(&named) {
            Ok(found) => found,
            Err(_) => {
                // A pipe, a device, a dangling link or something Rook can't
                // follow: it can't be opened either, so it stays refused.
                let is_folder = fs::symlink_metadata(&named).is_ok_and(|meta| meta.is_dir());
                return EditorEntry {
                    is_folder,
                    refused: true,
                };
            }
        };
        let is_folder = found.node.as_ref().is_some_and(|node| node.is_dir);
        let valid_name = name.to_str().is_some_and(|text| paths::vet(text).is_ok());
        let outside = !found.real.starts_with(&self.project);
        let refused = !valid_name
            || found.node.is_none()
            || outside
            || self.secrets.refuse(&plain, &found).is_err();
        EditorEntry { is_folder, refused }
    }
}

impl Policy {
    /// Judges `relative`, a path inside `folder`, a real project folder.
    pub(crate) fn judge_editor(&self, folder: &Path, relative: &Path) -> EditorVerdict {
        match self.editor_target(folder, relative) {
            Ok((target, true)) => EditorVerdict::AskFirst(target),
            Ok((target, false)) => EditorVerdict::Allowed(target),
            Err(refusal) => EditorVerdict::Refused(refusal),
        }
    }

    /// Judges `relative`, a folder inside `folder`, a real project folder. An
    /// empty path is the project folder itself.
    pub(crate) fn editor_folder(
        &self,
        folder: &Path,
        relative: &Path,
    ) -> Result<EditorFolder, Refusal> {
        self.editor_folder_in_walk(folder, relative, &mut DenyList::default())
    }

    /// `editor_folder` for one of many folders of a project: the same rules,
    /// keeping the deny list in `last` for the next one.
    pub(crate) fn editor_folder_in_walk(
        &self,
        folder: &Path,
        relative: &Path,
        last: &mut DenyList,
    ) -> Result<EditorFolder, Refusal> {
        check_editor_spelling(relative, true)?;
        let named = folder.join(relative);
        refuse_leaving(folder, &named, relative)?;
        let plain = paths::plain(&named);
        let found = paths::resolve(&named).map_err(|lost| lost.refusal(&named))?;
        refuse_outside(folder, &found.real, relative)?;
        let around = [folder, plain.as_path(), found.real.as_path()];
        let secrets = self.walk_secrets(folder, &around, last)?;
        secrets.refuse(&plain, &found)?;
        if !found.node.as_ref().is_some_and(|node| node.is_dir) {
            return Err(Refusal::new(format!(
                "{relative:?} is not a folder in this project"
            )));
        }
        Ok(EditorFolder {
            project: folder.to_path_buf(),
            handle: hold_folder(&found)?,
            real: found.real,
            secrets,
        })
    }

    /// The deny list around `paths`: the one in `last` if it was built from the
    /// same credential files, else a new one.
    fn walk_secrets(
        &self,
        folder: &Path,
        paths: &[&Path],
        last: &mut DenyList,
    ) -> Result<Rc<Secrets>, Refusal> {
        let git = GitSide::around(&self.places, paths)?;
        let mut credentials: Vec<PathBuf> = git.credentials.into_keys().collect();
        credentials.sort();
        if let Some((known, secrets)) = &last.0
            && *known == credentials
        {
            return Ok(Rc::clone(secrets));
        }
        let mut secrets = Secrets::now(&self.places, credentials.clone(), Budget::full())?;
        secrets.named_in = Some(folder.to_path_buf());
        let secrets = Rc::new(secrets);
        last.0 = Some((credentials, Rc::clone(&secrets)));
        Ok(secrets)
    }

    /// Refuses a save to `relative` or its real path `target`: names of Rook's
    /// own, anything in `.git`, and files that protect signing in.
    pub(crate) fn refuse_editor_save(
        &self,
        folder: &Path,
        relative: &Path,
        target: &EditorTarget,
    ) -> Result<(), Refusal> {
        let real = target.path();
        let below = real.strip_prefix(folder).unwrap_or(real);
        if in_git_folder(relative) || in_git_folder(below) {
            return Err(Refusal::new(format!(
                "{relative:?} is inside a .git folder, which the editor won't save"
            )));
        }
        if is_named_as_rooks(relative) || is_named_as_rooks(below) {
            return Err(Refusal::new(format!(
                "{relative:?} is named like the files Rook keeps for itself, so the editor won't save it"
            )));
        }
        let login = LoginFiles::now(&self.places)?;
        if login.holds(folder, real)? {
            return Err(Refusal::new(format!(
                "{relative:?} is where a mistake could stop the desktop from logging in, or is in a \
                 repository that a login file or folder links into, so the editor won't save it"
            )));
        }
        Ok(())
    }

    fn editor_target(
        &self,
        folder: &Path,
        relative: &Path,
    ) -> Result<(EditorTarget, bool), Refusal> {
        check_editor_spelling(relative, false)?;

        // Follow every link, then keep only what stays in the project.
        let named = folder.join(relative);
        refuse_leaving(folder, &named, relative)?;
        let plain = paths::plain(&named);
        let found = paths::resolve(&named).map_err(|lost| lost.refusal(&named))?;
        refuse_outside(folder, &found.real, relative)?;

        // The same deny list as an engine's read.
        let around = [folder, plain.as_path(), found.real.as_path()];
        let (mut secrets, _) = self.secrets(&around, Budget::full())?;
        secrets.named_in = Some(folder.to_path_buf());
        secrets.refuse(&plain, &found)?;

        // Only a file that may hold a sign-in asks; a folder is listed or opened
        // as a folder, and a missing file is refused by the editor.
        let file = found.node.as_ref().filter(|node| !node.is_dir);
        let asks = file
            .is_some_and(|node| may_leak(&plain, node.links) || may_leak(&found.real, node.links));
        let target = Target {
            path: found.real,
            node: found.node,
        };
        Ok((EditorTarget { target }, asks))
    }
}

/// Opens the judged folder to hold it, if it is still the one that was judged.
fn hold_folder(found: &Found) -> Result<File, Refusal> {
    let real = &found.real;
    let handle = paths::open_real_folder(real).map_err(|e| paths::unreadable(real, &e))?;
    let meta = handle.metadata().map_err(|e| paths::unreadable(real, &e))?;
    if found
        .node
        .as_ref()
        .is_some_and(|node| node.id == Id::of(&meta))
    {
        return Ok(handle);
    }
    Err(Refusal::new(format!(
        "{real:?} changed while Rook looked at it.{ASK_AGAIN}"
    )))
}

/// Refuses an absolute path or one that goes up with `..`, before any part of
/// it is looked at.
fn check_editor_spelling(relative: &Path, allow_empty: bool) -> Result<(), Refusal> {
    if relative.is_absolute() {
        return Err(Refusal::new(format!(
            "the path {relative:?} is absolute, but the editor takes a path inside the project"
        )));
    }
    if relative
        .components()
        .any(|part| part == Component::ParentDir)
    {
        return Err(Refusal::new(format!(
            "the path {relative:?} goes up with `..`, which the editor refuses"
        )));
    }
    if allow_empty && relative.as_os_str().is_empty() {
        return Ok(());
    }
    let text = relative.to_str().ok_or_else(|| {
        Refusal::new(format!(
            "the path {relative:?} isn't UTF-8, so Rook can't show it"
        ))
    })?;
    paths::vet(text)?;
    for part in relative.components() {
        if let Component::Normal(name) = part {
            let text = name.to_str().ok_or_else(|| {
                Refusal::new(format!(
                    "the path {relative:?} isn't UTF-8, so Rook can't show it"
                ))
            })?;
            paths::vet(text)?;
        }
    }
    Ok(())
}

/// Refuses a path that leaves the project, with the same words whether or not
/// anything is out there: nothing outside is looked at.
fn refuse_leaving(folder: &Path, named: &Path, relative: &Path) -> Result<(), Refusal> {
    match paths::leaves(folder, named) {
        Some(_) => Err(outside(relative)),
        None => Ok(()),
    }
}

/// The same for the real path, as a link can change after `refuse_leaving`.
fn refuse_outside(folder: &Path, real: &Path, relative: &Path) -> Result<(), Refusal> {
    if real.starts_with(folder) {
        return Ok(());
    }
    Err(outside(relative))
}

fn outside(relative: &Path) -> Refusal {
    Refusal::new(format!(
        "{relative:?} leads outside this project's folder, so the editor refuses it"
    ))
}

/// `EditorTarget::identity` of the file that `meta` is of.
pub(crate) fn identity_of(meta: &Metadata) -> String {
    named_by(Id::of(meta))
}

fn named_by(id: Id) -> String {
    format!("{id:?}")
}

/// Whether any part of `below` is a `.git` folder.
fn in_git_folder(below: &Path) -> bool {
    below
        .components()
        .any(|part| part.as_os_str() == OsStr::new(".git"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::testing::Scratch;

    #[test]
    fn a_folder_replaced_after_it_was_judged_is_not_held() {
        let scratch = Scratch::new("editor-hold");
        let folder = scratch.project().join("src");
        scratch.dir(&folder);
        let judged = paths::resolve(&folder).unwrap();
        assert!(hold_folder(&judged).is_ok());

        // The old folder is kept, so that its number can't be given out again.
        let old = scratch.project().join("old");
        fs::rename(&folder, &old).unwrap();
        scratch.adopt(&old);
        fs::create_dir(&folder).unwrap();
        let refusal = hold_folder(&judged).unwrap_err().to_string();
        assert!(refusal.contains("changed while Rook looked"), "{refusal}");
    }
}
