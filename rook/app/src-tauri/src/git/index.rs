//! A private copy of Git's index to stage and commit with, so that the real one
//! changes in one step or not at all. The rules are in docs/rook-git.md.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::read::{Reader, failed};
use super::run::{Args, GitError, Held, Kind, Options, Output};
use crate::random::random_hex;

/// While this lives, it holds `index.lock` as Git itself does, so no other Git
/// changes the index. Git's calls work on the copy. `keep` puts the copy in the
/// index's place; without it, dropping this leaves the index as it was.
pub(super) struct PrivateIndex<'a> {
    reader: Reader<'a>,
    /// Rook's own lock, let go after `drop` has cleaned up.
    held: Held<'a>,
    index: PathBuf,
    lock: PathBuf,
    /// Kept open, so that no other file can get its inode number.
    lock_file: File,
    /// The copy, as Git gets it. In the main working folder it is relative,
    /// as Git's own `GIT_INDEX_FILE` for hooks is: a hook that works in
    /// another repository then does not reach into this one's.
    copy: PathBuf,
}

impl<'a> PrivateIndex<'a> {
    pub(super) fn take(reader: &Reader<'a>) -> Result<PrivateIndex<'a>, GitError> {
        let held = reader.git.hold(reader.path)?;
        let named = reader.read_line(&Args::new("rev-parse").opt("--git-path").opt("index"))?;
        let named = PathBuf::from(OsString::from_vec(named));
        let index = reader.path.join(&named);
        let random = random_hex::<8>().map_err(|e| cannot("name a copy of the index", e))?;
        let copy = named.with_file_name(format!("rook-index-{random}"));

        let lock = with_ending(&index, ".lock");
        let lock_file = File::options()
            .write(true)
            .create_new(true)
            .open(&lock)
            .map_err(|e| match e.kind() {
                ErrorKind::AlreadyExists => GitError::IndexLocked(lock.clone()),
                _ => cannot("lock the index", e),
            })?;
        // From here on, `drop` cleans up.
        let private = PrivateIndex {
            reader: *reader,
            held,
            index,
            lock,
            lock_file,
            copy,
        };
        private.fill()?;
        Ok(private)
    }

    /// Copies the index, if there is one yet.
    fn fill(&self) -> Result<(), GitError> {
        let not_copied = |e| cannot("copy the index", e);
        let meta = match self.index.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(not_copied(e)),
        };
        if meta.is_symlink() {
            return Err(failed("Rook does not change an index that is a link"));
        }
        copy_index(&self.index, &self.on_disk("")).map_err(not_copied)
    }

    pub(super) fn held(&self) -> &Held<'a> {
        &self.held
    }

    /// A second copy, for work that `keep` must not put in the index's place.
    /// It starts as the first copy is now.
    pub(super) fn fill_second(&self) -> Result<(), GitError> {
        let copied = copy_index(&self.on_disk(""), &self.on_disk(".second"));
        copied.map_err(|e| cannot("copy the index", e))
    }

    /// Without the file, Git takes the second copy as an empty index.
    pub(super) fn empty_second(&self) -> Result<(), GitError> {
        let removed = fs::remove_file(self.on_disk(".second"));
        removed.map_err(|e| cannot("remove a copy of the index", e))
    }

    pub(super) fn run_on_second(
        &self,
        args: &Args,
        options: Options<'_>,
    ) -> Result<Output, GitError> {
        let options = Options {
            index_file: Some(with_ending(&self.copy, ".second")),
            ..options
        };
        self.held.run(args, options)
    }

    /// The copy, or a file of Rook's next to it.
    fn on_disk(&self, ending: &str) -> PathBuf {
        with_ending(&self.reader.path.join(&self.copy), ending)
    }

    /// A change that sees and changes the copy, never the index itself.
    pub(super) fn run(&self, args: &Args, options: Options<'_>) -> Result<Output, GitError> {
        self.held.run(args, self.on_copy(options))
    }

    pub(super) fn change(&self, args: &Args) -> Result<Vec<u8>, GitError> {
        let output = self.run(args, self.options())?;
        Ok(output.stdout)
    }

    pub(super) fn read(&self, args: &Args) -> Result<Vec<u8>, GitError> {
        let options = self.on_copy(self.options());
        let git = self.reader.git;
        let output = git.run(self.reader.path, Kind::Read, args, options)?;
        Ok(output.stdout)
    }

    fn options(&self) -> Options<'static> {
        Options {
            cancel: self.reader.cancel.cloned(),
            ..Options::default()
        }
    }

    fn on_copy<'o>(&self, options: Options<'o>) -> Options<'o> {
        Options {
            index_file: Some(self.copy.clone()),
            ..options
        }
    }

    /// A file for Git to read, such as a message. It goes when this does.
    pub(super) fn file(&self, content: &[u8]) -> Result<PathBuf, GitError> {
        fs::write(self.on_disk(".text"), content).map_err(|e| cannot("write a file", e))?;
        Ok(with_ending(&self.copy, ".text"))
    }

    /// The copy becomes the index, in one step.
    pub(super) fn keep(self) -> Result<(), GitError> {
        self.put()
    }

    /// The same, with the locks still held after it. The copy is then gone, so
    /// nothing can work on it any more.
    pub(super) fn put(&self) -> Result<(), GitError> {
        // Someone removed the lock by hand, and another Git may be at work.
        if !self.lock_is_ours() {
            return Err(GitError::IndexLocked(self.lock.clone()));
        }
        fs::rename(self.on_disk(""), &self.index).map_err(|e| cannot("replace the index", e))
    }

    fn lock_is_ours(&self) -> bool {
        let same = |a: fs::Metadata, b: fs::Metadata| (a.dev(), a.ino()) == (b.dev(), b.ino());
        match (self.lock.symlink_metadata(), self.lock_file.metadata()) {
            (Ok(there), Ok(ours)) => same(there, ours),
            _ => false,
        }
    }
}

impl Drop for PrivateIndex<'_> {
    fn drop(&mut self) {
        // A copy's own lock is there only if Git had to be killed.
        for ending in ["", ".lock", ".text", ".second", ".second.lock"] {
            let _ = fs::remove_file(self.on_disk(ending));
        }
        // Never another Git's.
        if self.lock_is_ours() {
            let _ = fs::remove_file(&self.lock);
        }
    }
}

fn copy_index(from: &Path, to: &Path) -> io::Result<()> {
    let mut index = File::open(from)?;
    let meta = index.metadata()?;
    let mut copy = File::create_new(to)?;
    io::copy(&mut index, &mut copy)?;
    copy.set_permissions(meta.permissions())?;
    // Git compares this time with each file's to find those that changed right
    // after they were staged. A newer time would hide them.
    copy.set_modified(meta.modified()?)
}

fn with_ending(path: &Path, ending: &str) -> PathBuf {
    let mut path = path.as_os_str().to_os_string();
    path.push(ending);
    path.into()
}

fn cannot(what: &str, e: io::Error) -> GitError {
    failed(format!("Rook could not {what}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::super::test_repo::TestRepo;
    use super::*;

    #[test]
    fn the_index_changes_only_when_the_copy_is_kept() {
        let r = TestRepo::new("private-index");
        r.write("a", "1\n");
        r.commit_all();
        r.write("a", "2\n");
        let before = r.git_folder();
        let add = Args::new("update-index").path("a");

        let index = PrivateIndex::take(&r.reader()).unwrap();
        index.change(&add).unwrap();
        // Another Git is kept out meanwhile, and Rook's own other changes too.
        assert_eq!(r.try_git(&["add", "a"]).unwrap_err(), GitError::Busy);
        assert!(r.repo.join(".git/index.lock").exists());
        drop(index);
        let mut after = r.git_folder();
        after.retain(|path, _| !path.starts_with(r.repo.join(".git/objects")));
        for (path, seen) in &after {
            assert_eq!(before.get(path), Some(seen), "{path:?}");
        }

        let index = PrivateIndex::take(&r.reader()).unwrap();
        index.change(&add).unwrap();
        index.keep().unwrap();
        assert!(!r.repo.join(".git/index.lock").exists());
        assert!(r.change("a").staged.is_some());
    }

    #[test]
    fn a_lock_of_another_git_is_refused_and_stays() {
        let r = TestRepo::new("foreign-lock");
        r.write("a", "1\n");
        r.commit_all();
        let lock = r.repo.join(".git/index.lock");
        fs::write(&lock, "theirs").unwrap();
        let refused = PrivateIndex::take(&r.reader()).err();
        assert_eq!(refused, Some(GitError::IndexLocked(lock.clone())));
        assert_eq!(fs::read(&lock).unwrap(), b"theirs");

        // One that took the place of Rook's, after someone removed Rook's.
        fs::remove_file(&lock).unwrap();
        let index = PrivateIndex::take(&r.reader()).unwrap();
        fs::remove_file(&lock).unwrap();
        fs::write(&lock, "theirs").unwrap();
        assert_eq!(index.keep(), Err(GitError::IndexLocked(lock.clone())));
        assert_eq!(fs::read(&lock).unwrap(), b"theirs");
    }

    #[test]
    fn a_linked_worktree_has_an_index_of_its_own() {
        let r = TestRepo::new("worktree-index");
        r.write("a", "1\n");
        r.commit_all();
        r.git(&["worktree", "add", "--quiet", "../linked"]);
        let linked = r.root.join("linked");
        fs::write(linked.join("a"), "2\n").unwrap();
        let reader = Reader::new(&r.git, &linked);
        let index = PrivateIndex::take(&reader).unwrap();
        index.change(&Args::new("update-index").path("a")).unwrap();
        // The lock is not in `.git` of either folder, and the error says so.
        let lock = r.repo.join(".git/worktrees/linked/index.lock");
        let held = File::options().write(true).create_new(true).open(&lock);
        assert_eq!(held.unwrap_err().kind(), ErrorKind::AlreadyExists);
        index.keep().unwrap();
        fs::write(&lock, "theirs").unwrap();
        let refused = PrivateIndex::take(&reader).err();
        let Some(GitError::IndexLocked(named)) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!(named.canonicalize().unwrap(), lock.canonicalize().unwrap());
        fs::remove_file(&lock).unwrap();
        assert!(reader.status().unwrap().changes[0].staged.is_some());
        assert_eq!(r.status().total, 0);
    }
}
