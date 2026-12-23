//! What the Git screen keeps between runs, in `$XDG_DATA_HOME/rook/git.json`
//! at mode 0600: the last host and repository, Forgejo's address, the
//! repositories the owner confirmed are on GitHub only, and when each remote
//! was last fetched.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::Serialize;
use serde_json::{Value, json};

use super::hosts::{Remote, is_github};
use super::rule::Side;
use super::run::common_or_own;
use crate::store::StoreError;
use crate::store::file::{self, DIR_NAME, FILE_MODE};

pub const FILE_NAME: &str = "git.json";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub last_host: Option<String>,
    pub last_repository: Option<String>,
    /// Forgejo's host names from its last answer. Empty until Rook has
    /// reached Forgejo once.
    pub forgejo_hosts: BTreeSet<String>,
    /// The repositories the owner confirmed are on GitHub only: the folder,
    /// and the GitHub addresses it had then.
    pub github_only: BTreeMap<String, String>,
    /// The last fetches that worked, by `fetch_key`.
    pub fetched: BTreeMap<String, Fetched>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fetched {
    /// The address, without any password.
    pub from: String,
    /// In seconds since 1970.
    pub at: i64,
}

/// The repository, the same for all its working folders, and the remote.
fn fetch_key(repo: &Path, remote: &str) -> String {
    format!("{}\n{remote}", common_or_own(repo).to_string_lossy())
}

/// Where the file lives, given `$XDG_DATA_HOME` (see `store::file::data_home`).
pub fn path(data_home: &Path) -> PathBuf {
    data_home.join(DIR_NAME).join(FILE_NAME)
}

struct Kept {
    now: Memory,
    /// What the file holds, as far as Rook knows.
    saved: Memory,
}

/// The memory and its file. What Rook goes by is the copy in memory; a change
/// that could not be saved still counts, and the next change saves it too.
pub struct Store {
    file: PathBuf,
    kept: Mutex<Kept>,
}

impl Store {
    /// `file` is `path` of the data folder.
    pub fn open(file: PathBuf) -> Store {
        let saved = Memory::load(&file);
        let kept = Mutex::new(Kept {
            now: saved.clone(),
            saved,
        });
        Store { file, kept }
    }

    /// A copy of what is remembered now.
    pub fn now(&self) -> Memory {
        self.lock().now.clone()
    }

    /// Changes what is remembered, in memory and then in the file, unless the
    /// file holds just that already.
    pub(super) fn update(&self, change: impl FnOnce(&mut Memory)) -> Result<(), StoreError> {
        let mut kept = self.lock();
        change(&mut kept.now);
        if kept.now != kept.saved {
            kept.now.save(&self.file)?;
            kept.saved = kept.now.clone();
        }
        Ok(())
    }

    /// The host and repository the screen showed last.
    pub fn last(&self) -> (Option<Side>, Option<PathBuf>) {
        let now = self.now();
        let side = [Side::Forgejo, Side::GitHub]
            .into_iter()
            .find(|side| now.last_host.as_deref() == Some(side.word()));
        (side, now.last_repository.map(PathBuf::from))
    }

    /// `repo` is None while the owner has chosen a host but no repository on it.
    pub fn remember_last(&self, side: Side, repo: Option<&Path>) -> Result<(), StoreError> {
        self.update(|memory| {
            memory.last_host = Some(side.word().into());
            memory.last_repository = repo.map(|repo| repo.to_string_lossy().into_owned());
        })
    }

    /// When a fetch from this remote last worked, in seconds since 1970. None
    /// if the remote had another address then.
    pub fn last_fetch(&self, repo: &Path, remote: &Remote) -> Option<i64> {
        let now = self.now();
        let last = now.fetched.get(&fetch_key(repo, &remote.name))?;
        (last.from == remote.fetched_from()).then_some(last.at)
    }

    /// Whether the last fetch from this remote that worked was from another
    /// address. False if there was none.
    pub(super) fn was_elsewhere(&self, repo: &Path, remote: &Remote) -> bool {
        let now = self.now();
        let last = now.fetched.get(&fetch_key(repo, &remote.name));
        last.is_some_and(|last| last.from != remote.fetched_from())
    }

    pub(super) fn remember_fetch(
        &self,
        repo: &Path,
        remote: &Remote,
        at: i64,
    ) -> Result<(), StoreError> {
        let key = fetch_key(repo, &remote.name);
        let from = remote.fetched_from().into();
        self.update(|memory| {
            memory.fetched.insert(key, Fetched { from, at });
        })
    }

    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Memory {
    /// What the file holds. A missing, unreadable or damaged file, or a link,
    /// is a fresh start: Rook then knows no Forgejo address and refuses every
    /// push until Forgejo answers again, and GitHub-only repositories must be
    /// confirmed again. The file is left as it is until the next save.
    pub fn load(file: &Path) -> Memory {
        let plain = fs::symlink_metadata(file).is_ok_and(|m| m.is_file());
        let value: Value = plain
            .then(|| fs::read_to_string(file).ok())
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null);
        let text_of = |key: &str| value.get(key).and_then(Value::as_str).map(String::from);
        let hosts = value.get("forgejo_hosts").and_then(Value::as_array);
        let github_only = value.get("github_only").and_then(Value::as_object);
        let fetched = value.get("fetched").and_then(Value::as_object);
        Memory {
            last_host: text_of("last_host"),
            last_repository: text_of("last_repository"),
            // A changed file must not make GitHub count as Forgejo.
            forgejo_hosts: hosts
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|host| !is_github(host))
                .map(String::from)
                .collect(),
            github_only: github_only
                .into_iter()
                .flatten()
                .filter_map(|(folder, address)| Some((folder.clone(), address.as_str()?.into())))
                .collect(),
            fetched: fetched
                .into_iter()
                .flatten()
                .filter_map(|(key, last)| {
                    let from = last.get("from")?.as_str()?.into();
                    let at = last.get("at")?.as_i64()?;
                    Some((key.clone(), Fetched { from, at }))
                })
                .collect(),
        }
    }

    /// Replaces the file whole, so a crash leaves the old one or the new one.
    /// The folder and the file are checked and made private as the store's
    /// are: the owner's, no link, 0700 and 0600.
    pub fn save(&self, file: &Path) -> Result<(), StoreError> {
        let real = file::prepare(file)?;
        let text = json!({
            "last_host": self.last_host,
            "last_repository": self.last_repository,
            "forgejo_hosts": self.forgejo_hosts,
            "github_only": self.github_only,
            "fetched": self.fetched,
        })
        .to_string();
        let next = real.with_extension("json.new");
        let io = |path: &Path| {
            let path = path.to_path_buf();
            move |source| StoreError::Io { path, source }
        };
        // A leftover from a save that was cut off.
        match fs::remove_file(&next) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(io(&next)(e)),
            _ => {}
        }
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(FILE_MODE)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&next)
            .map_err(io(&next))?;
        // The umask may have taken bits away, even the owner's own.
        out.set_permissions(fs::Permissions::from_mode(FILE_MODE))
            .map_err(io(&next))?;
        out.write_all(text.as_bytes()).map_err(io(&next))?;
        out.sync_all().map_err(io(&next))?;
        fs::rename(&next, &real).map_err(io(&real))
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_repo::TestRepo;
    use super::*;
    use std::os::unix::fs::symlink;

    fn memory() -> Memory {
        let fetched = Fetched {
            from: "ssh://git@forge.example.com/o/r.git".into(),
            at: 1_800_000_000,
        };
        Memory {
            last_host: Some("forgejo".into()),
            last_repository: Some("/p/r".into()),
            forgejo_hosts: ["forge.example.com".to_string()].into(),
            github_only: [("/p/r".to_string(), "https://github.com/o/r".to_string())].into(),
            fetched: [("/p/r/.git\norigin".to_string(), fetched)].into(),
        }
    }

    #[test]
    fn what_is_saved_comes_back_from_a_private_file() {
        let s = TestRepo::new("remember");
        let file = path(&s.root.join("data"));
        memory().save(&file).unwrap();
        memory().save(&file).unwrap();
        assert_eq!(Memory::load(&file), memory());
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o600);
        assert!(!file.with_extension("json.new").exists());
    }

    #[test]
    fn a_change_that_was_not_saved_counts_and_is_saved_later() {
        let s = TestRepo::new("remember-retry");
        let folder = s.root.join("data");
        let file = path(&folder);
        // A file where the folder should be: nothing can be saved.
        fs::write(&folder, "").unwrap();
        let store = Store::open(file.clone());
        let change = |memory: &mut Memory| memory.last_host = Some("github".into());
        assert!(store.update(change).is_err());
        assert_eq!(store.last().0, Some(Side::GitHub));
        assert!(store.update(change).is_err());
        fs::remove_file(&folder).unwrap();
        // The same change again: nothing new in memory, but not saved yet.
        store.update(change).unwrap();
        assert_eq!(Memory::load(&file), store.now());
        assert_eq!(Store::open(file).last().0, Some(Side::GitHub));
    }

    #[test]
    fn the_last_host_and_repository_are_remembered() {
        let s = TestRepo::new("remember-last");
        let file = path(&s.root.join("data"));
        let store = Store::open(file.clone());
        assert_eq!(store.last(), (None, None));
        store.remember_last(Side::GitHub, Some(&s.repo)).unwrap();
        let expected = (Some(Side::GitHub), Some(s.repo.clone()));
        assert_eq!(Store::open(file.clone()).last(), expected);
        store.remember_last(Side::Forgejo, None).unwrap();
        assert_eq!(Store::open(file).last(), (Some(Side::Forgejo), None));
    }

    #[test]
    fn a_missing_damaged_or_linked_file_is_a_fresh_start() {
        let s = TestRepo::new("remember-bad");
        let file = path(&s.root);
        assert_eq!(Memory::load(&file), Memory::default());
        memory().save(&file).unwrap();
        let link = s.root.join("link.json");
        symlink(&file, &link).unwrap();
        assert_eq!(Memory::load(&link), Memory::default());
        fs::write(&file, "{\"forgejo_hosts\": [").unwrap();
        assert_eq!(Memory::load(&file), Memory::default());
    }

    #[test]
    fn a_changed_file_cannot_make_github_count_as_forgejo() {
        let s = TestRepo::new("remember-github");
        let file = s.root.join("git.json");
        fs::write(&file, r#"{"forgejo_hosts": ["github.com"]}"#).unwrap();
        assert!(Memory::load(&file).forgejo_hosts.is_empty());
    }
}
