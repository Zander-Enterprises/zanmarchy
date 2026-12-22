//! Stashes on temporary repositories. Every refusal is checked against all
//! files, byte for byte.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use super::super::confirm::Refused;
use super::super::run::Cancel;
use super::super::status::CHANGE_LIMIT;
use super::super::test_repo::{TestRepo, wait_for};
use super::*;

fn named(name: &str) -> Name {
    Name::new(name.as_bytes())
}

/// Every file with its content, and links with their targets.
fn files(r: &TestRepo) -> BTreeMap<PathBuf, (Vec<u8>, u32)> {
    let mut found = BTreeMap::new();
    let mut folders = vec![r.repo.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = path.symlink_metadata().unwrap();
            if path.ends_with(".git") {
                continue;
            }
            let bytes = if meta.is_dir() {
                folders.push(path);
                continue;
            } else if meta.is_symlink() {
                let target = path.read_link().unwrap().into_os_string();
                target.into_encoded_bytes()
            } else {
                fs::read(&path).unwrap()
            };
            found.insert(path, (bytes, meta.permissions().mode()));
        }
    }
    found
}

fn read(r: &TestRepo, name: &str) -> Option<String> {
    fs::read_to_string(r.repo.join(name)).ok()
}

fn trash(r: &TestRepo) -> Trash {
    Trash::at(r.root.join("Trash"))
}

/// None of the files may need a copy in the Trash.
fn put(r: &TestRepo, name: &str) -> Stash {
    let done = put_aside(&r.reader(), &trash(r), name).unwrap();
    assert_eq!(done.copies, []);
    done.stash
}

/// Git itself, without the options Rook adds: with `--literal-pathspecs`,
/// `stash push --include-untracked` leaves the new files in the folder.
fn by_git(r: &TestRepo, words: &[&str]) {
    let words: Vec<&OsStr> = words.iter().map(OsStr::new).collect();
    let ran = r.git.helper("git", &words, &r.repo, Options::default());
    ran.unwrap();
}

fn all(r: &TestRepo) -> Vec<String> {
    let all = stashes(&r.reader()).unwrap().into_iter();
    all.map(|stash| stash.commit).collect()
}

/// `f` is committed and `.env` is ignored.
fn start(name: &str) -> TestRepo {
    let r = TestRepo::new(name);
    r.write(".gitignore", ".env\n");
    r.write("f", "old\n");
    r.commit_all();
    r.write(".env", "SECRET=mine\n");
    r
}

/// Putting aside is refused, and neither a file nor a stash changed.
fn refusal(r: &TestRepo) -> StashError {
    let before = (files(r), r.status(), all(r));
    let refused = put_aside(&r.reader(), &trash(r), "mine").unwrap_err();
    assert_eq!((files(r), r.status(), all(r)), before);
    refused
}

fn restore_refusal(r: &TestRepo, id: &str) -> StashError {
    let before = (files(r), r.status(), all(r));
    let refused = restore(&r.reader(), id).unwrap_err();
    assert_eq!((files(r), r.status(), all(r)), before);
    refused
}

/// Asks and says yes. `other` is the Git that then deletes it.
fn confirmed(r: &TestRepo, other: &Reader<'_>, id: &str) -> Result<Deleted, StashError> {
    let confirmations = Confirmations::new();
    let asked = ask_to_delete(&r.reader(), &confirmations, id)?;
    delete(
        other,
        &confirmations,
        Some(asked.question.token.as_str()),
        id,
    )
}

#[test]
fn every_change_goes_and_comes_back() {
    let r = start("stash-all");
    for name in ["staged", "both", "gone", "run", "moved"] {
        r.write(name, format!("{name}\n1\n2\n3\n"));
    }
    r.commit_all();
    let clean = files(&r);
    r.write("f", "mine\n");
    r.write("staged", "mine\n");
    r.write("both", "staged\n");
    r.git(&["add", "staged", "both"]);
    r.git(&["mv", "moved", "elsewhere"]);
    r.write("both", "later\n");
    fs::remove_file(r.repo.join("gone")).unwrap();
    fs::set_permissions(r.repo.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
    r.write("new", b"\0\xffnew");
    r.write("folder/ü new", "new\n");
    symlink("f", r.repo.join("link")).unwrap();
    let (changed, status) = (files(&r), r.status());

    let stash = put(&r, "  my \n name: 'x' ");
    assert_eq!(stash.title, "On main: my name: 'x'");
    assert!(stash.time.is_some());
    // Ignored files are not taken.
    assert_eq!(files(&r), clean);
    assert!(!r.repo.join("folder").exists());
    assert!(r.status().changes.is_empty());
    assert_eq!(stashes(&r.reader()).unwrap(), std::slice::from_ref(&stash));

    let back = restore(&r.reader(), &stash.commit).unwrap();
    let everything = Restored {
        conflicts: vec![],
        missing: vec![],
        staged_again: true,
    };
    assert_eq!(back, everything);
    assert_eq!(files(&r), changed);
    assert_eq!(r.status(), status);
    // Deleting it is a step of its own.
    assert_eq!(all(&r), [stash.commit]);
}

#[test]
fn a_stash_shows_what_is_in_it() {
    let r = start("stash-contents");
    r.write("f", "mine\n");
    let tracked = put(&r, "tracked");
    r.write("f", "mine\n");
    r.write("new", "new\n");
    let both = put(&r, "both");
    let paths = |commit: &Commit| -> Vec<Name> {
        let files = commit.files.iter();
        files.map(|file| file.path.clone()).collect()
    };
    let reader = r.reader();
    let inside = contents(&reader, &tracked.commit).unwrap();
    assert_eq!(paths(&inside.changed), [named("f")]);
    assert_eq!(inside.new, None);
    let inside = contents(&reader, &both.commit).unwrap();
    assert_eq!(paths(&inside.changed), [named("f")]);
    assert_eq!(paths(&inside.new.unwrap()), [named("new")]);

    let head = reader.head().unwrap().unwrap();
    assert_eq!(contents(&reader, &head), Err(StashError::NoSuchStash));
}

#[test]
fn a_restore_with_conflicts_keeps_the_stash() {
    let r = start("stash-conflict");
    r.write("f", "mine\n");
    r.write("new", "new\n");
    let stash = put(&r, "mine");
    r.write("f", "theirs\n");
    r.commit_all();
    let back = restore(&r.reader(), &stash.commit).unwrap();
    assert_eq!(back.conflicts, [named("f")]);
    assert_eq!(back.missing, []);
    assert!(!back.staged_again);
    assert!(read(&r, "f").unwrap().contains("<<<<<<<"));
    assert_eq!(read(&r, "new").unwrap(), "new\n");
    assert_eq!(all(&r), [stash.commit]);
}

#[test]
fn what_cannot_be_staged_again_comes_back_unstaged() {
    let r = start("stash-index");
    r.write("f", "staged\n");
    r.git(&["add", "f"]);
    r.write("f", "old\n");
    r.write("g", "mine\n");
    let stash = put(&r, "mine");
    // Only what was staged does not fit any more.
    r.write("f", "theirs\n");
    r.commit_all();
    let back = restore(&r.reader(), &stash.commit).unwrap();
    assert!(!back.staged_again);
    assert_eq!(back.conflicts, []);
    assert_eq!(read(&r, "f").unwrap(), "theirs\n");
    assert_eq!(read(&r, "g").unwrap(), "mine\n");
}

#[test]
fn a_stash_is_found_wherever_it_is_by_then() {
    let r = start("stash-worktree");
    r.write("f", "mine\n");
    r.write("new", "mine\n");
    let stash = put(&r, "it's $HOME; mine");
    // Another working folder of the same repository adds one.
    r.git(&["worktree", "add", "--quiet", "--detach", "../other"]);
    let other = r.root.join("other");
    fs::write(other.join("f"), "other\n").unwrap();
    let theirs = put_aside(&Reader::new(&r.git, &other), &trash(&r), "other").unwrap();
    let theirs = theirs.stash.commit;
    assert_eq!(all(&r), [theirs.clone(), stash.commit.clone()]);

    restore(&r.reader(), &stash.commit).unwrap();
    assert_eq!(read(&r, "f").unwrap(), "mine\n");
    assert_eq!(read(&r, "new").unwrap(), "mine\n");
    let deleted = confirmed(&r, &r.reader(), &stash.commit).unwrap();
    assert_eq!(all(&r), [theirs]);

    // The command that is given does bring it back, with its title.
    let again = r.script("again", &deleted.bring_back);
    let run = r
        .git
        .helper("sh", &[again.as_os_str()], &r.repo, Options::default());
    run.unwrap();
    let back = &stashes(&r.reader()).unwrap()[0];
    assert_eq!(back.commit, stash.commit);
    assert_eq!(back.title, "On main: it's $HOME; mine");
}

#[test]
fn a_title_that_cannot_be_typed_is_not_in_the_command() {
    for title in ["", "a\\b", "a\nb"] {
        assert_eq!(bring_back("abc", title), "git stash store abc");
    }
}

/// Runs of `git stash push` in a terminal.
#[test]
fn stashes_that_git_made_are_read_and_restored() {
    let push = &["stash", "push", "--quiet"][..];
    let named_push = &["stash", "push", "--quiet", "-m", "by hand"][..];
    let with_new = &["stash", "push", "--quiet", "--include-untracked"][..];
    for (words, title, has_new) in [
        (push, "WIP on main: ", false),
        (named_push, "On main: by hand", false),
        (with_new, "WIP on main: ", true),
        // Git then adds an empty commit for the new files.
        (with_new, "WIP on main: ", false),
    ] {
        let r = start("stash-by-git");
        let clean = files(&r);
        r.write("f", "staged\n");
        r.git(&["add", "f"]);
        r.write("f", "mine\n");
        if has_new {
            r.write("folder/new", "new\n");
        }
        let (changed, status) = (files(&r), r.status());
        by_git(&r, words);
        assert_eq!(files(&r), clean);

        let listed = stashes(&r.reader()).unwrap();
        let [stash] = listed.as_slice() else {
            panic!("{listed:?}");
        };
        assert!(stash.title.starts_with(title), "{}", stash.title);
        let inside = contents(&r.reader(), &stash.commit).unwrap();
        assert_eq!(inside.changed.files[0].path, named("f"));
        let new = inside.new.map(|new| new.files[0].path.clone());
        assert_eq!(new, has_new.then(|| named("folder/new")));

        let back = restore(&r.reader(), &stash.commit).unwrap();
        assert!(back.staged_again);
        assert_eq!(files(&r), changed);
        assert_eq!(r.status(), status);
        assert_eq!(all(&r), std::slice::from_ref(&stash.commit));
    }
}

#[test]
fn a_stash_with_too_many_files_has_its_own_message() {
    let r = start("stash-too-many");
    for n in 0..=CHANGE_LIMIT {
        r.write(format!("many/{n}"), "1\n");
    }
    r.commit_all();
    for n in 0..=CHANGE_LIMIT {
        r.write(format!("many/{n}"), "2\n");
    }
    by_git(&r, &["stash", "push", "--quiet"]);
    let stash = all(&r).remove(0);
    let refused = restore(&r.reader(), &stash).unwrap_err();
    assert_eq!(refused, StashError::TooManyInStash);
    assert!(r.status().changes.is_empty());
}

/// Git stores what a filter makes of a file, so the stash alone would lose it.
#[test]
fn what_the_stash_cannot_give_back_exactly_is_in_the_trash() {
    let r = start("stash-lossy");
    r.global_config("[filter \"up\"]\n\tclean = tr a-z A-Z\n\tsmudge = cat\n");
    r.write(
        ".gitattributes",
        "*.up filter=up\n*.txt text eol=lf\n*.win text eol=crlf\n",
    );
    r.write("a.up", "OLD\n");
    r.write("b.txt", "old\n");
    r.write("c.win", "old\r\n");
    r.commit_all();
    let mine = [
        ("a.up", "Mine\n"),
        // Only some lines have Windows line endings.
        ("b.txt", "mine\r\nmine\n"),
        ("new.up", "New\n"),
    ];
    for (name, text) in mine {
        r.write(name, text);
    }
    // These come back as they are.
    r.write("c.win", "mine\r\n");
    r.write("f", "mine\n");

    // Without a Trash, nothing changes.
    let home = r.root.join("Trash");
    fs::write(&home, "a file\n").unwrap();
    let not_ours = TrashError::NotOurs(home.clone());
    assert_eq!(refusal(&r), StashError::Trash(not_ours));
    fs::remove_file(&home).unwrap();

    let done = put_aside(&r.reader(), &trash(&r), "mine").unwrap();
    let mut copied: Vec<_> = done.copies.iter().map(|copy| copy.path.shown()).collect();
    copied.sort();
    assert_eq!(copied, mine.map(|(name, _)| name));
    for (name, text) in mine {
        let copy = done.copies.iter().find(|copy| copy.path == named(name));
        assert_eq!(fs::read(&copy.unwrap().copy).unwrap(), text.as_bytes());
    }
    assert!(r.status().changes.is_empty());

    restore(&r.reader(), &done.stash.commit).unwrap();
    assert_eq!(read(&r, "a.up").unwrap(), "MINE\n");
    assert_eq!(read(&r, "c.win").unwrap(), "mine\r\n");
}

/// `.gitattributes` goes back too, so the files are written as the last
/// commit's one says.
#[test]
fn files_go_back_as_the_old_attributes_say() {
    let mut r = start("stash-attributes");
    r.write(".gitattributes", "# none\n");
    r.commit_all();
    let clean = files(&r);
    r.write(".gitattributes", "f text eol=crlf\n");
    r.write("f", "mine\r\n");

    let git = r.git.clone();
    r.git = r.git_after("case \"$*\" in *--version*) echo 'git version 2.40.1'; exit;; esac");
    let refused = refusal(&r);
    assert_eq!(refused, StashError::OldGit);
    let text = refused.to_string();
    assert!(text.contains("needs Git 2.41.0"), "{text}");
    r.git = git;

    let done = put_aside(&r.reader(), &trash(&r), "mine").unwrap();
    assert_eq!(files(&r), clean);
    assert!(r.status().changes.is_empty());
    // Which attributes a restore goes by is not certain.
    assert_eq!(done.copies.len(), 1);
    assert_eq!(done.copies[0].path, named("f"));
    let back = restore(&r.reader(), &done.stash.commit).unwrap();
    assert_eq!(back.conflicts, []);
}

#[test]
fn files_only_the_owner_could_open_are_named() {
    let r = start("stash-private");
    let names = ["f", "a\nb", "new"];
    for (name, mode) in names.into_iter().zip([0o600, 0o600, 0o644]) {
        r.write(name, "mine\n");
        fs::set_permissions(r.repo.join(name), fs::Permissions::from_mode(mode)).unwrap();
    }
    let done = put_aside(&r.reader(), &trash(&r), "mine").unwrap();
    assert_eq!(done.private, ["a\nb", "f"].map(named));
}

#[test]
fn a_list_of_files_in_the_way_says_when_it_is_not_whole() {
    let mut found = InTheWay::default();
    found.add(named("f"));
    for more in [false, true] {
        found.more = more;
        let text = StashError::InTheWay(found.clone()).to_string();
        assert_eq!(text.ends_with("\nf\nand more"), more, "{text}");
    }
}

#[test]
fn it_works_without_a_name_and_an_email() {
    let r = start("stash-nobody");
    let config = r.root.join("home/.gitconfig");
    fs::write(config, "[user]\n\tuseConfigOnly = true\n").unwrap();
    r.write("f", "mine\n");
    r.write("new", "mine\n");
    let stash = put(&r, "mine").commit;
    let who = Args::new("log")
        .opt("-1")
        .opt("--format=%an <%ae> %cn <%ce>")
        .name(&stash);
    let who = r.git.read(&r.repo, &who).unwrap().stdout;
    assert_eq!(who, b"git <git@stash> git <git@stash>\n");
    restore(&r.reader(), &stash).unwrap();
    assert_eq!(read(&r, "f").unwrap(), "mine\n");
    assert_eq!(read(&r, "new").unwrap(), "mine\n");
}

#[test]
fn a_file_in_the_place_of_a_folder_and_the_reverse() {
    for is_staged in [false, true] {
        let r = start("stash-place");
        r.write("folder/deep/a", "old\n");
        r.write("folder/b", "old\n");
        r.write("file", "old\n");
        r.commit_all();
        let clean = files(&r);
        for name in ["folder/deep/a", "folder/b", "file"] {
            fs::remove_file(r.repo.join(name)).unwrap();
        }
        fs::remove_dir(r.repo.join("folder/deep")).unwrap();
        fs::remove_dir(r.repo.join("folder")).unwrap();
        r.write("folder", "mine\n");
        r.write("file/deep/new", "mine\n");
        if is_staged {
            r.git(&["add", "--all"]);
        }
        let changed = files(&r);

        // An ignored file would have to go with the folder.
        r.write("file/.env", "SECRET\n");
        let mut found = InTheWay::default();
        found.add(named("file"));
        assert_eq!(refusal(&r), StashError::InTheWay(found));
        fs::remove_file(r.repo.join("file/.env")).unwrap();

        let stash = put(&r, "mine").commit;
        assert_eq!(files(&r), clean, "staged: {is_staged}");
        assert!(r.status().changes.is_empty());
        let back = restore(&r.reader(), &stash).unwrap();
        assert_eq!((back.conflicts, back.missing), (vec![], vec![]));
        assert_eq!(files(&r), changed, "staged: {is_staged}");
    }
}

/// The other stash comes after Rook's last look, straight before `drop`.
#[test]
fn a_stash_deleted_by_mistake_is_brought_back() {
    let r = start("stash-race");
    r.write("f", "mine\n");
    let stash = put(&r, "mine");
    r.write("f", "other\n");
    let other = put(&r, "other");
    r.git(&["stash", "drop", "--quiet"]);
    let git = r.git_after(&format!(
        "case \"$*\" in *' stash drop '*) git stash store -m 'On main: other' {};; esac",
        other.commit
    ));
    let refused = confirmed(&r, &Reader::new(&git, &r.repo), &stash.commit).unwrap_err();
    let StashError::Moved(brought_back) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(brought_back.commit, other.commit);
    let left = stashes(&r.reader()).unwrap();
    let left: Vec<_> = left.iter().map(|s| (&*s.commit, &*s.title)).collect();
    let expected = [
        (&*other.commit, "On main: other"),
        (&*stash.commit, "On main: mine"),
    ];
    assert_eq!(left, expected);
}

#[test]
fn a_stash_goes_only_with_a_confirmation_for_it() {
    let r = start("stash-confirm");
    r.write("f", "one\n");
    let one = put(&r, "one").commit;
    r.write("f", "two\n");
    let two = put(&r, "two").commit;
    let confirmations = Confirmations::new();
    let reader = r.reader();
    let refused = |token: Option<&str>, id: &str, why: Refused| {
        let done = delete(&reader, &confirmations, token, id);
        assert_eq!(done, Err(StashError::Git(GitError::Refused(why))));
        assert_eq!(all(&r).len(), 2);
    };
    refused(None, &one, Refused::NotConfirmed);
    let asked = ask_to_delete(&reader, &confirmations, &one).unwrap();
    assert!(asked.question.description.contains("On main: one"));
    refused(Some(&asked.question.token), &two, Refused::OtherAction);
    refused(Some(&asked.question.token), &one, Refused::Unknown);

    // It went while the question was open.
    let asked = ask_to_delete(&reader, &confirmations, &two).unwrap();
    r.git(&["stash", "drop", "--quiet"]);
    let token = Some(asked.question.token.as_str());
    let gone = delete(&reader, &confirmations, token, &two);
    assert_eq!(gone, Err(StashError::NoSuchStash));
    assert_eq!(restore(&reader, &two), Err(StashError::NoSuchStash));
    assert_eq!(all(&r), [one]);
}

#[test]
fn restoring_writes_over_nothing() {
    let r = start("stash-over");
    r.write("f", "mine\n");
    r.write("new", "mine\n");
    r.write("folder/new", "mine\n");
    let stash = put(&r, "mine").commit;

    r.write("f", "local\n");
    let refused = restore_refusal(&r, &stash);
    assert_eq!(refused, StashError::LocalChanges(vec![named("f")]));
    r.git(&["restore", "f"]);

    // Untracked, ignored, and a file where a folder must be.
    r.write("new", "local\n");
    let in_the_way = |name: &str| {
        let mut found = InTheWay::default();
        found.add(named(name));
        StashError::InTheWay(found)
    };
    assert_eq!(restore_refusal(&r, &stash), in_the_way("new"));
    r.write(".git/info/exclude", "new\n");
    assert_eq!(restore_refusal(&r, &stash), in_the_way("new"));
    fs::remove_file(r.repo.join("new")).unwrap();
    r.write("folder", "local\n");
    assert_eq!(restore_refusal(&r, &stash), in_the_way("folder/new"));
    fs::remove_file(r.repo.join("folder")).unwrap();

    // Git stopped tracking `f`, and the owner's own one is ignored.
    r.git(&["rm", "--quiet", "f"]);
    r.write(".gitignore", ".env\nf\n");
    r.commit_all();
    r.write("f", "SECRET\n");
    assert_eq!(restore_refusal(&r, &stash), in_the_way("f"));
}

/// Git would otherwise take a new file along to the folder's new name.
#[test]
fn a_new_file_comes_back_under_its_own_name() {
    let r = start("stash-folder");
    r.write("folder/a", "1\n2\n3\n4\n");
    r.write("folder/b", "5\n6\n7\n8\n");
    r.commit_all();
    r.write("folder/new", "mine\n");
    r.git(&["add", "folder/new"]);
    let stash = put(&r, "mine").commit;
    r.git(&["mv", "folder", "moved"]);
    r.write(".gitignore", ".env\nmoved/new\n");
    r.commit_all();
    r.write("moved/new", "SECRET\n");
    let back = restore(&r.reader(), &stash).unwrap();
    assert_eq!(back.conflicts, []);
    assert_eq!(read(&r, "folder/new").unwrap(), "mine\n");
    assert_eq!(read(&r, "moved/new").unwrap(), "SECRET\n");
}

#[test]
fn what_git_would_lose_is_not_put_aside() {
    let r = start("stash-lose");
    // The last commit's one would come back over the owner's, ignored or not.
    r.write("secret", "theirs\n");
    r.commit_all();
    r.git(&["rm", "--quiet", "--cached", "secret"]);
    r.write("secret", "mine\n");
    assert_eq!(refusal(&r), StashError::KeptOnDisk(vec![named("secret")]));
    r.write(".git/info/exclude", "secret\n");
    assert_eq!(refusal(&r), StashError::KeptOnDisk(vec![named("secret")]));
    r.git(&["reset", "--quiet"]);
    r.git(&["restore", "secret"]);

    // Git does not see that a staged file has changed again.
    r.write("secret", "staged\n");
    r.git(&["add", "--force", "secret"]);
    for (mark, unmark) in [
        ("--assume-unchanged", "--no-assume-unchanged"),
        ("--skip-worktree", "--no-skip-worktree"),
    ] {
        r.git(&["update-index", mark, "secret"]);
        r.write("secret", "mine\n");
        let files = vec![named("secret")];
        assert_eq!(refusal(&r), StashError::NotLookedAt(files));
        r.git(&["update-index", unmark, "secret"]);
        r.git(&["restore", "secret"]);
    }

    r.write("new", "mine\n");
    r.git(&["add", "--intent-to-add", "new"]);
    assert_eq!(refusal(&r), StashError::Announced(vec![named("new")]));
    r.git(&["add", "new"]);

    r.nested("inner");
    assert_eq!(refusal(&r), StashError::Submodules(vec![named("inner/")]));
}

/// Files that Git does not look at stay as they are, and keep their mark.
#[test]
fn a_file_assumed_unchanged_is_never_written_over() {
    let r = start("stash-assumed");
    r.write("local", "theirs\n");
    r.commit_all();
    r.write("local", "stashed\n");
    let with_local = put(&r, "local").commit;
    r.git(&["update-index", "--assume-unchanged", "local"]);
    r.write("local", "mine\n");
    let refused = restore_refusal(&r, &with_local);
    assert_eq!(refused, StashError::NotLookedAt(vec![named("local")]));

    r.write("f", "mine\n");
    let other = put(&r, "other").commit;
    assert_eq!(read(&r, "local").unwrap(), "mine\n");
    assert!(r.status().changes.is_empty());
    restore(&r.reader(), &other).unwrap();
    assert_eq!(read(&r, "local").unwrap(), "mine\n");
}

/// Runs `edit` once, straight before the first call of Git with `call` in it.
fn put_while(r: &TestRepo, call: &str, edit: &str) -> Result<PutAside, StashError> {
    let ran = r.root.join(format!("ran {call}"));
    let git = r.git_after(&format!(
        "case \"$*\" in *'{call}'*) [ -e '{ran}' ] || {{ echo > '{ran}'; {edit}; }};; esac",
        ran = ran.display()
    ));
    let done = put_aside(&Reader::new(&git, &r.repo), &trash(r), "mine");
    assert!(ran.exists(), "no {call}");
    done
}

#[test]
fn an_edit_while_it_is_saved_stops_it() {
    for call in [
        "update-index",
        "commit-tree",
        "cat-file --filters",
        "read-tree",
    ] {
        let r = start("stash-edit");
        r.write("f", "mine\n");
        r.write("new", "mine\n");
        r.git(&["add", "f"]);
        let status = r.status();
        for name in ["f", "new"] {
            r.write(name, "mine\n");
            let refused = put_while(&r, call, &format!("echo newest > {name}")).unwrap_err();
            assert_eq!(refused, StashError::Changed(vec![named(name)]), "{call}");
            assert_eq!(read(&r, name).unwrap(), "newest\n");
            r.write(name, "mine\n");
            assert_eq!(all(&r), [""; 0]);
            assert_eq!(r.status(), status);
            fs::remove_file(r.root.join(format!("ran {call}"))).unwrap();
        }
    }
}

/// `git stash push` would reset the file, and the edit would be nowhere.
#[test]
fn an_edit_after_it_was_saved_stays() {
    for name in ["f", "new"] {
        let r = start("stash-late");
        r.write("f", "mine\n");
        r.write("new", "mine\n");
        r.write("other", "mine\n");
        let late = put_while(&r, "stash store", &format!("echo newest > {name}"));
        let error = late.unwrap_err();
        let text = error.to_string();
        let StashError::NotCleared(left) = error else {
            panic!("{error:?}");
        };
        let (stash, stayed) = (left.done.stash, left.stayed);
        assert_eq!((stayed.len(), left.still_staged), (1, None));
        let why = &stayed[0];
        assert!(why.starts_with(&format!("{name}: it changed")), "{why}");
        assert!(text.contains(&stash.title) && text.contains(why), "{text}");
        assert_eq!(read(&r, name).unwrap(), "newest\n");
        // The others are cleared, and the stash has what was there before.
        assert_eq!(read(&r, "other"), None);
        assert_eq!(r.status().changes.len(), 1);
        fs::remove_file(r.repo.join(name)).unwrap();
        r.git(&["restore", "f"]);
        restore(&r.reader(), &stash.commit).unwrap();
        assert_eq!(read(&r, name).unwrap(), "mine\n");
    }
}

/// Nothing was cleared, so what was staged is not taken off the list either.
#[test]
fn what_was_staged_stays_staged_when_no_file_was_cleared() {
    let r = start("stash-none");
    r.write("f", "staged\n");
    r.git(&["add", "f"]);
    let late = put_while(&r, "stash store", "echo newest > f");
    assert!(matches!(late, Err(StashError::NotCleared(_))));
    let status = r.status();
    assert_eq!(status.changes[0].staged, Some(Kind::Modified));
    assert_eq!(status.changes[0].unstaged, Some(Kind::Modified));
}

/// Someone takes Rook's lock away, so the new index can't be put in place.
#[test]
fn an_index_that_stays_as_it_was_is_told_apart_from_a_file_that_stays() {
    let r = start("stash-index-stays");
    r.write("f", "staged\n");
    r.git(&["add", "f"]);
    let lock = r.repo.join(".git/index.lock");
    let gone = r.root.join("gone");
    let edit = format!("mv '{}' '{}'", lock.display(), gone.display());
    let error = put_while(&r, "stash store", &edit).unwrap_err();
    let text = error.to_string();
    let StashError::StillStaged(left) = error else {
        panic!("{error:?}");
    };
    assert_eq!(left.stayed, [""; 0]);
    assert_eq!(left.still_staged, Some(GitError::IndexLocked(lock)));
    let words = "The files are done.\nWhat was staged still shows as staged.";
    assert!(text.contains(words), "{text}");
    assert!(!text.contains("could not all be cleared"), "{text}");
    assert_eq!(read(&r, "f").unwrap(), "old\n");
    assert_eq!(r.change("f").staged, Some(Kind::Modified));
    assert_eq!(all(&r), [left.done.stash.commit]);
}

#[test]
fn a_file_and_an_index_that_both_stay_are_both_told() {
    let r = start("stash-both-stay");
    r.write("f", "staged\n");
    r.git(&["add", "f"]);
    r.write("new", "mine\n");
    fs::set_permissions(r.repo.join("new"), fs::Permissions::from_mode(0o600)).unwrap();
    let lock = r.repo.join(".git/index.lock");
    let gone = r.root.join("gone");
    let edit = format!(
        "mv '{}' '{}'; echo newest > new",
        lock.display(),
        gone.display()
    );
    let error = put_while(&r, "stash store", &edit).unwrap_err();
    let text = error.to_string();
    let StashError::NotCleared(left) = error else {
        panic!("{error:?}");
    };
    assert_eq!(left.stayed.len(), 1);
    assert_eq!(left.still_staged, Some(GitError::IndexLocked(lock)));
    for words in [
        "could not all be cleared",
        "\nnew: it changed",
        "\nWhat was staged still shows as staged.",
        "makes them readable for others:\nnew",
    ] {
        assert!(text.contains(words), "{words}: {text}");
    }
    assert!(!text.contains("The files are done"), "{text}");
    assert_eq!(read(&r, "new").unwrap(), "newest\n");
    assert_eq!(read(&r, "f").unwrap(), "old\n");
}

/// The files would go back to a commit that is no longer the current one.
#[test]
fn a_new_commit_while_it_is_saved_stops_it() {
    let r = start("stash-commit");
    let first = r.reader().head().unwrap().unwrap();
    r.write("f", "second\n");
    r.commit_all();
    r.write("f", "mine\n");
    let edit = format!("git -C '{}' update-ref HEAD {first}", r.repo.display());
    let refused = put_while(&r, "read-tree", &edit).unwrap_err().to_string();
    assert!(refused.contains("current commit changed"), "{refused}");
    assert_eq!(read(&r, "f").unwrap(), "mine\n");
    assert_eq!(all(&r), [""; 0]);
}

/// Git's status says that only the index has a change.
#[test]
fn an_edit_right_after_the_status_is_saved_too() {
    let r = start("stash-early");
    r.write("f", "staged\n");
    r.git(&["add", "f"]);
    let done = put_while(&r, "ls-files -v", "echo newest > f").unwrap();
    let stash = done.stash;
    assert_eq!(read(&r, "f").unwrap(), "old\n");
    let back = restore(&r.reader(), &stash.commit).unwrap();
    assert!(back.staged_again);
    assert_eq!(read(&r, "f").unwrap(), "newest\n");
}

/// Runs `work` and stops it as soon as `started` exists.
fn stopped<T: Send>(started: &Path, work: impl FnOnce(&Cancel) -> T + Send) -> T {
    let cancel = Cancel::new();
    std::thread::scope(|scope| {
        let running = scope.spawn(|| work(&cancel));
        wait_for(started);
        cancel.cancel();
        running.join().unwrap()
    })
}

#[test]
fn a_stop_leaves_everything_or_finishes() {
    let r = start("stash-stop");
    r.write("f", "mine\n");
    r.write("new", "mine\n");
    r.git(&["add", "f"]);
    let before = (files(&r), r.status());
    let started = r.root.join("started");
    let stop_at = |call: &str, first: &str| {
        let git = r.git_after(&format!(
            "case \"$*\" in *'{call}'*) {first} echo > '{}'; exec sleep 60;; esac",
            started.display()
        ));
        let done = stopped(&started, |cancel| {
            let reader = Reader::new(&git, &r.repo).cancel(cancel);
            put_aside(&reader, &trash(&r), "mine").map(|done| done.stash)
        });
        fs::remove_file(&started).unwrap();
        done
    };
    for call in ["write-tree", "commit-tree", "read-tree", "stash store"] {
        let refused = stop_at(call, "").unwrap_err();
        assert_eq!(refused, StashError::Git(GitError::Cancelled), "{call}");
        assert_eq!(refused.to_string(), "Stopped.");
        assert_eq!((files(&r), r.status()), before, "{call}");
        assert_eq!(all(&r), [""; 0]);
        let left = r.git_folder().into_keys();
        let is_left = |path: &PathBuf| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with("rook-index") || name == "index.lock"
        };
        assert_eq!(left.filter(is_left).count(), 0, "{call}");
    }
    // Once the stash is there, clearing the files is not left half done.
    let stash = stop_at("stash store", "git \"$@\";").unwrap();
    assert_eq!(all(&r), [stash.commit]);
    assert!(r.status().changes.is_empty());
    assert_eq!(read(&r, "new"), None);
}

/// A stash of `a` and `z.slow`, whose filter then takes a minute.
fn slow(name: &str, started: &Path) -> (TestRepo, Stash) {
    let r = start(name);
    r.write(".gitattributes", "*.slow filter=slow\n");
    r.write("a", "old\n");
    r.write("z.slow", "old\n");
    r.commit_all();
    r.write("a", "mine\n");
    r.write("z.slow", "mine\n");
    r.write("new", "mine\n");
    let stash = put(&r, "mine");
    let smudge = r.script(
        "smudge",
        &format!("echo > '{}'\nexec sleep 60", started.display()),
    );
    r.global_config(&format!(
        "[filter \"slow\"]\n\tsmudge = '{}'\n\tclean = cat\n\trequired = true\n",
        smudge.display()
    ));
    (r, stash)
}

#[test]
fn a_stopped_restore_says_so_and_keeps_the_stash() {
    let folder = TestRepo::new("stash-started");
    for (name, times_out) in [("stash-restore-stop", false), ("stash-restore-time", true)] {
        let started = folder.root.join(name);
        let (r, stash) = slow(name, &started);
        let result = if times_out {
            restore_within(Duration::from_secs(3), &r.reader(), &stash.commit)
        } else {
            stopped(&started, |cancel| {
                restore(&r.reader().cancel(cancel), &stash.commit)
            })
        };
        assert!(started.exists());
        let why = if times_out {
            GitError::TimedOut
        } else {
            GitError::Cancelled
        };
        let error = result.unwrap_err();
        assert_eq!(error, StashError::Halfway(why));
        let text = error.to_string();
        assert!(text.contains("The stash is still there"), "{text}");
        assert_eq!(all(&r), [stash.commit]);
        assert_eq!(read(&r, ".env").unwrap(), "SECRET=mine\n");
        assert_eq!(read(&r, "a").unwrap(), "mine\n");
        assert_eq!(read(&r, "new"), None);
        assert!(!r.repo.join(".git/index.lock").exists());
    }
}

#[test]
fn other_reasons_not_to_start() {
    let r = TestRepo::new("stash-refused");
    r.write("f", "old\n");
    assert_eq!(refusal(&r), StashError::NoCommits);
    r.commit_all();
    assert_eq!(refusal(&r), StashError::Nothing);
    let long = "x".repeat(NAME_LIMIT + 1);
    for name in ["", " \n", "a\u{1b}[31m", long.as_str()] {
        let refused = put_aside(&r.reader(), &trash(&r), name);
        assert_eq!(refused, Err(StashError::BadName), "{name:?}");
    }

    r.write("f", "mine\n");
    let stash = put(&r, "mine").commit;
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write("f", "topic\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    r.write("f", "main\n");
    r.commit_all();
    assert!(r.try_git(&["merge", "topic"]).is_err());
    let unfinished = StashError::Unfinished(Operation::Merge);
    assert_eq!(refusal(&r), unfinished);
    assert_eq!(restore_refusal(&r, &stash), unfinished);
}
