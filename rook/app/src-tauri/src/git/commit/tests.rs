//! Commits on temporary repositories, with hooks and stand-ins for `gpg`.

use std::cell::Cell;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

use super::super::lines::{LineAt, Pick};
use super::super::run::{Cancel, Kind};
use super::super::stage::carry_over;
use super::super::status::Area;
use super::super::test_repo::{TestRepo, script};
use super::*;

/// One commit, then a staged change to `f`.
fn staged(name: &str) -> TestRepo {
    let r = TestRepo::new(name);
    with_change(&r);
    r
}

fn with_change(r: &TestRepo) {
    r.write("f", "1\n");
    r.commit_all();
    r.write("f", "2\n");
    r.git(&["add", "f"]);
}

pub(super) fn message(title: &str, description: &str) -> Message {
    Message {
        title: title.into(),
        description: description.into(),
    }
}

fn ready(reader: &Reader<'_>) -> ToCommit {
    look(reader).unwrap().1.unwrap()
}

fn commit_now(r: &TestRepo) -> Result<Committed, CommitError> {
    let seen = look(&r.reader())?.1?;
    commit(&r.reader(), &seen, &message("title", ""), None)
}

pub(super) fn hook(r: &TestRepo, name: &str, body: &str) {
    let folder = r.repo.join(".git/hooks");
    fs::create_dir_all(&folder).unwrap();
    script(&folder.join(name), body);
}

pub(super) fn read(r: &TestRepo, words: &[&'static str]) -> String {
    let args = words[1..]
        .iter()
        .fold(Args::new(words[0]), |args, &word| args.opt(word));
    let output = r.git.read(&r.repo, &args).unwrap();
    String::from_utf8(output.stdout).unwrap()
}

pub(super) fn head(r: &TestRepo) -> String {
    read(r, &["rev-parse", "HEAD"])
}

/// `gpg` asks for a passphrase in a window. The value is made up.
#[test]
fn a_commit_may_open_a_window() {
    let mut r = staged("commit-window");
    let git = Arc::get_mut(&mut r.git).unwrap();
    git.inherit("DISPLAY", ":made-up");
    let seen = r.root.join("seen");
    let body = format!("echo \"$DISPLAY\" > '{}'", seen.display());
    hook(&r, "pre-commit", &body);
    commit_now(&r).unwrap();
    assert_eq!(fs::read_to_string(seen).unwrap(), ":made-up\n");
}

/// Files that Rook or Git left in the Git folder.
pub(super) fn left_behind(r: &TestRepo) -> Vec<PathBuf> {
    let files = r.git_folder().into_keys();
    files
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            name.ends_with(".lock") || name.starts_with("rook-")
        })
        .collect()
}

#[test]
fn it_holds_what_is_staged_and_nothing_else() {
    let r = staged("commit");
    r.write("f", "3\n");
    r.write("untracked", "x\n");
    let before = head(&r);
    let (status, seen) = look(&r.reader()).unwrap();
    let seen = seen.unwrap();
    assert_eq!(seen.branch, Some(Name::new(b"main")));
    assert_eq!(seen.commit.as_deref(), Some(before.trim()));
    assert_eq!(seen.files, 1);
    assert_eq!(status, r.status());

    let done = commit(&r.reader(), &seen, &message("title", ""), None).unwrap();
    assert_eq!(done.commit.as_deref(), Some(head(&r).trim()));
    assert_eq!((done.changed_by_hook, done.note), (false, None));
    assert_eq!(read(&r, &["rev-parse", "HEAD^"]), before);
    assert_eq!(read(&r, &["show", "HEAD:f"]), "2\n");
    let status = r.status();
    assert_eq!(status.total, 2);
    assert!(status.changes.iter().all(|c| c.staged.is_none()));
    assert_eq!(fs::read(r.repo.join("f")).unwrap(), b"3\n");
    assert_eq!(left_behind(&r), Vec::<PathBuf>::new());
}

#[test]
fn a_chosen_line_is_committed_and_the_other_is_not() {
    let r = TestRepo::new("commit-line");
    r.write("f", "a\nb\nc\n");
    r.commit_all();
    r.write("f", "A\nb\nC\n");
    let (status, _) = look(&r.reader()).unwrap();
    let diff = r
        .reader()
        .diff(&status.changes[0], Area::Unstaged)
        .unwrap()
        .unwrap();
    // -a, +A, b, -c, +C
    let lines = [3, 4].map(|line| LineAt { hunk: 0, line });
    carry_over(&r.reader(), &diff, Pick::Lines(&lines)).unwrap();
    commit_now(&r).unwrap();
    assert_eq!(read(&r, &["show", "HEAD:f"]), "a\nb\nC\n");
    assert_eq!(fs::read(r.repo.join("f")).unwrap(), b"A\nb\nC\n");
}

#[test]
fn a_file_only_intended_to_be_added_is_not_staged() {
    let r = TestRepo::new("commit-intended");
    r.write("f", "1\n");
    r.commit_all();
    r.write("new", "1\n");
    r.git(&["add", "--intent-to-add", "new"]);
    assert_eq!(ready(&r.reader()).files, 0);
    assert_eq!(commit_now(&r), Err(CommitError::NothingStaged));
}

#[test]
fn the_first_commit_and_one_on_no_branch() {
    let r = TestRepo::new("first-commit");
    r.write("f", "1\n");
    r.git(&["add", "f"]);
    assert_eq!(ready(&r.reader()).commit, None);
    commit_now(&r).unwrap();
    r.git(&["checkout", "--quiet", "--detach"]);
    r.write("f", "2\n");
    r.git(&["add", "f"]);
    assert_eq!(ready(&r.reader()).branch, None);
    commit_now(&r).unwrap();
    assert_eq!(read(&r, &["show", "HEAD:f"]), "2\n");
}

#[test]
fn the_message_arrives_as_it_was_typed() {
    let r = staged("message");
    // The owner's settings must not clean it up, cut it or add to it.
    r.global_config(
        "[commit]\n\tcleanup = strip\n\tverbose = true\n[trailer \"x\"]\n\tkey = X\n\tcommand = echo y\n",
    );
    let scissors = "# ------------------------ >8 ------------------------";
    let long = "x".repeat(200_000);
    let cases = [
        ("title", String::new(), "title\n".to_string()),
        (
            "# not a comment",
            "- one\n# two  \n\n\n--amend".to_string(),
            "# not a comment\n\n- one\n# two  \n\n\n--amend\n".to_string(),
        ),
        (
            "--amend",
            format!("above\n{scissors}\nbelow\n"),
            format!("--amend\n\nabove\n{scissors}\nbelow\n"),
        ),
        ("grüße ☃", long.clone(), format!("grüße ☃\n\n{long}\n")),
    ];
    for (number, (title, description, expected)) in cases.into_iter().enumerate() {
        r.write("f", format!("change {number}\n"));
        r.git(&["add", "f"]);
        let seen = ready(&r.reader());
        commit(&r.reader(), &seen, &message(title, &description), None).unwrap();
        // The raw commit: its header, an empty line and the message.
        let raw = read(&r, &["cat-file", "commit", "HEAD"]);
        let (_, stored) = raw.split_once("\n\n").unwrap();
        assert!(stored == expected, "{title:?} was changed");
    }
    for (title, why) in [
        ("", CommitError::NoTitle),
        ("  ", CommitError::NoTitle),
        ("two\nlines", CommitError::BadText),
        ("nul\0", CommitError::BadText),
    ] {
        assert_eq!(written(&message(title, "")), Err(why));
    }
}

#[test]
fn nothing_staged_is_refused() {
    let r = staged("empty");
    r.git(&["reset", "--quiet"]);
    let before = head(&r);
    assert_eq!(ready(&r.reader()).files, 0);
    assert_eq!(commit_now(&r), Err(CommitError::NothingStaged));
    assert_eq!(head(&r), before);

    // Git itself says so on stdout only, and that is not lost.
    let args = Args::new("commit").opt("--message=x");
    let options = Options {
        hooks: true,
        ..Options::default()
    };
    let refused = r.git.run(&r.repo, Kind::Change, &args, options);
    let Err(GitError::Failed { message, .. }) = refused else {
        panic!("{refused:?}");
    };
    assert!(message.contains("no changes added to commit"), "{message}");

    // Git looks before the hook runs, so a hook can still make it empty.
    r.git(&["add", "f"]);
    hook(&r, "pre-commit", "git reset --quiet");
    let done = commit_now(&r).unwrap();
    assert!(done.changed_by_hook);
    let note = "A hook unstaged everything, so this commit is empty.";
    assert_eq!(done.note.as_deref(), Some(note));
    assert_eq!(read(&r, &["rev-parse", "HEAD^"]), before);
    let trees = read(&r, &["rev-parse", "HEAD^{tree}", "HEAD^^{tree}"]);
    let (tree, parent) = trees.trim_end().split_once('\n').unwrap();
    assert_eq!(tree, parent);
}

#[test]
fn it_carries_the_repositorys_identity() {
    let r = staged("identity");
    r.config("[user]\n\tname = Repo Name\n\temail = repo@example.com\n");
    r.config("[author]\n\temail = author@example.com\n");
    let seen = ready(&r.reader());
    assert_eq!(seen.author.name, "Repo Name");
    assert_eq!(seen.author.email, "author@example.com");
    assert_eq!(seen.committer.email, "repo@example.com");
    commit(&r.reader(), &seen, &message("title", ""), None).unwrap();
    let format = "--format=%an <%ae> %cn <%ce>";
    assert_eq!(
        read(&r, &["show", "--no-patch", format, "HEAD"]),
        "Repo Name <author@example.com> Repo Name <repo@example.com>\n"
    );

    // Another identity than the one that was shown is not used.
    r.write("f", "4\n");
    r.git(&["add", "f"]);
    let seen = ready(&r.reader());
    r.config("[user]\n\tname = Someone Else\n");
    let refused = commit(&r.reader(), &seen, &message("title", ""), None);
    assert_eq!(refused, Err(CommitError::Stale));
}

#[test]
fn without_an_identity_it_is_refused_with_the_commands() {
    let r = staged("no-identity");
    let config = r.root.join("home/.gitconfig");
    // In the last one, Git itself would make up the committer's address.
    for text in [
        "",
        "[user]\n\tname = Only Name\n",
        "[user]\n\tname = Name\n\temail =\n",
        "[user]\n\tname = Name\n[author]\n\temail = a@example.com\n",
    ] {
        fs::write(&config, text).unwrap();
        let (status, refused) = look(&r.reader()).unwrap();
        let refused = refused.unwrap_err();
        assert_eq!(refused, CommitError::NoIdentity, "{text:?}");
        assert_eq!(status, r.status());
        let shown = refused.to_string();
        assert!(shown.contains("git config user.name"), "{shown}");
        assert!(shown.contains("git config user.email"), "{shown}");
        // Nothing was saved.
        assert_eq!(fs::read_to_string(&config).unwrap(), text);
    }
}

#[test]
fn a_failing_hook_returns_its_output_and_changes_nothing() {
    let r = staged("hook-fails");
    r.write("f", "3\n");
    // It also stages something, and says what Rook knows as other errors.
    hook(
        &r,
        "pre-commit",
        "echo first line\necho >&2\necho '  Permission denied (publickey).' >&2\n\
         git add f || exit 9\necho last line >&2\nexit 1",
    );
    let before = (head(&r), r.git_folder().remove(&r.repo.join(".git/index")));
    let seen = ready(&r.reader());
    let mut lines = Vec::new();
    let mut progress = |line: &str| lines.push(line.to_string());
    let typed = message("title", "");
    let refused = commit(&r.reader(), &seen, &typed, Some(&mut progress));
    let output = "first line\n\n  Permission denied (publickey).\nlast line\n";
    assert_eq!(refused, Err(CommitError::Failed(output.into())));
    let told = refused.unwrap_err().to_string();
    assert!(told.starts_with("The commit was not made"), "{told}");
    // The page shows the first line as Rook's words, the rest as the hook's.
    assert_eq!(
        told.split_once('\n').map(|(_, rest)| rest),
        Some(output),
        "{told}"
    );
    assert_eq!(lines.last().map(String::as_str), Some("last line"));
    let after = (head(&r), r.git_folder().remove(&r.repo.join(".git/index")));
    assert_eq!(after, before);
    assert_eq!(ready(&r.reader()), seen);
    assert_eq!(left_behind(&r), Vec::<PathBuf>::new());
}

#[test]
fn every_hook_runs_and_can_look_for_files_by_pattern() {
    let r = staged("hooks-run");
    let log = r.root.join("log");
    for name in ["pre-commit", "commit-msg", "post-commit"] {
        hook(&r, name, &format!("echo {name} >> '{}'", log.display()));
    }
    // With `--literal-pathspecs` passed on, this check would find nothing.
    hook(
        &r,
        "prepare-commit-msg",
        &format!(
            "git diff --cached --name-only -- 'f*' >> '{}'",
            log.display()
        ),
    );
    commit_now(&r).unwrap();
    assert_eq!(
        fs::read_to_string(log).unwrap(),
        "pre-commit\nf\ncommit-msg\npost-commit\n"
    );
}

#[test]
fn what_a_hook_stages_is_committed_and_reported() {
    let r = staged("hook-stages");
    r.write("f", "formatted\n");
    hook(&r, "pre-commit", "git add f");
    let done = commit_now(&r).unwrap();
    assert!(done.changed_by_hook);
    assert_eq!(read(&r, &["show", "HEAD:f"]), "formatted\n");
    assert_eq!(r.status().total, 0);
}

#[test]
fn a_commit_that_cannot_be_read_back_still_counts() {
    let r = staged("read-back");
    r.write("f", "formatted\n");
    hook(&r, "pre-commit", "git add f");
    let git = r.git_after("case \"$*\" in *'HEAD^{tree}') echo unreadable >&2; exit 1;; esac");
    let reader = Reader::new(&git, &r.repo);
    let before = head(&r);
    let seen = ready(&reader);
    let done = commit(&reader, &seen, &message("title", ""), None).unwrap();
    assert_ne!(head(&r), before);
    assert_eq!(done.commit, None);
    let note = done.note.unwrap();
    assert!(note.contains("unreadable"), "{note}");
    // The index holds what the hook staged, as the commit does.
    assert_eq!(r.status().total, 0);
}

#[test]
fn a_change_after_it_was_shown_is_not_committed() {
    let r = staged("commit-stale");
    let title = message("title", "");
    let seen = ready(&r.reader());
    r.write("f", "secret\n");
    r.git(&["add", "f"]);
    let before = head(&r);
    let refused = commit(&r.reader(), &seen, &title, None);
    assert_eq!(refused, Err(CommitError::Stale));

    // The same content, but on another branch.
    let seen = ready(&r.reader());
    r.git(&["checkout", "--quiet", "-b", "other"]);
    let refused = commit(&r.reader(), &seen, &title, None);
    assert_eq!(refused, Err(CommitError::Stale));
    assert_eq!(head(&r), before);
}

#[test]
fn another_git_cannot_slip_a_change_in() {
    let r = staged("commit-meanwhile");
    r.write("late", "x\n");
    // After Rook's check and before Git reads the index, another Git stages.
    let tried = r.root.join("tried");
    let git = r.git_after(&format!(
        "case \"$*\" in *--cleanup=verbatim*) env -u GIT_INDEX_FILE git add late 2> '{}';; esac",
        tried.display()
    ));
    let reader = Reader::new(&git, &r.repo);
    let seen = ready(&reader);
    commit(&reader, &seen, &message("title", ""), None).unwrap();
    assert!(fs::read_to_string(tried).unwrap().contains("index.lock"));
    assert_eq!(read(&r, &["ls-tree", "--name-only", "HEAD"]), "f\n");
}

#[test]
fn another_gits_lock_and_a_half_finished_merge_are_refused() {
    let r = staged("commit-refused");
    let lock = r.repo.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let locked = CommitError::Git(GitError::IndexLocked(lock.clone()));
    assert_eq!(commit_now(&r), Err(locked));
    assert!(lock.exists());
    fs::remove_file(&lock).unwrap();

    fs::write(r.repo.join(".git/MERGE_HEAD"), head(&r)).unwrap();
    let unfinished = CommitError::Unfinished(Operation::Merge);
    assert_eq!(commit_now(&r), Err(unfinished));
}

#[test]
fn a_hook_that_hangs_is_stopped() {
    let r = staged("hook-hangs");
    hook(&r, "pre-commit", "echo checking >&2\nexec sleep 60");
    let before = head(&r);
    let seen = ready(&r.reader());
    let title = message("title", "");
    let start = Instant::now();
    let limit = Duration::from_secs(1);
    let refused = commit_within(limit, &r.reader(), &seen, &title, None);
    let refused = refused.unwrap_err();
    assert_eq!(refused, stopped(GitError::TimedOut, "checking\n"));
    let shown = refused.to_string();
    assert_eq!(shown, "Git took too long and was stopped.\nchecking\n");
    // `sleep` ends at once, so nothing waits for the whole `HOOK_GRACE`.
    assert!(start.elapsed() < Duration::from_secs(8));
    assert_eq!(head(&r), before);
    assert_eq!(ready(&r.reader()), seen);
    assert_eq!(left_behind(&r), Vec::<PathBuf>::new());
}

fn stopped(why: GitError, output: &str) -> CommitError {
    CommitError::Git(GitError::Stopped {
        why: Box::new(why),
        output: output.into(),
    })
}

#[test]
fn a_stopped_hook_can_put_back_what_it_moved_away() {
    let r = staged("hook-restores");
    r.write("f", "not staged\n");
    let aside = r.root.join("aside");
    // As `pre-commit` does with unstaged changes. It says nothing while it
    // cleans up, and has closed its output, so only the process itself shows.
    hook(
        &r,
        "pre-commit",
        &format!(
            "trap 'trap \"\" INT; exec 2>&- >&-; sleep 1; mv \"{0}\" f; exit 1' INT\n\
             mv f '{0}'\necho moved >&2\nwhile :; do sleep 0.1; done",
            aside.display()
        ),
    );
    let cancel = Cancel::new();
    let reader = r.reader().cancel(&cancel);
    let seen = ready(&reader);
    let mut progress = |line: &str| {
        if line == "moved" {
            cancel.cancel();
        }
    };
    let title = message("title", "");
    let refused = commit(&reader, &seen, &title, Some(&mut progress));
    assert_eq!(refused, Err(stopped(GitError::Cancelled, "moved\n")));
    let back = fs::read_to_string(r.repo.join("f"));
    assert_eq!(back.ok().as_deref(), Some("not staged\n"));
    assert_eq!(left_behind(&r), Vec::<PathBuf>::new());
}

#[test]
fn a_stop_ends_git_also_when_the_hook_then_succeeds() {
    let r = staged("hook-succeeds");
    hook(
        &r,
        "pre-commit",
        "trap 'exit 0' INT\necho ready >&2\nwhile :; do sleep 0.1; done",
    );
    let before = head(&r);
    let cancel = Cancel::new();
    let reader = r.reader().cancel(&cancel);
    let seen = ready(&reader);
    let mut progress = |line: &str| {
        if line == "ready" {
            cancel.cancel();
        }
    };
    let title = message("title", "");
    let refused = commit(&reader, &seen, &title, Some(&mut progress));
    assert_eq!(refused, Err(stopped(GitError::Cancelled, "ready\n")));
    assert_eq!(head(&r), before);
}

#[test]
fn a_stop_works_when_rook_was_started_with_sigint_ignored() {
    crate::test_wall::require();
    let mut rook = Command::new(std::env::current_exe().unwrap());
    // Without the reset, Git goes on after the stop and makes the commit.
    rook.args([
        "--exact",
        "git::commit::tests::a_stop_ends_git_also_when_the_hook_then_succeeds",
    ]);
    // SAFETY: signal is async-signal-safe and touches no memory.
    unsafe {
        rook.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_IGN);
            Ok(())
        });
    }
    let output = rook.output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("1 passed"), "{said}");
}

#[test]
fn a_hook_that_ignores_the_stop_is_killed() {
    let r = staged("hook-ignores");
    let log = r.root.join("log");
    hook(
        &r,
        "pre-commit",
        &format!(
            "trap '' INT TERM\nwhile :; do echo x >> '{}'; sleep 0.1; done",
            log.display()
        ),
    );
    let seen = ready(&r.reader());
    let limit = Duration::from_secs(1);
    let title = message("title", "");
    let refused = commit_within(limit, &r.reader(), &seen, &title, None);
    assert_eq!(refused, Err(stopped(GitError::TimedOut, "")));
    let written = fs::read(&log).unwrap().len();
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(fs::read(&log).unwrap().len(), written, "it still runs");
}

#[test]
fn a_stop_after_the_commit_does_not_deny_it() {
    let r = staged("post-commit-hangs");
    // A hook may name the notes, which says nothing about one left behind.
    let body = "echo refs/notes/commits >&2\necho made >&2\nexec sleep 60";
    hook(&r, "post-commit", body);
    let cancel = Cancel::new();
    let reader = r.reader().cancel(&cancel);
    let seen = ready(&reader);
    let stops = Cell::new(0);
    let mut progress = |line: &str| {
        if line == "made" {
            stops.set(stops.get() + 1);
            cancel.cancel();
        }
    };
    let title = message("title", "");
    let done = commit(&reader, &seen, &title, Some(&mut progress)).unwrap();
    assert_eq!(stops.get(), 1);
    assert_eq!(done.commit.as_deref(), Some(head(&r).trim()));
    let said = "Stopped.\nrefs/notes/commits\nmade\n";
    assert_eq!(done.note.as_deref(), Some(said));
    assert_eq!(r.status().total, 0);
}

/// Only an amend copies a note, whatever Git's words say.
#[test]
fn a_commit_that_failed_after_it_was_made_is_not_told_of_a_note() {
    let r = staged("commit-failed-after");
    let git = r.git_after(
        "case \"$*\" in *' commit '*) git \"$@\"; echo refs/notes/commits >&2; exit 1;; esac",
    );
    let reader = Reader::new(&git, &r.repo);
    let seen = ready(&reader);
    let done = commit(&reader, &seen, &message("title", ""), None).unwrap();
    assert_eq!(done.commit.as_deref(), Some(head(&r).trim()));
    assert_eq!(done.note.as_deref(), Some("refs/notes/commits\n"));
}

#[test]
fn a_stop_that_leaves_doubt_says_so() {
    let r = staged("stop-unsure");
    hook(&r, "post-commit", "echo made >&2\nexec sleep 60");
    let git = r.git_after("case \"$*\" in *'HEAD^{tree}') echo unreadable >&2; exit 1;; esac");
    let cancel = Cancel::new();
    let reader = Reader::new(&git, &r.repo).cancel(&cancel);
    let before = head(&r);
    let seen = ready(&reader);
    let mut progress = |line: &str| {
        if line == "made" {
            cancel.cancel();
        }
    };
    let title = message("title", "");
    let refused = commit(&reader, &seen, &title, Some(&mut progress)).unwrap_err();
    assert_ne!(head(&r), before);
    let CommitError::Git(stop) = stopped(GitError::Cancelled, "made\n") else {
        unreachable!();
    };
    assert_eq!(refused, CommitError::Unsure(stop));
    let shown = refused.to_string();
    assert!(shown.contains("could not tell"), "{shown}");
}

/// "Not made" is only said when it is known.
#[test]
fn a_failure_after_which_the_last_commit_is_unreadable_says_so() {
    let r = staged("fail-unsure");
    hook(&r, "pre-commit", "echo no >&2\nexit 1");
    let git = r.git_after("case \"$*\" in *'HEAD^{tree}') echo unreadable >&2; exit 1;; esac");
    let reader = Reader::new(&git, &r.repo);
    let seen = ready(&reader);
    let refused = commit(&reader, &seen, &message("title", ""), None).unwrap_err();
    assert!(matches!(refused, CommitError::Unsure(_)), "{refused:?}");
    let shown = refused.to_string();
    assert!(shown.contains("could not tell"), "{shown}");
    // With what the hook wrote.
    assert!(shown.ends_with("no"), "{shown}");
}

#[test]
fn endless_output_is_cut_in_the_middle() {
    let r = staged("hook-floods");
    hook(
        &r,
        "pre-commit",
        "echo first >&2\nhead -c 3000000 /dev/zero | tr '\\0' x >&2\necho >&2\necho last >&2\nexit 1",
    );
    let Err(CommitError::Failed(output)) = commit_now(&r) else {
        panic!("the hook did not stop it");
    };
    assert!(output.len() < 1_100_000, "{}", output.len());
    assert!(output.starts_with("first\n") && output.ends_with("\nlast\n"));
    assert!(output.contains("left out the middle"));
}

/// The start of the address goes with what is left out, and without it nothing
/// tells that the rest holds a token.
#[test]
fn a_cut_inside_an_address_shows_no_part_of_its_token() {
    let r = staged("hook-floods-address");
    hook(
        &r,
        "pre-commit",
        "echo first >&2\n{ printf 'https://me:'; head -c 3000000 /dev/zero | tr '\\0' x\n\
         echo 's3cret@example.com/r end'; echo last; } >&2\nexit 1",
    );
    let seen = ready(&r.reader());
    let mut lines = Vec::new();
    let mut progress = |line: &str| lines.push(line.to_string());
    let title = message("title", "");
    let refused = commit(&r.reader(), &seen, &title, Some(&mut progress));
    let Err(CommitError::Failed(output)) = refused else {
        panic!("the hook did not stop it");
    };
    assert!(!output.contains("s3cret"), "{}", output.len());
    assert!(output.starts_with("first\n") && output.ends_with(" end\nlast\n"));
    // Not `assert_eq!`, which would print megabytes.
    assert!(lines == ["first", "last"], "{} lines", lines.len());
}

#[test]
fn a_stopped_first_commit_is_known_not_to_be_made() {
    let r = TestRepo::new("stop-first");
    r.write("f", "1\n");
    r.git(&["add", "f"]);
    hook(&r, "pre-commit", "echo checking >&2\nexec sleep 60");
    let cancel = Cancel::new();
    let reader = r.reader().cancel(&cancel);
    let seen = ready(&reader);
    let mut progress = |line: &str| {
        if line == "checking" {
            cancel.cancel();
        }
    };
    let title = message("title", "");
    let refused = commit(&reader, &seen, &title, Some(&mut progress));
    assert_eq!(refused, Err(stopped(GitError::Cancelled, "checking\n")));
    assert_eq!(r.reader().head(), Ok(None));
    assert_eq!(left_behind(&r), Vec::<PathBuf>::new());
}

/// A `gpg` that notes how it is called, then does `body`.
pub(super) fn stand_in_gpg(r: &mut TestRepo, body: &str) -> PathBuf {
    let log = r.root.join("gpg-log");
    let bin = r.stand_ins();
    let body = format!("echo \"$*\" >> '{}'\n{body}", log.display());
    script(&bin.join("gpg"), &body);
    r.global_config("[commit]\n\tgpgSign = true\n[user]\n\tsigningKey = KEY\n");
    log
}

#[test]
fn a_commit_that_could_not_be_signed_is_not_made() {
    let mut r = TestRepo::new("not-signed");
    with_change(&r);
    let log = stand_in_gpg(
        &mut r,
        "echo 'gpg: signing failed: Operation cancelled' >&2\nexit 2",
    );
    let before = head(&r);
    let seen = ready(&r.reader());
    let refused = commit_now(&r).unwrap_err();
    let CommitError::NotSigned(output) = &refused else {
        panic!("{refused:?}");
    };
    assert!(output.contains("Operation cancelled"), "{output}");
    assert_eq!(head(&r), before);
    assert_eq!(ready(&r.reader()), seen);
    assert_eq!(left_behind(&r), Vec::<PathBuf>::new());
    // Once, as Git calls it: nothing was tried before.
    let calls = fs::read_to_string(log).unwrap();
    assert_eq!(calls, "--status-fd=2 -bsau KEY\n");
}

#[test]
fn a_key_that_waits_for_an_answer_can_be_stopped() {
    let mut r = TestRepo::new("key-waits");
    with_change(&r);
    stand_in_gpg(&mut r, "exec sleep 60");
    let before = head(&r);
    let seen = ready(&r.reader());
    let start = Instant::now();
    let limit = Duration::from_secs(1);
    let title = message("title", "");
    let refused = commit_within(limit, &r.reader(), &seen, &title, None);
    assert_eq!(refused, Err(stopped(GitError::TimedOut, "")));
    assert!(start.elapsed() < Duration::from_secs(8));
    assert_eq!(head(&r), before);
}

#[test]
fn a_key_signs() {
    let mut r = TestRepo::new("key-signs");
    with_change(&r);
    stand_in_gpg(
        &mut r,
        "cat > /dev/null\nprintf '\\n[GNUPG:] SIG_CREATED D\\n' >&2\n\
         printf -- '-----BEGIN PGP SIGNATURE-----\\n\\nx\\n-----END PGP SIGNATURE-----\\n'",
    );
    commit_now(&r).unwrap();
    let raw = read(&r, &["cat-file", "commit", "HEAD"]);
    assert!(
        raw.contains("\ngpgsig -----BEGIN PGP SIGNATURE-----"),
        "{raw}"
    );
}

#[test]
fn an_ssh_key_with_a_passphrase_fails_without_asking() {
    let r = staged("ssh-key");
    let key = r.root.join("key");
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "a passphrase", "-f"])
        .arg(&key)
        .status()
        .unwrap();
    assert!(made.success());
    r.global_config(&format!(
        "[gpg]\n\tformat = ssh\n[commit]\n\tgpgSign = true\n[user]\n\tsigningKey = {}.pub\n",
        key.display()
    ));
    let before = head(&r);
    let start = Instant::now();
    let refused = commit_now(&r).unwrap_err();
    assert!(matches!(refused, CommitError::NotSigned(_)), "{refused:?}");
    assert!(start.elapsed() < Duration::from_secs(20));
    assert_eq!(head(&r), before);
    assert_eq!(left_behind(&r), Vec::<PathBuf>::new());
}
