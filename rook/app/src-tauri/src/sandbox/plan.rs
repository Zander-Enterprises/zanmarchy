//! Works out what a sandbox shows of the owner's files. It starts from nothing
//! and adds folders, so whatever isn't named here isn't there.
//!
//! A folder that holds a private place is not mounted as it is. It is rebuilt:
//! an empty folder that can't be written, in which everything else is mounted
//! piece by piece. A cover over the private place would not do, because the
//! kernel drops it when a program outside replaces the file under it, and there
//! would be nothing to cover where the place doesn't exist yet.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::shown_to_all;
use crate::policy::{Look, Refusal, Survey, View, is_in};

/// How one path looks in the sandbox. The sources are real paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Show {
    Read(PathBuf),
    Write(PathBuf),
    /// Empty and read-only, but for what is mounted in it.
    Rebuilt,
    /// A link that leads there.
    Link(PathBuf),
    /// Something that leads nowhere, over a socket, pipe or device.
    Covered,
}

/// Everything shown, each folder before what is in it, and what must not be
/// seen.
#[derive(Default)]
pub struct Plan {
    pub shown: BTreeMap<PathBuf, Show>,
    /// What was asked for by name, and what is guarded with the folders above
    /// it: an engine could make its own in the place of one that is gone. So
    /// without these the sandbox doesn't start. Anything else may be gone.
    pub required: HashSet<PathBuf>,
    pub left_out: HashSet<PathBuf>,
    /// How many places are mounted on their own because of `writes`.
    pub guarded: usize,
}

/// One folder that is added to a plan.
struct Part<'a> {
    view: &'a View,
    writes: bool,
    left_out: HashSet<PathBuf>,
    guarded: HashSet<PathBuf>,
    /// The folders that hold something private, or would if it existed, and
    /// those that must stay as they are.
    rebuilt: HashSet<PathBuf>,
}

/// A real path to show, and what the first look found below it.
struct Looked {
    root: PathBuf,
    writes: bool,
    /// None for a file.
    survey: Option<Survey>,
}

impl Plan {
    /// Adds each real path, with whether it may be written. All are looked at
    /// before any is added, since a repository in one can name a password file
    /// in another. The looks give up once `ended` says so.
    pub fn add_all(
        &mut self,
        view: &mut View,
        wanted: Vec<(PathBuf, bool)>,
        ended: &dyn Fn() -> bool,
    ) -> Result<(), Refusal> {
        let mut all = Vec::new();
        for (root, writes) in wanted {
            let survey = root.is_dir().then(|| view.survey(&root, writes, ended));
            all.push(Looked {
                survey: survey.transpose()?,
                root,
                writes,
            });
        }
        close_passwords(view, &mut all, ended)?;
        for looked in all {
            self.add(view, looked)?;
        }
        Ok(())
    }

    /// Adds one path with everything below it. What the plan shows already
    /// stays as it is.
    fn add(&mut self, view: &View, looked: Looked) -> Result<(), Refusal> {
        let Looked {
            root,
            writes,
            survey,
        } = looked;
        let root = root.as_path();
        self.required.insert(root.to_path_buf());
        let Some(survey) = survey else {
            self.show(root, source(root, writes));
            return Ok(());
        };
        let private = survey.left_out.iter().chain(view.private_names());
        let mut rebuilt = folders_around(private, root);
        rebuilt.extend(survey.frozen.iter().cloned());
        let part = Part {
            view,
            writes,
            rebuilt,
            left_out: survey.left_out,
            guarded: survey.guarded,
        };
        self.lay_out(&part, root)?;
        for folder in &survey.frozen {
            self.lay_out(&part, folder)?;
        }
        for path in &part.guarded {
            let meta = path.symlink_metadata().map_err(|e| unclear(path, &e))?;
            if view.look(path, &meta)? != Look::LeftOut {
                self.require(path, source(path, false));
            }
        }
        for path in part.guarded.iter().chain(&survey.frozen) {
            self.pin_above(path, root, |folder| part.source(folder));
        }
        for path in survey.covered {
            // A rebuilt folder doesn't have it in the first place.
            match path.parent().and_then(|folder| self.shown.get(folder)) {
                Some(Show::Rebuilt) => _ = self.left_out.insert(path),
                _ => self.show(&path, Show::Covered),
            }
        }
        self.left_out.extend(part.left_out);
        self.guarded += part.guarded.len();
        Ok(())
    }

    fn lay_out(&mut self, part: &Part<'_>, folder: &Path) -> Result<(), Refusal> {
        if !part.rebuilt.contains(folder) {
            self.show(folder, part.source(folder));
            return Ok(());
        }
        self.show(folder, Show::Rebuilt);
        let entries = match fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(unclear(folder, &e)),
        };
        for entry in entries {
            let path = entry.map_err(|e| unclear(folder, &e))?.path();
            let meta = match path.symlink_metadata() {
                Ok(meta) => meta,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(unclear(&path, &e)),
            };
            // Judged again, since it may be newer than the survey.
            let look = part.view.look(&path, &meta)?;
            if part.left_out.contains(&path) || matches!(look, Look::LeftOut | Look::Covered) {
                continue;
            }
            if meta.is_symlink() {
                let target = fs::read_link(&path).map_err(|e| unclear(&path, &e))?;
                self.show(&path, Show::Link(target));
            } else if meta.is_dir() {
                self.lay_out(part, &path)?;
            } else {
                // A program outside may replace it, and the engine would go on
                // writing into the old file.
                self.show(&path, source(&path, false));
            }
        }
        Ok(())
    }

    /// Mounts each folder between `root` and `path` onto itself. A mounted
    /// folder can't be renamed, and otherwise an engine could move one away,
    /// with what is guarded in it, and make a new one in its place.
    pub fn pin_above(&mut self, path: &Path, root: &Path, how: impl Fn(&Path) -> Show) {
        let above = path.ancestors().skip(1);
        for folder in above.take_while(|folder| *folder != root && folder.starts_with(root)) {
            self.require(folder, how(folder));
        }
    }

    /// Shows `path` this way, unless the plan shows it already.
    pub fn show(&mut self, path: &Path, how: Show) {
        self.shown.entry(path.to_path_buf()).or_insert(how);
    }

    /// Shows `path` this way, and nothing starts without it.
    pub fn require(&mut self, path: &Path, how: Show) {
        self.required.insert(path.to_path_buf());
        self.show(path, how);
    }

    /// The rebuilt folder with the most in it, and how much that is.
    pub fn most_crowded(&self) -> Option<(&Path, usize)> {
        let mut counts = HashMap::new();
        for folder in self.shown.keys().filter_map(|path| path.parent()) {
            if self.shown.get(folder) == Some(&Show::Rebuilt) {
                *counts.entry(folder).or_insert(0) += 1;
            }
        }
        counts.into_iter().max_by_key(|(_, count)| *count)
    }
}

/// Makes the password files that repositories down there name private, and if
/// one is new, looks again at all that is shown.
fn close_passwords(
    view: &mut View,
    all: &mut [Looked],
    ended: &dyn Fn() -> bool,
) -> Result<(), Refusal> {
    let surveys = all.iter().filter_map(|looked| looked.survey.as_ref());
    let named = surveys.flat_map(|survey| &survey.passwords);
    let named = named.map(|(file, settings)| (file.clone(), settings.clone()));
    let new = view.close(named.collect(), shown_to_all)?;
    if new.is_empty() {
        return Ok(());
    }
    for looked in all {
        // What was asked for by name may be private by now.
        view.follow(&looked.root).map_err(|why| {
            let password = new.iter().find(|password| password.holds(&looked.root));
            password.map_or_else(|| why.clone(), |password| password.refusal(&why))
        })?;
        if let Some(survey) = &mut looked.survey {
            view.leave_out(&looked.root, survey, ended)?;
        }
    }
    Ok(())
}

impl Part<'_> {
    fn source(&self, path: &Path) -> Show {
        source(path, self.writes && !is_in(path, &self.guarded))
    }
}

pub fn source(path: &Path, writes: bool) -> Show {
    if writes {
        Show::Write(path.to_path_buf())
    } else {
        Show::Read(path.to_path_buf())
    }
}

/// Every existing folder from `root` down to one of `private`.
fn folders_around<'a>(private: impl Iterator<Item = &'a PathBuf>, root: &Path) -> HashSet<PathBuf> {
    let below = private.filter(|path| path.starts_with(root));
    below
        .flat_map(|path| path.ancestors().skip(1))
        .filter(|folder| folder.starts_with(root))
        .filter(|folder| folder.symlink_metadata().is_ok_and(|meta| meta.is_dir()))
        .map(Path::to_path_buf)
        .collect()
}

fn unclear(path: &Path, error: &io::Error) -> Refusal {
    Refusal::new(format!("Rook can't tell what {path:?} is: {error}"))
}
