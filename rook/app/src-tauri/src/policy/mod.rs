//! Rook's rules for what an engine may do on this PC. Every tool call of every
//! engine is judged here, and only this module can make the `Pass` an adapter
//! needs to allow one. When it can't tell what a call would do, it refuses.
//! See docs/rook-engines.md, also for what only the sandbox (#34) can stop.

pub mod call;
mod git_side;
mod paths;
mod secrets;
#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod tests;
mod view;

use std::collections::HashSet;
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

pub use call::{Action, Call, Field, Tool};
pub(crate) use paths::{plain, vet};
pub use secrets::SignIn;
pub(crate) use view::{Look, Survey, View, is_in, shown_of_owner};

use git_side::GitSide;
use paths::{Budget, Found, Id, Lost, Node};
use secrets::{EngineSettings, Places, Secrets};

/// Why something is refused, for the owner and the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal(String);

impl Refusal {
    pub(crate) fn new(why: String) -> Refusal {
        Refusal(why)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

/// How much of a session's work needs a card. No mode changes what is refused.
/// #59 may add another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Every tool call asks.
    AskAlways,
}

impl Mode {
    pub const ALL: [Mode; 1] = [Mode::AskAlways];
}

/// The session a tool call comes from.
#[derive(Clone, Debug)]
pub struct Session {
    /// The real path of the folder it is bound to.
    pub folder: PathBuf,
    pub mode: Mode,
    /// What the engine's sandbox shows of the owner's files besides the
    /// folder's own, such as the engine's program.
    pub reads: Vec<PathBuf>,
}

/// The right to run one judged tool call. Only this module can make one.
#[derive(Debug)]
pub struct Pass(());

/// A file or folder a tool call names, as it was when it was judged.
#[derive(Debug)]
pub struct Target {
    /// Its real path, with every link followed.
    pub path: PathBuf,
    /// The engine's sandbox has nothing there, so the engine can't see it,
    /// whatever the owner says. False whenever Rook can't tell.
    pub unseen: bool,
    node: Option<Node>,
}

impl Target {
    /// Whether something was there when it was judged, and whether that was a
    /// folder.
    pub(crate) fn is_folder(&self) -> Option<bool> {
        self.node.as_ref().map(|node| node.is_dir)
    }

    fn is_same(&self, other: &Target) -> bool {
        let id = |target: &Target| target.node.as_ref().map(|node| node.id);
        self.path == other.path && id(self) == id(other)
    }
}

/// A tool call that waits for the owner's answer. Dropping it allows nothing.
#[derive(Debug)]
pub struct Approval {
    pub call: Call,
    /// The files and folders it names.
    pub targets: Vec<Target>,
    /// Files the engine reads with the call, which it doesn't name.
    pub also: Vec<PathBuf>,
    session: Session,
}

#[derive(Debug)]
pub enum Verdict {
    Ask(Box<Approval>),
    /// No mode and no owner's answer changes this.
    Refuse(Refusal),
}

#[derive(Clone, Debug)]
pub struct Policy {
    places: Places,
}

impl Policy {
    /// `var` reads one environment variable.
    pub fn new(var: impl Fn(&str) -> Option<OsString>) -> Result<Policy, Refusal> {
        Ok(Policy {
            places: Places::from(var)?,
        })
    }

    /// The real path of a folder a session may be bound to.
    pub fn session_folder(&self, folder: &Path) -> Result<PathBuf, Refusal> {
        if !folder.is_absolute() {
            return Err(Refusal::new(format!("{folder:?} is not an absolute path")));
        }
        let found = paths::resolve(folder).map_err(|lost| lost.refusal(folder))?;
        if !found.node.as_ref().is_some_and(|node| node.is_dir) {
            return Err(Refusal::new(format!("{folder:?} is not a folder")));
        }
        let (secrets, _) = self.secrets(&[&found.real], Budget::full())?;
        secrets.refuse(folder, &found)?;
        Ok(found.real)
    }

    pub fn judge(&self, session: &Session, call: Call) -> Verdict {
        let targets = match self.targets(session, &call, Budget::full()) {
            Ok(targets) => targets,
            Err(refusal) => return Verdict::Refuse(refusal),
        };
        match session.mode {
            Mode::AskAlways => Verdict::Ask(Box::new(Approval {
                call,
                targets,
                also: Vec::new(),
                session: session.clone(),
            })),
        }
    }

    /// Turns the owner's yes into a pass. Everything is judged again, since a
    /// path may have been swapped while the card was open.
    pub fn approve(&self, approval: Approval) -> Result<Pass, Refusal> {
        let now = self.targets(&approval.session, &approval.call, Budget::full())?;
        let same = now.len() == approval.targets.len()
            && now
                .iter()
                .zip(&approval.targets)
                .all(|(now, shown)| now.is_same(shown));
        if !same {
            return Err(Refusal::new(
                "a file changed place while the card was open, so it is not what you approved"
                    .into(),
            ));
        }
        Ok(Pass(()))
    }

    /// Everything a call names, or why it is refused.
    fn targets(
        &self,
        session: &Session,
        call: &Call,
        budget: Budget,
    ) -> Result<Vec<Target>, Refusal> {
        let named = call
            .paths()
            .iter()
            .map(|path| Named::follow(&session.folder, path))
            .collect::<Result<Vec<_>, _>>()?;
        // The session's folder counts too: its repository's settings can name
        // files outside it.
        let mut around = vec![session.folder.as_path()];
        for Named { plain, found } in &named {
            around.extend([plain.as_path(), found.real.as_path()]);
        }

        let (secrets, git) = self.secrets(&around, budget)?;
        for Named { plain, found } in &named {
            secrets.refuse(plain, found)?;
        }
        if call.action == Action::Write {
            let settings = EngineSettings::around(&around)?;
            for Named { plain, found } in &named {
                for path in [plain, &found.real] {
                    git.refuse_write(path)?;
                    settings.refuse_write(path)?;
                }
                refuse_unclear_write(found)?;
            }
        } else {
            for Named { found, .. } in &named {
                if let Some(node) = found.node.as_ref().filter(|node| node.is_dir) {
                    self.search(&secrets, &found.real, node.id)?;
                }
            }
        }
        // Where a link leads inside the sandbox can't be told from here, so
        // only a path with no link on its way is ever said to be unseen.
        let target = |Named { plain, found }: Named| Target {
            unseen: plain == found.real
                && crate::sandbox::hides(&session.folder, &session.reads, &found.real),
            path: found.real,
            node: found.node,
        };
        Ok(named.into_iter().map(target).collect())
    }

    /// The deny list and the Git side around `paths`, as they are now.
    fn secrets(&self, paths: &[&Path], budget: Budget) -> Result<(Secrets, GitSide), Refusal> {
        let git = GitSide::around(&self.places, paths)?;
        let credentials = git.credentials.keys().cloned().collect();
        let secrets = Secrets::now(&self.places, credentials, budget)?;
        Ok((secrets, git))
    }

    /// Refuses a folder that holds a private place at any depth, or a link to
    /// one: Rook can't tell what a search leaves out.
    fn search(&self, secrets: &Secrets, folder: &Path, id: Id) -> Result<(), Refusal> {
        #[cfg(test)]
        testing::searching(folder);
        let within = |refusal: Refusal| {
            Refusal::new(format!("{folder:?} can't be searched or listed: {refusal}"))
        };
        let mut entered = HashSet::from([id]);
        paths::walk(folder, &secrets.budget.searched, &mut |path, meta| {
            secrets.refuse_entry(path, meta)?;
            if !meta.is_symlink() {
                let enter = meta.is_dir() && entered.insert(Id::of(meta));
                return Ok(enter.then(|| path.to_path_buf()));
            }
            let found = match paths::resolve(path) {
                Ok(found) => found,
                // Nothing there to read.
                Err(Lost::Dangling) => return Ok(None),
                Err(lost) => return Err(lost.refusal(path)),
            };
            secrets.refuse(path, &found)?;
            match found.node {
                Some(node) if node.is_dir && entered.insert(node.id) => Ok(Some(found.real)),
                _ => Ok(None),
            }
        })
        .map_err(within)
    }
}

/// A path as an engine named it, and where it leads.
struct Named {
    /// With `.` and `..` taken out.
    plain: PathBuf,
    found: Found,
}

impl Named {
    fn follow(folder: &Path, text: &str) -> Result<Named, Refusal> {
        let named = folder.join(paths::vet(text)?);
        let plain = paths::plain(&named);
        let resolve = |path: &Path| paths::resolve(path).map_err(|lost| lost.refusal(path));
        let found = resolve(&named)?;
        // Some programs take `..` out before they follow links. Both ways must
        // lead to one file, or Rook can't tell which one the engine opens.
        if resolve(&plain)?.real != found.real {
            return Err(Refusal::new(format!(
                "{text:?} can mean {plain:?} or {:?}",
                found.real
            )));
        }
        Ok(Named { plain, found })
    }
}

/// Refuses to write a folder, or a file with several names.
fn refuse_unclear_write(found: &Found) -> Result<(), Refusal> {
    let refuse = |why: &str| Err(Refusal::new(format!("{:?} {why}", found.real)));
    match &found.node {
        Some(node) if node.is_dir => refuse("is a folder, not a file"),
        Some(node) if node.links > 1 => {
            refuse("has more than one name, so writing it changes another file")
        }
        _ => Ok(()),
    }
}
