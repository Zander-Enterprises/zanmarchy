//! The marks against real repositories in temporary folders.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::super::tests::Room;
use super::super::{Editor, MAX_BYTES, OpenAnswer};
use super::{LineMarks, marks_between};
use crate::git::run::{Args, Git};

fn marks(added: &[u32], changed: &[u32], removed: &[u32]) -> LineMarks {
    LineMarks {
        added: added.to_vec(),
        changed: changed.to_vec(),
        removed: removed.to_vec(),
    }
}

fn between(before: &str, text: &str) -> LineMarks {
    marks_between(before.as_bytes(), text).expect("there should be marks")
}

#[test]
fn lines_are_added_changed_or_removed_by_their_number_in_the_text() {
    let before = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\n";
    assert_eq!(between(before, before), marks(&[], &[], &[]));
    // Two new lines, then far below one rewritten as two, then one gone.
    let text = "a\nnew\nmore\nb\nc\nd\ne\nF\nF2\ng\nh\ni\nj\nl\n";
    assert_eq!(between(before, text), marks(&[2, 3], &[8, 9], &[14]));
    assert_eq!(between("a\nb\n", "b\n"), marks(&[], &[], &[1]));
    assert_eq!(between("a\nb\n", "a\n"), marks(&[], &[], &[2]));
    assert_eq!(between("a\nb\n", ""), marks(&[], &[], &[1]));
    assert_eq!(between("", "a\n"), marks(&[1], &[], &[]));
    // Removed and added side by side in one hunk, with a kept line between.
    assert_eq!(between("a\nx\nb\n", "a\nb\ny\n"), marks(&[3], &[], &[2]),);
}

#[test]
fn windows_line_breaks_that_git_stores_as_unix_ones_mark_nothing() {
    assert_eq!(between("a\nb\n", "a\r\nb\r\n"), marks(&[], &[], &[]));
    assert_eq!(between("a\nb\n", "a\r\nc\r\n"), marks(&[], &[2], &[]));
    // Stored with Windows breaks, they count.
    assert_eq!(between("a\r\nb\r\n", "a\r\nb\r\n"), marks(&[], &[], &[]));
    assert_eq!(between("a\r\nb\r\n", "a\nb\r\n"), marks(&[], &[1], &[]));
}

#[test]
fn a_committed_file_that_is_not_text_or_differs_too_much_marks_nothing() {
    assert_eq!(marks_between(b"a\0b\n", "a\n"), None);
    let many: String = (0..=crate::change::LINE_LIMIT)
        .map(|at| format!("{at}\n"))
        .collect();
    assert_eq!(marks_between(b"", &many), None);
}

/// A project that is a repository, with a session in it.
struct Repo {
    room: Room,
    git: Git,
    editor: Editor,
    session: i64,
}

impl Repo {
    fn new(name: &str) -> Repo {
        let repo = Repo::without_init(name);
        repo.init(&repo.room.project());
        repo
    }

    fn without_init(name: &str) -> Repo {
        crate::test_wall::require();
        let room = Room::new(name);
        let home = room.scratch.root.join("home");
        let mut env = vec![
            ("HOME".into(), home.into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ];
        for who in ["AUTHOR", "COMMITTER"] {
            env.push((format!("GIT_{who}_NAME").into(), "Test".into()));
            env.push((format!("GIT_{who}_EMAIL").into(), "test@example.com".into()));
        }
        let git = Git::with_env("git", env).unwrap();
        let session = room.project_session();
        let editor = room.editor();
        Repo {
            room,
            git,
            editor,
            session,
        }
    }

    fn run(&self, folder: &Path, args: Args) {
        self.git.change(folder, &args).unwrap();
    }

    fn init(&self, folder: &Path) {
        self.run(folder, Args::new("init").opt("--quiet"));
    }

    fn commit_in(&self, folder: &Path) {
        self.run(folder, Args::new("add").opt("--all"));
        let commit = Args::new("commit").opt("--quiet").opt("--message=test");
        self.run(folder, commit);
    }

    fn commit(&self) {
        self.commit_in(&self.room.project());
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.room.project().join(name);
        self.room.file(&path, text);
        path
    }

    fn marks(&self, path: &str, text: &str) -> Option<LineMarks> {
        self.editor.marks(self.session, path, text).unwrap()
    }
}

#[test]
fn a_committed_file_is_compared_with_the_text_given_not_the_one_on_disk() {
    let repo = Repo::new("marks-plain");
    let path = repo.write("src/a.txt", "one\ntwo\n");
    // A program is a file too.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    repo.commit();
    repo.write("src/a.txt", "on the disk\n");
    assert_eq!(
        repo.marks("src/a.txt", "one\nTWO\nthree\n"),
        Some(marks(&[], &[2, 3], &[]))
    );
}

#[test]
fn a_file_without_a_committed_version_has_no_marks() {
    let repo = Repo::without_init("marks-none");
    repo.write("a.txt", "a\n");
    // No repository, then no commit.
    assert_eq!(repo.marks("a.txt", "b\n"), None);
    repo.init(&repo.room.project());
    assert_eq!(repo.marks("a.txt", "b\n"), None);
    repo.commit();
    assert!(repo.marks("a.txt", "b\n").is_some());
    // New, renamed, gone, and a folder.
    repo.write("new.txt", "a\n");
    assert_eq!(repo.marks("new.txt", "b\n"), None);
    let mv = Args::new("mv").path("a.txt").path("renamed.txt");
    repo.run(&repo.room.project(), mv);
    repo.room
        .scratch
        .adopt(&repo.room.project().join("renamed.txt"));
    assert_eq!(repo.marks("renamed.txt", "b\n"), None);
    assert_eq!(repo.marks("a.txt", "b\n"), None);
    repo.write("folder/f", "a\n");
    repo.commit();
    assert_eq!(repo.marks("folder", "b\n"), None);
}

#[test]
fn what_opening_refuses_or_asks_about_has_no_marks() {
    let repo = Repo::new("marks-policy");
    let project = repo.room.project();
    let denied = repo.room.scratch.policy().every_denied_place(&project);
    let denied = denied.last().unwrap();
    let denied = denied.strip_prefix(&project).unwrap().to_str().unwrap();
    repo.write(denied, "secret\n");
    repo.write(".env", "TOKEN=not-real\n");
    repo.write("a.txt", "a\n");
    let outside = repo.room.scratch.root.join("outside.txt");
    repo.room.file(&outside, "a\n");
    repo.room.scratch.link(&outside, &project.join("out"));
    repo.commit();

    assert!(repo.editor.open(repo.session, denied, None).is_err());
    assert_eq!(repo.marks(denied, "x\n"), None);
    let asks = repo.editor.open(repo.session, ".env", None).unwrap();
    assert!(matches!(asks, OpenAnswer::Ask { .. }));
    assert_eq!(repo.marks(".env", "x\n"), None);
    for path in ["out", "../app/a.txt", "/etc/hostname", ""] {
        assert_eq!(repo.marks(path, "x\n"), None, "{path:?}");
    }
    assert!(repo.marks("a.txt", "x\n").is_some());
}

#[test]
fn a_link_within_the_project_is_marked_as_its_target() {
    let repo = Repo::new("marks-link");
    let real = repo.write("real.txt", "a\nb\n");
    repo.room
        .scratch
        .link(&real, &repo.room.project().join("alias"));
    repo.commit();
    assert_eq!(repo.marks("alias", "a\nB\n"), Some(marks(&[], &[2], &[])));
}

#[test]
fn a_link_that_was_committed_is_not_read_as_a_file() {
    let repo = Repo::new("marks-was-link");
    repo.write("real.txt", "a\n");
    let was = repo.room.project().join("was");
    repo.room.scratch.link(Path::new("real.txt"), &was);
    repo.commit();
    fs::remove_file(&was).unwrap();
    repo.write("was", "a\n");
    assert_eq!(repo.marks("was", "b\n"), None);
}

#[test]
fn a_repository_above_the_project_is_not_looked_at() {
    let repo = Repo::without_init("marks-above");
    repo.write("a.txt", "a\n");
    let above = repo.room.project().parent().unwrap().to_path_buf();
    repo.init(&above);
    repo.commit_in(&above);
    assert_eq!(repo.marks("a.txt", "b\n"), None);
}

#[test]
fn a_file_of_a_repository_inside_the_project_has_no_marks() {
    let repo = Repo::new("marks-inside");
    let inner = repo.room.project().join("inner");
    repo.write("inner/f.txt", "a\n");
    repo.init(&inner);
    repo.commit_in(&inner);
    // The outer commit records it as a submodule.
    repo.commit();
    assert_eq!(repo.marks("inner/f.txt", "b\n"), None);
}

#[test]
fn a_repository_that_names_a_program_is_not_read_and_nothing_runs() {
    let repo = Repo::new("marks-programs");
    repo.write("a.txt", "a\n");
    repo.write(".gitattributes", "* filter=x diff=t\n");
    repo.commit();
    let ran = repo.room.scratch.root.join("ran");
    let program = repo.room.scratch.root.join("program");
    let body = format!("#!/bin/sh\ntouch '{}'\ncat\n", ran.display());
    repo.room.scratch.program(&program, &body);
    let config = repo.room.project().join(".git/config");
    let clean = fs::read_to_string(&config).unwrap();
    let program = program.display();

    // Attributes alone name nothing, and hooks and a watcher are never run.
    let hook = repo.room.project().join(".git/hooks/post-index-change");
    fs::write(&hook, &body).unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(&config, format!("{clean}[core]\n\tfsmonitor = {program}\n")).unwrap();
    assert_eq!(repo.marks("a.txt", "b\n"), Some(marks(&[], &[1], &[])));

    for setting in [
        "[filter \"x\"]\n\tsmudge",
        "[filter \"x\"]\n\tprocess",
        "[diff \"t\"]\n\ttextconv",
        "[diff]\n\texternal",
    ] {
        fs::write(&config, format!("{clean}{setting} = {program}\n")).unwrap();
        assert_eq!(repo.marks("a.txt", "b\n"), None, "{setting}");
    }
    assert!(!ran.exists(), "a program of the repository ran");
}

#[test]
fn a_file_too_large_on_either_side_has_no_marks() {
    let repo = Repo::new("marks-large");
    let limit = MAX_BYTES as usize;
    repo.write("at", &"x".repeat(limit));
    repo.write("over", &"x".repeat(limit + 1));
    repo.write("small", "a\n");
    repo.write(
        "lfs",
        "version https://git-lfs.github.com/spec/v1\noid sha256:00\nsize 3\n",
    );
    repo.commit();
    assert!(repo.marks("at", "y\n").is_some());
    assert_eq!(repo.marks("over", "y\n"), None);
    assert_eq!(repo.marks("lfs", "y\n"), None);
    assert!(repo.marks("small", &"y".repeat(limit)).is_some());
    assert_eq!(repo.marks("small", &"y".repeat(limit + 1)), None);
}

#[test]
fn a_missing_or_slow_git_gives_no_marks_and_does_not_hang() {
    let repo = Repo::new("marks-slow");
    repo.write("a.txt", "a\n");
    repo.commit();
    let answer = |git: &dyn Fn() -> Option<Git>| {
        let time = Duration::from_millis(500);
        repo.editor
            .marks_with(git, time, repo.session, "a.txt", "b\n")
            .unwrap()
    };
    assert_eq!(answer(&|| None), None);

    let slow = repo.room.scratch.root.join("slow-git");
    let body = "#!/bin/sh\n[ \"$1\" = --version ] && exec git --version\nexec sleep 60\n";
    repo.room.scratch.program(&slow, body);
    let start = Instant::now();
    assert_eq!(answer(&|| Git::with_env(&slow, Vec::new()).ok()), None);
    assert!(start.elapsed() < Duration::from_secs(20));
}
