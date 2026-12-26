//! Merging, settling and aborting on temporary repositories with a temporary
//! Trash. "Nothing changed" always means every file, branch and index entry.

use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::PathBuf;

use super::super::commit::{self, CommitError, Message, look_at_merge};
use super::super::status::Conflict;
use super::super::test_repo::{TestRepo, script, wait_for};
use super::super::trash::{Trash, TrashError};
use super::abort::{Aborted, abort, ask_to_abort};
use super::now::{Merging, Now, now};
use super::settle::{Doubt, Keep, Kept, Why, ask_to_keep, keep, settle};
use super::*;
use crate::confirm::Refused;

pub(super) fn named(name: &str) -> Name {
    Name::new(name.as_bytes())
}

fn topic() -> Place {
    Place::Local(named("topic"))
}

/// `main` has `f`, `same` and a `.gitignore` for `.env`. `topic` and the
/// current branch `work` start there and get what the two calls write.
fn two(name: &str, topic: impl Fn(&TestRepo), work: impl Fn(&TestRepo)) -> TestRepo {
    let r = TestRepo::new(name);
    r.write(".gitignore", ".env\n");
    r.write("f", "one\ntwo\nthree\n");
    r.write("same", "1\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    topic(&r);
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "work", "main"]);
    work(&r);
    r.commit_all();
    r
}

/// Both sides change `f` in the same line, and `topic` has the file `new`.
pub(super) fn conflict(name: &str) -> TestRepo {
    two(
        name,
        |r| {
            r.write("f", "one\ntheirs\nthree\n");
            r.write("new", "theirs\n");
        },
        |r| r.write("f", "one\nours\nthree\n"),
    )
}

/// Both sides add a file of their own.
fn clean(name: &str) -> TestRepo {
    two(
        name,
        |r| r.write("new", "theirs\n"),
        |r| r.write("own", "ours\n"),
    )
}

fn trash(r: &TestRepo) -> Trash {
    Trash::at(r.root.join("Trash"))
}

/// Asks where Rook asks, and says yes.
fn merge_topic(r: &TestRepo) -> Result<Merged, MergeError> {
    let confirmations = Confirmations::new();
    let seen = look(&r.reader(), &topic())?;
    let asked = ask_to_merge(&r.reader(), &confirmations, &seen)?;
    let token = asked.as_ref().map(|question| question.token.as_str());
    merge(&r.reader(), &confirmations, token, &seen)
}

pub(super) fn stop_at_conflict(r: &TestRepo) -> Vec<Name> {
    match merge_topic(r) {
        Ok(Merged::Stopped { conflicts, .. }) => conflicts,
        other => panic!("{other:?}"),
    }
}

/// The same conflict, from `git merge` outside Rook.
fn stop_elsewhere(r: &TestRepo) {
    assert!(r.try_git(&["merge", "--quiet", "topic"]).is_err());
}

fn abort_now(r: &TestRepo) -> Result<Aborted, MergeError> {
    let confirmations = Confirmations::new();
    let asked = ask_to_abort(&r.reader(), &confirmations)?.question;
    let token = asked.as_ref().map(|question| question.token.as_str());
    abort(&r.reader(), &trash(r), &confirmations, token)
}

fn keep_now(r: &TestRepo, name: &str, side: Keep) -> Result<Kept, MergeError> {
    let confirmations = Confirmations::new();
    let asked = ask_to_keep(&r.reader(), &confirmations, &named(name), side)?;
    let token = Some(asked.question.token.as_str());
    keep(
        &r.reader(),
        &trash(r),
        &confirmations,
        token,
        &named(name),
        side,
    )
}

pub(super) fn doubt(r: &TestRepo, name: &str) -> Doubt {
    match settle(&r.reader(), &named(name), None) {
        Err(MergeError::Doubtful(doubt)) => *doubt,
        other => panic!("{other:?}"),
    }
}

fn merging(r: &TestRepo) -> Merging {
    match now(&r.reader()).unwrap() {
        Now::Merging(merging) => *merging,
        other => panic!("{other:?}"),
    }
}

fn finish(r: &TestRepo) -> Result<commit::Committed, CommitError> {
    let seen = look_at_merge(&r.reader())?.1?;
    let message = Message {
        title: merging(r).message.lines().next().unwrap().into(),
        description: String::new(),
    };
    commit::commit(&r.reader(), &seen, &message, None)
}

fn output(r: &TestRepo, args: Args) -> String {
    let output = r.git.read(&r.repo, &args).unwrap();
    String::from_utf8(output.stdout).unwrap()
}

fn commit_of(r: &TestRepo, name: &str) -> String {
    let args = Args::new("rev-parse").opt("--verify").name(name);
    output(r, args).trim().into()
}

fn read(r: &TestRepo, name: &str) -> Option<String> {
    fs::read_to_string(r.repo.join(name)).ok()
}

fn copy_of(copies: &[super::super::trash::Copied], name: &str) -> String {
    let copy = copies.iter().find(|copy| copy.path == named(name));
    fs::read_to_string(&copy.unwrap().copy).unwrap()
}

/// Files with their permissions, links with their targets, without Git's own.
fn files(top: PathBuf) -> Vec<(PathBuf, u32, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![top];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            let meta = path.symlink_metadata().unwrap();
            if meta.is_symlink() {
                let target = path.read_link().unwrap().into_os_string();
                found.push((path, 0, target.into_encoded_bytes()));
            } else if meta.is_file() {
                let bytes = fs::read(&path).unwrap();
                found.push((path, meta.mode(), bytes));
            } else if !path.ends_with(".git") {
                folders.push(path);
            }
        }
    }
    found.sort();
    found
}

type Everything = (Vec<(PathBuf, u32, Vec<u8>)>, String, String, Status);

/// The working folder, all branches, the index and what is half finished.
fn everything(r: &TestRepo) -> Everything {
    (
        files(r.repo.clone()),
        output(r, Args::new("for-each-ref")),
        output(r, Args::new("ls-files").opt("--stage")),
        r.status(),
    )
}

fn assert_refused(r: &TestRepo) -> MergeError {
    let before = everything(r);
    let refused = merge_topic(r).unwrap_err();
    assert_eq!(everything(r), before);
    refused
}

fn in_the_way(refused: MergeError) -> Vec<Name> {
    match refused {
        MergeError::NotMerged(why) => match *why {
            SwitchError::InTheWay(found) => found.files,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_look_says_what_a_merge_would_do_and_changes_nothing() {
    let r = conflict("merge-look");
    let without_objects = || {
        let mut all = r.git_folder();
        all.retain(|path, _| !path.starts_with(r.repo.join(".git/objects")));
        all
    };
    let (before, git) = (everything(&r), without_objects());
    let seen = look(&r.reader(), &topic()).unwrap();
    assert_eq!(seen.outcome, Outcome::Conflicts(vec![named("f")]));
    assert_eq!((seen.commits, seen.is_default), (1, false));
    let main = look(&r.reader(), &Place::Local(named("main"))).unwrap();
    assert_eq!(main.outcome, Outcome::NothingNew);
    assert_eq!(everything(&r), before);
    assert_eq!(without_objects(), git);

    let r = clean("merge-look-clean");
    let seen = look(&r.reader(), &topic()).unwrap();
    assert_eq!(seen.outcome, Outcome::Clean);
    r.git(&["switch", "--quiet", "--create", "behind", "main"]);
    let seen = look(&r.reader(), &topic()).unwrap();
    assert_eq!(seen.outcome, Outcome::Forward);
}

#[test]
fn a_merge_without_conflicts_makes_a_commit_of_both_and_can_be_undone() {
    let r = clean("merge-clean");
    let (ours, theirs) = (commit_of(&r, "work"), commit_of(&r, "topic"));
    let before = everything(&r);
    let Ok(Merged::Done(done)) = merge_topic(&r) else {
        panic!("not merged");
    };
    assert_eq!((done.commits, done.is_forward), (1, false));
    assert_eq!(done.files.differ, []);
    assert_eq!(commit_of(&r, "HEAD^1"), ours);
    assert_eq!(commit_of(&r, "HEAD^2"), theirs);
    assert_eq!(read(&r, "new").as_deref(), Some("theirs\n"));
    let title = output(&r, Args::new("log").opt("--max-count=1").opt("--format=%s"));
    assert_eq!(title.trim(), "Merge branch 'topic' into work");
    assert_eq!(now(&r.reader()), Ok(Now::Nothing));
    assert!(!r.repo.join(".git/rook-merge.json").exists());

    assert_eq!(done.undo, format!("git reset --keep {ours}"));
    let undo = Args::new("reset").opt("--keep").name(&ours);
    r.git.change(&r.repo, &undo).unwrap();
    assert_eq!(everything(&r), before);
}

#[test]
fn a_branch_with_nothing_new_moves_forward_and_a_second_merge_does_nothing() {
    let r = clean("merge-forward");
    r.git(&["switch", "--quiet", "--create", "behind", "main"]);
    let Ok(Merged::Done(done)) = merge_topic(&r) else {
        panic!("not merged");
    };
    assert!(done.is_forward);
    assert_eq!(commit_of(&r, "HEAD"), commit_of(&r, "topic"));
    assert_eq!(merge_topic(&r), Ok(Merged::NothingNew));
}

#[test]
fn changes_and_files_in_the_way_stop_a_merge_before_anything_changes() {
    let r = two(
        "merge-env",
        |r| {
            r.write(".env", "theirs\n");
            r.git(&["add", "--force", ".env"]);
            r.write("new", "theirs\n");
        },
        |r| r.write("own", "ours\n"),
    );
    r.write(".env", "SECRET=mine\n");
    assert_eq!(in_the_way(assert_refused(&r)), [named(".env")]);
    fs::remove_file(r.repo.join(".env")).unwrap();
    r.write("new", "mine\n");
    assert_eq!(in_the_way(assert_refused(&r)), [named("new")]);
    fs::remove_file(r.repo.join("new")).unwrap();

    // Also in a file that the merge does not touch, staged or not.
    let changed = MergeError::LocalChanges {
        files: vec![named("same")],
        more: false,
    };
    r.write("same", "mine\n");
    assert_eq!(assert_refused(&r), changed);
    r.git(&["add", "same"]);
    assert_eq!(assert_refused(&r), changed);
}

#[test]
fn a_file_git_was_told_not_to_look_at_stops_a_merge() {
    let r = conflict("merge-unseen");
    r.git(&["update-index", "--assume-unchanged", "f"]);
    r.write("f", "mine\n");
    assert_eq!(assert_refused(&r), MergeError::NotLookedAt(named("f")));
}

#[test]
fn the_default_branch_needs_a_fresh_yes_and_a_pull_request_is_suggested() {
    let r = clean("merge-default");
    r.git(&["switch", "--quiet", "main"]);
    r.write("own", "ours\n");
    r.commit_all();
    let before = everything(&r);
    let confirmations = Confirmations::new();
    let seen = look(&r.reader(), &topic()).unwrap();
    assert!(seen.is_default);
    let refused = |why| Err(MergeError::Git(GitError::Refused(why)));
    let without = merge(&r.reader(), &confirmations, None, &seen);
    assert_eq!(without, refused(Refused::NotConfirmed));

    let ask = |seen: &ToMerge| {
        let asked = ask_to_merge(&r.reader(), &confirmations, seen).unwrap();
        asked.unwrap()
    };
    let asked = ask(&seen);
    assert!(asked.description.contains("pull request"));
    assert_eq!(everything(&r), before);

    // The branch gets another commit after the question.
    r.write("own", "newer\n");
    r.commit_all();
    let late = merge(&r.reader(), &confirmations, Some(&asked.token), &seen);
    assert_eq!(late, refused(Refused::StateChanged));

    let seen = look(&r.reader(), &topic()).unwrap();
    let token = ask(&seen).token;
    let done = merge(&r.reader(), &confirmations, Some(&token), &seen);
    assert!(matches!(done, Ok(Merged::Done(_))), "{done:?}");
}

#[test]
fn what_was_shown_must_still_hold() {
    let r = clean("merge-stale");
    let seen = look(&r.reader(), &topic()).unwrap();
    assert!(!seen.is_default);
    r.write("own", "newer\n");
    r.commit_all();
    let before = everything(&r);
    let late = merge(&r.reader(), &Confirmations::new(), None, &seen);
    assert_eq!(late, Err(MergeError::Stale));
    assert_eq!(everything(&r), before);
}

#[test]
fn branches_that_cannot_be_merged_are_refused() {
    let r = clean("merge-refused");
    let gone = look(&r.reader(), &Place::Local(named("nowhere")));
    assert_eq!(gone, Err(MergeError::NoSuchBranch));
    r.git(&["switch", "--quiet", "--detach"]);
    assert_eq!(assert_refused(&r), MergeError::NoBranch);
    r.git(&["switch", "--quiet", "--orphan", "alone"]);
    assert_eq!(assert_refused(&r), MergeError::NoCommits);
    r.write("f", "alone\n");
    r.commit_all();
    assert_eq!(assert_refused(&r), MergeError::Unrelated);
}

#[test]
fn an_abort_restores_everything_also_after_a_restart() {
    let r = conflict("merge-abort");
    // Git itself would leave it readable by others.
    let private = Permissions::from_mode(0o600);
    fs::set_permissions(r.repo.join("f"), private).unwrap();
    let before = everything(&r);
    assert_eq!(stop_at_conflict(&r), [named("f")]);
    assert!(read(&r, "f").unwrap().contains("<<<<<<<"));

    // Nothing in memory is left from the merge.
    let git = r.git_after("");
    let reader = Reader::new(&git, &r.repo);
    let Now::Merging(merging) = now(&reader).unwrap() else {
        panic!("no merge");
    };
    assert!(merging.by_rook);
    assert_eq!(merging.ours.branch, Some(named("work")));
    assert_eq!(merging.theirs.branch, Some(named("topic")));
    assert_eq!(merging.files.len(), 1);
    assert_eq!(merging.files[0].conflict, Conflict::BothModified);

    let confirmations = Confirmations::new();
    let asked = ask_to_abort(&reader, &confirmations).unwrap();
    assert!(asked.question.is_none());
    let done = abort(&reader, &trash(&r), &confirmations, None).unwrap();
    assert_eq!(done.copies, []);
    assert_eq!(everything(&r), before);
    assert_eq!(now(&reader), Ok(Now::Nothing));
    assert!(!r.root.join("Trash").exists());
    assert!(!r.repo.join(".git/rook-merge.json").exists());
}

/// Runs before the merge commit. Its folder is the working folder.
fn hook(r: &TestRepo, body: &str) {
    let hooks = r.repo.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    script(&hooks.join("pre-merge-commit"), body);
}

#[test]
fn an_edit_while_a_hook_ran_is_not_taken_for_the_merges() {
    let r = two(
        "merge-hook-edit",
        |r| {
            r.write("f", "theirs\n");
            r.write("new", "theirs\n");
            r.git(&["rm", "--quiet", "same"]);
        },
        |r| r.write("own", "ours\n"),
    );
    let before = everything(&r);
    hook(
        &r,
        "echo 'hours of work' > new\necho 'made again' > same\nexit 1",
    );
    let Ok(Merged::Stopped { conflicts, .. }) = merge_topic(&r) else {
        panic!("not stopped");
    };
    assert_eq!(conflicts, []);
    let confirmations = Confirmations::new();
    let asked = ask_to_abort(&r.reader(), &confirmations).unwrap();
    assert_eq!(asked.copied, [named("new"), named("same")]);
    let question = asked.question.unwrap();
    assert!(question.description.contains("Files were edited"));
    let without = abort(&r.reader(), &trash(&r), &confirmations, None);
    let refused = GitError::Refused(Refused::NotConfirmed);
    assert_eq!(without, Err(MergeError::Git(refused)));

    let done = abort_now(&r).unwrap();
    assert_eq!(copy_of(&done.copies, "new"), "hours of work\n");
    assert_eq!(copy_of(&done.copies, "same"), "made again\n");
    assert_eq!(done.copies.len(), 2);
    assert_eq!(everything(&r), before);
}

#[test]
fn an_edit_right_after_git_stopped_is_not_taken_for_the_merges() {
    let r = conflict("merge-late-edit");
    let before = everything(&r);
    // Only the merge itself has this option.
    let git = r.git_after(&format!(
        "case \"$*\" in *--no-overwrite-ignore*) git \"$@\"; code=$?; echo mine >> '{}/f'; exit $code ;; esac",
        r.repo.display()
    ));
    let reader = Reader::new(&git, &r.repo);
    let seen = look(&reader, &topic()).unwrap();
    let stopped = merge(&reader, &Confirmations::new(), None, &seen);
    assert!(matches!(stopped, Ok(Merged::Stopped { .. })), "{stopped:?}");
    let asked = ask_to_abort(&r.reader(), &Confirmations::new()).unwrap();
    assert!(asked.question.is_some());
    assert_eq!(asked.copied, [named("f")]);
    let done = abort_now(&r).unwrap();
    assert!(copy_of(&done.copies, "f").ends_with("mine\n"));
    assert_eq!(everything(&r), before);
}

#[test]
fn what_a_merge_leaves_is_known_for_every_kind_of_file() {
    let r = two(
        "merge-kinds",
        |r| {
            r.write(".gitattributes", "*.crlf text eol=crlf\n");
            r.write("lines.crlf", "theirs\n");
            r.write("run", "#!/bin/sh\n");
            let program = Permissions::from_mode(0o755);
            fs::set_permissions(r.repo.join("run"), program).unwrap();
            symlink("run", r.repo.join("link")).unwrap();
            r.write("f", "theirs\n");
            r.write("same", b"\0theirs");
        },
        |r| {
            r.write("f", "ours\n");
            r.write("same", b"\0ours");
        },
    );
    r.global_config("[merge]\n\tconflictStyle = diff3\n");
    // Git leaves this one as it is, with its permissions.
    fs::set_permissions(r.repo.join("same"), Permissions::from_mode(0o600)).unwrap();
    let before = everything(&r);
    assert_eq!(stop_at_conflict(&r), [named("f"), named("same")]);
    assert!(read(&r, "f").unwrap().contains("|||||||"));
    assert_eq!(read(&r, "lines.crlf").as_deref(), Some("theirs\r\n"));
    let asked = ask_to_abort(&r.reader(), &Confirmations::new()).unwrap();
    assert!(asked.question.is_none(), "{asked:?}");
    abort_now(&r).unwrap();
    assert_eq!(everything(&r), before);
}

#[test]
fn an_abort_makes_a_file_private_again_after_one_side_was_kept() {
    let r = conflict("merge-private");
    let f = r.repo.join("f");
    let set = |mode| fs::set_permissions(&f, Permissions::from_mode(mode)).unwrap();
    set(0o600);
    let before = everything(&r);
    stop_at_conflict(&r);
    keep_now(&r, "f", Keep::Ours).unwrap();
    // It is as in the last commit now, so no status lists it.
    assert!(r.status().changes.iter().all(|c| c.path != named("f")));
    abort_now(&r).unwrap();
    assert_eq!(everything(&r), before);

    // Permissions that the owner chose meanwhile stay.
    for (before, chosen) in [(0o644, 0o640), (0o600, 0o755)] {
        set(before);
        stop_at_conflict(&r);
        keep_now(&r, "f", Keep::Ours).unwrap();
        set(chosen);
        abort_now(&r).unwrap();
        assert_eq!(f.metadata().unwrap().mode() & 0o777, chosen);
    }
}

#[test]
fn the_same_merge_begun_again_elsewhere_is_not_rooks() {
    let r = conflict("merge-again");
    stop_at_conflict(&r);
    assert!(merging(&r).by_rook);
    r.git(&["merge", "--abort"]);
    stop_elsewhere(&r);
    assert!(r.repo.join(".git/rook-merge.json").exists());
    assert!(!merging(&r).by_rook);
    let asked = ask_to_abort(&r.reader(), &Confirmations::new()).unwrap();
    assert_eq!(asked.copied, [named("new"), named("f")]);
    let question = asked.question.unwrap().description;
    assert!(question.contains("can't tell"), "{question}");
    assert!(question.contains("or that is staged"), "{question}");
}

#[test]
fn a_merge_that_could_not_be_noted_down_says_so_and_asks() {
    let r = conflict("merge-not-noted");
    fs::create_dir(r.repo.join(".git/rook-merge.json")).unwrap();
    let Ok(Merged::Stopped { note, .. }) = merge_topic(&r) else {
        panic!("not stopped");
    };
    assert!(note.contains("An abort will ask first"), "{note}");
    let asked = ask_to_abort(&r.reader(), &Confirmations::new()).unwrap();
    assert!(asked.question.is_some());
}

#[test]
fn an_abort_that_could_miss_a_change_is_refused() {
    let r = conflict("merge-abort-hidden");
    stop_at_conflict(&r);
    r.git(&["update-index", "--assume-unchanged", "new"]);
    let before = everything(&r);
    let hidden = MergeError::NotLookedAt(named("new"));
    assert_eq!(abort_now(&r).unwrap_err(), hidden);
    assert_eq!(everything(&r), before);
    r.git(&["update-index", "--no-assume-unchanged", "new"]);

    for number in 0..=CHANGE_LIMIT {
        r.write(format!("many/{number}"), "");
    }
    r.git(&["add", "many"]);
    let refused = abort_now(&r).unwrap_err();
    assert_eq!(refused, MergeError::TooManyToAbort);
    assert!(refused.to_string().contains("still under way"));
    assert!(r.repo.join("many/0").exists());
}

#[test]
fn an_ignored_file_that_only_changes_its_case_comes_back() {
    for ignore_case in ["false", "true"] {
        let r = TestRepo::new("merge-case");
        r.config(&format!("[core]\n\tignoreCase = {ignore_case}\n"));
        r.write(".gitignore", "foo\n");
        r.write("Foo", "content\n");
        r.write("f", "one\n");
        r.git(&["add", "--force", "Foo"]);
        r.commit_all();
        r.git(&["switch", "--quiet", "--create", "topic"]);
        r.git(&["mv", "Foo", "foo"]);
        r.write("f", "theirs\n");
        r.commit_all();
        r.git(&["switch", "--quiet", "--create", "work", "main"]);
        r.write("f", "ours\n");
        r.commit_all();

        r.write("foo", "SECRET=mine\n");
        assert_eq!(in_the_way(assert_refused(&r)), [named("foo")]);
        fs::remove_file(r.repo.join("foo")).unwrap();

        let before = everything(&r);
        assert_eq!(stop_at_conflict(&r), [named("f")]);
        assert_eq!(read(&r, "Foo"), None);
        assert_eq!(read(&r, "foo").as_deref(), Some("content\n"));
        assert_eq!(abort_now(&r).unwrap().copies, []);
        assert_eq!(everything(&r), before);
    }
}

#[test]
fn an_abort_after_an_edit_asks_and_keeps_a_copy() {
    let r = conflict("merge-abort-edited");
    let before = everything(&r);
    stop_at_conflict(&r);
    r.write("f", "one\nhours of work\nthree\n");
    let edited = everything(&r);
    let confirmations = Confirmations::new();
    let without = abort(&r.reader(), &trash(&r), &confirmations, None);
    let refused = GitError::Refused(Refused::NotConfirmed);
    assert_eq!(without, Err(MergeError::Git(refused)));

    let asked = ask_to_abort(&r.reader(), &confirmations).unwrap();
    assert_eq!(asked.copied, [named("f")]);
    let token = asked.question.unwrap().token;
    // A Trash that can't be made: a file is in its place.
    fs::write(r.root.join("file"), "").unwrap();
    let no_trash = Trash::at(r.root.join("file/Trash"));
    let failed = abort(&r.reader(), &no_trash, &confirmations, Some(&token));
    assert!(matches!(failed, Err(MergeError::Trash(_))), "{failed:?}");
    assert_eq!(everything(&r), edited);

    let done = abort_now(&r).unwrap();
    assert_eq!(copy_of(&done.copies, "f"), "one\nhours of work\nthree\n");
    assert_eq!(done.copies.len(), 1);
    assert_eq!(everything(&r), before);
}

#[test]
fn an_ignored_file_that_appears_after_the_checks_stops_a_merge_too() {
    let r = two(
        "merge-late-env",
        |r| {
            r.write(".env", "theirs\n");
            r.git(&["add", "--force", ".env"]);
        },
        |r| r.write("own", "ours\n"),
    );
    // Asking for the committer comes after all other checks.
    let git = r.git_after(&format!(
        "case \"$*\" in *GIT_COMMITTER_IDENT*) echo SECRET=mine > '{}/.env' ;; esac",
        r.repo.display()
    ));
    let head = commit_of(&r, "HEAD");
    let reader = Reader::new(&git, &r.repo);
    let seen = look(&reader, &topic()).unwrap();
    let refused = merge(&reader, &Confirmations::new(), None, &seen).unwrap_err();
    assert_eq!(in_the_way(refused), [named(".env")]);
    assert_eq!(read(&r, ".env").as_deref(), Some("SECRET=mine\n"));
    assert_eq!(commit_of(&r, "HEAD"), head);
    assert_eq!(now(&reader), Ok(Now::Nothing));
    assert!(!r.repo.join(".git/rook-merge.json").exists());
}

/// Has every checkout of `f` run `body` first, as a filter of the owner's.
fn filter_f(r: &TestRepo, body: &str) {
    let filter = r.script("filter", &format!("{body}\nexec cat"));
    r.global_config(&format!(
        "[filter \"slow\"]\n\tsmudge = {}\n\tclean = cat\n",
        filter.display()
    ));
    r.write(".git/info/attributes", "f filter=slow\n");
}

/// Runs `call` and presses Stop once `started` is there.
fn stopped<T: Send>(
    r: &TestRepo,
    call: impl FnOnce(&Reader<'_>) -> Result<T, MergeError> + Send,
) -> Result<T, MergeError> {
    let cancel = Cancel::new();
    std::thread::scope(|scope| {
        let reader = r.reader().cancel(&cancel);
        let running = scope.spawn(move || call(&reader));
        wait_for(&r.root.join("started"));
        cancel.cancel();
        running.join().unwrap()
    })
}

#[test]
fn a_stop_while_new_files_are_made_changes_nothing() {
    let r = conflict("merge-stop");
    let at_first = everything(&r);
    stop_at_conflict(&r);
    r.write("f", "hours of work\n");
    let before = everything(&r);
    let started = r.root.join("started");
    filter_f(&r, &format!("touch '{}'\nsleep 60", started.display()));
    let confirmations = Confirmations::new();
    let trash = trash(&r);
    let cancelled = MergeError::Git(GitError::Cancelled);

    let asked = ask_to_abort(&r.reader(), &confirmations).unwrap();
    let token = asked.question.unwrap().token;
    let ended = stopped(&r, |reader| {
        abort(reader, &trash, &confirmations, Some(&token))
    });
    assert_eq!(ended.unwrap_err(), cancelled);
    assert_eq!(everything(&r), before);

    fs::remove_file(&started).unwrap();
    let f = named("f");
    let asked = ask_to_keep(&r.reader(), &confirmations, &f, Keep::Ours).unwrap();
    let token = asked.question.token;
    let ended = stopped(&r, |reader| {
        keep(reader, &trash, &confirmations, Some(&token), &f, Keep::Ours)
    });
    assert_eq!(ended.unwrap_err(), cancelled);
    assert_eq!(everything(&r), before);
    assert!(!r.root.join("Trash").exists());

    filter_f(&r, "");
    let done = abort_now(&r).unwrap();
    assert_eq!(copy_of(&done.copies, "f"), "hours of work\n");
    assert_eq!(everything(&r), at_first);
}

#[test]
fn an_abort_that_stops_in_the_middle_loses_nothing_and_can_be_repeated() {
    let r = two(
        "merge-abort-middle",
        |r| {
            r.write("f", "theirs\n");
            r.write("a-new", "theirs\n");
            r.write("locked/new", "theirs\n");
        },
        |r| r.write("f", "ours\n"),
    );
    let at_first = everything(&r);
    stop_at_conflict(&r);
    r.write("a-new", "hours of work\n");
    r.write("f", "more work\n");
    // `a-new` goes first, and nothing can be removed from this folder.
    let locked = r.repo.join("locked");
    fs::set_permissions(&locked, Permissions::from_mode(0o500)).unwrap();
    let Err(MergeError::Partly(partly)) = abort_now(&r) else {
        panic!("not stopped");
    };
    assert_eq!(partly.done, [named("a-new")]);
    assert_eq!(copy_of(&partly.copies, "a-new"), "hours of work\n");
    assert_eq!(copy_of(&partly.copies, "f"), "more work\n");
    assert_eq!(read(&r, "a-new"), None);
    assert_eq!(read(&r, "f").as_deref(), Some("more work\n"));
    assert_eq!(read(&r, "locked/new").as_deref(), Some("theirs\n"));
    assert_eq!(merging(&r).files.len(), 1);

    fs::set_permissions(&locked, Permissions::from_mode(0o755)).unwrap();
    let done = abort_now(&r).unwrap();
    assert_eq!(copy_of(&done.copies, "f"), "more work\n");
    assert_eq!(everything(&r), at_first);
}

#[test]
fn a_kept_side_that_git_could_not_note_down_can_be_kept_again() {
    let r = conflict("merge-keep-middle");
    stop_at_conflict(&r);
    r.write("f", "hours of work\n");
    // Someone removes Rook's lock while the new file is made.
    let lock = r.repo.join(".git/index.lock");
    filter_f(&r, &format!("rm -f '{}'", lock.display()));
    let Err(MergeError::Partly(partly)) = keep_now(&r, "f", Keep::Theirs) else {
        panic!("not stopped");
    };
    assert_eq!(copy_of(&partly.copies, "f"), "hours of work\n");
    assert_eq!(read(&r, "f").as_deref(), Some("one\ntheirs\nthree\n"));
    assert_eq!(merging(&r).files.len(), 1);

    filter_f(&r, "");
    keep_now(&r, "f", Keep::Theirs).unwrap();
    assert_eq!(merging(&r).files, []);
}

#[test]
fn an_abort_that_git_could_not_note_down_can_be_done_again() {
    let r = conflict("merge-abort-index");
    let before = everything(&r);
    stop_at_conflict(&r);
    r.write("f", "hours of work\n");
    // Someone removes Rook's lock while the old file is made.
    let lock = r.repo.join(".git/index.lock");
    filter_f(&r, &format!("rm -f '{}'", lock.display()));
    let Err(MergeError::Partly(partly)) = abort_now(&r) else {
        panic!("not stopped");
    };
    assert!(partly.why.contains("The files are done"), "{partly}");
    assert_eq!(copy_of(&partly.copies, "f"), "hours of work\n");
    assert_eq!(read(&r, "f").as_deref(), Some("one\nours\nthree\n"));
    assert_eq!(merging(&r).files.len(), 1);

    filter_f(&r, "");
    abort_now(&r).unwrap();
    assert_eq!(everything(&r), before);
}

#[test]
fn an_edit_after_the_question_needs_a_new_one() {
    let r = conflict("merge-abort-late");
    stop_elsewhere(&r);
    let confirmations = Confirmations::new();
    let asked = ask_to_abort(&r.reader(), &confirmations).unwrap();
    let token = asked.question.unwrap().token;
    r.write("f", "later\n");
    let edited = everything(&r);
    let late = abort(&r.reader(), &trash(&r), &confirmations, Some(&token));
    let refused = GitError::Refused(Refused::StateChanged);
    assert_eq!(late, Err(MergeError::Git(refused)));
    assert_eq!(everything(&r), edited);
}

#[test]
fn a_merge_begun_elsewhere_asks_before_its_abort_and_copies_every_file() {
    let r = conflict("merge-elsewhere");
    let before = everything(&r);
    stop_elsewhere(&r);
    let merging = merging(&r);
    assert!(!merging.by_rook);
    assert_eq!(merging.theirs.branch, Some(named("topic")));
    // The merge does not touch this one, so the abort does not either.
    r.write("same", "mine\n");
    let confirmations = Confirmations::new();
    let without = abort(&r.reader(), &trash(&r), &confirmations, None);
    let refused = GitError::Refused(Refused::NotConfirmed);
    assert_eq!(without, Err(MergeError::Git(refused)));

    let marked = read(&r, "f").unwrap();
    let done = abort_now(&r).unwrap();
    assert_eq!(copy_of(&done.copies, "f"), marked);
    assert_eq!(copy_of(&done.copies, "new"), "theirs\n");
    assert_eq!(read(&r, "same").as_deref(), Some("mine\n"));
    r.write("same", "1\n");
    assert_eq!(everything(&r), before);
}

#[test]
fn a_staged_version_that_was_edited_again_is_named() {
    let r = conflict("merge-abort-staged");
    stop_at_conflict(&r);
    r.write("f", "settled\n");
    settle(&r.reader(), &named("f"), None).unwrap();
    r.write("f", "edited again\n");
    let asked = ask_to_abort(&r.reader(), &Confirmations::new()).unwrap();
    assert_eq!(asked.only_staged, [named("f")]);
    assert!(asked.question.unwrap().description.contains("no copy"));
}

#[test]
fn a_staged_version_alone_is_a_reason_to_ask() {
    let r = conflict("merge-only-staged");
    stop_at_conflict(&r);
    let left = read(&r, "f").unwrap();
    r.write("f", "settled\n");
    settle(&r.reader(), &named("f"), None).unwrap();
    // On the disk it is again as the merge left it.
    r.write("f", left);
    let confirmations = Confirmations::new();
    let asked = ask_to_abort(&r.reader(), &confirmations).unwrap();
    assert_eq!(asked.copied, []);
    assert_eq!(asked.only_staged, [named("f")]);
    let without = abort(&r.reader(), &trash(&r), &confirmations, None);
    let refused = GitError::Refused(Refused::NotConfirmed);
    assert_eq!(without, Err(MergeError::Git(refused)));
}

#[test]
fn a_yes_to_keep_counts_only_for_that_file_and_side_as_it_was() {
    let r = two(
        "merge-keep-token",
        |r| {
            r.write("f", "theirs\n");
            r.write("same", "theirs\n");
        },
        |r| {
            r.write("f", "ours\n");
            r.write("same", "ours\n");
        },
    );
    stop_at_conflict(&r);
    let confirmations = Confirmations::new();
    let try_keep = |name: &str, side, meanwhile: &dyn Fn()| {
        let f = named("f");
        let asked = ask_to_keep(&r.reader(), &confirmations, &f, Keep::Ours).unwrap();
        meanwhile();
        let before = everything(&r);
        let token = Some(asked.question.token.as_str());
        let name = named(name);
        let kept = keep(&r.reader(), &trash(&r), &confirmations, token, &name, side);
        assert!(
            matches!(kept, Err(MergeError::Git(GitError::Refused(_)))),
            "{kept:?}"
        );
        assert_eq!(everything(&r), before);
    };
    try_keep("f", Keep::Theirs, &|| {});
    try_keep("same", Keep::Ours, &|| {});
    try_keep("f", Keep::Ours, &|| r.write("f", "later\n"));
    assert!(!r.root.join("Trash").exists());
}

#[test]
fn a_yes_to_keep_does_not_count_for_a_file_with_the_same_versions() {
    let both = |text: &'static str| {
        move |r: &TestRepo| {
            r.write("a", text);
            r.write("b", text);
        }
    };
    let r = two("merge-keep-twins", both("theirs\n"), both("ours\n"));
    assert_eq!(stop_at_conflict(&r), [named("a"), named("b")]);
    assert_eq!(read(&r, "a"), read(&r, "b"));
    let confirmations = Confirmations::new();
    let asked = ask_to_keep(&r.reader(), &confirmations, &named("a"), Keep::Ours).unwrap();
    let token = Some(asked.question.token.as_str());
    let before = everything(&r);
    let b = named("b");
    let kept = keep(
        &r.reader(),
        &trash(&r),
        &confirmations,
        token,
        &b,
        Keep::Ours,
    );
    assert!(
        matches!(kept, Err(MergeError::Git(GitError::Refused(_)))),
        "{kept:?}"
    );
    assert_eq!(everything(&r), before);
}

#[test]
fn a_side_can_be_kept_of_a_renamed_file_that_is_not_there() {
    let r = two(
        "merge-keep-nothing",
        |r| r.git(&["mv", "f", "theirs"]),
        |r| r.git(&["mv", "f", "ours"]),
    );
    stop_at_conflict(&r);
    assert_eq!(read(&r, "f"), None);
    let asked = ask_to_keep(&r.reader(), &Confirmations::new(), &named("f"), Keep::Ours);
    let asked = asked.unwrap();
    assert!(asked.goes);
    assert!(!asked.question.description.contains("Trash"));
    assert_eq!(keep_now(&r, "f", Keep::Ours).unwrap().copies, []);
    assert_eq!(read(&r, "f"), None);
    let left = merging(&r).files;
    let left: Vec<_> = left.iter().map(|file| file.path.shown()).collect();
    assert_eq!(left, ["ours", "theirs"]);
}

#[test]
fn an_edit_while_a_file_is_settled_stops_it() {
    let r = conflict("merge-settle-late");
    stop_at_conflict(&r);
    r.write("f", "settled\n");
    // Git has read the file by then.
    let git = r.git_after(&format!(
        "case \"$*\" in *check-attr*) echo later >> '{}/f' ;; esac",
        r.repo.display()
    ));
    let late = settle(&Reader::new(&git, &r.repo), &named("f"), None);
    assert_eq!(late, Err(MergeError::Stale));
    assert_eq!(merging(&r).files.len(), 1);
    assert_eq!(read(&r, "f").as_deref(), Some("settled\nlater\n"));
}

#[test]
fn markers_are_found_in_what_git_records_whatever_the_file_is_encoded_in() {
    let r = conflict("merge-utf16");
    stop_at_conflict(&r);
    let marked = read(&r, "f").unwrap();
    r.write(".git/info/attributes", "f working-tree-encoding=UTF-16\n");
    let units = std::iter::once(0xfeff).chain(marked.encode_utf16());
    r.write("f", units.flat_map(u16::to_be_bytes).collect::<Vec<u8>>());
    assert_eq!(doubt(&r, "f").why, Why::Markers);
}

#[test]
fn markers_of_the_usual_length_count_next_to_those_of_the_attribute() {
    let r = conflict("merge-marker-size");
    stop_at_conflict(&r);
    r.write(".git/info/attributes", "f conflict-marker-size=9\n");
    assert_eq!(doubt(&r, "f").why, Why::Markers);

    let r = conflict("merge-marker-long");
    r.write(".git/info/attributes", "f conflict-marker-size=9\n");
    stop_at_conflict(&r);
    assert!(read(&r, "f").unwrap().contains("<<<<<<<<< HEAD"));
    assert_eq!(doubt(&r, "f").why, Why::Markers);
}

#[test]
fn a_file_with_two_new_names_can_be_settled_and_the_merge_finished() {
    let r = two(
        "merge-renamed-kept",
        |r| r.git(&["mv", "f", "theirs"]),
        |r| r.git(&["mv", "f", "ours"]),
    );
    stop_at_conflict(&r);
    // No side has the old name any more, so nothing is in doubt.
    settle(&r.reader(), &named("f"), None).unwrap();
    keep_now(&r, "ours", Keep::Ours).unwrap();
    let kept = keep_now(&r, "theirs", Keep::Ours).unwrap();
    assert_eq!(copy_of(&kept.copies, "theirs"), "one\ntwo\nthree\n");
    assert_eq!(merging(&r).files, []);
    finish(&r).unwrap();
    let args = Args::new("ls-tree").opt("--name-only").name("HEAD");
    assert_eq!(output(&r, args), ".gitignore\nours\nsame\n");
    assert_eq!(commit_of(&r, "HEAD^2"), commit_of(&r, "topic"));
}

#[test]
fn only_the_branchs_own_upstream_asks_without_a_pull_request() {
    let r = clean("merge-server");
    // A contributor's branch, one commit further.
    r.git(&["switch", "--quiet", "--create", "hers", "topic"]);
    r.write("hers", "new\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    r.write("own", "ours\n");
    r.commit_all();
    r.config(
        "[remote \"origin\"]\n\turl = /nowhere\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n",
    );
    r.config("[remote \"alice\"]\n\turl = /nowhere\n[remote \"upstream\"]\n\turl = /nowhere\n");
    for name in ["refs/remotes/origin/main", "refs/remotes/origin/x/main"] {
        r.git(&["update-ref", name, "topic"]);
    }
    for name in ["refs/remotes/alice/main", "refs/remotes/upstream/main"] {
        r.git(&["update-ref", name, "hers"]);
    }
    // So that the server's branches are only there.
    r.git(&["branch", "--quiet", "--delete", "--force", "topic"]);
    let ask_for = |from: Place| {
        let seen = look(&r.reader(), &from).unwrap();
        let asked = ask_to_merge(&r.reader(), &Confirmations::new(), &seen);
        asked.unwrap().unwrap().description
    };
    let ask = |name| ask_for(Place::Remote(named(name)));
    // The same question before the finish of a merge begun in a terminal.
    let ask_at_finish = |name: &'static str| {
        r.git(&["merge", "--quiet", "--no-ff", "--no-commit", name]);
        let seen = commit::look_at_merge(&r.reader()).unwrap().1.unwrap();
        let asked = ask_to_finish(&r.reader(), &Confirmations::new(), &seen);
        r.git(&["merge", "--abort"]);
        asked.unwrap().unwrap().description
    };

    // `main` follows nothing yet, so a server's branch may or may not be its
    // copy there, and there is nothing to push.
    for unsure in [ask("origin/main"), ask_at_finish("origin/main")] {
        assert!(
            unsure.contains("main follows no branch on a server"),
            "{unsure}"
        );
        assert!(unsure.contains("pull request"), "{unsure}");
        assert!(!unsure.contains("push "), "{unsure}");
    }
    // A branch here is named as the one to push.
    let here = ask_for(Place::Local(named("hers")));
    assert!(
        here.contains("pull request: push hers and open one"),
        "{here}"
    );
    let here = ask_at_finish("hers");
    assert!(
        here.contains("abort this merge, push hers and open one"),
        "{here}"
    );
    r.git(&[
        "branch",
        "--quiet",
        "--set-upstream-to",
        "origin/main",
        "main",
    ]);

    for copy in [ask("origin/main"), ask_at_finish("origin/main")] {
        assert!(copy.contains("server's new commits"), "{copy}");
        assert!(!copy.contains("pull request"), "{copy}");
    }
    // Branches whose names only end the same.
    for name in ["origin/x/main", "alice/main", "upstream/main"] {
        let asked = ask(name);
        assert!(asked.contains("pull request"), "{name}: {asked}");
    }
    // One that the server has already needs no push.
    let asked = ask("alice/main");
    assert!(
        asked.contains("pull request: open one for alice/main"),
        "{asked}"
    );

    // With no branch here at that commit, a finish names the server's one.
    r.git(&["tag", "mark", "hers"]);
    r.git(&["branch", "--quiet", "--delete", "--force", "hers"]);
    let asked = ask_at_finish("alice/main");
    assert!(
        asked.contains("abort this merge, open one for alice/main"),
        "{asked}"
    );
    // And with no branch at all there, there is nothing to name.
    for name in ["refs/remotes/alice/main", "refs/remotes/upstream/main"] {
        r.git(&["update-ref", "-d", name]);
    }
    let asked = ask_at_finish("mark");
    assert!(
        asked.contains("abort this merge, put what comes in on a branch, push it and open one"),
        "{asked}"
    );
}

#[test]
fn messages_name_the_branches_and_the_next_step() {
    let r = two(
        "merge-messages",
        |r| r.write("f", b"\0theirs"),
        |r| r.write("f", b"\0ours"),
    );
    stop_at_conflict(&r);
    let only = |r: &TestRepo, why, kept: &str, other: &str| {
        let doubt = doubt(r, "f");
        assert_eq!(doubt.why, why);
        let text = doubt.to_string();
        assert!(text.contains(&format!("as on {kept}.")), "{text}");
        assert!(text.contains(&format!("what {other} did")), "{text}");
    };
    only(&r, Why::OnlyOurs, "work", "topic");
    r.write("f", b"\0theirs");
    only(&r, Why::OnlyTheirs, "topic", "work");

    let again = look(&r.reader(), &topic()).unwrap_err();
    assert_eq!(again, MergeError::Unfinished(Operation::Merge));
    assert!(again.to_string().contains("abort it here in Rook"));
    let partly = Partly {
        done: vec![named("f")],
        copies: Vec::new(),
        why: "x".into(),
    };
    assert!(partly.to_string().ends_with("Fix that, then try again."));
    let heading = "except where the reason above says otherwise";
    assert!(partly.to_string().contains(heading), "{partly}");

    // Rook can't abort this one.
    let heads = [commit_of(&r, "topic"), commit_of(&r, "main")];
    fs::write(r.repo.join(".git/MERGE_HEAD"), heads.join("\n") + "\n").unwrap();
    let many = look(&r.reader(), &topic()).unwrap_err();
    assert_eq!(many, MergeError::SeveralBranches);
}

#[test]
fn an_abort_brings_back_a_file_where_the_merge_made_a_folder() {
    let r = two(
        "merge-folder",
        |r| {
            r.git(&["rm", "--quiet", "same"]);
            r.write("same/inside", "theirs\n");
        },
        |r| r.write("same", "ours\n"),
    );
    // Git moves the file aside. The look names it as the merge does, so a file
    // of the owner's with that name is seen too.
    r.write("same~HEAD", "mine\n");
    assert_eq!(in_the_way(assert_refused(&r)), [named("same~HEAD")]);
    fs::remove_file(r.repo.join("same~HEAD")).unwrap();

    let before = everything(&r);
    let seen = look(&r.reader(), &topic()).unwrap();
    let conflicts = stop_at_conflict(&r);
    assert_eq!(conflicts, [named("same~HEAD")]);
    assert_eq!(seen.outcome, Outcome::Conflicts(conflicts));
    assert!(r.repo.join("same/inside").exists());
    let asked = ask_to_abort(&r.reader(), &Confirmations::new()).unwrap();
    assert!(asked.question.is_none());
    assert_eq!(abort_now(&r).unwrap().copies, []);
    assert_eq!(everything(&r), before);
}

#[test]
fn an_abort_never_replaces_a_folder_of_the_owners() {
    let r = two(
        "merge-abort-taken",
        |r| {
            r.write("f", "theirs\n");
            r.git(&["rm", "--quiet", "same"]);
        },
        |r| r.write("f", "ours\n"),
    );
    stop_at_conflict(&r);
    r.write("same/mine", "mine\n");
    let before = everything(&r);
    let refused = MergeError::InTheWay(vec![named("same")]);
    assert_eq!(abort_now(&r).unwrap_err(), refused);
    assert_eq!(everything(&r), before);
}

#[test]
fn one_side_is_kept_only_after_a_yes_and_with_a_copy() {
    for (side, content) in [
        (Keep::Ours, "one\nours\nthree\n"),
        (Keep::Theirs, "one\ntheirs\nthree\n"),
    ] {
        let r = conflict("merge-keep");
        stop_at_conflict(&r);
        r.write("f", "half settled\n");
        let before = everything(&r);
        let confirmations = Confirmations::new();
        let f = named("f");
        let reader = r.reader();
        let without = keep(&reader, &trash(&r), &confirmations, None, &f, side);
        let refused = GitError::Refused(Refused::NotConfirmed);
        assert_eq!(without, Err(MergeError::Git(refused)));

        let asked = ask_to_keep(&reader, &confirmations, &f, side).unwrap();
        for branch in ["work", "topic"] {
            assert!(asked.question.description.contains(branch));
        }
        let says = "The file as it is now goes to the Trash first.";
        assert!(asked.question.description.contains(says));
        fs::write(r.root.join("file"), "").unwrap();
        let no_trash = Trash::at(r.root.join("file/Trash"));
        let token = Some(asked.question.token.as_str());
        let failed = keep(&reader, &no_trash, &confirmations, token, &f, side);
        assert!(matches!(failed, Err(MergeError::Trash(_))), "{failed:?}");
        assert_eq!(everything(&r), before);

        let kept = keep_now(&r, "f", side).unwrap();
        assert_eq!(copy_of(&kept.copies, "f"), "half settled\n");
        assert_eq!(read(&r, "f").as_deref(), Some(content));
        assert_eq!(merging(&r).files, []);
        let again = keep_now(&r, "f", side).unwrap_err();
        assert_eq!(again, MergeError::NotInConflict(f));

        // Keeping all of ours can leave nothing staged, and is still a merge.
        finish(&r).unwrap();
        assert_eq!(commit_of(&r, "HEAD^2"), commit_of(&r, "topic"));
        assert_eq!(now(&r.reader()), Ok(Now::Nothing));
        assert!(!r.repo.join(".git/rook-merge.json").exists());
    }
}

#[test]
fn a_file_that_one_side_deleted_can_be_kept_or_removed() {
    let deleted = |name| {
        let r = two(
            name,
            |r| r.git(&["rm", "--quiet", "f"]),
            |r| r.write("f", "ours\n"),
        );
        stop_at_conflict(&r);
        r
    };
    let r = deleted("merge-deleted");
    let file = &merging(&r).files[0];
    assert_eq!(file.conflict, Conflict::DeletedByThem);
    assert_eq!((file.in_ours, file.in_theirs), (true, false));
    let kept = keep_now(&r, "f", Keep::Theirs).unwrap();
    assert_eq!(read(&r, "f"), None);
    assert_eq!(copy_of(&kept.copies, "f"), "ours\n");
    finish(&r).unwrap();

    let r = deleted("merge-deleted-kept");
    keep_now(&r, "f", Keep::Ours).unwrap();
    assert_eq!(read(&r, "f").as_deref(), Some("ours\n"));
    // The merge then changes no file at all.
    finish(&r).unwrap();
    assert_eq!(commit_of(&r, "HEAD^2"), commit_of(&r, "topic"));

    let r = deleted("merge-deleted-settled");
    assert_eq!(doubt(&r, "f").why, Why::OnlyOurs);
    fs::remove_file(r.repo.join("f")).unwrap();
    let gone = doubt(&r, "f");
    assert_eq!(gone.why, Why::Gone);
    settle(&r.reader(), &named("f"), Some(&gone)).unwrap();
    assert_eq!(merging(&r).files, []);
}

#[test]
fn a_file_with_markers_is_settled_only_after_a_warning() {
    let r = conflict("merge-markers");
    stop_at_conflict(&r);
    let early = finish(&r);
    assert_eq!(early, Err(CommitError::Conflicted));
    let before = everything(&r);
    let marked = doubt(&r, "f");
    assert_eq!(marked.why, Why::Markers);
    assert_eq!(everything(&r), before);

    // The yes was for another content.
    let more = format!("{}more\n", read(&r, "f").unwrap());
    r.write("f", more);
    let late = settle(&r.reader(), &named("f"), Some(&marked));
    assert!(matches!(late, Err(MergeError::Doubtful(_))), "{late:?}");

    // Nor once the reason for the question is gone.
    r.write("f", "one\nboth\nthree\n");
    let gone = settle(&r.reader(), &named("f"), Some(&marked));
    assert_eq!(gone, Err(MergeError::Stale));
    assert_eq!(merging(&r).files.len(), 1);
    settle(&r.reader(), &named("f"), None).unwrap();
    assert_eq!(read(&r, "f").as_deref(), Some("one\nboth\nthree\n"));
    finish(&r).unwrap();
    assert_eq!(r.status().total, 0);
}

#[test]
fn a_binary_file_leaves_a_doubt_until_a_side_is_chosen() {
    let r = two(
        "merge-binary",
        |r| r.write("f", b"\0theirs"),
        |r| r.write("f", b"\0ours"),
    );
    stop_at_conflict(&r);
    let ours = doubt(&r, "f");
    assert_eq!(ours.why, Why::OnlyOurs);
    keep_now(&r, "f", Keep::Theirs).unwrap();
    assert_eq!(fs::read(r.repo.join("f")).unwrap(), b"\0theirs");
    finish(&r).unwrap();
}

#[test]
fn a_file_with_two_new_names_is_shown_as_its_parts_and_aborted_whole() {
    let r = two(
        "merge-renamed",
        |r| r.git(&["mv", "f", "theirs"]),
        |r| r.git(&["mv", "f", "ours"]),
    );
    let before = everything(&r);
    stop_at_conflict(&r);
    let shown = merging(&r).files;
    let shown: Vec<_> = shown.iter().map(|f| (f.path.shown(), f.conflict)).collect();
    let expected = [
        ("f", Conflict::BothDeleted),
        ("ours", Conflict::AddedByUs),
        ("theirs", Conflict::AddedByThem),
    ];
    let expected: Vec<_> = expected.iter().map(|(n, c)| (n.to_string(), *c)).collect();
    assert_eq!(shown, expected);
    abort_now(&r).unwrap();
    assert_eq!(everything(&r), before);
}

#[test]
fn attributes_in_conflict_come_first_and_their_own_side_counts() {
    let r = two(
        "merge-attributes",
        |r| {
            r.write(".gitattributes", "f text eol=crlf\n");
            r.write("f", "theirs\n");
        },
        |r| {
            r.write(".gitattributes", "f text eol=lf\n");
            r.write("f", "ours\n");
        },
    );
    let before = everything(&r);
    stop_at_conflict(&r);
    let first = MergeError::AttributesFirst(named(".gitattributes"));
    assert_eq!(keep_now(&r, "f", Keep::Theirs), Err(first));
    keep_now(&r, ".gitattributes", Keep::Theirs).unwrap();
    keep_now(&r, "f", Keep::Theirs).unwrap();
    assert_eq!(read(&r, "f").as_deref(), Some("theirs\r\n"));
    // The abort writes with the attributes of the last commit.
    abort_now(&r).unwrap();
    assert_eq!(everything(&r), before);
}

#[test]
fn a_hook_that_refuses_leaves_a_merge_to_finish_or_abort() {
    let r = clean("merge-hook");
    hook(&r, "echo not today >&2\nexit 1");
    let before = everything(&r);
    let Ok(Merged::Stopped { conflicts, note }) = merge_topic(&r) else {
        panic!("not stopped");
    };
    assert_eq!(conflicts, []);
    assert!(note.contains("not today"), "{note}");
    assert_eq!(abort_now(&r).unwrap().copies, []);
    assert_eq!(everything(&r), before);
}

#[test]
fn an_ordinary_commit_never_finishes_a_merge_by_surprise() {
    let r = conflict("merge-commit");
    stop_at_conflict(&r);
    keep_now(&r, "f", Keep::Theirs).unwrap();
    let ordinary = commit::look(&r.reader()).unwrap().1;
    let unfinished = CommitError::Unfinished(Operation::Merge);
    assert_eq!(ordinary, Err(unfinished));
}

#[test]
fn a_rebase_a_cherry_pick_and_a_merge_of_many_are_shown_and_left_alone() {
    let left_alone = |r: &TestRepo, shown: Now, refused: MergeError| {
        let before = everything(r);
        assert_eq!(now(&r.reader()), Ok(shown));
        assert_eq!(abort_now(r).unwrap_err(), refused);
        let kept = keep_now(r, "f", Keep::Ours);
        assert_eq!(kept.unwrap_err(), refused);
        let settled = settle(&r.reader(), &named("f"), None);
        assert_eq!(settled.unwrap_err(), refused);
        assert!(merge_topic(r).is_err());
        assert_eq!(everything(r), before);
    };
    let r = conflict("merge-rebase");
    assert!(r.try_git(&["rebase", "topic"]).is_err());
    let rebase = Operation::Rebase;
    left_alone(&r, Now::Other(rebase), MergeError::Unfinished(rebase));

    let r = conflict("merge-pick");
    assert!(r.try_git(&["cherry-pick", "topic"]).is_err());
    let pick = Operation::CherryPick;
    left_alone(&r, Now::Other(pick), MergeError::Unfinished(pick));
    // The page shows it by the name that the rest of it uses.
    let sent = serde_json::to_value(Now::Other(pick)).unwrap();
    assert_eq!(sent, serde_json::json!({ "other": "cherry-pick" }));

    let r = conflict("merge-many");
    stop_elsewhere(&r);
    let heads = [commit_of(&r, "topic"), commit_of(&r, "main")];
    fs::write(r.repo.join(".git/MERGE_HEAD"), heads.join("\n") + "\n").unwrap();
    left_alone(&r, Now::SeveralBranches, MergeError::SeveralBranches);
}

#[test]
fn a_link_or_a_folder_in_the_place_of_a_conflict_is_not_followed() {
    let r = conflict("merge-link");
    stop_at_conflict(&r);
    let outside = r.root.join("outside");
    fs::write(&outside, "mine\n").unwrap();
    fs::remove_file(r.repo.join("f")).unwrap();
    symlink(&outside, r.repo.join("f")).unwrap();
    // The link itself goes to the Trash, and what it leads to stays.
    keep_now(&r, "f", Keep::Ours).unwrap();
    assert!(r.repo.join("f").symlink_metadata().unwrap().is_file());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "mine\n");

    let r = conflict("merge-link-folder");
    stop_at_conflict(&r);
    fs::remove_file(r.repo.join("f")).unwrap();
    r.write("f/mine", "mine\n");
    let taken = MergeError::InTheWay(vec![named("f")]);
    assert_eq!(keep_now(&r, "f", Keep::Ours), Err(taken));
    let settled = settle(&r.reader(), &named("f"), None);
    assert_eq!(settled, Err(MergeError::NotAFile(named("f"))));
    assert_eq!(read(&r, "f/mine").as_deref(), Some("mine\n"));
}

#[test]
fn a_trash_that_would_show_up_in_the_repository_stops_an_abort() {
    let r = conflict("merge-trash-inside");
    stop_elsewhere(&r);
    let before = everything(&r);
    let confirmations = Confirmations::new();
    let asked = ask_to_abort(&r.reader(), &confirmations).unwrap();
    let token = asked.question.unwrap().token;
    let inside = Trash::at(r.repo.join("Trash"));
    let refused = abort(&r.reader(), &inside, &confirmations, Some(&token));
    let is_inside = matches!(refused, Err(MergeError::Trash(TrashError::InRepository(_))));
    assert!(is_inside, "{refused:?}");
    assert_eq!(everything(&r), before);
}

/// `topic` changes files that `work` has closed to others. With `ours`, `work`
/// has a commit of its own too.
fn with_closed_files(name: &str, ours: Option<&str>) -> TestRepo {
    let r = TestRepo::new(name);
    r.commit_closed_files();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.commit_changes_to_closed_files();
    r.git(&["switch", "--quiet", "--create", "work", "main"]);
    if let Some(file) = ours {
        r.write(file, "ours\n");
        r.commit_all();
    }
    r.close_files();
    r
}

#[test]
fn a_merge_leaves_files_closed_to_others() {
    for (name, ours) in [("forward", None), ("commit", Some("own"))] {
        let r = with_closed_files(&format!("merge-closed-{name}"), ours);
        let Ok(Merged::Done(done)) = merge_topic(&r) else {
            panic!("{name}: not done");
        };
        assert_eq!(done.files, Switched::default(), "{name}");
        r.assert_still_closed();
    }
}

#[test]
fn a_stopped_merge_leaves_files_closed_and_its_abort_needs_no_question() {
    // `f` is in conflict, and Git writes `same` anew without one.
    let r = two(
        "merge-closed-stopped",
        |r| {
            r.write("f", "one\ntheirs\nthree\n");
            r.write("same", "2\n");
        },
        |r| r.write("f", "one\nours\nthree\n"),
    );
    r.set_mode("f", 0o600);
    r.set_mode("same", 0o600);
    assert_eq!(stop_at_conflict(&r), [named("f")]);
    assert_eq!((r.mode("f"), r.mode("same")), (0o600, 0o600));
    // What Rook noted down is what is there, permissions included.
    let asked = ask_to_abort(&r.reader(), &Confirmations::new()).unwrap();
    assert!(asked.question.is_none(), "{:?}", asked.copied);
}

#[test]
fn a_merge_says_what_it_could_not_close() {
    for (name, ours) in [("forward", None), ("commit", Some("own"))] {
        let r = with_closed_files(&format!("merge-open-{name}"), ours);
        r.hook("post-merge", "chmod 000 private");
        let Ok(Merged::Done(done)) = merge_topic(&r) else {
            panic!("{name}: not done");
        };
        let note = done.files.note.unwrap();
        assert!(note.contains("could not close"), "{name}: {note}");
    }
}
