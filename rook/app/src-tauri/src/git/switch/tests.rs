//! Switching on temporary repositories. Every refusal is checked against all
//! files, byte for byte.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::super::run::Output;
use super::super::status::CHANGE_LIMIT;
use super::super::test_repo::{TestRepo, wait_for};
use super::*;

/// `main` and `topic` differ in `f`, and only `topic` has `new`.
fn two(name: &str) -> TestRepo {
    let r = TestRepo::new(name);
    r.write("f", "main\n");
    r.write("same", "1\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write("f", "topic\n");
    r.write("new", "topic\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    r
}

/// `topic` has `.env`, while `main` ignores it and there is one.
fn with_env_on_topic(name: &str) -> TestRepo {
    let r = TestRepo::new(name);
    r.write(".gitignore", ".env\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write(".env", "theirs\n");
    r.git(&["add", "--force", ".env"]);
    r.git(&["commit", "--quiet", "--message=env"]);
    r.git(&["switch", "--quiet", "main"]);
    r.write(".env", "SECRET=mine\n");
    r
}

/// `topic` adds, changes and removes files, and `.env`, which `main` ignores.
/// `z.slow` comes last and goes through a filter of the owner's. `mine` has a
/// change that is not in the way.
fn with_filter(name: &str) -> TestRepo {
    let r = TestRepo::new(name);
    r.write(".gitattributes", "*.slow filter=slow\n");
    r.write(".gitignore", ".env\n");
    for name in ["a", "folder", "gone", "mine", "z.slow"] {
        r.write(name, "main\n");
    }
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write("a", "topic\n");
    r.write("z.slow", "topic\n");
    r.write("it's", "topic\n");
    r.write(".env", "topic\n");
    r.git(&["rm", "--quiet", "folder", "gone"]);
    r.write("folder/inside", "topic\n");
    r.git(&["add", "--force", ".env"]);
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    r.write("mine", "changed\n");
    r
}

/// What the owner's filter does with `*.slow`, for the tests that need one.
fn filter(r: &TestRepo, body: &str, required: bool) {
    let smudge = r.script("smudge", body);
    r.global_config(&format!(
        "[filter \"slow\"]\n\tsmudge = '{}'\n\tclean = cat\n\trequired = {required}\n",
        smudge.display()
    ));
}

fn named(name: &str) -> Name {
    Name::new(name.as_bytes())
}

fn all_named<const N: usize>(names: [&str; N]) -> Vec<Name> {
    names.map(named).into()
}

fn to(r: &TestRepo, name: &str) -> Result<Switched, SwitchError> {
    switch(&r.reader(), &named(name))
}

/// Switches to `topic`, and stops that as soon as `started` exists.
fn stopped(r: &TestRepo, started: &Path) -> Result<Switched, SwitchError> {
    let cancel = Cancel::new();
    std::thread::scope(|scope| {
        let reader = r.reader().cancel(&cancel);
        let running = scope.spawn(move || switch(&reader, &named("topic")));
        wait_for(started);
        cancel.cancel();
        running.join().unwrap()
    })
}

fn halfway(result: Result<Switched, SwitchError>) -> Halfway {
    match result {
        Err(SwitchError::Halfway(halfway)) => *halfway,
        other => panic!("{other:?}"),
    }
}

fn current(r: &TestRepo) -> Option<Name> {
    r.status().branch
}

/// Every file outside the Git folder, and the status.
fn files(r: &TestRepo) -> (BTreeMap<PathBuf, Vec<u8>>, Status) {
    let mut files = BTreeMap::new();
    let mut folders = vec![r.repo.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with(".git") {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else {
                files.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
    (files, r.status())
}

/// The refusal to switch to `topic`, which must leave everything as it was.
fn refusal(r: &TestRepo) -> SwitchError {
    let index = || fs::read(r.repo.join(".git/index")).unwrap();
    let before = (index(), files(r));
    let refused = to(r, "topic").unwrap_err();
    assert_eq!((index(), files(r)), before, "{refused:?}");
    refused
}

fn hook(r: &TestRepo, body: &str) {
    r.hook("post-checkout", body);
}

#[test]
fn it_switches_and_keeps_changes_that_are_not_in_the_way() {
    let r = two("switch");
    r.write("same", "mine\n");
    r.write("untracked", "mine\n");
    assert_eq!(to(&r, "topic"), Ok(Switched::default()));
    assert_eq!(current(&r), Some(named("topic")));
    for (name, content) in [
        ("f", "topic\n"),
        ("new", "topic\n"),
        ("same", "mine\n"),
        ("untracked", "mine\n"),
    ] {
        let now = fs::read_to_string(r.repo.join(name)).unwrap();
        assert_eq!(now, content, "{name}");
    }
    // Already there.
    assert_eq!(to(&r, "topic"), Ok(Switched::default()));

    // A tag of the same name is not the branch. Git warns of it.
    r.git(&["tag", "main", "topic"]);
    let note = to(&r, "main").unwrap().note.unwrap();
    assert!(note.contains("ambiguous"), "{note}");
    assert_eq!(current(&r), Some(named("main")));
}

#[test]
fn changed_files_in_the_way_are_named_and_kept() {
    let f = SwitchError::LocalChanges(all_named(["f"]));
    assert!(f.to_string().ends_with("\nf"));
    let r = two("switch-changed");
    r.write("f", "mine\n");
    assert_eq!(refusal(&r), f);
    r.git(&["add", "f"]);
    assert_eq!(refusal(&r), f);
    r.git(&["rm", "--quiet", "--cached", "f"]);
    assert_eq!(refusal(&r), f);

    let r = two("switch-deleted");
    fs::remove_file(r.repo.join("f")).unwrap();
    assert_eq!(refusal(&r), f);

    // Git leaves this change out of a status, but not out of a switch.
    let r = two("switch-assumed");
    r.git(&["update-index", "--assume-unchanged", "f"]);
    r.write("f", "mine\n");
    let refused = refusal(&r);
    let SwitchError::NotSwitched(message) = &refused else {
        panic!("{refused:?}");
    };
    assert!(message.contains("\tf"), "{message}");
}

#[test]
fn untracked_and_ignored_files_in_the_way_are_named_and_kept() {
    let untracked = two("switch-untracked");
    untracked.write("new", "mine\n");
    let ignored = with_env_on_topic("switch-env");
    for (r, name) in [(untracked, "new"), (ignored, ".env")] {
        let refused = refusal(&r);
        let SwitchError::InTheWay(found) = &refused else {
            panic!("{refused:?}");
        };
        assert_eq!(found.files, [named(name)]);
    }
}

/// Git's own check, for a file that appears after Rook looked.
#[test]
fn an_ignored_file_that_appears_in_the_last_moment_is_kept() {
    let r = with_env_on_topic("switch-env-late");
    fs::remove_file(r.repo.join(".env")).unwrap();
    late_edit_is_kept(&r, ".env");
}

#[test]
fn an_edit_in_the_last_moment_is_kept() {
    late_edit_is_kept(&two("switch-late"), "f");
}

/// Git refuses, and the error must not call the file a leftover, or offer a
/// command that would lose it.
fn late_edit_is_kept(r: &TestRepo, name: &'static str) {
    let edit = format!("case \"$*\" in *' switch '*) echo mine > {name};; esac");
    let git = r.git_after(&edit);
    let left = halfway(switch(&Reader::new(&git, &r.repo), &named("topic")));
    assert_eq!(left.not_known, [named(name)]);
    assert!(left.new.is_empty() && left.changed.is_empty() && left.staged.is_empty());
    let text = left.to_string();
    assert!(!text.contains("\ngit "), "{text}");
    assert_eq!(fs::read(r.repo.join(name)).unwrap(), b"mine\n");
    assert_eq!(current(r), Some(named("main")));
}

#[test]
fn a_half_finished_operation_comes_first() {
    let r = two("switch-operation");
    r.write("f", "other\n");
    r.commit_all();
    assert!(r.try_git(&["merge", "topic"]).is_err());
    assert_eq!(refusal(&r), SwitchError::Unfinished(Operation::Merge));
    r.git(&["merge", "--abort"]);
    r.git(&["bisect", "start"]);
    assert_eq!(refusal(&r), SwitchError::Unfinished(Operation::Bisect));
}

#[test]
fn only_a_free_local_branch_is_switched_to() {
    let r = two("switch-refused");
    for name in ["gone", "HEAD", "main~0"] {
        let refused = to(&r, name);
        assert_eq!(refused, Err(BranchError::NoSuchBranch.into()), "{name}");
    }
    r.git(&["worktree", "add", "--quiet", "../linked", "topic"]);
    // Another name for it must not hide that.
    r.git(&["symbolic-ref", "refs/heads/alias", "refs/heads/topic"]);
    // The same from the linked folder, for the one that the main folder has.
    let linked = r.root.join("linked");
    let there = switch(&Reader::new(&r.git, &linked), &named("main"));
    for (refused, folder) in [(refusal(&r), &linked), (there.unwrap_err(), &r.repo)] {
        let folder = folder.canonicalize().unwrap();
        let folder = Name::new(folder.as_os_str().as_encoded_bytes());
        assert_eq!(refused, BranchError::OpenElsewhere(folder).into());
    }
}

#[test]
fn commits_on_no_branch_are_not_left_behind() {
    let r = two("switch-detached");
    r.git(&["switch", "--quiet", "--detach"]);
    r.git(&["commit", "--quiet", "--allow-empty", "--message=alone"]);
    assert_eq!(refusal(&r), SwitchError::LeavesCommits(1));
    r.git(&["branch", "kept"]);
    to(&r, "topic").unwrap();
    assert_eq!(current(&r), Some(named("topic")));
}

#[test]
fn a_failing_hook_does_not_hide_that_it_switched() {
    let r = two("switch-hook");
    // `--literal-pathspecs` would reach the hook as this variable.
    hook(
        &r,
        "echo \"literal=$GIT_LITERAL_PATHSPECS\" >&2\necho oh no >&2\nexit 3",
    );
    let done = to(&r, "topic").unwrap();
    assert_eq!(done.note.as_deref(), Some("literal=\noh no"));
    assert_eq!(current(&r), Some(named("topic")));

    // One that ends well and only says something.
    hook(&r, "echo welcome >&2");
    let done = to(&r, "main").unwrap();
    assert_eq!(done.note.as_deref(), Some("welcome"));
    assert!(done.differ.is_empty());
}

#[test]
fn a_stopped_hook_does_not_hide_that_it_switched() {
    let r = two("switch-hook-stopped");
    let started = r.root.join("started");
    let body = format!(
        "echo working >&2\necho > '{}'\nexec sleep 60",
        started.display()
    );
    hook(&r, &body);
    let done = stopped(&r, &started).unwrap();
    assert!(done.note.unwrap().contains("working"));
    assert_eq!(current(&r), Some(named("topic")));
}

/// Git ends well in both cases and only writes what went wrong.
#[test]
fn errors_after_which_git_ends_well_are_not_lost() {
    // The file gets the content without the filter.
    let r = with_filter("switch-filter");
    filter(&r, "exit 1", false);
    let done = to(&r, "topic").unwrap();
    let note = done.note.unwrap();
    assert!(note.contains("filter"), "{note}");
    assert_eq!(current(&r), Some(named("topic")));

    let r = TestRepo::new("switch-read-only");
    r.write("locked/changed", "main\n");
    r.write("locked/gone", "main\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write("locked/changed", "topic\n");
    r.write("locked/new", "topic\n");
    r.git(&["rm", "--quiet", "locked/gone"]);
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    let locked = r.repo.join("locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let done = to(&r, "topic").unwrap();
    assert_eq!(current(&r), Some(named("topic")));
    let names = ["locked/changed", "locked/gone", "locked/new"];
    assert_eq!(done.differ, all_named(names));
    let note = done.note.unwrap();
    assert!(note.contains("locked/changed"), "{note}");
}

/// Takes the steps that the error shows, and then nothing is left of the
/// switch, and the next one works.
fn follow_the_steps(
    r: &TestRepo,
    halfway: &Halfway,
    before: &(BTreeMap<PathBuf, Vec<u8>>, Status),
) {
    let text = halfway.to_string();
    assert!(text.contains("Don't commit"), "{text}");
    assert_eq!(halfway.not_known, []);
    for name in &halfway.new {
        assert!(text.contains(&format!("\n{}", name.shown())), "{text}");
        fs::remove_file(r.repo.join(name)).unwrap();
    }
    for (number, name) in halfway.blocked.iter().enumerate() {
        let away = r.root.join(format!("moved-{number}"));
        fs::rename(r.repo.join(name), away).unwrap();
    }
    // With the filter still broken they fail, but do no harm.
    if matches!(halfway.why, GitError::Failed { .. }) && halfway.staged.is_empty() {
        assert!(run_commands(r, &text).is_err());
        assert_eq!(fs::read(r.repo.join("mine")).unwrap(), b"changed\n");
    }
    filter(r, "cat", true);
    run_commands(r, &text).unwrap();
    // What `git status` says for the ones without a command.
    if !halfway.blocked.is_empty() {
        r.git(&["restore", "--staged", "folder"]);
        r.git(&["restore", "folder"]);
    }
    assert_eq!(files(r), *before, "{text}");
    assert_eq!(to(r, "topic"), Ok(Switched::default()));
}

/// Runs the commands in a text as in a terminal, in another folder.
fn run_commands(r: &TestRepo, text: &str) -> Result<Output, GitError> {
    let commands: Vec<&str> = text.lines().filter(|l| l.starts_with("git ")).collect();
    assert!(!commands.is_empty(), "{text}");
    let steps = r.script("steps", &commands.join("\n"));
    // A script alone gives only the exit code of its last command.
    let args = ["-e".as_ref(), steps.as_os_str()];
    r.git.helper("sh", &args, &r.root, Options::default())
}

/// Lets the next switch write the files and the index, and then fail.
fn without_a_move(r: &TestRepo) -> Halfway {
    let lock = r.repo.join(".git/HEAD.lock");
    fs::write(&lock, "").unwrap();
    let left = halfway(to(r, "topic"));
    fs::remove_file(&lock).unwrap();
    left
}

/// Putting `folder` back would remove everything in the folder there now.
#[test]
fn a_folder_in_a_files_place_is_never_replaced() {
    let r = with_filter("switch-folder");
    filter(&r, "exit 1", true);
    let left = halfway(to(&r, "topic"));
    assert_eq!(left.blocked, all_named(["folder"]));
    let text = left.to_string();
    assert!(text.contains("Move what is there"), "{text}");
    r.write("folder/inside", "edited\n");
    r.write("folder/unlisted", "mine\n");
    filter(&r, "cat", true);
    run_commands(&r, &text).unwrap();
    let now = |name| fs::read_to_string(r.repo.join(name)).unwrap();
    assert_eq!(now("folder/inside"), "edited\n");
    assert_eq!(now("folder/unlisted"), "mine\n");
    assert_eq!(now("a"), "main\n");
}

/// Putting `folder/x` back would replace what is at `folder` now.
#[test]
fn a_file_or_link_above_a_file_is_never_replaced() {
    for is_link in [true, false] {
        let r = TestRepo::new("switch-above");
        r.write("a", "main\n");
        r.write("folder/x", "main\n");
        r.commit_all();
        r.git(&["switch", "--quiet", "--create", "topic"]);
        r.write("a", "topic\n");
        r.git(&["rm", "--quiet", "-r", "folder"]);
        let outside = r.root.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("x"), "outside\n").unwrap();
        let folder = r.repo.join("folder");
        if is_link {
            symlink(&outside, &folder).unwrap();
        } else {
            r.write("folder", "topic\n");
        }
        r.commit_all();
        r.git(&["switch", "--quiet", "main"]);

        let left = without_a_move(&r);
        assert_eq!(left.blocked, all_named(["folder/x"]));
        if !is_link {
            r.write("folder", "edited\n");
        }
        run_commands(&r, &left.to_string()).unwrap();
        assert_eq!(folder.is_symlink(), is_link);
        assert_eq!(fs::read(outside.join("x")).unwrap(), b"outside\n");
        if !is_link {
            assert_eq!(fs::read(&folder).unwrap(), b"edited\n");
        }
        assert_eq!(fs::read(r.repo.join("a")).unwrap(), b"main\n");
    }
}

/// With `submodule.recurse`, `git restore` also resets files in a submodule.
#[test]
fn work_in_a_submodule_is_kept() {
    let r = TestRepo::new("switch-submodule");
    r.write("a", "main\n");
    let sub = r.nested("sub");
    r.write(
        ".gitmodules",
        "[submodule \"sub\"]\n\tpath = sub\n\turl = ./sub\n",
    );
    // Git leaves one alone that is not active.
    r.config("[submodule \"sub\"]\n\tactive = true\n\turl = ./sub\n");
    r.commit_all();
    r.git(&["submodule", "--quiet", "absorbgitdirs"]);
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write("a", "topic\n");
    r.write("sub/inside", "next\n");
    let commit = ["commit", "--quiet", "--all", "--message=next"];
    r.try_git_in(&sub, &commit).unwrap();
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    r.try_git_in(&sub, &["checkout", "--quiet", "HEAD~1"])
        .unwrap();
    r.write("sub/inside", "work\n");
    r.global_config("[submodule]\n\trecurse = true\n");

    let mut left = without_a_move(&r);
    assert_eq!(left.submodules, all_named(["sub"]));
    assert_eq!(left.changed, all_named(["a"]));
    let text = left.to_string();
    assert!(text.contains("no command for them"), "{text}");
    run_commands(&r, &text).unwrap();
    assert_eq!(fs::read(r.repo.join("a")).unwrap(), b"main\n");
    assert_eq!(fs::read(sub.join("inside")).unwrap(), b"work\n");
    // The option alone keeps it too, should a command ever name a submodule.
    // Git only has something to do when it is on another commit.
    r.try_git_in(&sub, &["checkout", "--quiet", "--force", "main"])
        .unwrap();
    r.write("sub/inside", "work\n");
    left.changed = all_named(["sub"]);
    run_commands(&r, &left.to_string()).unwrap();
    assert_eq!(fs::read(sub.join("inside")).unwrap(), b"work\n");
}

/// The other branch's `.gitattributes` is on the disk when the command runs.
#[test]
fn files_come_back_with_the_old_branchs_attributes() {
    let r = TestRepo::new("switch-attributes");
    r.write(".gitattributes", "# none\n");
    // Git comes to this one before it puts `.gitattributes` back.
    r.write(".a.txt", "main\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write(".gitattributes", "*.txt eol=crlf\n");
    r.git(&["rm", "--quiet", ".a.txt"]);
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    let before = files(&r);
    let left = without_a_move(&r);
    assert_eq!(left.changed, all_named([".a.txt", ".gitattributes"]));
    run_commands(&r, &left.to_string()).unwrap();
    assert_eq!(files(&r), before);
}

/// Files outside a sparse checkout are not on the disk.
#[test]
fn a_sparse_checkout_keeps_what_the_owner_put_outside_it() {
    let r = TestRepo::new("switch-sparse");
    r.write("a", "main\n");
    r.write("out/x", "main\n");
    r.write("out/same", "main\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write("a", "topic\n");
    r.write("out/x", "topic\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    r.git(&["sparse-checkout", "set", "--no-cone", "/*", "!/out/"]);
    assert!(!r.repo.join("out").exists());
    let left = without_a_move(&r);
    r.write("out/same", "mine\n");
    run_commands(&r, &left.to_string()).unwrap();
    assert_eq!(fs::read(r.repo.join("out/same")).unwrap(), b"mine\n");
    // The switch had changed it in the index, so it is named, and written.
    assert_eq!(left.changed, all_named(["a", "out/x"]));
    assert_eq!(fs::read(r.repo.join("out/x")).unwrap(), b"main\n");
    assert_eq!(fs::read(r.repo.join("a")).unwrap(), b"main\n");
}

/// `a` comes from a filter that changes it, and then `z.slow` fails.
#[test]
fn a_file_that_a_filter_changed_is_not_known() {
    let r = with_filter("switch-two-filters");
    r.write(".git/info/attributes", "a filter=upper\n");
    let upper = r.script("upper", "tr a-z A-Z");
    r.global_config(&format!(
        "[filter \"upper\"]\n\tsmudge = '{}'\n\tclean = tr A-Z a-z\n",
        upper.display()
    ));
    filter(&r, "exit 1", true);
    let left = halfway(to(&r, "topic"));
    assert_eq!(fs::read(r.repo.join("a")).unwrap(), b"TOPIC\n");
    assert_eq!(left.not_known, all_named(["a"]));
    let text = left.to_string();
    assert!(text.contains("Copy each one somewhere else first"));
    assert!(!text.contains("'a'"), "{text}");
}

/// Comparing takes too long, or the owner stops it with a second press.
#[test]
fn what_was_not_compared_is_not_known() {
    let r = with_filter("switch-compare");
    let compares = r.root.join("compares");
    let git = r.git_after(&format!(
        "case \"$*\" in *hash-object*) echo > '{}'; exec sleep 60;; esac",
        compares.display()
    ));
    let not_known = all_named([".env", "a", "folder/inside", "it's"]);
    filter(&r, "exit 1", true);
    let topic = named("topic");
    let limit = Duration::from_secs(5);
    let start = Instant::now();
    let left = halfway(switch_within(limit, &Reader::new(&git, &r.repo), &topic));
    assert!(start.elapsed() < Duration::from_secs(15));
    assert_eq!(left.not_known, not_known);
    assert_eq!(left.new, []);

    filter(&r, "cat", true);
    r.git(&["reset", "--quiet", "--hard"]);
    r.git(&["clean", "--quiet", "--force", "-d", "-x"]);
    fs::remove_file(&compares).unwrap();
    let started = r.root.join("started");
    let body = format!("echo > '{}'\nexec sleep 60", started.display());
    filter(&r, &body, true);
    let cancel = Cancel::new();
    let left = std::thread::scope(|scope| {
        let reader = Reader::new(&git, &r.repo).cancel(&cancel);
        let topic = &topic;
        let limit = Duration::from_secs(600);
        let running = scope.spawn(move || switch_within(limit, &reader, topic));
        wait_for(&started);
        cancel.cancel();
        // The first press did not stop the comparing.
        wait_for(&compares);
        cancel.cancel();
        let pressed = Instant::now();
        let left = halfway(running.join().unwrap());
        // Well before a call's own limit of 20 seconds.
        assert!(pressed.elapsed() < Duration::from_secs(10));
        left
    });
    assert_eq!(left.not_known, not_known);
}

/// The text names 20 of each list, and says when a command is not for all.
#[test]
fn long_lists_and_odd_names_are_not_passed_over() {
    let many = |start: &str| -> Vec<Name> {
        let names = (0..25).map(|n| named(&format!("{start}{n:02}")));
        names.collect()
    };
    let mut left = Halfway {
        by: By::Switch,
        changed: many("c"),
        blocked: many("b"),
        submodules: Vec::new(),
        new: many("n"),
        not_known: many("k"),
        staged: many("n"),
        more: false,
        top: named("/it's here"),
        git: KNOWS_ATTR_SOURCE,
        why: GitError::Cancelled,
    };
    let text = left.to_string();
    assert!(text.starts_with("Stopped.\n\nThe switch stopped in the middle;"));
    assert_eq!(text.matches("\nand 5 more").count(), 4, "{text}");
    let commands: Vec<&str> = text.lines().filter(|l| l.starts_with("git ")).collect();
    assert_eq!(commands.len(), 2);
    for (command, last, next) in [(0, "'n19'", "'n20'"), (1, "'c19'", "'c20'")] {
        let command = commands[command];
        assert!(command.starts_with(r"git -C '/it'\''s here' "), "{command}");
        assert!(command.ends_with(last) && !command.contains(next));
    }
    assert!(text.contains("covers only the files named in it"));
    assert!(text.contains("Not all files are named above"));
    // Once for the cut lists and once for the files that are not known.
    assert_eq!(text.matches("status --ignored").count(), 2, "{text}");
    assert_eq!(text.matches("leave those alone").count(), 2, "{text}");
    assert!(!text.contains("update Git"), "{text}");

    // A name that shells read differently is listed, but not in a command.
    left.staged.clear();
    left.changed = all_named(["a", r"b\c", "d\ne"]);
    let text = left.to_string();
    assert!(text.contains("shows no command for them, because a name"));
    assert!(text.contains("covers only the files named in it"));
    let command = text.lines().find(|l| l.starts_with("git ")).unwrap();
    assert!(command.ends_with(" -- 'a'"), "{command}");
    // The same for the folder: then there is no command at all.
    left.top = named(r"/a\b");
    assert!(!left.to_string().contains("\ngit "));
    left.top = named("/a");
    left.changed = all_named(["a"]);
    for files in [&mut left.blocked, &mut left.new, &mut left.not_known] {
        files.clear();
    }
    let text = left.to_string();
    assert!(!text.contains("covers only") && !text.contains("Not all files"));
}

/// `git status` shows the owner's own files among the ones that are left.
#[test]
fn after_the_steps_another_try_names_only_files_of_the_switch() {
    let r = TestRepo::new("switch-again");
    r.write(".gitignore", "ignored\n");
    r.write("mine", "main\n");
    for n in 0..25 {
        r.write(format!("c{n:02}"), "main\n");
    }
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    for n in 0..25 {
        r.write(format!("c{n:02}"), "topic\n");
        r.write(format!("n{n:02}"), "topic\n");
    }
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    for name in ["mine", "untracked", "ignored"] {
        r.write(name, "mine\n");
    }

    let left = without_a_move(&r);
    run_commands(&r, &left.to_string()).unwrap();
    for name in &left.new[..NAMES_SHOWN] {
        fs::remove_file(r.repo.join(name)).unwrap();
    }
    let rest = [&left.changed[NAMES_SHOWN..], &left.new[NAMES_SHOWN..]].concat();
    assert_eq!(rest.len(), 10);
    assert_eq!(to(&r, "topic"), Err(SwitchError::LocalChanges(rest)));
    for name in ["mine", "untracked", "ignored"] {
        assert_eq!(fs::read(r.repo.join(name)).unwrap(), b"mine\n");
    }
}

/// Git would take the name for a pattern that stands for every file.
#[test]
fn a_file_called_star_does_not_stand_for_all() {
    let r = TestRepo::new("switch-star");
    r.write("*", "main\n");
    r.write("mine", "main\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write("*", "topic\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    r.write("mine", "changed\n");
    let left = without_a_move(&r);
    assert_eq!(left.changed, all_named(["*"]));
    run_commands(&r, &left.to_string()).unwrap();
    assert_eq!(fs::read(r.repo.join("*")).unwrap(), b"main\n");
    assert_eq!(fs::read(r.repo.join("mine")).unwrap(), b"changed\n");
}

#[test]
fn a_git_too_old_for_the_command_is_named() {
    let mut r = two("switch-old-git");
    r.git = r.git_after("case \"$*\" in *--version*) echo 'git version 2.40.1'; exit;; esac");
    let text = without_a_move(&r).to_string();
    let needs = "It needs Git 2.41.0 or newer, and this is Git 2.40.1: update Git first.";
    assert!(text.contains(needs), "{text}");
}

#[test]
fn too_many_changes_to_know_them_all_are_refused() {
    let r = TestRepo::new("switch-too-many");
    for n in 0..=CHANGE_LIMIT {
        r.write(format!("many/{n}"), "1\n");
    }
    r.write("f", "main\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write("f", "topic\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    for n in 0..=CHANGE_LIMIT {
        r.write(format!("many/{n}"), "changed\n");
    }
    let refused = refusal(&r);
    assert_eq!(refused, SwitchError::TooManyChanges);
    assert!(refused.to_string().contains("but not files that are left"));
}

#[test]
fn a_switch_that_ends_in_the_middle_says_how_to_go_back() {
    let new = all_named([".env", "folder/inside", "it's"]);
    let changed = all_named(["a", "gone", "z.slow"]);
    let blocked = all_named(["folder"]);
    let started = |r: &TestRepo| r.root.join("started");

    // Stopped while the filter runs, or the filter fails.
    for is_stopped in [true, false] {
        let r = with_filter("switch-halfway");
        if is_stopped {
            let body = format!("echo > '{}'\nexec sleep 60", started(&r).display());
            filter(&r, &body, true);
        } else {
            filter(&r, "exit 1", true);
        }
        // The filter must not run for the look at the start.
        let before = files(&r);
        let result = if is_stopped {
            stopped(&r, &started(&r))
        } else {
            to(&r, "topic")
        };
        let halfway = halfway(result);
        assert_eq!(halfway.new, new, "{is_stopped}");
        assert_eq!(halfway.changed, changed, "{is_stopped}");
        assert_eq!(halfway.blocked, blocked, "{is_stopped}");
        assert_eq!(halfway.staged, [], "{is_stopped}");
        let is_known = matches!(halfway.why, GitError::Stopped { .. }) == is_stopped;
        assert!(is_known, "{:?}", halfway.why);
        assert_eq!(current(&r), Some(named("main")));
        assert!(!r.repo.join(".git/index.lock").exists());
        // Another try still names them, and touches nothing.
        let again = to(&r, "topic").unwrap_err();
        assert!(matches!(again, SwitchError::LocalChanges(_)), "{again:?}");
        follow_the_steps(&r, &halfway, &before);
    }

    // All files and the index are written, but Git can't move to the branch.
    let r = with_filter("switch-no-move");
    filter(&r, "cat", true);
    let before = files(&r);
    let halfway = without_a_move(&r);
    assert_eq!((&halfway.new, &halfway.changed), (&new, &changed));
    assert_eq!(halfway.blocked, blocked);
    assert_eq!(halfway.staged, new);
    follow_the_steps(&r, &halfway, &before);
}

/// No status shows a file that the old branch ignores.
#[test]
fn an_ignored_file_that_was_left_is_named() {
    for is_stopped in [true, false] {
        let r = TestRepo::new("switch-left");
        r.write(".gitattributes", "*.slow filter=slow\n");
        r.write(".gitignore", ".env\nz.slow\n");
        r.commit_all();
        r.git(&["switch", "--quiet", "--create", "topic"]);
        r.write(".env", "topic\n");
        r.write("z.slow", "topic\n");
        r.git(&["add", "--force", ".env", "z.slow"]);
        r.git(&["commit", "--quiet", "--message=ignored"]);
        r.git(&["switch", "--quiet", "main"]);
        let started = r.root.join("started");
        let result = if is_stopped {
            let body = format!("echo > '{}'\nexec sleep 60", started.display());
            filter(&r, &body, true);
            stopped(&r, &started)
        } else {
            filter(&r, "exit 1", true);
            to(&r, "topic")
        };
        let halfway = halfway(result);
        assert_eq!(halfway.new, all_named([".env"]), "{is_stopped}");
        assert!(halfway.changed.is_empty() && halfway.staged.is_empty());
        assert!(!halfway.to_string().contains("\ngit "));
    }
}

/// Nothing may be fetched, and Git must not find that out halfway.
#[test]
fn a_partial_clone_without_the_files_is_refused() {
    let r = two("switch-partial");
    r.config("[uploadpack]\n\tallowFilter = true\n");
    let clone = Args::new("clone")
        .opt("--quiet")
        .opt("--filter=blob:none")
        .url(format!("file://{}", r.repo.display()))
        .path("partial");
    r.git.change(&r.root, &clone).unwrap();
    let partial = r.root.join("partial");
    let there = |words: &[&'static str]| r.try_git_in(&partial, words).unwrap();
    there(&["branch", "--quiet", "topic", "origin/topic"]);
    let reader = Reader::new(&r.git, &partial);
    let refused = switch(&reader, &named("topic"));
    assert_eq!(refused, Err(SwitchError::MissingContent));
    assert_eq!(fs::read(partial.join("f")).unwrap(), b"main\n");
    assert!(!partial.join("new").exists());
    // Once a terminal has fetched them, it works.
    there(&["switch", "--quiet", "topic"]);
    there(&["switch", "--quiet", "main"]);
    switch(&reader, &named("topic")).unwrap();
}

/// `topic` changes files that `main` has closed to others.
fn with_closed_files(name: &str) -> TestRepo {
    let r = TestRepo::new(name);
    r.commit_closed_files();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.commit_changes_to_closed_files();
    r.git(&["switch", "--quiet", "main"]);
    r.close_files();
    r
}

#[test]
fn files_closed_to_others_stay_closed() {
    let r = with_closed_files("switch-closed");
    assert_eq!(to(&r, "topic"), Ok(Switched::default()));
    r.assert_still_closed();
}

#[test]
fn a_file_that_could_not_be_closed_again_is_said() {
    let r = with_closed_files("switch-open");
    hook(&r, "chmod 000 private");
    let note = to(&r, "topic").unwrap().note.unwrap();
    assert!(note.contains("could not close"), "{note}");
    assert!(note.ends_with("\nprivate"), "{note}");
}

/// Also when the switch stops in the middle.
#[test]
fn a_stopped_switch_says_what_it_could_not_close() {
    let r = with_filter("switch-halfway-open");
    r.set_mode("a", 0o600);
    filter(&r, "chmod 000 a; exit 1", true);
    let text = to(&r, "topic").unwrap_err().to_string();
    assert!(text.contains("could not close"), "{text}");
    assert!(text.contains("\na\n"), "{text}");
}

/// `git status --ignored` alone names a whole ignored folder, not its files.
#[test]
fn the_command_for_the_other_files_names_each_one() {
    let r = TestRepo::new("switch-ignored-folder");
    r.write(".gitignore", "built/\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    for number in 0..25 {
        r.write(format!("built/n{number:02}"), "topic\n");
    }
    r.git(&["add", "--force", "built"]);
    r.git(&["commit", "--quiet", "--message=built"]);
    r.git(&["switch", "--quiet", "main"]);
    let left = without_a_move(&r);
    // As after a stop before Git wrote the index: the new files are ignored.
    r.git(&["rm", "--quiet", "-r", "--cached", "built"]);
    let text = left.to_string();
    let mut quoted = text.split('`');
    let command = quoted.find(|part| part.starts_with("git status --ignored"));
    let command = command.unwrap_or_else(|| panic!("{text}"));
    let script = format!("cd \"$1\" && {command} --porcelain");
    let script = r.script("status", &script);
    let args = [script.as_os_str(), r.repo.as_os_str()];
    let shown = r.git.helper("sh", &args, &r.root, Options::default());
    let shown = String::from_utf8(shown.unwrap().stdout).unwrap();
    assert!(shown.contains("built/n24"), "{command}: {shown}");
}
