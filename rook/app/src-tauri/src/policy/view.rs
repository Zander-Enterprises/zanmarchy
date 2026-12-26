//! What the rules say to the engines' sandbox (`src/sandbox/`): which places it
//! must leave out, and which it may show only for reading. The sandbox knows no
//! path of its own, so the deny list is written down once.

use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::git_side::{self, GitSide};
use super::paths::{self, Budget, JudgedVisit, Lost, Node, PROJECT_CHAT, SMALLER_FOLDER};
use super::secrets::{EngineSettings, Places, Secrets, SignIn, has_other_names, settings_link};
use super::{Policy, Refusal};

/// What a thread of the walk found an entry to be, or None if it left that open.
type Judged = Option<Result<Look, Refusal>>;

/// The most entries Rook looks at for one start of an engine. More than for a
/// tool call, since this happens once and covers all the engine may see.
const WALK_LIMIT: usize = 2_000_000;

/// How many entries of a walk go by between two looks at whether it is still
/// wanted. Asking can look at the disk.
const ASK_EVERY: usize = 1024;

/// What a sandbox for `folder` shows of the owner's files, besides an engine's
/// own folder and sign-in: the folder, the history of a worktree, and what the
/// adapter asks to `read`. The mounts are made from this list.
/// A sign-in shown below `/tmp` has a path there that no rule refuses, so an
/// adapter may not show one until the policy does.
pub(crate) fn shown_of_owner(folder: &Path, read: &[PathBuf]) -> Result<Vec<PathBuf>, Refusal> {
    let history = git_side::shared_by_worktree(folder)?;
    let own = std::iter::once(folder.to_path_buf());
    Ok(own.chain(history).chain(read.iter().cloned()).collect())
}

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
    /// The password files that Git settings down there name, each with a
    /// settings file that names it. `View::close` makes them private.
    pub passwords: HashMap<PathBuf, PathBuf>,
}

/// A password file that the settings of a repository further down name.
pub(crate) struct Password {
    file: PathBuf,
    settings: PathBuf,
}

impl Password {
    /// Whether `path` is this file or lies in it, under any name.
    pub fn holds(&self, path: &Path) -> bool {
        paths::identity(&self.file).is_some_and(|file| {
            path.ancestors()
                .any(|above| paths::identity(above) == Some(file))
        })
    }

    /// Refuses the start, and says which setting the owner can change. Both
    /// paths are escaped: a stranger may have written the settings.
    pub fn refusal(&self, why: impl Display) -> Refusal {
        Refusal::new(format!(
            "{:?} has a `credential.helper = store --file` setting that names {:?}, and Rook can't \
             keep that file from an engine: {why}. Change or remove that setting.",
            self.settings, self.file
        ))
    }
}

impl Survey {
    /// Drops what isn't there or can't be written anyway.
    fn tidy(&mut self) {
        let Survey {
            left_out,
            covered,
            guarded,
            frozen,
            ..
        } = self;
        covered.retain(|path| !is_in(path, left_out));
        guarded.retain(|path| !is_in(path, left_out));
        // The mount of a guarded folder covers all that is in it.
        let all = guarded.clone();
        guarded.retain(|path| !path.parent().is_some_and(|folder| is_in(folder, &all)));
        frozen.retain(|path| !is_in(path, left_out) && !is_in(path, guarded));
    }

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
        let budget = walk_budget(way_out(folder, self.places.home()));
        let (secrets, git) = self.secrets(&here, budget)?;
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

    /// What the owner can do about a limit that is passed.
    pub fn way_out(&self) -> &'static str {
        self.secrets.way_out()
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

    /// Looks at everything below the real folder `root`, unless `ended`.
    pub fn survey(
        &self,
        root: &Path,
        writes: bool,
        ended: &dyn Fn() -> bool,
    ) -> Result<Survey, Refusal> {
        let mut found = Survey::default();
        let mut repositories = Vec::new();
        let mut settings_links = Vec::new();
        let mut other_links = Vec::new();
        let inside_git = self.git.refuse_write(root).is_err();
        if writes && (inside_git || self.settings.refuse_write(root).is_err()) {
            found.guarded.insert(root.to_path_buf());
        }
        let mut seen = 0;
        self.walk(root, &mut |path, meta, judged| {
            still_wanted(&mut seen, ended)?;
            let (hidden, enter) = self.entry(&mut found, path, meta, judged, ended)?;
            if hidden {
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
            Ok(enter)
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
        for top in &repositories {
            stop_if(ended)?;
            let side = match GitSide::around(&self.places, &[top.as_path()]) {
                Ok(side) => side,
                Err(refusal) if top == root => return Err(refusal),
                Err(_) => {
                    found.left_out.insert(top.clone());
                    continue;
                }
            };
            if writes {
                for path in side.found() {
                    found.guard(root, path);
                }
            }
            found.passwords.extend(side.credentials);
        }
        found.tidy();
        Ok(found)
    }

    /// Makes the password files in `named` private too, by name and by
    /// identity, wherever they lie. Returns those that are new: if there are
    /// any, folders need another look. One that `cant_be_hidden` is true of
    /// can't be kept from an engine.
    pub fn close(
        &mut self,
        named: HashMap<PathBuf, PathBuf>,
        cant_be_hidden: fn(&Path) -> bool,
    ) -> Result<Vec<Password>, Refusal> {
        let known = self.secrets.names();
        let new: Vec<_> = named
            .into_iter()
            .filter(|(file, _)| !known.contains(file))
            .map(|(file, settings)| Password { file, settings })
            .collect();
        if new.is_empty() {
            return Ok(new);
        }
        // Each by itself first, so that the refusal names its setting.
        for password in &new {
            if let Err(Lost::Unclear(why)) = paths::resolve(&password.file) {
                return Err(password.refusal(why));
            }
            if cant_be_hidden(&password.file) {
                return Err(password.refusal("every sandbox has it"));
            }
        }
        let settings = new
            .iter()
            .map(|password| (password.file.clone(), password.settings.clone()));
        self.git.credentials.extend(settings);
        let all = self.git.credentials.keys().cloned().collect();
        self.secrets = Secrets::now(&self.places, all, walk_budget(self.way_out()))?;
        Ok(new)
    }

    /// Looks below `root` again for what is private by now. What `found`
    /// guards stays guarded.
    pub fn leave_out(
        &self,
        root: &Path,
        found: &mut Survey,
        ended: &dyn Fn() -> bool,
    ) -> Result<(), Refusal> {
        let mut seen = 0;
        self.walk(root, &mut |path, meta, judged| {
            still_wanted(&mut seen, ended)?;
            Ok(self.entry(found, path, meta, judged, ended)?.1)
        })?;
        found.tidy();
        Ok(())
    }

    /// Walks everything below `root`, and has most entries looked at on several
    /// threads on the way, since a home folder holds very many.
    fn walk(&self, root: &Path, visit: &mut JudgedVisit<'_, Judged>) -> Result<(), Refusal> {
        // A file with several names is left to the visit: the search for its
        // other names must stop once nothing waits for it.
        let judge =
            |path: &Path, meta: &Metadata| (!has_other_names(meta)).then(|| self.look(path, meta));
        paths::walk_judged(root, &self.secrets.budget.searched, &judge, visit)
    }

    /// One entry of a walk: notes it if it must not be seen, and says whether
    /// it is such a one and which folder the walk goes into.
    fn entry(
        &self,
        found: &mut Survey,
        path: &Path,
        meta: &Metadata,
        judged: Judged,
        ended: &dyn Fn() -> bool,
    ) -> Result<(bool, Option<PathBuf>), Refusal> {
        let look = match judged {
            Some(look) => look?,
            None => {
                self.secrets.seek_linked(meta, ended);
                self.look(path, meta)?
            }
        };
        match look {
            Look::LeftOut => found.left_out.insert(path.to_path_buf()),
            Look::Covered => found.covered.insert(path.to_path_buf()),
            Look::Shown | Look::Locked => false,
        };
        let hidden = matches!(look, Look::LeftOut | Look::Covered);
        let enter = look == Look::Shown && meta.is_dir();
        Ok((hidden, enter.then(|| path.to_path_buf())))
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

/// Counts the entries of one walk, and refuses to go on once `ended` says so.
pub(super) fn still_wanted(seen: &mut usize, ended: &dyn Fn() -> bool) -> Result<(), Refusal> {
    let ask = seen.is_multiple_of(ASK_EVERY);
    *seen += 1;
    if ask {
        stop_if(ended)?;
    }
    Ok(())
}

/// Refuses to go on once `ended` says so.
fn stop_if(ended: &dyn Fn() -> bool) -> Result<(), Refusal> {
    if ended() {
        return Err(Refusal::new(
            "the look through the folder was stopped, since nothing waits for it".into(),
        ));
    }
    Ok(())
}

/// What one look over everything an engine is shown may walk through.
fn walk_budget(way_out: &'static str) -> Budget {
    Budget::of(WALK_LIMIT, WALK_LIMIT).advising(way_out)
}

/// The way out of a limit for a session in `folder`: its chat is a Home chat if
/// that is the `home` folder itself.
fn way_out(folder: &Path, home: &Path) -> &'static str {
    let id = |path: &Path| fs::metadata(path).map(|meta| (meta.dev(), meta.ino()));
    match (id(folder), id(home)) {
        (Ok(folder), Ok(home)) if folder == home => PROJECT_CHAT,
        _ => SMALLER_FOLDER,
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
