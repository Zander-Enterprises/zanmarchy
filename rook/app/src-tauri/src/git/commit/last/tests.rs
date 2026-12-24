//! Amend and undo on temporary repositories, also while another program moves
//! the branch.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::process::parent_id;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use super::super::tests::{head, hook, left_behind, message, read, stand_in_gpg};
use super::*;
use crate::git::confirm::Refused;
use crate::git::run::Cancel;
use crate::git::status::Operation;
use crate::git::test_repo::{TestRepo, script, wait_for};

/// A commit on top of the last one, as a terminal would make it.
const CHILD: &str =
    "git update-ref refs/heads/main \"$(git commit-tree 'HEAD^{tree}' -p HEAD -m terminal)\"";
/// Another commit in the last one's place, with the same files.
const SIBLING: &str =
    "git update-ref refs/heads/main \"$(git commit-tree 'HEAD^{tree}' -p 'HEAD^' -m terminal)\"";

const WRITTEN: [&str; 4] = ["log", "-1", "--format=%an <%ae> %ad", "--date=iso-strict"];

/// The body of a stand-in `gpg` that signs.
const SIGNS: &str = "cat > /dev/null\nprintf '\\n[GNUPG:] SIG_CREATED D\\n' >&2\n\
     printf -- '-----BEGIN PGP SIGNATURE-----\\n\\nx\\n-----END PGP SIGNATURE-----\\n'";

/// Two commits on `main`. The second changes `f`, adds `g`, and has an author
/// and a date of its own.
fn two(name: &str) -> TestRepo {
    let r = TestRepo::new(name);
    r.write("f", "1\n");
    r.write("s", "1\n");
    r.commit_all();
    r.write("f", "2\n");
    r.write("g", "1\n");
    r.git(&["add", "--all"]);
    r.git(&[
        "commit",
        "--quiet",
        "--author=Ada <ada@example.com>",
        "--date=2001-02-03T04:05:06+0100",
        "--message=second\n\nwhy",
    ]);
    r
}

fn stage(r: &TestRepo, name: &'static str, content: &str) {
    r.write(name, content);
    r.git(&["add", "--all"]);
}

fn shown_by(reader: &Reader<'_>) -> (LastCommit, Result<ToCommit, CommitError>) {
    let (status, to_commit) = super::super::look(reader).unwrap();
    let last = last_commit(reader, &status, &to_commit).unwrap().unwrap();
    (last, to_commit)
}

fn shown(r: &TestRepo) -> LastCommit {
    shown_by(&r.reader()).0
}

fn staged(r: &TestRepo) -> ToCommit {
    shown_by(&r.reader()).1.unwrap()
}

/// Asks, and answers yes.
fn undo_by(reader: &Reader<'_>) -> Result<(), LastError> {
    let confirmations = Confirmations::new();
    let (last, _) = shown_by(reader);
    let question = ask_to_undo(reader, &confirmations, &last)?;
    undo(reader, &confirmations, Some(&question.token), &last)
}

fn amend_by(reader: &Reader<'_>, title: &str, description: &str) -> Result<(), LastError> {
    committed_by(reader, title, description).map(|_| ())
}

fn committed_by(
    reader: &Reader<'_>,
    title: &str,
    description: &str,
) -> Result<Committed, LastError> {
    let confirmations = Confirmations::new();
    let (seen, staged) = shown_by(reader);
    let wanted = Amend {
        seen: &seen,
        staged: &staged.unwrap(),
        message: &message(title, description),
    };
    let question = ask_to_amend(reader, &confirmations, &wanted)?;
    amend(reader, &confirmations, Some(&question.token), &wanted)
}

/// Every file in the working folder, with its content.
fn files(r: &TestRepo) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![r.repo.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with(".git") {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            found.insert(path.clone(), fs::read(path).unwrap());
        }
    }
    found
}

fn index_of(r: &TestRepo) -> Vec<u8> {
    fs::read(r.repo.join(".git/index")).unwrap()
}

/// Neither is offered, and neither is done when asked for all the same.
fn assert_left_alone(r: &TestRepo, staged: &ToCommit, why: Off) {
    let before = head(r);
    let seen = shown(r);
    assert_eq!(seen.off, Some(why.clone()));
    assert_eq!(seen.amend_off, Some(why.clone()));
    let refused = Err(LastError::Off(why));
    assert_eq!(undo_by(&r.reader()), refused);
    let wanted = Amend {
        seen: &seen,
        staged,
        message: &message("new", ""),
    };
    let asked = ask_to_amend(&r.reader(), &Confirmations::new(), &wanted);
    assert_eq!(asked.map(|_| ()), refused);
    let done = amend(&r.reader(), &Confirmations::new(), None, &wanted);
    assert_eq!(done.map(|_| ()), refused);
    assert_eq!(head(r), before);
}

#[test]
fn the_message_is_shown_as_title_and_description() {
    let r = two("last-shown");
    let last = shown(&r);
    assert_eq!(
        (last.title.as_str(), last.description.as_str()),
        ("second", "why")
    );
    assert_eq!(format!("{}\n", last.commit), head(&r));
    assert_eq!(last.branch, Some(Name::new(b"main")));
    assert_eq!(last.off, None);

    let new = TestRepo::new("last-none");
    let (status, to_commit) = super::super::look(&new.reader()).unwrap();
    assert_eq!(last_commit(&new.reader(), &status, &to_commit), Ok(None));
}

#[test]
fn a_replaced_commit_is_shown_and_amended_as_it_is_stored() {
    let r = two("last-replaced");
    let first = read(&r, &["rev-parse", "HEAD^"]);
    r.git(&["replace", "HEAD", "HEAD^"]);
    assert_eq!(shown(&r).title, "second");
    amend_by(&r.reader(), "new", "").unwrap();
    assert_eq!(read(&r, &["rev-parse", "HEAD^"]), first);
}

#[test]
fn undo_moves_only_the_branch_and_leaves_the_commit_staged() {
    let r = two("undo");
    let first = read(&r, &["rev-parse", "HEAD^"]);
    let second = head(&r);
    stage(&r, "s", "staged\n");
    r.write("f", "not staged\n");
    r.write("untracked", "x\n");
    let before = (files(&r), index_of(&r));

    let confirmations = Confirmations::new();
    let last = shown(&r);
    let question = ask_to_undo(&r.reader(), &confirmations, &last).unwrap();
    let way_back = format!("git reset --soft {}", second.trim());
    assert!(
        question.description.contains(&way_back),
        "{}",
        question.description
    );
    undo(&r.reader(), &confirmations, Some(&question.token), &last).unwrap();

    assert_eq!(head(&r), first);
    assert_eq!(r.status().branch, Some(Name::new(b"main")));
    assert_eq!((files(&r), index_of(&r)), before);
    let staged = read(&r, &["diff-index", "--cached", "--name-only", "HEAD"]);
    assert_eq!(staged, "f\ng\ns\n");
    assert!(r.change("f").unstaged.is_some());
    assert_eq!(read(&r, &["rev-parse", "HEAD@{1}"]), second);
    assert_eq!(left_behind(&r), Vec::<PathBuf>::new());
}

/// The newer version stays staged, and the commit's own is in the old commit.
#[test]
fn a_file_with_newer_staged_changes_keeps_them() {
    let r = two("undo-newer");
    stage(&r, "f", "3\n");
    r.write("f", "4\n");
    undo_by(&r.reader()).unwrap();
    assert_eq!(read(&r, &["show", ":f"]), "3\n");
    assert_eq!(read(&r, &["show", "HEAD:f"]), "1\n");
    assert_eq!(read(&r, &["show", "HEAD@{1}:f"]), "2\n");
    assert_eq!(fs::read(r.repo.join("f")).unwrap(), b"4\n");
}

#[test]
fn a_commit_that_a_remote_branch_holds_is_left_alone() {
    let r = two("last-pushed");
    let staged = staged(&r);
    // Behind it: the commit itself was not sent there.
    r.git(&["update-ref", "refs/remotes/origin/main", "HEAD^"]);
    assert_eq!(shown(&r).off, None);

    r.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    r.git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ]);
    let why = Off::Pushed("origin/main".into());
    let words = why.to_string();
    assert!(words.contains("make a new commit"), "{words}");
    assert!(!words.contains("force"), "{words}");
    assert_left_alone(&r, &staged, why);
}

/// Of any remote, also when the branch there has gone further.
#[test]
fn every_remote_counts() {
    let r = two("last-pushed-further");
    r.git(&["checkout", "--quiet", "-b", "side"]);
    r.write("h", "1\n");
    r.commit_all();
    r.git(&["update-ref", "refs/remotes/backup/side", "HEAD"]);
    r.git(&["checkout", "--quiet", "main"]);
    assert_left_alone(&r, &staged(&r), Off::Pushed("backup/side".into()));
}

#[test]
fn it_stays_off_when_the_remote_branches_cant_be_read() {
    let r = two("last-unread");
    let git = r.git_after("case \"$*\" in *--contains*) echo broken >&2; exit 1;; esac");
    let (last, _) = shown_by(&Reader::new(&git, &r.repo));
    assert!(
        matches!(last.off, Some(Off::Now(CommitError::Git(_)))),
        "{:?}",
        last.off
    );
}

#[test]
fn a_commit_pushed_after_the_question_is_left_alone() {
    let r = two("last-pushed-late");
    let confirmations = Confirmations::new();
    let (seen, staged) = (shown(&r), staged(&r));
    let wanted = Amend {
        seen: &seen,
        staged: &staged,
        message: &message("new", ""),
    };
    let amending = ask_to_amend(&r.reader(), &confirmations, &wanted).unwrap();
    let undoing = ask_to_undo(&r.reader(), &confirmations, &seen).unwrap();
    r.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let before = head(&r);
    let refused = Err(LastError::Off(Off::Pushed("origin/main".into())));
    let done = amend(&r.reader(), &confirmations, Some(&amending.token), &wanted);
    assert_eq!(done.map(|_| ()), refused);
    let done = undo(&r.reader(), &confirmations, Some(&undoing.token), &seen);
    assert_eq!(done, refused);
    assert_eq!(head(&r), before);
}

#[test]
fn a_merge_and_the_first_commit_are_left_alone() {
    let r = TestRepo::new("last-first");
    r.write("f", "1\n");
    r.commit_all();
    assert_left_alone(&r, &staged(&r), Off::First);

    r.git(&["checkout", "--quiet", "-b", "side"]);
    r.write("g", "1\n");
    r.commit_all();
    r.git(&["checkout", "--quiet", "main"]);
    r.git(&["merge", "--quiet", "--no-ff", "--no-edit", "side"]);
    assert_left_alone(&r, &staged(&r), Off::Merge);
}

#[test]
fn nothing_is_rewritten_while_something_is_half_finished() {
    let r = two("last-half");
    let clean = staged(&r);
    for (file, operation) in [
        ("MERGE_HEAD", Operation::Merge),
        // A commit goes through during a bisect. A rewrite does not.
        ("BISECT_LOG", Operation::Bisect),
    ] {
        let marker = r.repo.join(".git").join(file);
        fs::write(&marker, head(&r)).unwrap();
        let why = Off::Now(CommitError::Unfinished(operation));
        assert_left_alone(&r, &clean, why);
        fs::remove_file(marker).unwrap();
    }
    assert_eq!(shown(&r).off, None);

    // A stash that does not fit leaves a conflict and nothing half finished.
    r.write("f", "mine\n");
    r.git(&["stash", "--quiet"]);
    r.write("f", "theirs\n");
    r.commit_all();
    assert!(r.try_git(&["stash", "pop", "--quiet"]).is_err());
    assert_left_alone(&r, &clean, Off::Now(CommitError::Conflicted));
}

#[test]
fn on_no_branch_only_head_moves() {
    let r = two("last-detached");
    let main = head(&r);
    r.git(&["checkout", "--quiet", "--detach"]);
    stage(&r, "f", "3\n");
    r.git(&["commit", "--quiet", "--message=third"]);
    assert_eq!(shown(&r).branch, None);
    amend_by(&r.reader(), "amended", "").unwrap();
    undo_by(&r.reader()).unwrap();
    assert_eq!(head(&r), main);
    assert_eq!(read(&r, &["rev-parse", "main"]), main);
    assert_eq!(r.status().branch, None);
}

#[test]
fn a_change_after_the_question_stops_both() {
    let r = two("last-late");
    let confirmations = Confirmations::new();
    let (seen, staged) = (shown(&r), staged(&r));
    let wanted = Amend {
        seen: &seen,
        staged: &staged,
        message: &message("new", ""),
    };
    let ask_both = || {
        let amending = ask_to_amend(&r.reader(), &confirmations, &wanted).unwrap();
        let undoing = ask_to_undo(&r.reader(), &confirmations, &seen).unwrap();
        (amending.token, undoing.token)
    };
    let assert_stale = |(amending, undoing): (String, String)| {
        let before = head(&r);
        let done = amend(&r.reader(), &confirmations, Some(&amending), &wanted);
        assert_eq!(done.map(|_| ()), Err(LastError::Stale));
        let done = undo(&r.reader(), &confirmations, Some(&undoing), &seen);
        assert_eq!(done, Err(LastError::Stale));
        assert_eq!(head(&r), before);
    };

    // Another branch at the same commit.
    let tokens = ask_both();
    r.git(&["checkout", "--quiet", "-b", "other"]);
    assert_stale(tokens);

    // A commit made in a terminal.
    r.git(&["checkout", "--quiet", "main"]);
    let tokens = ask_both();
    r.write("h", "1\n");
    r.commit_all();
    assert_stale(tokens);
}

#[test]
fn it_takes_one_yes_for_just_what_was_asked() {
    fn refused<T>(why: Refused) -> Result<T, LastError> {
        Err(LastError::Git(GitError::Refused(why)))
    }
    let r = two("last-yes");
    let before = head(&r);
    let confirmations = Confirmations::new();
    let (seen, staged) = (shown(&r), staged(&r));
    let done = undo(&r.reader(), &confirmations, None, &seen);
    assert_eq!(done, refused(Refused::NotConfirmed));

    let wanted = Amend {
        seen: &seen,
        staged: &staged,
        message: &message("one", ""),
    };
    let question = ask_to_amend(&r.reader(), &confirmations, &wanted).unwrap();
    let other = Amend {
        message: &message("other", ""),
        ..wanted
    };
    let run = |wanted: &Amend<'_>| {
        amend(&r.reader(), &confirmations, Some(&question.token), wanted).map(|_| ())
    };
    assert_eq!(run(&other), refused(Refused::StateChanged));
    assert_eq!(run(&wanted), refused(Refused::Unknown));
    stage(&r, "f", "3\n");
    assert_eq!(run(&wanted), Err(LastError::Stale));
    assert_eq!(head(&r), before);
}

#[test]
fn a_commit_made_in_a_terminal_at_that_moment_is_never_undone() {
    let r = two("undo-race");
    let git = r.git_after(&format!("case \"$*\" in *update-ref*) {CHILD};; esac"));
    assert_eq!(undo_by(&Reader::new(&git, &r.repo)), Err(LastError::Stale));
    let titles = read(&r, &["log", "--format=%s"]);
    assert_eq!(titles, "terminal\nsecond\ntest\n");
}

#[test]
fn what_the_branch_says_decides_when_git_fails() {
    // It moved the branch, and then failed.
    let r = two("undo-failed-after");
    let first = read(&r, &["rev-parse", "HEAD^"]);
    let git = r.git_after("case \"$*\" in *update-ref*) git \"$@\"; exit 1;; esac");
    assert_eq!(undo_by(&Reader::new(&git, &r.repo)), Ok(()));
    assert_eq!(head(&r), first);

    // It could not move it.
    let r = two("undo-locked");
    fs::write(r.repo.join(".git/refs/heads/main.lock"), "").unwrap();
    let before = head(&r);
    let refused = undo_by(&r.reader());
    assert!(matches!(refused, Err(LastError::Git(_))), "{refused:?}");
    assert_eq!(head(&r), before);
}

#[test]
fn an_amend_keeps_who_wrote_it_and_adds_what_is_staged() {
    let r = two("amend");
    let first = read(&r, &["rev-parse", "HEAD^"]);
    let second = head(&r);
    stage(&r, "f", "3\n");
    r.write("f", "4\n");
    let written = read(&r, &WRITTEN);
    assert_eq!(written, "Ada <ada@example.com> 2001-02-03T04:05:06+01:00\n");

    amend_by(&r.reader(), "better", "and why").unwrap();

    assert_ne!(head(&r), second);
    assert_eq!(read(&r, &WRITTEN), written);
    let whole = read(&r, &["log", "-1", "--format=%B"]);
    assert_eq!(whole, "better\n\nand why\n\n");
    assert_eq!(read(&r, &["rev-parse", "HEAD^"]), first);
    assert_eq!(read(&r, &["show", "HEAD:f"]), "3\n");
    assert_eq!(read(&r, &["show", "HEAD:g"]), "1\n");
    assert_eq!(fs::read(r.repo.join("f")).unwrap(), b"4\n");
    assert!(r.change("f").staged.is_none());
    assert_eq!(read(&r, &["rev-parse", "HEAD@{1}"]), second);

    // Only the message.
    let tree = read(&r, &["rev-parse", "HEAD^{tree}"]);
    amend_by(&r.reader(), "only words", "").unwrap();
    assert_eq!(read(&r, &["rev-parse", "HEAD^{tree}"]), tree);
}

#[test]
fn an_amend_that_would_leave_nothing_is_refused() {
    let r = two("amend-empty");
    fs::remove_file(r.repo.join("g")).unwrap();
    stage(&r, "f", "1\n");
    let before = head(&r);
    assert_eq!(amend_by(&r.reader(), "new", ""), Err(LastError::Empties));
    assert_eq!(head(&r), before);
}

#[test]
fn an_amend_runs_every_hook_and_a_failing_one_changes_nothing() {
    let r = two("amend-hooks");
    stage(&r, "f", "3\n");
    let before = (head(&r), index_of(&r));
    hook(&r, "pre-commit", "echo no-good >&2\nexit 1");
    let refused = amend_by(&r.reader(), "new", "");
    let Err(LastError::Commit(CommitError::Failed(output))) = &refused else {
        panic!("{refused:?}");
    };
    assert!(output.contains("no-good"), "{output}");
    assert_eq!((head(&r), index_of(&r)), before);
    assert_eq!(left_behind(&r), Vec::<PathBuf>::new());

    let log = r.root.join("hooks");
    let names = [
        "pre-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-commit",
        "post-rewrite",
    ];
    for name in names {
        hook(&r, name, &format!("echo {name} >> '{}'", log.display()));
    }
    amend_by(&r.reader(), "new", "").unwrap();
    let ran = fs::read_to_string(log).unwrap();
    assert_eq!(ran, format!("{}\n", names.join("\n")));
}

#[test]
fn an_amend_that_cant_be_signed_changes_nothing() {
    let mut r = two("amend-not-signed");
    stand_in_gpg(&mut r, "echo 'gpg: signing failed' >&2\nexit 2");
    stage(&r, "f", "3\n");
    let before = (head(&r), index_of(&r));
    let refused = amend_by(&r.reader(), "new", "");
    let Err(LastError::Commit(CommitError::NotSigned(output))) = &refused else {
        panic!("{refused:?}");
    };
    // In an amend's own words, with what Git said under them.
    let words = "The commit was not amended, and the old commit is as it was: the new one has to be signed, and signing did not work. Your new message is kept. To test your key, run git commit-tree -S -m test \"HEAD^{tree}\" in a terminal: it signs a throwaway commit that is on no branch (an SSH key with a passphrase also has to be added with ssh-add). Once that prints an ID and no error, press Amend commit again.";
    let told = format!("{words}\n{output}");
    assert_eq!(refused.unwrap_err().to_string(), told);
    assert_eq!((head(&r), index_of(&r)), before);
}

#[test]
fn a_signed_commit_is_signed_again() {
    let mut r = TestRepo::new("amend-signed");
    r.write("f", "1\n");
    r.commit_all();
    stage(&r, "f", "2\n");
    let log = stand_in_gpg(&mut r, SIGNS);
    r.git(&["commit", "--quiet", "--message=signed"]);
    // No setting signs from here on.
    let settings = "[user]\n\tname = Test\n\temail = test@example.com\n\tsigningKey = KEY\n";
    fs::write(r.root.join("home/.gitconfig"), settings).unwrap();

    amend_by(&r.reader(), "again", "").unwrap();
    let raw = read(&r, &["cat-file", "commit", "HEAD"]);
    assert!(raw.contains("\ngpgsig "), "{raw}");
    assert_eq!(fs::read_to_string(log).unwrap().lines().count(), 2);

    // One that can't be signed any more is not replaced.
    script(&r.root.join("bin/gpg"), "exit 2");
    let before = head(&r);
    let refused = amend_by(&r.reader(), "unsigned", "");
    assert!(
        matches!(refused, Err(LastError::Commit(CommitError::NotSigned(_)))),
        "{refused:?}"
    );
    assert_eq!(head(&r), before);
}

#[test]
fn an_amend_that_hangs_or_is_stopped_changes_nothing() {
    let r = two("amend-hangs");
    stage(&r, "f", "3\n");
    let before = (head(&r), index_of(&r));
    hook(&r, "pre-commit", "exec sleep 60");
    let confirmations = Confirmations::new();
    let (seen, staged) = (shown(&r), staged(&r));
    let wanted = Amend {
        seen: &seen,
        staged: &staged,
        message: &message("new", ""),
    };
    let question = ask_to_amend(&r.reader(), &confirmations, &wanted).unwrap();
    let refused = amend_within(
        Duration::from_secs(1),
        &r.reader(),
        &confirmations,
        Some(&question.token),
        &wanted,
    );
    let Err(LastError::Commit(CommitError::Git(GitError::Stopped { why, .. }))) = &refused else {
        panic!("{refused:?}");
    };
    assert_eq!(**why, GitError::TimedOut);
    assert_eq!((head(&r), index_of(&r)), before);

    let started = r.root.join("started");
    let body = format!("touch '{}'\nexec sleep 60", started.display());
    hook(&r, "pre-commit", &body);
    let cancel = Cancel::new();
    let stopper = cancel.clone();
    let stop = thread::spawn(move || {
        wait_for(&started);
        stopper.cancel();
    });
    let refused = amend_by(&r.reader().cancel(&cancel), "new", "");
    stop.join().unwrap();
    let Err(LastError::Commit(CommitError::Git(GitError::Stopped { why, .. }))) = &refused else {
        panic!("{refused:?}");
    };
    assert_eq!(**why, GitError::Cancelled);
    assert_eq!((head(&r), index_of(&r)), before);
    assert_eq!(left_behind(&r), Vec::<PathBuf>::new());
}

#[test]
fn an_amend_replaces_only_the_commit_that_was_shown() {
    for (name, moved, is_staged) in [
        ("amend-race-child", CHILD, true),
        // The same files, so only the hook's no shows that nothing was made.
        ("amend-race-sibling", SIBLING, false),
    ] {
        let r = two(name);
        if is_staged {
            stage(&r, "f", "3\n");
        }
        let git = r.git_after(&format!("case \"$*\" in *--amend*) {moved};; esac"));
        let refused = amend_by(&Reader::new(&git, &r.repo), "new", "");
        assert_eq!(refused, Err(LastError::Stale), "{name}");
        let title = read(&r, &["log", "-1", "--format=%s"]);
        assert_eq!(title, "terminal\n", "{name}");
    }
}

#[test]
fn an_amend_moves_no_branch_that_was_switched_to() {
    let r = two("amend-race-switch");
    let second = head(&r);
    let git = r.git_after(
        "case \"$*\" in *--amend*) git update-ref refs/heads/other HEAD\n\
         git symbolic-ref HEAD refs/heads/other;; esac",
    );
    let refused = amend_by(&Reader::new(&git, &r.repo), "new", "");
    assert_eq!(refused, Err(LastError::Stale));
    assert_eq!(read(&r, &["rev-parse", "main"]), second);
    assert_eq!(read(&r, &["rev-parse", "other"]), second);
}

#[test]
fn a_hooks_own_git_may_still_move_branches() {
    let r = two("amend-hook-git");
    hook(&r, "pre-commit", "git branch before\ntrue");
    // Also the branch that is being amended.
    hook(&r, "post-commit", &format!("git branch after\n{CHILD}"));
    let second = head(&r);
    amend_by(&r.reader(), "new", "").unwrap();
    assert_eq!(read(&r, &["rev-parse", "before"]), second);
    assert_eq!(
        read(&r, &["rev-parse", "after"]),
        read(&r, &["rev-parse", "HEAD^"])
    );
    let titles = read(&r, &["log", "--format=%s"]);
    assert_eq!(titles, "terminal\nnew\ntest\n");
}

/// A watcher or server that a hook leaves running is not held by the guard.
#[test]
fn a_git_that_a_hook_left_running_works_after_the_amend() {
    let r = two("amend-left-running");
    let (go, done) = (r.root.join("go"), r.root.join("done"));
    // It waits for the amend to end, 20s at most, and then moves the branch.
    let body = format!(
        "(for wait in $(seq 400); do test -e '{}' && break; sleep 0.05; done\n\
         git update-ref refs/heads/main 'HEAD^'; echo $? > '{done}.new'\n\
         mv '{done}.new' '{done}') > /dev/null 2>&1 &",
        go.display(),
        done = done.display(),
    );
    hook(&r, "post-commit", &body);
    let first = read(&r, &["rev-parse", "HEAD^"]);
    amend_by(&r.reader(), "new", "").unwrap();
    fs::write(&go, "").unwrap();
    wait_for(&done);
    assert_eq!(fs::read_to_string(done).unwrap(), "0\n");
    assert_eq!(head(&r), first);
}

/// The guard looks for a remote branch again as the branch is about to move.
#[test]
fn a_commit_pushed_while_the_hooks_run_is_left_alone() {
    let r = two("amend-pushed-during");
    stage(&r, "f", "3\n");
    hook(
        &r,
        "pre-commit",
        "git update-ref refs/remotes/origin/main HEAD",
    );
    let before = (head(&r), index_of(&r));
    let refused = amend_by(&r.reader(), "new", "");
    let why = Off::Pushed("origin/main".into());
    assert_eq!(refused, Err(LastError::Off(why)));
    assert_eq!((head(&r), index_of(&r)), before);
}

/// The same files stand on the branch, but another program put them there.
#[test]
fn a_commit_that_moved_the_branch_during_the_hooks_is_not_taken_for_the_amend() {
    let r = two("amend-moved-in-hook");
    hook(&r, "pre-commit", SIBLING);
    let refused = amend_by(&r.reader(), "new", "");
    assert_eq!(refused, Err(LastError::Stale));
    assert_eq!(read(&r, &["log", "-1", "--format=%s"]), "terminal\n");
}

/// Only the guard's own no shows that Git ran it.
#[test]
fn another_failure_of_the_trial_is_not_taken_for_the_guard() {
    let r = two("amend-trial-other");
    stage(&r, "f", "3\n");
    let before = (head(&r), index_of(&r));
    let git = r.git_after(
        "unset GIT_CONFIG_COUNT\ncase \"$*\" in *update-ref*) echo no >&2; exit 1;; esac",
    );
    let refused = amend_by(&Reader::new(&git, &r.repo), "new", "");
    assert!(
        matches!(refused, Err(LastError::Commit(CommitError::Failed(_)))),
        "{refused:?}"
    );
    assert_eq!((head(&r), index_of(&r)), before);

    // The branch moved before the trial: said as that, not as a failure.
    let git = r.git_after(&format!("case \"$*\" in *update-ref*) {CHILD};; esac"));
    let refused = amend_by(&Reader::new(&git, &r.repo), "new", "");
    assert_eq!(refused, Err(LastError::Stale));
}

/// A commit's words would say to commit again, which makes a second commit.
#[test]
fn a_failed_amend_is_told_in_its_own_words() {
    let r = two("amend-words");
    hook(&r, "pre-commit", "echo no-good >&2\nexit 1");
    let said = amend_by(&r.reader(), "new", "").unwrap_err().to_string();
    let words = "The commit was not amended: a hook or Git stopped it, and the old commit is as it was. Your new message is kept. Fix what is said below, stage it, and press Amend commit again.\n";
    assert!(said.starts_with(words), "{said}");
    assert!(said.contains("no-good"), "{said}");

    // Also where the remote branches can't be read once it has failed.
    let ran = r.root.join("ran");
    hook(
        &r,
        "pre-commit",
        &format!("touch '{}'\nexit 1", ran.display()),
    );
    let git = r.git_after(&format!(
        "case \"$*\" in *--contains*) test ! -e '{}' || exit 1;; esac",
        ran.display()
    ));
    let refused = amend_by(&Reader::new(&git, &r.repo), "new", "");
    let said = refused.unwrap_err().to_string();
    assert!(said.starts_with(words), "{said}");
}

/// The words of the question before an amend with this message.
fn amend_question(r: &TestRepo, title: &str, description: &str) -> String {
    let (seen, staged) = (shown(r), staged(r));
    let wanted = Amend {
        seen: &seen,
        staged: &staged,
        message: &message(title, description),
    };
    let question = ask_to_amend(&r.reader(), &Confirmations::new(), &wanted);
    question.unwrap().description
}

fn undo_question(r: &TestRepo) -> String {
    let question = ask_to_undo(&r.reader(), &Confirmations::new(), &shown(r));
    question.unwrap().description
}

#[test]
fn the_questions_say_what_goes_in_and_what_stays_staged() {
    let r = two("last-questions");
    let id = head(&r);
    let way_back = format!(
        "with main checked out, before you commit again:\ngit reset --soft {}",
        id.trim()
    );

    let amending = amend_question(&r, "second", "why, and more");
    assert!(
        amending.contains("Nothing is staged, so only what you changed in the message goes in."),
        "{amending}"
    );
    assert!(!amending.contains("titled"), "{amending}");
    assert!(amending.ends_with(&way_back), "{amending}");
    let undoing = undo_question(&r);
    assert!(!undoing.contains("you staged"), "{undoing}");
    assert!(undoing.ends_with(&way_back), "{undoing}");

    stage(&r, "s", "2\n");
    let amending = amend_question(&r, "better", "why");
    assert!(
        amending.contains("titled “better”.\nWhat is staged is added to it."),
        "{amending}"
    );
    let undoing = undo_question(&r);
    assert!(
        undoing.contains(
            "what the commit changed stays staged, and so does what you staged after it. If a file is in both, your newer staged version is kept.\n"
        ),
        "{undoing}"
    );

    r.git(&["checkout", "--quiet", "--detach"]);
    let undoing = undo_question(&r);
    assert!(
        undoing.contains("with no branch checked out, before you commit again:"),
        "{undoing}"
    );
}

/// Without a name, amend waits as a commit does. Undo writes no commit.
#[test]
fn without_an_identity_amend_is_off_and_undo_works() {
    let r = two("last-nobody");
    fs::write(
        r.root.join("home/.gitconfig"),
        "[user]\n\tuseConfigOnly = true\n",
    )
    .unwrap();
    let first = read(&r, &["rev-parse", "HEAD^"]);
    let seen = shown(&r);
    assert_eq!(seen.off, None);
    assert_eq!(seen.amend_off, Some(Off::Now(CommitError::NoIdentity)));
    undo_by(&r.reader()).unwrap();
    assert_eq!(head(&r), first);
}

#[test]
fn undo_leaves_another_git_its_index_lock() {
    let r = two("undo-index-locked");
    let lock = r.repo.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let before = head(&r);
    let refused = undo_by(&r.reader());
    assert!(matches!(refused, Err(LastError::Git(_))), "{refused:?}");
    assert_eq!(head(&r), before);
    assert!(lock.exists());
}

/// Git hides the parent of the oldest commit of a shallow clone, and an amend
/// there would write a commit with none.
#[test]
fn the_oldest_commit_of_a_shallow_clone_is_left_alone() {
    let r = two("last-shallow");
    // `--no-local`, so that the depth counts in a copy on this disk.
    let clone = [
        "clone",
        "--quiet",
        "--no-local",
        "--depth=1",
        "repo",
        "shallow",
    ];
    r.try_git_in(&r.root, &clone).unwrap();
    let shallow = r.root.join("shallow");
    let reader = Reader::new(&r.git, &shallow);
    assert_eq!(shown_by(&reader).0.off, Some(Off::First));
    let refused = Err(LastError::Off(Off::First));
    assert_eq!(amend_by(&reader, "new", ""), refused);
    assert_eq!(undo_by(&reader), refused);
}

#[test]
fn a_linked_worktree_amends_and_undoes_its_own_branch_only() {
    let r = two("last-worktree");
    r.git(&["worktree", "add", "--quiet", "-b", "side", "../side"]);
    let side = r.root.join("side");
    let reader = Reader::new(&r.git, &side);
    let main = (head(&r), index_of(&r), files(&r));
    let first = read(&r, &["rev-parse", "HEAD^"]);

    fs::write(side.join("h"), "1\n").unwrap();
    r.try_git_in(&side, &["add", "--all"]).unwrap();
    amend_by(&reader, "in the side tree", "").unwrap();
    assert_eq!(read(&r, &["show", "side:h"]), "1\n");

    r.git(&["update-ref", "refs/remotes/origin/side", "side"]);
    let refused = Err(LastError::Off(Off::Pushed("origin/side".into())));
    assert_eq!(amend_by(&reader, "again", ""), refused);
    assert_eq!(undo_by(&reader), refused);
    r.git(&["update-ref", "-d", "refs/remotes/origin/side"]);

    undo_by(&reader).unwrap();
    assert_eq!(read(&r, &["rev-parse", "side"]), first);
    assert_eq!((head(&r), index_of(&r), files(&r)), main);
}

/// Git moves the branch before it copies the old commit's note to the new one,
/// so a failure there comes after the amend.
#[test]
fn an_amend_whose_note_cant_be_copied_is_still_an_amend() {
    let locked: fn(&TestRepo) =
        |r| fs::write(r.repo.join(".git/refs/notes/commits.lock"), "").unwrap();
    // Git's words for this one name no ref.
    let refused: fn(&TestRepo) = |r| {
        let body = "test \"$1\" = prepared || exit 0\n! grep -q refs/notes/";
        hook(r, "reference-transaction", body);
    };
    for (name, in_the_way) in [("note-locked", locked), ("note-refused", refused)] {
        let r = two(name);
        r.git(&["notes", "add", "--message=mine"]);
        r.config("[notes]\n\trewriteRef = refs/notes/commits\n");
        in_the_way(&r);
        hook(&r, "pre-commit", "echo added > h\ngit add h");
        let old = head(&r);

        let done = committed_by(&r.reader(), "new", "").expect(name);

        assert_ne!(head(&r), old, "{name}");
        assert_eq!(read(&r, &["log", "-1", "--format=%s"]), "new\n", "{name}");
        // What the hook staged went in, and the index is the one it went in from.
        assert_eq!(read(&r, &["status", "--porcelain"]), "", "{name}");
        assert!(done.changed_by_hook, "{name}");
        let note = done.note.unwrap();
        assert!(
            note.contains("its note to the new commit"),
            "{name}: {note}"
        );
        let kept = r.try_git(&["notes", "show", "HEAD@{1}"]).unwrap();
        assert_eq!(kept.stdout, b"mine\n", "{name}");
        // The lock that was in the way is the test's own.
        let _ = fs::remove_file(r.repo.join(".git/refs/notes/commits.lock"));
        assert_eq!(left_behind(&r), Vec::<PathBuf>::new(), "{name}");
    }
}

/// A Stop in a `post-commit` hook ends Git before it copies the note, and what
/// the hooks printed by then says nothing about one.
#[test]
fn a_stopped_amend_is_not_told_of_a_note() {
    let r = two("amend-stopped-after");
    r.git(&["notes", "add", "--message=mine"]);
    r.config("[notes]\n\trewriteRef = refs/notes/commits\n");
    let started = r.root.join("started");
    let body = format!(
        "echo refs/notes/commits >&2\ntouch '{}'\nexec sleep 60",
        started.display()
    );
    hook(&r, "post-commit", &body);
    let rewritten = r.root.join("rewritten");
    let body = format!("touch '{}'", rewritten.display());
    hook(&r, "post-rewrite", &body);
    let cancel = Cancel::new();
    let stopper = cancel.clone();
    let stop = thread::spawn(move || {
        wait_for(&started);
        stopper.cancel();
    });

    let done = committed_by(&r.reader().cancel(&cancel), "new", "").unwrap();

    stop.join().unwrap();
    assert_eq!(read(&r, &["log", "-1", "--format=%s"]), "new\n");
    let said = "Stopped.\nrefs/notes/commits\n";
    assert_eq!(done.note.as_deref(), Some(said));
    let copied = r.try_git(&["notes", "show", "HEAD"]);
    assert!(copied.is_err(), "{copied:?}");
    assert!(!rewritten.exists());
}

/// The words for a failed signature send the owner to this command: it has to
/// try the key, and move no branch.
#[test]
fn the_command_that_tests_a_key_moves_no_branch() {
    let mut r = two("amend-test-key");
    let test_key = ["commit-tree", "-S", "-m", "test", "HEAD^{tree}"];
    let refs = |r: &TestRepo| {
        let logged = read(r, &["log", "--walk-reflogs", "--format=%H %gs", "HEAD"]);
        read(r, &["for-each-ref"]) + &logged
    };
    let before = refs(&r);

    stand_in_gpg(&mut r, "echo 'gpg: signing failed' >&2\nexit 2");
    let failed = r.try_git(&test_key);
    assert!(failed.is_err(), "{failed:?}");

    let log = stand_in_gpg(&mut r, SIGNS);
    let made = r.try_git(&test_key).unwrap().stdout;
    let id = String::from_utf8(made).unwrap();
    assert_eq!(id.trim().len(), 40, "{id}");
    assert!(fs::read_to_string(log).unwrap().contains("KEY"));
    assert_eq!(refs(&r), before);
}

/// Git takes quotes, `$` and more in a branch name, but no space or line break.
#[test]
fn a_branch_name_is_never_run_as_code() {
    let r = two("amend-odd-name");
    let name = "q'u\"o$HOME$(touch${IFS}ran)`touch${IFS}ran`;&|x";
    r.git(&["checkout", "--quiet", "-b", name]);
    amend_by(&r.reader(), "new", "").unwrap();
    assert_eq!(shown(&r).branch, Some(Name::new(name.as_bytes())));

    // The guard still compares it, as text.
    let git = r.git_after(
        "case \"$*\" in *--amend*) git update-ref HEAD \
         \"$(git commit-tree 'HEAD^{tree}' -p 'HEAD^' -m terminal)\";; esac",
    );
    let refused = amend_by(&Reader::new(&git, &r.repo), "newer", "");
    assert_eq!(refused, Err(LastError::Stale));
    assert_eq!(read(&r, &["log", "-1", "--format=%s"]), "terminal\n");
    assert!(!r.repo.join("ran").exists());
}

/// Git says nothing when it does not run a hook, so an amend is refused rather
/// than run unguarded.
#[test]
fn an_amend_is_refused_where_git_does_not_run_the_guard() {
    for (name, stand_in) in [
        // As a Git that takes no hook from a setting.
        ("amend-no-hook", "unset GIT_CONFIG_COUNT"),
        // A script around Git: the guard's Git is not the one Rook started.
        ("amend-wrapped", "git \"$@\"; exit"),
    ] {
        let r = two(name);
        stage(&r, "f", "3\n");
        let before = (head(&r), index_of(&r));
        let git = r.git_after(stand_in);
        let refused = amend_by(&Reader::new(&git, &r.repo), "new", "");
        assert_eq!(refused, Err(LastError::Off(Off::Unguarded)), "{name}");
        assert_eq!((head(&r), index_of(&r)), before, "{name}");
        assert_eq!(left_behind(&r), Vec::<PathBuf>::new(), "{name}");
    }
}

#[test]
fn hooks_that_the_owner_switched_off_stay_off_and_so_does_amend() {
    let r = two("amend-hooks-off");
    let ran = r.root.join("ran");
    // One from a setting: the switch leaves a hook file running.
    r.global_config(&format!(
        "[hook \"mine\"]\n\tevent = reference-transaction\n\tcommand = touch '{}'\n\
         [hook \"reference-transaction\"]\n\tenabled = false\n",
        ran.display()
    ));
    let before = head(&r);

    let refused = amend_by(&r.reader(), "new", "");

    assert_eq!(refused, Err(LastError::Off(Off::Unguarded)));
    assert_eq!(head(&r), before);
    assert!(!ran.exists());
    // Switched on again, the same amend goes through and the hook runs.
    r.global_config("[hook \"reference-transaction\"]\n\tenabled = true\n");
    amend_by(&r.reader(), "new", "").unwrap();
    assert!(ran.exists());
}

/// The guard's own answer on a move of `main` from the commit `old`, where only
/// `seen` may be replaced. It is run as Git runs it: this test stands for Git,
/// so whatever started it stands for Rook.
fn guard_allows(folder: &Path, seen: &str, old: &str, rook: u32, proc: &str) -> bool {
    let guard = MovesOnly {
        reference: "refs/heads/main".into(),
        from: seen.into(),
    };
    let mut command = Command::new("sh");
    let mut settings = Vec::new();
    guard.apply(&mut command, &mut settings);
    let text = format!("{} \"$@\"", settings[0].1.replace("/proc/", proc));
    let mut child = command
        .args(["-c", &text, "sh", "prepared"])
        .current_dir(folder)
        .env("ROOK_PID", rook.to_string())
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let line = format!("{old} new refs/heads/main\n");
    // A guard that can't tell says no without reading what moves.
    let _ = child.stdin.take().unwrap().write_all(line.as_bytes());
    child.wait().unwrap().success()
}

#[test]
fn the_guard_holds_only_the_git_that_rook_started() {
    let r = two("amend-guard");
    let seen = head(&r);
    let seen = seen.trim();
    let allows = |old, rook, proc| guard_allows(&r.repo, seen, old, rook, proc);
    let rook = parent_id();
    assert!(allows(seen, rook, "/proc/"));
    assert!(!allows("moved", rook, "/proc/"));
    // Another program's Git passes.
    assert!(allows("moved", std::process::id(), "/proc/"));
    // The parent can't be read.
    assert!(!allows(seen, rook, "/nonexistent/"));
    // The remote branches can't be read: this folder is no repository.
    assert!(!guard_allows(&r.root, seen, seen, rook, "/proc/"));
    // A remote branch has the commit by now.
    r.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    assert!(!allows(seen, rook, "/proc/"));
}

#[test]
fn the_owners_own_hook_on_branches_still_says_no() {
    let r = two("amend-own-hook");
    hook(&r, "reference-transaction", "test \"$1\" != prepared");
    let before = head(&r);
    let refused = amend_by(&r.reader(), "new", "");
    assert!(
        matches!(refused, Err(LastError::Commit(CommitError::Failed(_)))),
        "{refused:?}"
    );
    assert_eq!(head(&r), before);
}

#[test]
fn an_older_git_is_not_asked_to_amend_but_may_undo() {
    let r = two("amend-old-git");
    let first = read(&r, &["rev-parse", "HEAD^"]);
    let git = r.git_after("case \"$*\" in *--version*) echo 'git version 2.53.0'; exit;; esac");
    let reader = Reader::new(&git, &r.repo);
    let why = Off::OldGit(Version(2, 53, 0));
    // The page hears of it with the commit, before anything is clicked.
    let (seen, staged) = shown_by(&reader);
    assert_eq!((&seen.off, &seen.amend_off), (&None, &Some(why.clone())));
    let words = why.to_string();
    assert!(words.contains("Git 2.54 or newer"), "{words}");

    let too_old = Err(LastError::Off(why));
    assert_eq!(amend_by(&reader, "new", ""), too_old);
    let wanted = Amend {
        seen: &seen,
        staged: &staged.unwrap(),
        message: &message("new", ""),
    };
    let done = amend(&reader, &Confirmations::new(), None, &wanted);
    assert_eq!(done.map(|_| ()), too_old);
    undo_by(&reader).unwrap();
    assert_eq!(head(&r), first);
}
