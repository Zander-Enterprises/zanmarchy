//! Finds the local files that a target commit would overwrite although Git
//! ignores or does not track them, such as a local `.env`. Git's own checks
//! leave ignored files out. See docs/rook-git.md.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use serde::Serialize;

use super::read::{Name, Reader, Record, SUBMODULE, records, text};
use super::run::{Args, GitError};

/// How many files are named. One is enough to refuse.
pub const NAME_LIMIT: usize = 1000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct InTheWay {
    /// In no fixed order. A folder that could not be read stands for itself.
    pub files: Vec<Name>,
    /// There are more than `NAME_LIMIT`.
    pub more: bool,
}

impl InTheWay {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    fn is_full(&self) -> bool {
        self.files.len() >= NAME_LIMIT
    }

    pub(super) fn add(&mut self, name: Name) {
        if self.is_full() {
            self.more = true;
        } else if !self.files.contains(&name) {
            self.files.push(name);
        }
    }
}

impl Reader<'_> {
    /// Local files, ignored or untracked, where `target` has something else
    /// than the current commit. Anything but an empty answer means: do not go
    /// there. `target` is a commit, or the tree a merge would result in.
    ///
    /// Changes to tracked files are not listed; those are in the status.
    pub fn in_the_way(&self, target: &str) -> Result<InTheWay, GitError> {
        self.in_the_way_of(&self.changes_to(target)?)
    }

    /// The same for changes that `changes_to` gave.
    pub(super) fn in_the_way_of(&self, changes: &[Record]) -> Result<InTheWay, GitError> {
        let index = self.read(&Args::new("ls-files").opt("-z"))?;
        let tracked: HashSet<&[u8]> = index.split(|&b| b == 0).collect();

        let mut found = InTheWay::default();
        for record in changes {
            if record.status != b'D' {
                let submodule = record.new_mode == SUBMODULE;
                self.check(record.path.bytes(), submodule, &tracked, &mut found);
            }
            if found.more {
                break;
            }
        }
        Ok(found)
    }

    /// Every file that differs between the current commit and `target`. A
    /// renamed one is two: the old name goes, the new one comes.
    pub(super) fn changes_to(&self, target: &str) -> Result<Vec<Record>, GitError> {
        self.changes_between(&self.head_or_empty()?, target)
    }

    pub(super) fn changes_between(&self, old: &str, target: &str) -> Result<Vec<Record>, GitError> {
        let mut tree = target.to_string();
        tree.push_str("^{tree}");
        let tree = self.read_line(&Args::new("rev-parse").opt("--verify").name(tree))?;
        let changes = Args::new("diff-tree")
            .opt("-r")
            .opt("-z")
            .opt("--raw")
            .opt("--no-renames")
            .opt("--no-abbrev")
            .name(old)
            .name(text(&tree)?);
        records(&self.read(&changes)?)
    }

    /// Adds what is in the way of one file of the target.
    fn check(&self, name: &[u8], submodule: bool, tracked: &HashSet<&[u8]>, found: &mut InTheWay) {
        // A folder on the way to it can be a file or a link here.
        let slashes = name.iter().enumerate().filter(|&(_, &b)| b == b'/');
        for (end, _) in slashes {
            let folder = &name[..end];
            match self.look_at(folder) {
                Here::Nothing => return,
                Here::Folder => {}
                Here::File => {
                    if !tracked.contains(folder) {
                        found.add(Name::new(folder));
                    }
                    return;
                }
            }
        }
        match self.look_at(name) {
            Here::Nothing => {}
            Here::File => {
                if !tracked.contains(name) {
                    found.add(Name::new(name));
                }
            }
            // Git leaves a folder where a submodule goes as it is.
            Here::Folder if submodule => {}
            Here::Folder => self.files_in(name, tracked, found),
        }
    }

    /// Every untracked file in a folder that a file of the target replaces.
    fn files_in(&self, folder: &[u8], tracked: &HashSet<&[u8]>, found: &mut InTheWay) {
        let mut folders = vec![folder.to_vec()];
        while let Some(folder) = folders.pop() {
            let entries = fs::read_dir(self.path.join(Name::new(&folder)));
            let names: Result<Vec<_>, _> =
                entries.and_then(|entries| entries.map(|e| e.map(|e| e.file_name())).collect());
            let Ok(names) = names else {
                found.add(Name::new(&folder));
                continue;
            };
            for name in names {
                let mut path = folder.clone();
                path.push(b'/');
                path.extend_from_slice(name.as_bytes());
                match self.look_at(&path) {
                    Here::Nothing => {}
                    Here::Folder => folders.push(path),
                    Here::File if tracked.contains(path.as_slice()) => {}
                    Here::File => found.add(Name::new(&path)),
                }
                if found.more {
                    return;
                }
            }
        }
    }

    /// Whether there is a file or a link at exactly this name, not one that a
    /// link on the way to it leads to.
    pub(super) fn is_file_at(&self, name: &Name) -> bool {
        matches!(self.look_above(name), Here::Folder)
            && matches!(self.look_at(name.bytes()), Here::File)
    }

    /// Whether writing a file at this name would first remove something that
    /// has another name: a folder in its place, or a file or link above it.
    pub(super) fn is_blocked(&self, name: &Name) -> bool {
        match self.look_above(name) {
            Here::Nothing => false,
            Here::File => true,
            Here::Folder => matches!(self.look_at(name.bytes()), Here::Folder),
        }
    }

    /// Whether anything besides the files in `going` is at this name, or above
    /// or below it. An empty folder counts: it goes with no file.
    pub(super) fn is_taken(&self, name: &Name, going: &HashSet<Name>) -> bool {
        let bytes = name.bytes();
        let slashes = bytes.iter().enumerate().filter(|&(_, &b)| b == b'/');
        for (end, _) in slashes {
            match self.look_at(&bytes[..end]) {
                Here::Nothing => return false,
                Here::Folder => {}
                Here::File => return !going.contains(&Name::new(&bytes[..end])),
            }
        }
        self.holds_others(bytes, going)
    }

    fn holds_others(&self, name: &[u8], going: &HashSet<Name>) -> bool {
        match self.look_at(name) {
            Here::Nothing => return false,
            Here::File => return !going.contains(&Name::new(name)),
            Here::Folder => {}
        }
        let Ok(entries) = fs::read_dir(self.path.join(Name::new(name))) else {
            return true;
        };
        let mut is_empty = true;
        for entry in entries {
            is_empty = false;
            let Ok(entry) = entry else {
                return true;
            };
            let below = [name, b"/", entry.file_name().as_bytes()].concat();
            if self.holds_others(&below, going) {
                return true;
            }
        }
        is_empty
    }

    /// The first thing above a name that is not a real folder, or `Folder`.
    fn look_above(&self, name: &Name) -> Here {
        let name = name.bytes();
        let slashes = name.iter().enumerate().filter(|&(_, &b)| b == b'/');
        let mut above = slashes.map(|(end, _)| self.look_at(&name[..end]));
        above
            .find(|here| !matches!(here, Here::Folder))
            .unwrap_or(Here::Folder)
    }

    fn look_at(&self, name: &[u8]) -> Here {
        let name = Name::new(name);
        let path: &Path = name.as_ref();
        match self.path.join(path).symlink_metadata() {
            Ok(meta) if meta.is_dir() => Here::Folder,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                Here::Nothing
            }
            // One that cannot be looked at may well be there.
            Ok(_) | Err(_) => Here::File,
        }
    }
}

/// What is at a name in the working folder. A link counts as a file, wherever
/// it leads.
enum Here {
    Nothing,
    Folder,
    File,
}

#[cfg(test)]
mod tests {
    use super::super::test_repo::TestRepo;
    use super::*;
    use std::os::unix::fs::symlink;

    /// `topic` adds what `add` writes; `main` is checked out again after.
    fn with_topic(name: &str, add: impl FnOnce(&TestRepo)) -> TestRepo {
        let r = TestRepo::new(name);
        r.write("f", "1\n");
        r.write("folder/tracked", "1\n");
        r.commit_all();
        r.git(&["checkout", "--quiet", "-b", "topic"]);
        add(&r);
        r.commit_all();
        r.git(&["checkout", "--quiet", "main"]);
        // Ignored here only, as a local rule.
        r.write(".git/info/exclude", ".env\nconfig\nlocal/\n");
        r
    }

    fn in_the_way(r: &TestRepo, target: &str) -> Vec<String> {
        let found = r.reader().in_the_way(target).unwrap();
        assert!(!found.more);
        let mut names: Vec<_> = found.files.iter().map(Name::shown).collect();
        names.sort();
        names
    }

    #[test]
    fn an_ignored_file_that_the_target_has_is_in_the_way() {
        let r = with_topic("env", |r| {
            r.write(".env", "theirs\n");
            r.write("new", "theirs\n");
            r.write("f", "theirs\n");
            r.write("sub/deep", "theirs\n");
        });
        assert!(in_the_way(&r, "topic").is_empty());
        r.write(".env", "secret\n");
        assert_eq!(in_the_way(&r, "topic"), [".env"]);
        r.write("new", "mine\n");
        r.write("sub/deep", "mine\n");
        r.write("sub/other", "mine\n");
        assert_eq!(in_the_way(&r, "topic"), [".env", "new", "sub/deep"]);
        assert!(in_the_way(&r, "main").is_empty());
        // Why the check exists: Git itself overwrites the ignored file.
        std::fs::remove_file(r.repo.join("new")).unwrap();
        std::fs::remove_file(r.repo.join("sub/deep")).unwrap();
        r.git(&["checkout", "--quiet", "topic"]);
        assert_eq!(
            std::fs::read(r.repo.join(".env")).unwrap(),
            b"theirs\n",
            "Git kept the file; is the check still needed?"
        );
    }

    #[test]
    fn a_folder_or_file_that_takes_the_place_of_a_local_one() {
        let r = with_topic("place", |r| {
            // A folder where an ignored file is, and the reverse.
            r.write(".env/inside", "theirs\n");
            r.write("local", "theirs\n");
            r.git(&["rm", "--quiet", "-r", "folder"]);
            r.write("folder", "theirs\n");
        });
        r.write(".env", "secret\n");
        r.write("local/a", "mine\n");
        r.write("local/deep/b", "mine\n");
        r.write("folder/.env", "secret\n");
        assert_eq!(
            in_the_way(&r, "topic"),
            [".env", "folder/.env", "local/a", "local/deep/b"]
        );
    }

    #[test]
    fn a_link_in_the_way_is_named_and_not_followed() {
        let r = with_topic("links", |r| {
            r.write("sub/file", "theirs\n");
            r.write("config", "theirs\n");
        });
        let outside = r.root.join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("file"), "mine\n").unwrap();
        symlink(&outside, r.repo.join("sub")).unwrap();
        symlink(&outside, r.repo.join("config")).unwrap();
        assert_eq!(in_the_way(&r, "topic"), ["config", "sub"]);
    }

    #[test]
    fn it_works_without_commits_and_with_odd_names() {
        let r = with_topic("unborn", |r| {
            r.write(Name::new(b"a\nb \xff"), "theirs\n");
        });
        r.git(&["checkout", "--quiet", "--orphan", "empty"]);
        r.git(&["rm", "--quiet", "-r", "--force", "."]);
        r.write(Name::new(b"a\nb \xff"), "mine\n");
        r.write("f", "mine\n");
        let found = r.reader().in_the_way("topic").unwrap();
        assert_eq!(found.files.len(), 2);
        assert!(found.files.contains(&Name::new(b"a\nb \xff")));
        assert!(found.files.contains(&Name::new(b"f")));
    }

    #[test]
    fn a_removed_but_kept_file_counts_only_when_the_target_changes_it() {
        let r = with_topic("kept", |r| r.write("f", "theirs\n"));
        r.git(&["branch", "same"]);
        r.git(&["rm", "--quiet", "--cached", "f"]);
        assert!(in_the_way(&r, "same").is_empty());
        assert_eq!(in_the_way(&r, "topic"), ["f"]);
    }

    #[test]
    fn a_long_list_is_cut_and_a_bad_target_is_an_error() {
        let r = with_topic("many", |r| r.write("local", "theirs\n"));
        for n in 0..=NAME_LIMIT {
            r.write(format!("local/{n}"), "");
        }
        let found = r.reader().in_the_way("topic").unwrap();
        assert_eq!(found.files.len(), NAME_LIMIT);
        assert!(found.more);
        for target in ["no-such-branch", "--all", ""] {
            assert!(r.reader().in_the_way(target).is_err(), "{target:?}");
        }
    }
}
