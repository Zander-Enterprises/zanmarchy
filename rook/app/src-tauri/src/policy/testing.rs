//! A fake home folder for the policy's and the engines' tests. Nothing here
//! reads the real HOME, a real secret or a real environment variable.

use std::cell::RefCell;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::Policy;

/// What a test does while one of its folders is searched.
type Meanwhile = (PathBuf, Box<dyn FnOnce() + Send>);

static MEANWHILE: Mutex<Vec<Meanwhile>> = Mutex::new(Vec::new());

/// Has `then` run during the next search of `folder`, so that a test can change
/// things in the middle of a judgment.
pub fn while_searching(folder: &Path, then: impl FnOnce() + Send + 'static) {
    let entry = (folder.to_path_buf(), Box::new(then) as Box<_>);
    MEANWHILE.lock().unwrap().push(entry);
}

/// The policy calls this when it searches `folder`.
pub(super) fn searching(folder: &Path) {
    let mut waiting = MEANWHILE.lock().unwrap();
    let Some(at) = waiting.iter().position(|(wanted, _)| wanted == folder) else {
        return;
    };
    let (_, then) = waiting.remove(at);
    drop(waiting);
    then();
}

/// A temporary folder with a fake home and a fake project. It remembers each
/// file, folder and link it makes, and at the end removes only those.
pub struct Scratch {
    pub root: PathBuf,
    made: RefCell<Vec<PathBuf>>,
}

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let name = format!("rook-policy-{name}-{}-{n}", std::process::id());
        let root = fs::canonicalize(std::env::temp_dir()).unwrap().join(name);
        fs::create_dir(&root).unwrap();
        let scratch = Scratch {
            made: RefCell::new(vec![root.clone()]),
            root,
        };
        scratch.dir(&scratch.project());
        scratch
    }

    pub fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    pub fn project(&self) -> PathBuf {
        self.home().join("Documents/Projects/app")
    }

    /// Rook's own data folder.
    pub fn data(&self) -> PathBuf {
        self.home().join(".local/share/rook")
    }

    /// Makes a folder and those above it.
    pub fn dir(&self, path: &Path) {
        assert!(path.starts_with(&self.root), "{path:?}");
        if path.is_dir() {
            return;
        }
        self.dir(path.parent().unwrap());
        fs::create_dir(path).unwrap();
        self.made.borrow_mut().push(path.to_path_buf());
    }

    /// Remembers what the code under test may make here, to remove it at the
    /// end: a folder before what is in it.
    pub fn adopt(&self, path: &Path) {
        assert!(path.starts_with(&self.root), "{path:?}");
        self.made.borrow_mut().push(path.to_path_buf());
    }

    pub fn file(&self, path: &Path, text: &str) {
        self.dir(path.parent().unwrap());
        fs::write(path, text).unwrap();
        self.made.borrow_mut().push(path.to_path_buf());
    }

    pub fn program(&self, path: &Path, text: &str) {
        self.dir(path.parent().unwrap());
        crate::test_program::write(path, text);
        self.made.borrow_mut().push(path.to_path_buf());
    }

    pub fn link(&self, target: &Path, path: &Path) {
        self.dir(path.parent().unwrap());
        symlink(target, path).unwrap();
        self.made.borrow_mut().push(path.to_path_buf());
    }

    pub fn hard_link(&self, target: &Path, path: &Path) {
        self.dir(path.parent().unwrap());
        fs::hard_link(target, path).unwrap();
        self.made.borrow_mut().push(path.to_path_buf());
    }

    /// Makes what a Git repository's top folder needs to be one.
    pub fn repository(&self, top: &Path, config: &str) {
        let git = top.join(".git");
        self.file(&git.join("HEAD"), "ref: refs/heads/main\n");
        self.file(&git.join("config"), config);
        self.dir(&git.join("objects"));
        self.dir(&git.join("hooks"));
    }

    /// The fake environment: `HOME`, a `PATH`, and `more`.
    pub fn var(&self, more: &[(&str, OsString)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        // The first of two values counts, so `more` can replace the usual ones.
        let mut vars: Vec<(String, OsString)> = more
            .iter()
            .map(|(name, value)| (name.to_string(), value.clone()))
            .collect();
        vars.push(("HOME".into(), self.home().into()));
        vars.push(("PATH".into(), "/usr/bin:/bin".into()));
        move |name| {
            let found = vars.iter().find(|(known, _)| known == name);
            found.map(|(_, value)| value.clone())
        }
    }

    /// Whether the folder that holds `path` still lies in here, so that a link
    /// an engine left behind can't lead a cleanup to other files.
    pub fn still_holds(&self, path: &Path) -> bool {
        let folder = path.parent().and_then(|dir| fs::canonicalize(dir).ok());
        folder.is_some_and(|dir| dir.starts_with(&self.root))
    }

    pub fn policy(&self) -> Policy {
        Policy::new(self.var(&[])).unwrap()
    }
}

impl Policy {
    /// The policy without the rule that a call stays in the session's folder.
    /// For a test of another rule, or of what the sandbox holds back alone.
    pub fn asking_outside(mut self) -> Policy {
        self.asks_outside = true;
        self
    }

    /// The whole deny list below the home folder, read from the list itself:
    /// each place by its full name, and in a backup in `folder` each run of
    /// names that is refused anywhere. A place added to the list is tested
    /// without another edit.
    pub fn every_denied_place(&self, folder: &Path) -> Vec<PathBuf> {
        let mut all = self.places.denied().unwrap();
        let backup = folder.join("backup");
        all.extend(super::secrets::refused_anywhere().map(|name| backup.join(name)));
        all
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for path in self.made.borrow().iter().rev() {
            if *path != self.root && !self.still_holds(path) {
                continue;
            }
            // A folder that still holds something else stays.
            if path.is_dir() && !path.is_symlink() {
                let _ = fs::remove_dir(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[test]
fn a_program_runs_while_other_threads_start_programs() {
    crate::test_wall::require();
    let scratch = Scratch::new("program-race");
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..500 {
                    Command::new("/bin/true").status().unwrap();
                }
            });
        }
        for turn in 0..300 {
            let path = scratch.project().join(format!("turn-{turn}"));
            scratch.program(&path, "#!/bin/sh\nexit 0\n");
            assert!(Command::new(path).status().unwrap().success());
        }
    });
}
