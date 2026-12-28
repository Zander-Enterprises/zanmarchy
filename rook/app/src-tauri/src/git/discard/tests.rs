//! Discarding on temporary repositories with a temporary Trash. Each check
//! compares exact bytes: of the file, of its copy and of what is staged.

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::replacer::tests::{get, set};
use crate::replacer::{Folder, Mode, New};

use super::super::diff::Content;
use super::super::patch::{Line, LineKind};
use super::super::read::NAMES_SHOWN;
use super::super::replace::{is_leftover, leftovers};
use super::super::test_repo::TestRepo;
use super::super::trash::look_at;
use super::*;
use crate::confirm::Refused;

fn named(name: &str) -> Name {
    Name::new(name.as_bytes())
}

fn trash(r: &TestRepo) -> Trash {
    Trash::at(r.root.join("Trash"))
}

fn seen(r: &TestRepo, name: &str, area: Area) -> FileDiff {
    let diff = r.reader().diff(&r.change(name), area).unwrap();
    diff.unwrap_or_else(|| panic!("no {area:?} diff of {name}"))
}

fn whole(seen: &FileDiff) -> Choice<'_> {
    Choice {
        seen,
        pick: Pick::File,
    }
}

/// The places of lines given as `+text` or `-text`. Each must be there once.
fn at(diff: &FileDiff, wanted: &[&str]) -> Vec<LineAt> {
    let hunks: Vec<&[Line]> = match &diff.content {
        Content::Text { hunks, .. } => hunks.iter().map(|h| h.lines.as_slice()).collect(),
        Content::RawText { lines, .. } => vec![lines],
        other => panic!("no lines: {other:?}"),
    };
    let mut places = Vec::new();
    for wanted in wanted {
        let before = places.len();
        for (hunk, lines) in hunks.iter().enumerate() {
            for (line, shown) in lines.iter().enumerate() {
                let sign = match shown.kind {
                    LineKind::Context => ' ',
                    LineKind::Added => '+',
                    LineKind::Removed => '-',
                };
                let text = String::from_utf8_lossy(&shown.bytes);
                if format!("{sign}{}", text.trim_end_matches('\r')) == *wanted {
                    places.push(LineAt { hunk, line });
                }
            }
        }
        assert_eq!(places.len(), before + 1, "{wanted:?} in {diff:?}");
    }
    places
}

/// Asks and says yes.
fn confirmed(r: &TestRepo, choices: &[Choice<'_>]) -> Result<Discarded, DiscardError> {
    let confirmations = Confirmations::new();
    let asked = ask_to_discard(&r.reader(), &confirmations, choices)?;
    let token = Some(asked.question.token.as_str());
    discard(&r.reader(), &trash(r), &confirmations, token, choices)
}

/// Discards a whole file, or only some of its lines.
fn try_do(r: &TestRepo, name: &str, area: Area, lines: &[&str]) -> Result<Discarded, DiscardError> {
    let diff = seen(r, name, area);
    if lines.is_empty() {
        return confirmed(r, &[whole(&diff)]);
    }
    let places = at(&diff, lines);
    let pick = Pick::Lines(&places);
    confirmed(r, &[Choice { seen: &diff, pick }])
}

fn refusal(r: &TestRepo, name: &str, area: Area, lines: &[&str]) -> Why {
    let before = everything(r);
    let refused = try_do(r, name, area, lines).unwrap_err();
    assert_eq!(everything(r), before);
    match refused {
        DiscardError::Cannot { why, .. } => why,
        other => panic!("{other:?}"),
    }
}

fn read(r: &TestRepo, name: &str) -> Option<Vec<u8>> {
    fs::read(r.repo.join(name)).ok()
}

/// What is staged for a file.
fn staged(r: &TestRepo, name: &str) -> Option<Vec<u8>> {
    let list = Args::new("ls-files").opt("--stage").opt("-z").path(name);
    let entry = r.git.read(&r.repo, &list).unwrap().stdout;
    let entry = String::from_utf8(entry).unwrap();
    let id = entry.split(' ').nth(1)?.to_string();
    let blob = Args::new("cat-file").opt("blob").name(id);
    Some(r.git.read(&r.repo, &blob).unwrap().stdout)
}

/// Every file below a folder, with links as their targets.
fn files_below(top: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![top.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            let meta = path.symlink_metadata().unwrap();
            if meta.is_dir() {
                if !path.ends_with(".git") {
                    folders.push(path);
                }
            } else if meta.is_symlink() {
                let target = path.read_link().unwrap().into_os_string();
                found.push((path, target.into_encoded_bytes()));
            } else {
                let bytes = fs::read(&path).unwrap();
                found.push((path, bytes));
            }
        }
    }
    found.sort();
    found
}

/// The working folder, the Trash and the index.
type Everything = (Vec<(PathBuf, Vec<u8>)>, Vec<(PathBuf, Vec<u8>)>, Vec<u8>);

fn everything(r: &TestRepo) -> Everything {
    let index = fs::read(r.repo.join(".git/index")).unwrap_or_default();
    (
        files_below(&r.repo),
        files_below(&r.root.join("Trash")),
        index,
    )
}

fn copy_of(done: &Discarded, name: &str) -> Vec<u8> {
    let copy = done.copies.iter().find(|copy| copy.path == named(name));
    fs::read(&copy.unwrap().copy).unwrap()
}

#[test]
fn a_whole_file_goes_back_and_its_copy_is_in_the_trash() {
    let r = TestRepo::new("discard-whole");
    r.write("f", "old\n");
    r.write("binary", b"\0old");
    r.write("other", "old\n");
    r.commit_all();
    r.write("f", "mine\n");
    r.write("binary", b"\0\xffmine");
    r.write("other", "mine\n");
    for (name, mine, old) in [
        ("f", &b"mine\n"[..], &b"old\n"[..]),
        ("binary", b"\0\xffmine", b"\0old"),
    ] {
        let done = try_do(&r, name, Area::Unstaged, &[]).unwrap();
        assert_eq!(done.files, [named(name)]);
        assert_eq!(copy_of(&done, name), mine);
        assert_eq!(read(&r, name).unwrap(), old);
    }
    assert_eq!(read(&r, "other").unwrap(), b"mine\n");
    let left: Vec<Name> = r.status().changes.into_iter().map(|c| c.path).collect();
    assert_eq!(left, [named("other")]);
}

#[test]
fn nothing_goes_without_a_fresh_confirmation() {
    let r = TestRepo::new("discard-confirm");
    r.write("f", "old\n");
    r.write("g", "old\n");
    r.commit_all();
    r.write("f", "mine\n");
    r.write("g", "mine\n");
    let (f, g) = (seen(&r, "f", Area::Unstaged), seen(&r, "g", Area::Unstaged));
    let confirmations = Confirmations::new();
    let reader = r.reader();
    let before = everything(&r);
    let refused = |token: Option<&str>, seen: &FileDiff, why: Refused| {
        let done = discard(&reader, &trash(&r), &confirmations, token, &[whole(seen)]);
        assert_eq!(done, Err(DiscardError::Git(GitError::Refused(why))));
    };
    refused(None, &f, Refused::NotConfirmed);
    refused(Some("made up"), &f, Refused::Unknown);
    let ask = || {
        let asked = ask_to_discard(&reader, &confirmations, &[whole(&f)]);
        asked.unwrap().question.token
    };
    refused(Some(&ask()), &g, Refused::OtherAction);
    // An older question gives way to a newer one.
    let first = ask();
    let second = ask();
    refused(Some(&first), &f, Refused::Unknown);
    assert_eq!(everything(&r), before);

    let token = Some(second.as_str());
    discard(&reader, &trash(&r), &confirmations, token, &[whole(&f)]).unwrap();
    assert_eq!(read(&r, "f").unwrap(), b"old\n");
    // It worked once.
    refused(token, &g, Refused::Unknown);
    assert_eq!(read(&r, "g").unwrap(), b"mine\n");
}

#[test]
fn a_confirmation_from_before_a_change_does_not_count() {
    let r = TestRepo::new("discard-changed");
    r.write("f", "old\n");
    r.commit_all();
    r.write("f", "mine\n");
    r.write("new", "mine\n");
    let confirmations = Confirmations::new();
    let reader = r.reader();
    for (name, back) in [("f", "mine\n"), ("new", "mine\n")] {
        let diff = seen(&r, name, Area::Unstaged);
        let choices = [whole(&diff)];
        let asked = ask_to_discard(&reader, &confirmations, &choices).unwrap();
        let token = Some(asked.question.token.as_str());
        r.write(name, "newer\n");
        let before = everything(&r);
        let refused = discard(&reader, &trash(&r), &confirmations, token, &choices);
        let changed = GitError::Refused(Refused::StateChanged);
        assert_eq!(refused, Err(DiscardError::Git(changed)));
        assert_eq!(everything(&r), before);
        // The token is used up, also when the file is as it was.
        r.write(name, back);
        let refused = discard(&reader, &trash(&r), &confirmations, token, &choices);
        assert!(refused.is_err());
        assert_eq!(read(&r, name).unwrap(), back.as_bytes());
        // An old diff can't be asked about.
        r.write(name, "newer\n");
        let stale = ask_to_discard(&reader, &confirmations, &choices).unwrap_err();
        assert_eq!(stale, DiscardError::Stale(named(name)));
    }
}

#[test]
fn a_file_that_changes_at_the_last_moment_is_put_back() {
    let r = TestRepo::new("discard-late");
    r.write("f", "old\n");
    r.commit_all();
    r.write("f", "mine\n");
    let mode = r.repo.join("f").metadata().unwrap().permissions().mode() & 0o7777;
    let reader = r.reader();
    let back = seen(&r, "f", Area::Unstaged);
    let record = reader.fingerprinted(&back.change, Area::Unstaged).unwrap();
    let id = record.unwrap().1.unwrap().old_id;
    for goes in [false, true] {
        let after = if goes {
            After::Gone
        } else {
            After::Stored {
                mode: "100644".into(),
                id: id.clone(),
            }
        };
        let planned = Planned {
            name: named("f"),
            found: Found::File {
                sha: Sha256::digest("mine\n").into(),
                mode,
            },
            after,
        };
        let ready = Ready::make(&reader, &planned, None).unwrap();
        // After the last look, before the swap.
        r.write("f", "newest\n");
        let stopped = ready.swap().err().unwrap();
        assert!(!stopped.is_changed, "{}", stopped.why);
        drop(ready);
        assert_eq!(read(&r, "f").unwrap(), b"newest\n");
        assert_eq!(files_below(&r.repo).len(), 1);
    }
}

/// The look before the swap: nothing of a file that changed is moved.
#[test]
fn a_file_that_changed_since_it_was_planned_is_not_touched() {
    let r = TestRepo::new("discard-untouched");
    r.write("f", "mine\n");
    let reader = r.reader();
    for after in [After::Gone, After::Lines(b"old\n".to_vec())] {
        r.write("f", "mine\n");
        let planned = Planned {
            name: named("f"),
            found: look_at(&r.repo.join("f")).unwrap(),
            after,
        };
        let ready = Ready::make(&reader, &planned, None).unwrap();
        r.write("f", "newest\n");
        let stopped = ready.swap().err().unwrap();
        assert!(!stopped.is_changed);
        assert_eq!(
            stopped.why,
            "it changed in the last moment, so it was left as it is"
        );
        assert_eq!(read(&r, "f").unwrap(), b"newest\n");
    }
}

/// The look after the swap, which alone sees a change made after the other one.
#[test]
fn what_came_out_is_looked_at_again() {
    let r = TestRepo::new("discard-again");
    r.write("f", "mine\n");
    let reader = r.reader();
    for after in [After::Gone, After::Lines(b"old\n".to_vec())] {
        let planned = Planned {
            name: named("f"),
            found: look_at(&r.repo.join("f")).unwrap(),
            after,
        };
        let ready = Ready::make(&reader, &planned, None).unwrap();
        // It finds something else than was planned.
        let stopped = ready.swap_with(|_| Ok(Found::Nothing)).err().unwrap();
        assert!(!stopped.is_changed);
        assert_eq!(
            stopped.why,
            "it changed in the last moment, so Rook took its change back"
        );
        assert_eq!(read(&r, "f").unwrap(), b"mine\n");
    }
}

/// A file under the heading may be the one that the reason is about.
#[test]
fn a_stop_in_the_middle_does_not_call_every_listed_file_done() {
    let partly = Partly {
        done: vec![named("f")],
        copies: Vec::new(),
        why: "x".into(),
    };
    let heading = "except where the reason above says otherwise";
    assert!(partly.to_string().contains(heading), "{partly}");
}

/// A program that had the file open can write to it until the end.
#[test]
fn a_write_while_the_old_file_is_read_counts_as_a_change() {
    let r = TestRepo::new("discard-still");
    r.write("f", "mine\n");
    let reader = r.reader();
    for after in [After::Gone, After::Lines(b"old\n".to_vec())] {
        r.write("f", "mine\n");
        let planned = Planned {
            name: named("f"),
            found: look_at(&r.repo.join("f")).unwrap(),
            after,
        };
        let ready = Ready::make(&reader, &planned, None).unwrap();
        let stopped = ready.swap_with(|path| {
            let read = look_at(path);
            fs::write(path, "newest\n").unwrap();
            read
        });
        assert!(!stopped.err().unwrap().is_changed);
        assert_eq!(read(&r, "f").unwrap(), b"newest\n");
    }
}

#[test]
fn files_left_by_a_killed_rook_are_found() {
    let r = TestRepo::new("discard-left");
    r.write(".gitignore", "build\n");
    r.write("mine", "1\n");
    r.write("build/mine", "1\n");
    r.write("build/.rook-discard-0123456789abcdef", "1\n");
    r.write("folder/.rook-discard-fedcba9876543210", "1\n");
    let mut left = leftovers(&r.reader()).unwrap();
    left.sort();
    let expected = [
        "build/.rook-discard-0123456789abcdef",
        "folder/.rook-discard-fedcba9876543210",
    ];
    assert_eq!(left, expected.map(named));
    assert!(!is_leftover(&named(".rook-discard-fedcba9876543210/mine")));

    // They may belong to a change that still runs.
    let _held = r.git.hold(&r.repo).unwrap();
    assert_eq!(leftovers(&r.reader()), Err(GitError::Busy));
}

/// No status shows the later edit, so it would go without a word.
#[test]
fn a_staged_file_git_does_not_look_at_is_refused() {
    let r = TestRepo::new("discard-not-looked-at");
    r.write("f", "old\n");
    r.commit_all();
    r.write("f", "staged\n");
    r.git(&["add", "f"]);
    for (mark, unmark) in [
        ("--assume-unchanged", "--no-assume-unchanged"),
        ("--skip-worktree", "--no-skip-worktree"),
    ] {
        r.git(&["update-index", mark, "f"]);
        r.write("f", "mine\n");
        for lines in [&[][..], &["+staged"]] {
            assert_eq!(refusal(&r, "f", Area::Staged, lines), Why::NotLookedAt);
        }
        r.git(&["update-index", unmark, "f"]);
        r.write("f", "staged\n");
    }
    try_do(&r, "f", Area::Staged, &[]).unwrap();
    assert_eq!(read(&r, "f").unwrap(), b"old\n");
}

/// The files are written as the `.gitattributes` says that comes back.
#[test]
fn files_go_back_as_the_old_attributes_say() {
    for area in [Area::Unstaged, Area::Staged] {
        let mut r = TestRepo::new("discard-attributes");
        r.write(".gitattributes", "# none\n");
        r.write("f", "old\n");
        r.commit_all();
        r.write(".gitattributes", "f text eol=crlf\n");
        r.write("f", "mine\r\n");
        if area == Area::Staged {
            r.git(&["add", "--all"]);
        }
        let diffs = [".gitattributes", "f"].map(|name| seen(&r, name, area));
        let choices: Vec<Choice> = diffs.iter().map(whole).collect();

        let git = r.git.clone();
        r.git = r.git_after("case \"$*\" in *--version*) echo 'git version 2.40.1'; exit;; esac");
        let before = everything(&r);
        let refused = confirmed(&r, &choices).unwrap_err();
        let text = refused.to_string();
        let (path, why) = (named(".gitattributes"), Why::OldGit);
        assert_eq!(refused, DiscardError::Cannot { path, why });
        assert!(text.contains("needs Git 2.41.0"), "{text}");
        assert_eq!(everything(&r), before);
        r.git = git;

        confirmed(&r, &choices).unwrap();
        assert_eq!(read(&r, "f").unwrap(), b"old\n", "{area:?}");
        assert_eq!(read(&r, ".gitattributes").unwrap(), b"# none\n");
        assert!(r.status().changes.is_empty(), "{area:?}");
    }
}

#[test]
fn a_long_question_is_cut_but_its_files_are_not() {
    let r = TestRepo::new("discard-many");
    let names: Vec<String> = (0..NAMES_SHOWN + 2).map(|n| format!("new{n:02}")).collect();
    for name in &names {
        r.write(name, "mine\n");
    }
    let diffs: Vec<_> = names
        .iter()
        .map(|name| seen(&r, name, Area::Unstaged))
        .collect();
    let choices: Vec<Choice> = diffs.iter().map(whole).collect();
    let asked = ask_to_discard(&r.reader(), &Confirmations::new(), &choices).unwrap();
    let text = asked.question.description;
    assert_eq!(text.matches("\nand 2 more").count(), 2, "{text}");
    assert!(!text.contains(names.last().unwrap()), "{text}");
    let files: Vec<String> = asked.files.iter().map(|file| file.path.shown()).collect();
    assert_eq!(files, names);
    assert!(asked.files.iter().all(|file| file.never_in_git));
}

#[test]
fn without_a_trash_nothing_is_discarded() {
    let r = TestRepo::new("discard-no-trash");
    r.write("a", "old\n");
    r.write("b", "old\n");
    r.commit_all();
    r.write("a", "mine\n");
    r.write("b", "mine\n");
    r.write("new", "mine\n");
    let names = ["a", "b", "new"];
    let diffs = names.map(|name| seen(&r, name, Area::Unstaged));
    let choices: Vec<Choice> = diffs.iter().map(whole).collect();
    let home = r.root.join("Trash");

    // Something else has its place.
    fs::write(&home, "a file\n").unwrap();
    let before = everything(&r);
    let refused = confirmed(&r, &choices).unwrap_err();
    assert!(matches!(refused, DiscardError::Trash(_)), "{refused:?}");
    assert_eq!(everything(&r), before);
    fs::remove_file(&home).unwrap();

    // It takes no more files.
    for folder in ["files", "info"] {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
    fs::set_permissions(home.join("files"), Permissions::from_mode(0o500)).unwrap();
    let refused = confirmed(&r, &choices).unwrap_err();
    assert!(matches!(refused, DiscardError::Trash(_)), "{refused:?}");
    assert_eq!(everything(&r), before);

    fs::set_permissions(home.join("files"), Permissions::from_mode(0o700)).unwrap();
    let done = confirmed(&r, &choices).unwrap();
    assert_eq!(done.copies.len(), 3);
    assert!(r.status().changes.is_empty());
}

#[test]
fn one_line_goes_and_every_other_change_stays() {
    let r = TestRepo::new("discard-line");
    r.write("f", "a\nb\nc\nd\ne\n");
    r.write("other", "old\n");
    r.commit_all();
    // One change is staged, and there are later ones in the same file.
    r.write("f", "A\nb\nc\nd\ne\n");
    r.write("other", "staged\n");
    r.git(&["add", "f", "other"]);
    r.write("f", "A\nb\nX\nc\nD\ne\nY\n");
    let done = try_do(&r, "f", Area::Unstaged, &["+X"]).unwrap();
    assert_eq!(read(&r, "f").unwrap(), b"A\nb\nc\nD\ne\nY\n");
    assert_eq!(staged(&r, "f").unwrap(), b"A\nb\nc\nd\ne\n");
    assert_eq!(staged(&r, "other").unwrap(), b"staged\n");
    assert_eq!(copy_of(&done, "f"), b"A\nb\nX\nc\nD\ne\nY\n");

    // A removed line comes back, a changed one is two.
    try_do(&r, "f", Area::Unstaged, &["-d", "+D"]).unwrap();
    assert_eq!(read(&r, "f").unwrap(), b"A\nb\nc\nd\ne\nY\n");
    r.write("f", "A\nc\nd\ne\nY\n");
    try_do(&r, "f", Area::Unstaged, &["-b"]).unwrap();
    assert_eq!(read(&r, "f").unwrap(), b"A\nb\nc\nd\ne\nY\n");
}

#[test]
fn one_hunk_goes() {
    let r = TestRepo::new("discard-hunk");
    let lines = |first: &str, last: &str| {
        let middle: String = (0..20).map(|n| format!("{n}\n")).collect();
        format!("{first}\n{middle}{last}\n")
    };
    r.write("f", lines("a", "z"));
    r.commit_all();
    r.write("f", lines("A", "Z"));
    let diff = seen(&r, "f", Area::Unstaged);
    let choice = |hunk| Choice {
        seen: &diff,
        pick: Pick::Hunk(hunk),
    };
    let none = confirmed(&r, &[choice(2)]).unwrap_err();
    let why = Why::Lines(NoPick::NotAChange);
    let path = named("f");
    assert_eq!(none, DiscardError::Cannot { path, why });
    confirmed(&r, &[choice(1)]).unwrap();
    assert_eq!(read(&r, "f").unwrap(), lines("A", "z").as_bytes());
}

#[test]
fn line_endings_and_the_program_bit_stay() {
    let r = TestRepo::new("discard-crlf");
    r.write(".gitattributes", "*.txt text eol=crlf\n*.odd filter=odd\n");
    r.global_config("[filter \"odd\"]\n\tclean = tr a-z A-Z\n\tsmudge = cat\n");
    r.write("f.txt", "a\r\nb\r\n");
    r.write("run", "a\n");
    r.write("f.odd", "a\n");
    fs::set_permissions(r.repo.join("run"), Permissions::from_mode(0o700)).unwrap();
    r.commit_all();
    r.write("f.txt", "a\r\nX\r\nb\r\nY\r\n");
    try_do(&r, "f.txt", Area::Unstaged, &["+X"]).unwrap();
    assert_eq!(read(&r, "f.txt").unwrap(), b"a\r\nb\r\nY\r\n");
    try_do(&r, "f.txt", Area::Unstaged, &[]).unwrap();
    assert_eq!(read(&r, "f.txt").unwrap(), b"a\r\nb\r\n");

    // A private program stays one, with a whole file and with lines.
    r.write("run", "a\nX\nY\n");
    for lines in [&["+X"][..], &[]] {
        try_do(&r, "run", Area::Unstaged, lines).unwrap();
        let mode = r.repo.join("run").metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
    assert_eq!(read(&r, "run").unwrap(), b"a\n");

    // The lines Git shows are not those on the disk.
    r.write("f.odd", "a\nx\ny\n");
    let why = refusal(&r, "f.odd", Area::Unstaged, &["+X"]);
    assert_eq!(why, Why::Lines(NoPick::StoredDifferently));
}

#[test]
fn new_files_go_and_are_named_as_never_in_git() {
    let r = TestRepo::new("discard-new");
    r.write("f", "old\n");
    r.commit_all();
    r.write("f", "mine\n");
    r.write("new", "SECRET=1\n");
    let diffs = ["f", "new"].map(|name| seen(&r, name, Area::Unstaged));
    let choices: Vec<Choice> = diffs.iter().map(whole).collect();
    let confirmations = Confirmations::new();
    let asked = ask_to_discard(&r.reader(), &confirmations, &choices).unwrap();
    let flags: Vec<_> = asked
        .files
        .iter()
        .map(|file| (file.path.shown(), file.never_in_git, file.goes))
        .collect();
    let expected = [
        ("f".to_string(), false, false),
        ("new".to_string(), true, true),
    ];
    assert_eq!(flags, expected);
    let text = asked.question.description;
    assert!(text.contains("\nf: all unstaged changes\n"), "{text}");
    assert!(text.contains("\nnew: the whole file goes\n"), "{text}");
    assert!(text.contains("in the Trash. If a file holds a password"));
    let (_, never) = text.split_once("These were never in Git").unwrap();
    assert!(never.ends_with(":\nnew"), "{text}");

    let done = confirmed(&r, &choices).unwrap();
    assert_eq!(copy_of(&done, "new"), b"SECRET=1\n");
    assert_eq!(read(&r, "new"), None);

    // Single lines of one, then the rest.
    r.write("new", "1\n2\n3\n");
    try_do(&r, "new", Area::Unstaged, &["+2"]).unwrap();
    assert_eq!(read(&r, "new").unwrap(), b"1\n3\n");
    try_do(&r, "new", Area::Unstaged, &["+1", "+3"]).unwrap();
    assert_eq!(read(&r, "new"), None);

    // Git knows only its name. Without the entry, it would show as deleted.
    for lines in [&[][..], &["+1"]] {
        r.write("new", "1\n");
        r.git(&["add", "--intent-to-add", "new"]);
        try_do(&r, "new", Area::Unstaged, lines).unwrap();
        assert_eq!(read(&r, "new"), None);
        assert!(r.status().changes.is_empty());
    }
}

#[test]
fn deleted_and_renamed_files_come_back() {
    let r = TestRepo::new("discard-back");
    let text = "1\n2\n3\n4\n5\n6\n";
    r.write("folder/f", text);
    r.write("old", text.replace('1', "one"));
    r.commit_all();
    fs::remove_file(r.repo.join("folder/f")).unwrap();
    fs::remove_dir(r.repo.join("folder")).unwrap();
    assert_eq!(refusal(&r, "folder/f", Area::Unstaged, &["-1"]), Why::Gone);
    let done = try_do(&r, "folder/f", Area::Unstaged, &[]).unwrap();
    assert_eq!(done.copies, []);
    assert_eq!(read(&r, "folder/f").unwrap(), text.as_bytes());

    for is_staged in [true, false] {
        fs::rename(r.repo.join("old"), r.repo.join("new")).unwrap();
        let area = if is_staged {
            r.git(&["add", "--all"]);
            Area::Staged
        } else {
            r.git(&["add", "--intent-to-add", "new"]);
            Area::Unstaged
        };
        assert_eq!(r.change("new").kind(area), Some(Kind::Renamed));
        let done = try_do(&r, "new", area, &[]).unwrap();
        assert_eq!(done.copies.len(), 1);
        assert_eq!(read(&r, "new"), None);
        assert!(read(&r, "old").unwrap().starts_with(b"one\n"));
        assert!(r.status().changes.is_empty());
    }
}

#[test]
fn what_would_be_written_over_stops_it() {
    let r = TestRepo::new("discard-in-the-way");
    r.write(".gitignore", ".env\nfolder\n");
    r.write(".env", "theirs\n");
    r.write("folder/f", "old\n");
    r.git(&["add", "--force", ".gitignore", ".env", "folder/f"]);
    r.git(&["commit", "--quiet", "--message=test"]);
    // Git no longer tracks it and ignores the owner's own.
    r.git(&["rm", "--quiet", "--cached", ".env"]);
    r.write(".env", "SECRET=mine\n");
    assert_eq!(refusal(&r, ".env", Area::Staged, &[]), Why::KeptOnDisk);
    // The same when it is not ignored.
    r.write(".gitignore", "folder\n");
    assert_eq!(refusal(&r, ".env", Area::Staged, &[]), Why::KeptOnDisk);

    fs::remove_file(r.repo.join("folder/f")).unwrap();
    fs::remove_dir(r.repo.join("folder")).unwrap();
    fs::write(r.repo.join("folder"), "mine\n").unwrap();
    assert_eq!(refusal(&r, "folder/f", Area::Unstaged, &[]), Why::InTheWay);
}

#[test]
fn ignored_files_are_never_touched() {
    let r = TestRepo::new("discard-ignored");
    r.write("f", "old\n");
    r.commit_all();
    r.write("f", "mine\n");
    r.write("notes", "mine\n");
    r.write("build/out", "mine\n");
    let diffs = ["f", "notes"].map(|name| seen(&r, name, Area::Unstaged));
    // It is ignored only since it was shown.
    r.write(".gitignore", "notes\nbuild\n");
    let before = everything(&r);
    let stale = confirmed(&r, &[whole(&diffs[1])]).unwrap_err();
    assert_eq!(stale, DiscardError::Stale(named("notes")));
    assert_eq!(everything(&r), before);
    confirmed(&r, &[whole(&diffs[0])]).unwrap();
    assert_eq!(read(&r, "notes").unwrap(), b"mine\n");
    assert_eq!(read(&r, "build/out").unwrap(), b"mine\n");
}

#[test]
fn staged_changes_go_only_when_chosen() {
    let r = TestRepo::new("discard-staged");
    r.write("f", "a\nb\n");
    r.commit_all();
    r.write("f", "a\nX\nb\nY\n");
    r.write("new", "1\n");
    r.git(&["add", "--all"]);
    r.write("f", "a\nX\nb\nY\nZ\n");
    assert_eq!(refusal(&r, "f", Area::Staged, &[]), Why::AlsoUnstaged);
    try_do(&r, "f", Area::Unstaged, &[]).unwrap();
    assert_eq!(read(&r, "f").unwrap(), b"a\nX\nb\nY\n");
    assert_eq!(staged(&r, "f").unwrap(), b"a\nX\nb\nY\n");

    try_do(&r, "f", Area::Staged, &["+X"]).unwrap();
    assert_eq!(read(&r, "f").unwrap(), b"a\nb\nY\n");
    assert_eq!(staged(&r, "f").unwrap(), b"a\nb\nY\n");
    assert_eq!(r.change("f").unstaged, None);
    try_do(&r, "f", Area::Staged, &[]).unwrap();
    try_do(&r, "new", Area::Staged, &[]).unwrap();
    assert_eq!(read(&r, "new"), None);
    assert!(r.status().changes.is_empty());
}

#[test]
fn a_link_is_replaced_and_never_followed() {
    let r = TestRepo::new("discard-link");
    let outside = r.root.join("outside");
    fs::write(&outside, "not yours\n").unwrap();
    symlink("first", r.repo.join("link")).unwrap();
    r.write("f", "old\n");
    r.commit_all();
    for name in ["link", "f"] {
        fs::remove_file(r.repo.join(name)).unwrap();
        symlink(&outside, r.repo.join(name)).unwrap();
    }
    symlink(&outside, r.repo.join("new")).unwrap();
    for name in ["link", "f", "new"] {
        let done = try_do(&r, name, Area::Unstaged, &[]).unwrap();
        let copy: &Path = done.copies[0].copy.as_ref();
        assert_eq!(copy.read_link().unwrap(), outside);
    }
    let link = r.repo.join("link").read_link().unwrap();
    assert_eq!(link, Path::new("first"));
    assert_eq!(read(&r, "f").unwrap(), b"old\n");
    assert!(r.repo.join("new").symlink_metadata().is_err());
    assert_eq!(fs::read(&outside).unwrap(), b"not yours\n");
}

#[test]
fn conflicts_repositories_and_half_finished_merges_are_refused() {
    let r = TestRepo::new("discard-refused");
    r.write("f", "old\n");
    r.write(".gitattributes", "# none\n");
    r.commit_all();
    r.nested("inner");
    assert_eq!(refusal(&r, "inner/", Area::Unstaged, &[]), Why::Submodule);
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write("f", "topic\n");
    r.write("theirs", "topic\n");
    r.git(&["add", "f", "theirs"]);
    r.git(&["commit", "--quiet", "--message=topic"]);
    r.git(&["switch", "--quiet", "main"]);
    r.write("f", "main\n");
    r.git(&["commit", "--quiet", "--all", "--message=main"]);
    assert!(r.try_git(&["merge", "topic"]).is_err());
    let why = refusal(&r, "f", Area::Unstaged, &[]);
    assert_eq!(why, Why::Conflicted);
    let why = refusal(&r, "theirs", Area::Staged, &[]);
    assert_eq!(why, Why::HalfFinished(Operation::Merge));

    // Refused before the owner is asked.
    r.write(".gitattributes", "# mine\n");
    let attributes = seen(&r, ".gitattributes", Area::Unstaged);
    let confirmations = Confirmations::new();
    let refused = ask_to_discard(&r.reader(), &confirmations, &[whole(&attributes)]);
    let (path, why) = (named("f"), Why::AttributesInConflict);
    assert_eq!(refused.unwrap_err(), DiscardError::Cannot { path, why });
}

#[test]
fn the_same_file_twice_and_nothing_are_refused() {
    let r = TestRepo::new("discard-twice");
    r.write("f", "old\n");
    r.commit_all();
    r.write("f", "mine\n");
    let diff = seen(&r, "f", Area::Unstaged);
    let twice = confirmed(&r, &[whole(&diff), whole(&diff)]).unwrap_err();
    let (path, why) = (named("f"), Why::Twice);
    assert_eq!(twice, DiscardError::Cannot { path, why });
    assert_eq!(confirmed(&r, &[]), Err(DiscardError::NothingChosen));
    assert_eq!(read(&r, "f").unwrap(), b"mine\n");
}

#[test]
fn files_left_under_the_name_rook_uses_now_are_found() {
    let r = TestRepo::new("discard-left-now");
    r.write(".gitignore", "build\n");
    r.write("build/mine", "1\n");
    r.write("build/.rook-write-0123456789abcdef", "1\n");
    r.write("build/.rook-discard-fedcba9876543210", "1\n");
    let mut left = leftovers(&r.reader()).unwrap();
    left.sort();
    let expected = [
        "build/.rook-discard-fedcba9876543210",
        "build/.rook-write-0123456789abcdef",
    ];
    assert_eq!(left, expected.map(named));
}

#[test]
fn only_a_plain_file_under_exactly_rooks_name_is_listed() {
    let r = TestRepo::new("discard-left-exact");
    let left = ".rook-write-00000000000000af";
    r.write(left, "1\n");
    for owners in [
        ".rook-discard-notes.md",
        ".rook-write-backup",
        ".rook-write-0123456789abcde",
        ".rook-write-0123456789abcdef0",
        ".rook-write-0123456789ABCDEF",
        ".rook-discard-0123456789abcdeg",
    ] {
        r.write(owners, "mine\n");
    }
    symlink(left, r.repo.join(".rook-write-00000000000000b0")).unwrap();
    assert_eq!(leftovers(&r.reader()).unwrap(), [named(left)]);
}

#[test]
fn a_file_of_a_change_still_under_way_is_not_listed() {
    let r = TestRepo::new("discard-left-under-way");
    let folder = Folder::open(&r.repo, Path::new("")).unwrap();
    let new = New::file(&folder, b"new\n", Mode::AsNew(0o666)).unwrap();
    assert_eq!(leftovers(&r.reader()).unwrap(), []);
    // Ended with its file kept: now it is one that was left.
    drop(new);
    assert_eq!(leftovers(&r.reader()).unwrap().len(), 1);
}

#[test]
fn a_discarded_file_keeps_its_attributes() {
    let r = TestRepo::new("discard-attribute-kept");
    r.write("f", "old\n");
    r.commit_all();
    r.write("f", "mine\n");
    set(&r.repo.join("f"), "user.note", b"mine");

    try_do(&r, "f", Area::Unstaged, &[]).unwrap();
    assert_eq!(read(&r, "f").unwrap(), b"old\n");
    assert_eq!(get(&r.repo.join("f"), "user.note"), Some(b"mine".to_vec()));
}

/// Git's own checkout would lose it too, so this must not stop a discard.
#[test]
fn an_attribute_that_cant_be_kept_stops_no_discard() {
    let r = TestRepo::new("discard-attribute-lost");
    r.write("f", "old\n");
    r.commit_all();
    r.write("f", "mine\n");
    let file = r.repo.join("f");
    set(&file, "user.note", b"mine");
    // A file capability. Only a namespace of its own lets a test set one, and
    // only an administrator can give it to another file.
    let made = Command::new("unshare")
        .args(["--user", "--map-root-user", "setcap", "cap_net_raw+ep"])
        .arg(&file)
        .status()
        .unwrap();
    assert!(made.success());
    assert!(get(&file, "security.capability").is_some());

    try_do(&r, "f", Area::Unstaged, &[]).unwrap();
    assert_eq!(read(&r, "f").unwrap(), b"old\n");
    assert_eq!(get(&file, "security.capability"), None);
    assert_eq!(get(&file, "user.note"), Some(b"mine".to_vec()));
}
