//! What the rules say to the engines' sandbox (`src/sandbox/`): which places it
//! must leave out, and which it may show only for reading. The sandbox knows no
//! path of its own, so the deny list is written down once.

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::git_side::{self, GitSide};
use super::paths::{self, Budget, Node};
use super::secrets::{EngineSettings, Places, Secrets, SignIn, settings_link};
use super::{Policy, Refusal};

/// The most entries Rook looks at for one start of an engine. More than for a
/// tool call, since this happens once and covers all the engine may see.
const WALK_LIMIT: usize = 2_000_000;

/// The rules around one session's folder, as they are now.
pub(crate) struct View {
    places: Places,
    secrets: Secrets,
    git: GitSide,
    /// Empty if the engine may write nothing anyway.
    settings: EngineSettings,
}

/// What the sandbox does with one entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Shown,
    /// Shown, but Rook can't look into it, and neither can the engine: a
    /// folder of another user.
    Locked,
    /// A socket, pipe or device: its name is there, but leads nowhere.
    Covered,
    LeftOut,
}

/// What Rook found below a folder.
#[derive(Default)]
pub(crate) struct Survey {
    /// Private places, and folders this user closed to themself.
    pub left_out: HashSet<PathBuf>,
    pub covered: HashSet<PathBuf>,
    /// The Git side and the engines' settings, if the rest may be written.
    pub guarded: HashSet<PathBuf>,
    /// Folders in which one of those is a link, or has a name but doesn't
    /// exist. Nothing can be mounted there, so the folder has to stay as it is.
    pub frozen: HashSet<PathBuf>,
}

impl Survey {
    /// Guards `path`, if it lies in `root`.
    fn guard(&mut self, root: &Path, path: &Path) {
        let path = paths::plain(path);
        let Ok(below) = path.strip_prefix(root) else {
            return;
        };
        let mut at = root.to_path_buf();
        for name in below {
            let next = at.join(name);
            let there = next.symlink_metadata();
            let on_the_way = next != path;
            if !there.is_ok_and(|meta| meta.is_dir() || (meta.is_file() && !on_the_way)) {
                self.frozen.insert(at);
                return;
            }
            at = next;
        }
        self.guarded.insert(path);
    }

    /// Guards what the links `in_settings` lead to, and what those of `others`
    /// lead to that lie in there, and so on.
    fn guard_linked(
        &mut self,
        root: &Path,
        mut in_settings: Vec<PathBuf>,
        mut others: Vec<PathBuf>,
    ) -> Result<(), Refusal> {
        while !in_settings.is_empty() {
            let mut targets = HashSet::new();
            for link in &in_settings {
                targets.extend(settings_link(link)?);
            }
            for target in &targets {
                self.guard(root, target);
            }
            (in_settings, others) = others.into_iter().partition(|link| is_in(link, &targets));
        }
        Ok(())
    }
}

impl Policy {
    /// The rules for an engine in `folder`, which may write there if `writes`.
    pub(crate) fn view(&self, folder: &Path, writes: bool) -> Result<View, Refusal> {
        let here = [folder];
        let around = if writes { &here[..] } else { &[] };
        let (secrets, git) = self.secrets(&here, Budget::of(WALK_LIMIT, WALK_LIMIT))?;
        Ok(View {
            places: self.places.clone(),
            secrets,
            git,
            settings: EngineSettings::around(around)?,
        })
    }
}

impl View {
    pub fn home(&self) -> &Path {
        self.places.home()
    }

    /// The deny list by full name, also of places that don't exist.
    pub fn private_names(&self) -> &[PathBuf] {
        self.secrets.names()
    }

    /// The real path of something the sandbox is asked to show. A private or
    /// missing one is refused.
    pub fn follow(&self, path: &Path) -> Result<PathBuf, Refusal> {
        let found = paths::resolve(path).map_err(|lost| lost.refusal(path))?;
        self.secrets.refuse(path, &found)?;
        if found.node.is_none() || found.real == Path::new("/") {
            return Err(cant_show(path));
        }
        Ok(found.real)
    }

    /// What the sandbox does with an entry met on a walk.
    pub fn look(&self, path: &Path, meta: &Metadata) -> Result<Look, Refusal> {
        if self.secrets.holds(path, meta)? {
            return Ok(Look::LeftOut);
        }
        let kind = meta.file_type();
        if kind.is_file() || kind.is_symlink() {
            return Ok(Look::Shown);
        }
        if !kind.is_dir() {
            return Ok(Look::Covered);
        }
        // Such as a procfs, which shows other processes.
        if paths::resolve(path).is_err() {
            return Ok(Look::LeftOut);
        }
        // SAFETY: geteuid only reads.
        let user = unsafe { libc::geteuid() };
        Ok(match fs::read_dir(path) {
            Ok(_) => Look::Shown,
            Err(e) if e.kind() == ErrorKind::NotFound => Look::Shown,
            // The engine could make its own folder readable again.
            Err(_) if meta.uid() == user => Look::LeftOut,
            Err(_) => Look::Locked,
        })
    }

    /// Looks at everything below the real folder `root`.
    pub fn survey(&self, root: &Path, writes: bool) -> Result<Survey, Refusal> {
        let mut found = Survey::default();
        let mut repositories = Vec::new();
        let mut settings_links = Vec::new();
        let mut other_links = Vec::new();
        let inside_git = self.git.refuse_write(root).is_err();
        if writes && (inside_git || self.settings.refuse_write(root).is_err()) {
            found.guarded.insert(root.to_path_buf());
        }
        paths::walk(root, &self.secrets.budget.searched, &mut |path, meta| {
            let look = self.look(path, meta)?;
            match look {
                Look::LeftOut => found.left_out.insert(path.to_path_buf()),
                Look::Covered => found.covered.insert(path.to_path_buf()),
                Look::Shown | Look::Locked => false,
            };
            if matches!(look, Look::LeftOut | Look::Covered) {
                return Ok(None);
            }
            if path.ends_with(".git") {
                repositories.extend(path.parent().map(Path::to_path_buf));
            }
            if writes && !is_in(path, &found.guarded) && self.guards(path, meta) {
                found.guard(root, path);
            }
            if writes && meta.is_symlink() {
                let links = match self.settings.refuse_write(path) {
                    Err(_) => &mut settings_links,
                    Ok(()) => &mut other_links,
                };
                links.push(path.to_path_buf());
            }
            let enter = look == Look::Shown && meta.is_dir();
            Ok(enter.then(|| path.to_path_buf()))
        })?;
        if writes {
            for path in self.git.found().chain(self.settings.found()) {
                found.guard(root, path);
            }
            found.guard_linked(root, settings_links, other_links)?;
        }

        // Git's settings can name more: hooks folders under any name, and files
        // with passwords. A repository whose settings Rook can't read is left
        // out as a whole.
        let sides = repositories
            .iter()
            .map(|top| (top, GitSide::around(&self.places, &[top.as_path()])));
        for (top, side) in sides {
            let side = match side {
                Ok(side) => side,
                Err(refusal) if top == root => return Err(refusal),
                Err(_) => {
                    found.left_out.insert(top.clone());
                    continue;
                }
            };
            for file in &side.credentials {
                found.left_out.extend(fs::canonicalize(file));
                found.left_out.insert(file.clone());
            }
            if writes {
                for path in side.found() {
                    found.guard(root, path);
                }
            }
        }
        found.left_out.retain(|path| path.starts_with(root));
        // What isn't there or can't be written anyway needs no more care.
        let Survey {
            left_out,
            covered,
            guarded,
            frozen,
        } = &mut found;
        covered.retain(|path| !is_in(path, left_out));
        guarded.retain(|path| !is_in(path, left_out));
        // The mount of a guarded folder covers all that is in it.
        let all = guarded.clone();
        guarded.retain(|path| !path.parent().is_some_and(|folder| is_in(folder, &all)));
        frozen.retain(|path| !is_in(path, left_out) && !is_in(path, guarded));
        Ok(found)
    }

    /// The Git directory outside `folder` that its history is in, if it is a
    /// worktree.
    pub fn shared_git(&self, folder: &Path) -> Result<Option<PathBuf>, Refusal> {
        git_side::shared_by_worktree(folder)
    }

    /// The sign-in file of `engine` in `home`: the path the engine opens, and
    /// the real file behind it.
    pub fn sign_in(&self, engine: SignIn, home: &Path) -> Result<(PathBuf, PathBuf), Refusal> {
        let named = self.places.sign_in_file(engine, home)?;
        let found = paths::resolve(&named).map_err(|lost| lost.refusal(&named))?;
        let one_file = |node: &Node| !node.is_dir && node.links == 1;
        if !found.node.as_ref().is_some_and(one_file) {
            return Err(cant_show(&named));
        }
        Ok((named, found.real))
    }

    /// The real path of the folder Rook made for this start of the engine. It
    /// is the one place of Rook's own that an engine may see.
    pub fn launch_folder(&self, folder: &Path) -> Result<PathBuf, Refusal> {
        let found = paths::resolve(folder).map_err(|lost| lost.refusal(folder))?;
        let is_dir = found.node.as_ref().is_some_and(|node| node.is_dir);
        if !is_dir || !self.places.is_launch_folder(&found.real) {
            return Err(Refusal::new(format!(
                "{folder:?} is not a folder Rook made for an engine"
            )));
        }
        Ok(found.real)
    }

    fn guards(&self, path: &Path, meta: &Metadata) -> bool {
        self.git.holds(path, meta.is_dir()) || self.settings.refuse_write(path).is_err()
    }
}

/// Whether `path` is one of `places` or lies in one.
pub(crate) fn is_in(path: &Path, places: &HashSet<PathBuf>) -> bool {
    path.ancestors().any(|above| places.contains(above))
}

fn cant_show(path: &Path) -> Refusal {
    Refusal::new(format!(
        "{path:?} is missing, or not something the sandbox can show"
    ))
}
