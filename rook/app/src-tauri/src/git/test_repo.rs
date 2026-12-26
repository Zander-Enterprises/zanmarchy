//! A temporary repository with a fake HOME, for the tests of the Git code.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

use super::read::{Name, Reader};
use super::run::{Args, Git, GitError, Output};
use super::status::{Change, Status};

/// Nothing deletes it: the wall's `/tmp` is its own and goes with the wall.
pub struct TestRepo {
    pub root: PathBuf,
    pub repo: PathBuf,
    pub git: Arc<Git>,
    env: Vec<(OsString, OsString)>,
}

impl TestRepo {
    pub fn new(name: &str) -> TestRepo {
        TestRepo::with_format(name, "--object-format=sha1")
    }

    pub fn with_format(name: &str, format: &'static str) -> TestRepo {
        crate::test_wall::require();
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let folder = format!("rook-git-{name}-{}-{n}", std::process::id());
        let root = std::env::temp_dir().join(folder);
        let home = root.join("home");
        let repo = root.join("repo");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&repo).unwrap();
        fs::write(
            home.join(".gitconfig"),
            "[user]\n\tname = Test\n\temail = test@example.com\n[init]\n\tdefaultBranch = main\n",
        )
        .unwrap();
        let env: Vec<(OsString, OsString)> = vec![
            ("HOME".into(), home.clone().into()),
            ("XDG_CONFIG_HOME".into(), home.join(".config").into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ];
        let git = Arc::new(Git::with_env("git", env.clone()).unwrap());
        let made = TestRepo {
            root,
            repo,
            git,
            env,
        };
        made.git(&["init", "--quiet", format]);
        made
    }

    pub fn try_git_in(&self, folder: &Path, words: &[&'static str]) -> Result<Output, GitError> {
        let args = words[1..]
            .iter()
            .fold(Args::new(words[0]), |args, &word| args.opt(word));
        self.git.change(folder, &args)
    }

    pub fn try_git(&self, words: &[&'static str]) -> Result<Output, GitError> {
        self.try_git_in(&self.repo, words)
    }

    pub fn git(&self, words: &[&'static str]) {
        self.try_git(words)
            .unwrap_or_else(|e| panic!("{words:?}: {e:?}"));
    }

    pub fn commit_all(&self) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message=test"]);
    }

    pub fn write(&self, name: impl AsRef<Path>, content: impl AsRef<[u8]>) {
        let file = self.repo.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }

    // For the tests of switch, pull and merge: files that are closed to others,
    // and a commit that changes what is at their names.

    pub fn commit_closed_files(&self) {
        for name in [
            "private", "program", "shared", "gone", "turned", "d/under", "e/under", "other",
        ] {
            self.write(name, "1\n");
        }
        self.set_mode("program", 0o755);
        self.commit_all();
    }

    pub fn commit_changes_to_closed_files(&self) {
        for name in ["private", "program", "shared"] {
            self.write(name, "2\n");
        }
        fs::remove_file(self.repo.join("gone")).unwrap();
        fs::remove_file(self.repo.join("turned")).unwrap();
        symlink("other", self.repo.join("turned")).unwrap();
        fs::remove_file(self.repo.join("d/under")).unwrap();
        fs::remove_dir(self.repo.join("d")).unwrap();
        symlink("e", self.repo.join("d")).unwrap();
        self.commit_all();
    }

    /// Git writes a file with the permissions of a new one, so after each of
    /// Git's own checkouts they have to be closed again.
    pub fn close_files(&self) {
        for (name, mode) in [
            ("private", 0o600),
            ("program", 0o700),
            ("gone", 0o600),
            ("turned", 0o600),
            ("d/under", 0o600),
        ] {
            self.set_mode(name, mode);
        }
    }

    /// After the changes: the closed files are still closed, and nothing that a
    /// link now leads to was closed with them.
    pub fn assert_still_closed(&self) {
        for (name, mode) in [
            ("private", 0o600),
            ("program", 0o700),
            ("shared", 0o644),
            ("other", 0o644),
            ("e/under", 0o644),
        ] {
            assert_eq!(self.mode(name), mode, "{name}");
        }
        assert!(!self.repo.join("gone").exists());
        assert!(self.repo.join("turned").is_symlink() && self.repo.join("d").is_symlink());
    }

    pub fn set_mode(&self, name: &str, mode: u32) {
        let permissions = Permissions::from_mode(mode);
        fs::set_permissions(self.repo.join(name), permissions).unwrap();
    }

    pub fn mode(&self, name: &str) -> u32 {
        let meta = self.repo.join(name).symlink_metadata().unwrap();
        meta.permissions().mode() & 0o7777
    }

    /// Git's hook `name`, run in the working folder.
    pub fn hook(&self, name: &str, body: &str) {
        let folder = self.repo.join(".git/hooks");
        fs::create_dir_all(&folder).unwrap();
        script(&folder.join(name), body);
    }

    /// An untracked repository of its own at `name`, with one commit.
    pub fn nested(&self, name: &str) -> PathBuf {
        let folder = self.repo.join(name);
        self.write(format!("{name}/inside"), "1\n");
        for words in [
            &["init", "--quiet"][..],
            &["add", "inside"],
            &["commit", "--quiet", "--message=nested"],
        ] {
            self.try_git_in(&folder, words).unwrap();
        }
        folder
    }

    pub fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.root.join(name);
        script(&path, body);
        path
    }

    /// A `git` that first runs `before`, a piece of shell, on every call.
    /// `$*` holds the arguments of the call.
    pub fn git_after(&self, before: &str) -> Arc<Git> {
        let program = self.script("git-after", &format!("{before}\nexec git \"$@\""));
        Arc::new(Git::with_env(program, self.env.clone()).unwrap())
    }

    /// A folder first on PATH for `git`, with an `ssh`, a `forgejo-api` and a
    /// `gh` that only fail, so the real ones never run. Tests write their own
    /// over them.
    pub fn stand_ins(&mut self) -> PathBuf {
        let bin = self.root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        for name in ["ssh", "forgejo-api", "gh"] {
            script(&bin.join(name), "exit 255");
        }
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        self.env.push(("PATH".into(), path.into()));
        self.git = Arc::new(Git::with_env("git", self.env.clone()).unwrap());
        bin
    }

    /// A `git` whose PATH holds Git and nothing else, so no program for a host
    /// is found.
    pub fn git_alone(&self) -> Arc<Git> {
        let folder = self.root.join("only-git");
        fs::create_dir(&folder).unwrap();
        std::os::unix::fs::symlink(real_git(), folder.join("git")).unwrap();
        let mut env = self.env.clone();
        env.push(("PATH".into(), folder.into()));
        Arc::new(Git::with_env("git", env).unwrap())
    }

    pub fn config(&self, text: &str) {
        append(&self.repo.join(".git/config"), text);
    }

    pub fn global_config(&self, text: &str) {
        append(&self.root.join("home/.gitconfig"), text);
    }

    pub fn reader(&self) -> Reader<'_> {
        Reader::new(&self.git, &self.repo)
    }

    pub fn status(&self) -> Status {
        self.reader().status().unwrap()
    }

    pub fn change(&self, name: &str) -> Change {
        let name = Name::new(name.as_bytes());
        let status = self.status();
        let found = status.changes.iter().find(|c| c.path == name);
        found
            .unwrap_or_else(|| panic!("{name:?} is not in {status:?}"))
            .clone()
    }

    /// Every file in the Git folder, with its content and time.
    pub fn git_folder(&self) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
        let mut found = BTreeMap::new();
        let mut folders = vec![self.repo.join(".git")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let time = path.metadata().unwrap().modified().unwrap();
                found.insert(path.clone(), (fs::read(&path).unwrap(), time));
            }
        }
        found
    }
}

/// The `git` on PATH, for a test that leaves PATH or stands in front of it.
pub fn real_git() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap();
    let mut programs = std::env::split_paths(&path).map(|folder| folder.join("git"));
    programs.find(|git| git.is_file()).unwrap()
}

pub fn script(path: &Path, body: &str) {
    crate::test_program::write(path, &format!("#!/bin/sh\n{body}\n"));
}

pub fn wait_for(path: &Path) {
    let start = Instant::now();
    while !path.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{path:?} never appeared"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn append(file: &Path, text: &str) {
    let mut file = fs::OpenOptions::new().append(true).open(file).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

#[test]
fn a_script_runs_while_other_threads_start_programs() {
    let room = TestRepo::new("script-race");
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..500 {
                    Command::new("/bin/true").status().unwrap();
                }
            });
        }
        for turn in 0..300 {
            let script = room.script(&format!("turn-{turn}"), "exit 0");
            assert!(Command::new(script).status().unwrap().success());
        }
    });
}
