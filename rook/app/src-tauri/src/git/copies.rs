//! The Git side of a team job: a branch of its own and a working copy for each
//! task (`git worktree`), so that coders reach neither each other's files nor the
//! owner's. Only Rook runs Git here, and never a hook: a coder could have changed
//! one. The rules are in docs/rook-team.md.

use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use super::read::{Name, Reader, failed, text};
use super::run::{Args, Git, GitError, Kind, Options, Output};

/// The longest change a reviewer gets, in bytes.
const MAX_CHANGE: u64 = 256 * 1024;

/// How long a change waits for another one in the same repository: another
/// task's, or one on the Git screen.
const TURN: Duration = Duration::from_secs(60);

/// The copy in which the job's branch is checked out. No task may have this name.
pub(crate) const WHOLE: &str = "whole";

/// A job's branch and its copies.
#[derive(Debug)]
pub struct Copies {
    /// The owner's own checkout.
    repo: PathBuf,
    /// The commit the job's branch began at.
    base: String,
    /// The folder that holds them all, which only this job uses.
    folder: PathBuf,
    branch: String,
}

/// Why a task's work was not taken over.
#[derive(Debug, PartialEq, Eq)]
pub enum NotTaken {
    /// The coder can mend it: what it did wrong.
    Coder(String),
    Git(GitError),
}

impl From<GitError> for NotTaken {
    fn from(error: GitError) -> NotTaken {
        NotTaken::Git(error)
    }
}

/// What is there of a job once it has ended.
#[derive(Debug, PartialEq, Eq)]
pub struct Left {
    /// The branch, if a task was kept on it.
    pub branch: Option<String>,
    /// The folder with the copies that hold unfinished work.
    pub folder: Option<PathBuf>,
}

/// A task's work as one commit, which is on no branch yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub commit: String,
    /// The change as a patch, for the reviewer.
    pub patch: String,
}

impl Copies {
    /// Makes the job's branch, `rook/<job>`, at the commit the owner's `repo` is
    /// at now, and its copy in a new folder in `place`. What the owner hasn't
    /// committed is not in it. The owner's own checkout stays as it is.
    pub fn begin(git: &Git, repo: &Path, place: &Path, job: &str) -> Result<Copies, GitError> {
        let head = Reader::new(git, repo).head()?;
        let head = head.ok_or_else(|| failed("this repository has no commits yet"))?;
        // Git needs the owner's name for each commit. Better to hear of it now.
        change(git, repo, Args::new("var").opt("GIT_COMMITTER_IDENT"))?;
        let copies = Copies {
            repo: repo.into(),
            base: head.clone(),
            folder: place.join(job),
            branch: format!("rook/{job}"),
        };
        let mut folder = fs::DirBuilder::new();
        folder.mode(0o700);
        let made = fs::create_dir_all(place).and_then(|()| folder.create(&copies.folder));
        made.map_err(|error| failed(format!("Rook can't make the job's folder: {error}")))?;
        let args = Args::new("worktree")
            .opt("add")
            .opt("--quiet")
            .opt("--no-track")
            .opt("-b")
            .name(&copies.branch)
            .path(copies.whole())
            .path(head);
        change(git, repo, args)?;
        Ok(copies)
    }

    /// Removes what earlier jobs of `repo` left when Rook ended in their middle:
    /// the copies of their branches, which hold nothing else. A copy of a task
    /// may hold work, so it stays. No other job may run.
    pub fn sweep(git: &Git, repo: &Path, place: &Path) {
        let Ok(jobs) = fs::read_dir(place) else {
            return;
        };
        for job in jobs.flatten() {
            let folder = job.path();
            let whole = folder.join(WHOLE);
            if !whole.is_dir() {
                continue;
            }
            // Rook may have ended while it added a task to the branch.
            drop(change(git, &whole, Args::new("cherry-pick").opt("--abort")));
            // Git refuses one that is another repository's or holds a change.
            if remove_copy(git, repo, &whole).is_ok() {
                drop(fs::remove_dir(folder));
            }
        }
    }

    /// Tidies up at the end of the job. The branch is free for the owner's own
    /// checkout then, or gone if no task was kept. A copy with unfinished work stays.
    pub fn finish(&self, git: &Git) -> Left {
        let kept = Reader::new(git, &self.whole()).head();
        let is_empty = kept.is_ok_and(|head| head.as_deref() == Some(&*self.base));
        let is_removed = remove_copy(git, &self.repo, &self.whole()).is_ok();
        if is_removed && is_empty {
            // Only while it is still at the commit it began at.
            let branch = Args::new("update-ref")
                .opt("-d")
                .name(format!("refs/heads/{}", self.branch))
                .name(&self.base);
            drop(change(git, &self.repo, branch));
        }
        // Refused while a copy is in it.
        let is_gone = fs::remove_dir(&self.folder).is_ok();
        Left {
            branch: (!is_empty).then(|| self.branch.clone()),
            folder: (!is_gone).then(|| self.folder.clone()),
        }
    }

    pub fn branch(&self) -> &str {
        &self.branch
    }

    /// The copy of the whole job, which holds every task that was kept.
    pub fn whole(&self) -> PathBuf {
        self.folder.join(WHOLE)
    }

    /// The task's copy, made from the job's branch as it is now. A second try
    /// goes on in the copy of the first.
    pub fn of_task(&self, git: &Git, task: &str) -> Result<PathBuf, GitError> {
        if task == WHOLE {
            return Err(failed(format!("a task can't be called {WHOLE:?}")));
        }
        let copy = self.folder.join(task);
        if copy.join(".git").is_file() {
            return Ok(copy);
        }
        let args = Args::new("worktree")
            .opt("add")
            .opt("--quiet")
            .opt("--detach")
            .path(&copy)
            .path(&self.branch);
        change(git, &self.whole(), args)?;
        Ok(copy)
    }

    /// Commits what the coder changed in the task's copy, if it changed only
    /// `files`. A try that follows one that was committed starts from there, and
    /// its commit takes the place of the old one.
    pub fn take(
        &self,
        git: &Git,
        task: &str,
        files: &[String],
        message: &str,
    ) -> Result<Taken, NotTaken> {
        let copy = self.folder.join(task);
        let reader = Reader::new(git, &copy);
        let changed = reader.status()?.changes;
        let is_named = |name: &Name| files.iter().any(|file| file.as_bytes() == name.bytes());
        let names = changed
            .iter()
            .flat_map(|change| change.from.iter().chain([&change.path]));
        let others: Vec<_> = names
            .filter(|name| !is_named(name))
            .map(Name::shown)
            .collect();
        if !others.is_empty() {
            return Err(NotTaken::Coder(format!(
                "these files are not in the brief, so they may not be changed: {}",
                others.join(", ")
            )));
        }
        let base = self.base_of(&reader)?;
        // Named files only, also one that Git ignores.
        let stage = Args::new("update-index").opt("--add").opt("--remove");
        let there = |file: &&String| {
            copy.join(file).symlink_metadata().is_ok()
                || changed
                    .iter()
                    .any(|one| one.path.bytes() == file.as_bytes())
        };
        let named: Vec<_> = files.iter().filter(there).collect();
        if !named.is_empty() {
            change(
                git,
                &copy,
                named.iter().fold(stage, |args, file| args.path(file)),
            )?;
        }
        let tree = text(&change(git, &copy, Args::new("write-tree"))?)?;
        if tree == text(&reader.read_line(&tree_of(&base))?)? {
            return Err(NotTaken::Coder("no file was changed".into()));
        }
        let args = Args::new("commit-tree")
            .opt("--no-gpg-sign")
            .opt("-p")
            .name(&base)
            .opt("-F")
            .opt("-")
            .name(&tree);
        let commit = text(&change_with(git, &copy, args, Some(message))?)?;
        let settle = Args::new("reset")
            .opt("--quiet")
            .opt("--soft")
            .name(&commit);
        change(git, &copy, settle)?;
        let patch = patch(&reader, &base, &commit)?;
        Ok(Taken { commit, patch })
    }

    /// The commit of the job's branch that a task's copy was made from.
    fn base_of(&self, reader: &Reader<'_>) -> Result<String, GitError> {
        let args = Args::new("merge-base").name("HEAD").name(&self.branch);
        text(&reader.read_line(&args)?)
    }

    /// Adds a taken commit to the job's branch. Call it for one task at a time.
    /// If it doesn't fit, the branch stays as it was.
    pub fn keep(&self, git: &Git, commit: &str) -> Result<(), GitError> {
        let whole = self.whole();
        let pick = Args::new("cherry-pick")
            .opt("--no-gpg-sign")
            .opt("--allow-empty")
            .name(commit);
        let Err(error) = change(git, &whole, pick) else {
            return Ok(());
        };
        // Nothing but Rook works in this copy, so there is nothing to lose. It
        // fails if the pick never began.
        drop(change(git, &whole, Args::new("cherry-pick").opt("--abort")));
        Err(error)
    }

    /// Removes a task's copy. Git refuses while it holds a change that is in no
    /// commit.
    pub fn remove(&self, git: &Git, task: &str) -> Result<(), GitError> {
        remove_copy(git, &self.repo, &self.folder.join(task))
    }
}

fn remove_copy(git: &Git, repo: &Path, copy: &Path) -> Result<(), GitError> {
    let args = Args::new("worktree").opt("remove").path(copy);
    change(git, repo, args).map(drop)
}

/// A change that runs no hook, and the line it answers. A chat's worktree is
/// made with it too.
pub(super) fn change(git: &Git, copy: &Path, args: Args) -> Result<Vec<u8>, GitError> {
    change_with(git, copy, args, None)
}

/// The same with `input`. It waits for its turn.
fn change_with(
    git: &Git,
    copy: &Path,
    args: Args,
    input: Option<&str>,
) -> Result<Vec<u8>, GitError> {
    // A copy holds the whole project, also where the owner's checkout is sparse:
    // a file that is left out would pass for a new one.
    let args = args.in_a_jobs_copy();
    let began = Instant::now();
    loop {
        let options = Options {
            input: input.map(|text| text.as_bytes().to_vec()),
            ..Options::default()
        };
        match git.run(copy, Kind::Change, &args, options) {
            Err(GitError::Busy) if began.elapsed() < TURN => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(error),
            Ok(Output { stdout, .. }) => return Ok(stdout.trim_ascii_end().to_vec()),
        }
    }
}

fn tree_of(commit: &str) -> Args {
    Args::new("rev-parse")
        .opt("--verify")
        .name(format!("{commit}^{{tree}}"))
}

fn patch(reader: &Reader<'_>, from: &str, to: &str) -> Result<String, NotTaken> {
    let args = Args::new("diff-tree")
        .opt("-p")
        .opt("--no-ext-diff")
        .opt("--no-textconv")
        .opt("--no-color")
        // The project can call a file binary, and its change would not be shown.
        .opt("--text")
        .name(from)
        .name(to);
    let patch = reader.read_part(&args, Some(MAX_CHANGE))?;
    if patch.len() as u64 >= MAX_CHANGE {
        return Err(NotTaken::Coder(
            "the change is too long to be checked; make a smaller one".into(),
        ));
    }
    Ok(String::from_utf8_lossy(&patch).into_owned())
}

#[cfg(test)]
mod tests {
    use super::super::test_repo::TestRepo;
    use super::*;

    struct Room {
        repo: TestRepo,
        copies: Copies,
    }

    fn room(name: &str) -> Room {
        let repo = TestRepo::new(name);
        repo.write("a.txt", "old\n");
        repo.write("b.txt", "old\n");
        repo.commit_all();
        // The owner's own unfinished work.
        repo.write("mine.txt", "not committed\n");
        let copies = Copies::begin(&repo.git, &repo.repo, &repo.root.join("jobs"), "job").unwrap();
        Room { repo, copies }
    }

    impl Room {
        fn copy(&self, task: &str) -> PathBuf {
            self.copies.of_task(&self.repo.git, task).unwrap()
        }

        fn take(&self, task: &str, files: &[&str]) -> Result<Taken, NotTaken> {
            let files: Vec<_> = files.iter().map(ToString::to_string).collect();
            self.copies.take(&self.repo.git, task, &files, "Do a task")
        }

        fn keep(&self, taken: &Taken) -> Result<(), GitError> {
            self.copies.keep(&self.repo.git, &taken.commit)
        }

        fn whole(&self, file: &str) -> String {
            fs::read_to_string(self.copies.whole().join(file)).unwrap()
        }
    }

    fn told(result: Result<Taken, NotTaken>) -> String {
        match result {
            Err(NotTaken::Coder(why)) => why,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn two_tasks_side_by_side_end_on_the_jobs_branch_and_not_in_the_owners_folder() {
        let room = room("copies-two");
        let before = room.repo.reader().head().unwrap();
        let (one, two) = (room.copy("one"), room.copy("two"));
        assert!(!one.join("mine.txt").exists());
        fs::write(one.join("a.txt"), "one\n").unwrap();
        fs::write(two.join("new.txt"), "two\n").unwrap();
        fs::remove_file(two.join("b.txt")).unwrap();
        assert!(!two.join("a.txt").starts_with(&one));
        let first = room.take("one", &["a.txt"]).unwrap();
        assert!(first.patch.contains("-old\n+one\n"), "{}", first.patch);
        let second = room.take("two", &["new.txt", "b.txt"]).unwrap();
        room.keep(&first).unwrap();
        room.keep(&second).unwrap();
        assert_eq!(
            (room.whole("a.txt"), room.whole("new.txt")),
            ("one\n".into(), "two\n".into())
        );
        assert!(!room.copies.whole().join("b.txt").exists());

        assert_eq!(room.repo.reader().head().unwrap(), before);
        let owners = |file: &str| fs::read_to_string(room.repo.repo.join(file)).unwrap();
        assert_eq!(
            (owners("a.txt"), owners("mine.txt")),
            ("old\n".into(), "not committed\n".into())
        );
        // A task that begins now has what was kept.
        assert_eq!(
            fs::read_to_string(room.copy("three").join("a.txt")).unwrap(),
            "one\n"
        );
    }

    #[test]
    fn a_change_outside_the_brief_is_sent_back() {
        let room = room("copies-outside");
        let copy = room.copy("one");
        fs::write(copy.join("a.txt"), "one\n").unwrap();
        fs::write(copy.join("b.txt"), "one\n").unwrap();
        fs::write(copy.join("extra.txt"), "one\n").unwrap();
        let why = told(room.take("one", &["a.txt"]));
        assert!(why.contains("b.txt") && why.contains("extra.txt"), "{why}");
        // The same copy is there for the second try.
        assert_eq!(room.copy("one"), copy);
        fs::write(copy.join("b.txt"), "old\n").unwrap();
        fs::remove_file(copy.join("extra.txt")).unwrap();
        assert!(room.take("one", &["a.txt"]).is_ok());
    }

    #[test]
    fn a_second_try_takes_the_place_of_the_first() {
        let room = room("copies-again");
        let copy = room.copy("one");
        assert_eq!(told(room.take("one", &["a.txt"])), "no file was changed");
        fs::write(copy.join("a.txt"), "wrong\n").unwrap();
        let first = room.take("one", &["a.txt"]).unwrap();
        fs::write(copy.join("a.txt"), "right\n").unwrap();
        let second = room.take("one", &["a.txt"]).unwrap();
        assert_ne!(first.commit, second.commit);
        assert!(second.patch.contains("-old\n+right\n"), "{}", second.patch);
        room.keep(&second).unwrap();
        assert_eq!(room.whole("a.txt"), "right\n");
    }

    #[test]
    fn work_that_does_not_fit_leaves_the_branch_as_it_was() {
        let room = room("copies-conflict");
        for (task, text) in [("one", "one\n"), ("two", "two\n")] {
            fs::write(room.copy(task).join("a.txt"), text).unwrap();
        }
        room.keep(&room.take("one", &["a.txt"]).unwrap()).unwrap();
        let second = room.take("two", &["a.txt"]).unwrap();
        assert!(room.keep(&second).is_err());
        assert_eq!(room.whole("a.txt"), "one\n");
        // The branch takes the next one as if nothing had happened.
        fs::write(room.copy("three").join("b.txt"), "three\n").unwrap();
        room.keep(&room.take("three", &["b.txt"]).unwrap()).unwrap();
        assert_eq!(room.whole("b.txt"), "three\n");
    }

    #[test]
    fn no_hook_runs_for_a_job() {
        let room = room("copies-hooks");
        for hook in [
            "post-checkout",
            "pre-commit",
            "commit-msg",
            "post-commit",
            "reference-transaction",
        ] {
            let ran = format!("touch {}/ran", room.repo.root.display());
            room.repo.hook(hook, &ran);
            // Newer Git also takes them from its settings.
            let set = format!("[hook \"my-{hook}\"]\n\tevent = {hook}\n\tcommand = {ran}\n");
            room.repo.global_config(&set);
        }
        fs::write(room.copy("one").join("a.txt"), "one\n").unwrap();
        room.keep(&room.take("one", &["a.txt"]).unwrap()).unwrap();
        room.copies.remove(&room.repo.git, "one").unwrap();
        assert!(!room.repo.root.join("ran").exists());
    }

    #[test]
    fn many_tasks_at_once_wait_for_their_turn() {
        let room = room("copies-many");
        let names: Vec<_> = (0..6).map(|at| format!("t{at}")).collect();
        thread::scope(|scope| {
            for name in &names {
                let room = &room;
                scope.spawn(move || {
                    let file = format!("{name}.txt");
                    fs::write(room.copy(name).join(&file), name).unwrap();
                    room.take(name, &[&file]).unwrap();
                });
            }
        });
    }

    #[test]
    fn a_job_commits_as_the_owner() {
        let room = room("copies-owner");
        fs::write(room.copy("one").join("a.txt"), "one\n").unwrap();
        room.keep(&room.take("one", &["a.txt"]).unwrap()).unwrap();
        let args = Args::new("log").opt("-1").opt("--format=%an %cn %s");
        let whole = room.copies.whole();
        let line = Reader::new(&room.repo.git, &whole)
            .read_line(&args)
            .unwrap();
        assert_eq!(line, b"Test Test Do a task");
    }

    #[test]
    fn a_copy_with_work_in_no_commit_is_not_removed() {
        let room = room("copies-remove");
        let copy = room.copy("one");
        fs::write(copy.join("a.txt"), "one\n").unwrap();
        assert!(room.copies.remove(&room.repo.git, "one").is_err());
        assert!(copy.join("a.txt").exists());
        room.take("one", &["a.txt"]).unwrap();
        room.copies.remove(&room.repo.git, "one").unwrap();
        assert!(!copy.exists());
    }

    #[test]
    fn the_end_leaves_the_branch_and_unfinished_work_and_nothing_else() {
        let room = room("copies-end");
        fs::write(room.copy("one").join("a.txt"), "one\n").unwrap();
        room.keep(&room.take("one", &["a.txt"]).unwrap()).unwrap();
        room.copies.remove(&room.repo.git, "one").unwrap();
        let unfinished = room.copy("two");
        fs::write(unfinished.join("b.txt"), "two\n").unwrap();
        let left = room.copies.finish(&room.repo.git);
        assert_eq!(left.branch.as_deref(), Some("rook/job"));
        assert_eq!(left.folder, Some(room.repo.root.join("jobs/job")));
        assert!(unfinished.join("b.txt").exists() && !room.copies.whole().exists());
        // The owner can go to the branch now.
        room.repo.git(&["switch", "--quiet", "rook/job"]);
        let file = room.repo.repo.join("a.txt");
        assert_eq!(fs::read_to_string(file).unwrap(), "one\n");
    }

    #[test]
    fn a_job_that_kept_nothing_leaves_nothing() {
        let room = room("copies-nothing");
        let left = room.copies.finish(&room.repo.git);
        assert_eq!((left.branch, left.folder), (None, None));
        let args = Args::new("for-each-ref").opt("--format=%(refname)");
        let refs = room.repo.reader().read_part(&args, None).unwrap();
        assert!(!String::from_utf8(refs).unwrap().contains("rook/"));
        assert!(!room.repo.root.join("jobs/job").exists());
    }

    #[test]
    fn what_a_broken_off_job_left_is_swept_but_not_its_work() {
        let room = room("copies-sweep");
        let place = room.repo.root.join("jobs");
        let unfinished = room.copy("one");
        let sweep = |repo: &TestRepo| Copies::sweep(&repo.git, &repo.repo, &place);
        // Another project's jobs are not this one's to sweep.
        sweep(&TestRepo::new("copies-other"));
        assert!(room.copies.whole().exists());
        sweep(&room.repo);
        assert!(!room.copies.whole().exists() && unfinished.exists());
        sweep(&room.repo);
        assert!(unfinished.exists());
    }

    #[test]
    fn the_reviewer_sees_a_change_that_the_project_calls_binary() {
        let room = room("copies-binary");
        let copy = room.copy("one");
        fs::write(copy.join(".gitattributes"), "a.txt binary\n").unwrap();
        fs::write(copy.join("a.txt"), "one\n").unwrap();
        let taken = room.take("one", &[".gitattributes", "a.txt"]).unwrap();
        assert!(taken.patch.contains("-old\n+one\n"), "{}", taken.patch);
    }

    #[test]
    fn a_copy_is_whole_where_the_owners_checkout_is_sparse() {
        let repo = TestRepo::new("copies-sparse");
        repo.write("in/a.txt", "old\n");
        repo.write("out/b.txt", "old\n");
        repo.commit_all();
        repo.git(&["sparse-checkout", "set", "in"]);
        assert!(!repo.repo.join("out/b.txt").exists());
        let place = repo.root.join("jobs");
        let copies = Copies::begin(&repo.git, &repo.repo, &place, "job").unwrap();
        let copy = copies.of_task(&repo.git, "one").unwrap();
        assert!(copy.join("out/b.txt").exists());
        fs::write(copy.join("out/b.txt"), "new\n").unwrap();
        let files = ["out/b.txt".to_string()];
        let taken = copies.take(&repo.git, "one", &files, "Do it").unwrap();
        assert!(taken.patch.contains("-old\n+new\n"), "{}", taken.patch);
        copies.keep(&repo.git, &taken.commit).unwrap();
        let kept = fs::read_to_string(copies.whole().join("out/b.txt")).unwrap();
        assert_eq!(kept, "new\n");
        assert!(!repo.repo.join("out/b.txt").exists());
    }

    #[test]
    fn a_job_does_not_begin_without_a_name_for_its_commits() {
        let repo = TestRepo::new("copies-noname");
        repo.write("a.txt", "old\n");
        repo.commit_all();
        repo.global_config("[user]\n\tname =\n");
        let place = repo.root.join("jobs");
        assert!(Copies::begin(&repo.git, &repo.repo, &place, "job").is_err());
        assert!(!place.exists());
    }

    #[test]
    fn a_job_that_broke_off_while_it_added_a_task_is_swept() {
        let room = room("copies-midpick");
        for (task, text) in [("one", "one\n"), ("two", "two\n")] {
            fs::write(room.copy(task).join("a.txt"), text).unwrap();
        }
        room.keep(&room.take("one", &["a.txt"]).unwrap()).unwrap();
        let second = room.take("two", &["a.txt"]).unwrap();
        let pick = Args::new("cherry-pick").name(&second.commit);
        assert!(change(&room.repo.git, &room.copies.whole(), pick).is_err());
        let place = room.repo.root.join("jobs");
        Copies::sweep(&room.repo.git, &room.repo.repo, &place);
        assert!(!room.copies.whole().exists());
        // What was kept is still on the branch.
        room.repo.git(&["switch", "--quiet", "rook/job"]);
        let file = room.repo.repo.join("a.txt");
        assert_eq!(fs::read_to_string(file).unwrap(), "one\n");
    }

    #[test]
    fn a_change_too_long_to_be_checked_is_sent_back() {
        let room = room("copies-long");
        let long = "x\n".repeat(MAX_CHANGE as usize);
        fs::write(room.copy("one").join("a.txt"), long).unwrap();
        assert!(told(room.take("one", &["a.txt"])).contains("too long"));
    }

    #[test]
    fn a_job_begins_only_on_a_commit_and_in_a_folder_of_its_own() {
        let empty = TestRepo::new("copies-empty");
        let place = empty.root.join("jobs");
        assert!(Copies::begin(&empty.git, &empty.repo, &place, "job").is_err());
        let room = room("copies-twice");
        let place = room.repo.root.join("jobs");
        assert!(Copies::begin(&room.repo.git, &room.repo.repo, &place, "job").is_err());
        assert!(room.copies.of_task(&room.repo.git, WHOLE).is_err());
    }
}
