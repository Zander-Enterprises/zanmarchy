//! Staging and unstaging on temporary repositories. Each check compares the
//! exact bytes in the index, and that the working file kept its own.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use super::super::diff::Content;
use super::super::patch::LineKind;
use super::super::status::Change;
use super::super::test_repo::{TestRepo, script};
use super::*;

fn seen(r: &TestRepo, name: &[u8], area: Area) -> FileDiff {
    let name = Name::new(name);
    let status = r.status();
    let change = status.changes.iter().find(|c| c.path == name);
    let change = change.unwrap_or_else(|| panic!("{name:?} is not in {status:?}"));
    let diff = r.reader().diff(change, area).unwrap();
    diff.unwrap_or_else(|| panic!("no {area:?} diff of {name:?}"))
}

/// The places of lines given as `+text` or `-text`. Each must be there once.
fn at(diff: &FileDiff, wanted: &[&str]) -> Vec<LineAt> {
    let hunks: Vec<&[Line]> = match &diff.content {
        _ if wanted.is_empty() => Vec::new(),
        Content::Text { hunks, .. } => hunks.iter().map(|h| h.lines.as_slice()).collect(),
        Content::RawText { lines, .. } => vec![lines],
        other => panic!("no lines: {other:?}"),
    };
    let mut places = Vec::new();
    for wanted in wanted {
        let mut found = Vec::new();
        for (hunk, lines) in hunks.iter().enumerate() {
            for (line, shown) in lines.iter().enumerate() {
                let sign = match shown.kind {
                    LineKind::Context => ' ',
                    LineKind::Added => '+',
                    LineKind::Removed => '-',
                };
                if format!("{sign}{}", String::from_utf8_lossy(&shown.bytes)) == *wanted {
                    found.push(LineAt { hunk, line });
                }
            }
        }
        assert_eq!(found.len(), 1, "{wanted:?} in {diff:?}");
        places.extend(found);
    }
    places
}

fn try_do(r: &TestRepo, name: &str, area: Area, lines: &[&str]) -> Result<(), StageError> {
    let diff = seen(r, name.as_bytes(), area);
    let places = at(&diff, lines);
    let pick = if lines.is_empty() {
        Pick::File
    } else {
        Pick::Lines(&places)
    };
    carry_over(&r.reader(), &diff, pick)
}

/// Without lines, the whole file.
fn stage_these(r: &TestRepo, name: &str, lines: &[&str]) {
    let on_disk = fs::read(r.repo.join(name)).ok();
    try_do(r, name, Area::Unstaged, lines).unwrap();
    assert_eq!(fs::read(r.repo.join(name)).ok(), on_disk);
}

fn unstage_these(r: &TestRepo, name: &str, lines: &[&str]) {
    let on_disk = fs::read(r.repo.join(name)).ok();
    try_do(r, name, Area::Staged, lines).unwrap();
    assert_eq!(fs::read(r.repo.join(name)).ok(), on_disk);
}

/// Every file in the index: its mode, name and content.
fn index(r: &TestRepo) -> Vec<(String, String, String)> {
    let args = Args::new("ls-files").opt("--stage").opt("-z");
    let answer = r.git.read(&r.repo, &args).unwrap().stdout;
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let entries = answer.split('\0').filter(|entry| !entry.is_empty());
    entries
        .map(|entry| {
            let (fields, name) = entry.split_once('\t').unwrap();
            let fields: Vec<&str> = fields.split(' ').collect();
            let blob = r
                .git
                .read(&r.repo, &Args::new("cat-file").opt("blob").name(fields[1]));
            let content = blob.map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
            (
                fields[0].into(),
                name.into(),
                content.unwrap_or_else(|_| fields[1].into()),
            )
        })
        .collect()
}

fn in_index(r: &TestRepo, name: &str) -> Option<String> {
    let found = index(r).into_iter().find(|(_, path, _)| path == name);
    found.map(|(_, _, content)| content)
}

/// The Git folder without its objects, which only ever get more.
fn state(r: &TestRepo) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let objects = r.repo.join(".git/objects");
    let files = r.git_folder().into_iter();
    files
        .filter(|(path, _)| !path.starts_with(&objects))
        .map(|(path, (bytes, _))| (path, bytes))
        .collect()
}

#[test]
fn single_lines_of_a_larger_hunk() {
    let old = "a\nb\nc\nd\ne\n";
    // b and d changed, c gone, X and Y new: all one hunk.
    let new = "a\nB\nX\nD\ne\nY\n";
    let cases: [(&[&str], &str); 9] = [
        (&["+Y"], "a\nb\nc\nd\ne\nY\n"),
        (&["-c"], "a\nb\nd\ne\n"),
        (&["+X"], "a\nb\nc\nd\nX\ne\n"),
        (&["-b", "+B"], "a\nB\nc\nd\ne\n"),
        (&["-d", "+D"], "a\nb\nc\nD\ne\n"),
        (&["-c", "+X"], "a\nb\nX\nd\ne\n"),
        (&["-b"], "a\nc\nd\ne\n"),
        (&["-b", "-c", "-d"], "a\ne\n"),
        (&["-b", "-c", "-d", "+B", "+X", "+D", "+Y"], new),
    ];
    for (lines, expected) in cases {
        let r = TestRepo::new("lines");
        r.write("f", old);
        r.commit_all();
        r.write("f", new);
        stage_these(&r, "f", lines);
        assert_eq!(in_index(&r, "f").unwrap(), expected, "{lines:?}");
        r.git(&["commit", "--quiet", "--message=part"]);
        assert_eq!(in_index(&r, "f").unwrap(), expected, "{lines:?}");
    }
}

#[test]
fn unstaging_lines_is_the_opposite() {
    let old = "a\nb\nc\nd\ne\n";
    let new = "a\nB\nX\nD\ne\nY\n";
    let r = TestRepo::new("opposite");
    r.write("f", old);
    r.commit_all();
    r.write("f", new);
    // What is left staged is the same as if only the rest had been staged.
    let cases: [(&[&str], &str); 5] = [
        (&["+Y"], "a\nB\nX\nD\ne\n"),
        (&["-b", "+B"], "a\nb\nX\nD\ne\nY\n"),
        (&["-c"], "a\nB\nc\nX\nD\ne\nY\n"),
        (&["+X"], "a\nB\nD\ne\nY\n"),
        (&["-b", "-c", "-d", "+B", "+X", "+D", "+Y"], old),
    ];
    for (lines, expected) in cases {
        r.git(&["add", "f"]);
        unstage_these(&r, "f", lines);
        assert_eq!(in_index(&r, "f").unwrap(), expected, "{lines:?}");
    }
    // Some lines, there and back.
    r.git(&["reset", "--quiet"]);
    for lines in [&["-d", "+D"][..], &["+X"], &["-c"]] {
        stage_these(&r, "f", lines);
        assert_ne!(in_index(&r, "f").unwrap(), old);
        unstage_these(&r, "f", lines);
        assert_eq!(in_index(&r, "f").unwrap(), old, "{lines:?}");
    }
}

#[test]
fn a_changed_line_keeps_its_place_among_others() {
    // Per case: the file before and after, the lines chosen, and what the
    // index holds when only those are staged, and when only those are not.
    type Case = (
        &'static str,
        &'static str,
        &'static [&'static str],
        &'static str,
        &'static str,
    );
    let cases: [Case; 4] = [
        ("a\nb\n", "N\nA\nB\n", &["-a", "+A"], "A\nb\n", "a\nN\nB\n"),
        ("a\nb\nc\n", "C\n", &["-c", "+C"], "a\nb\nC\n", "c\n"),
        ("b\nc\nd\n", "D\n", &["-d", "+D"], "b\nc\nD\n", "d\n"),
        // More added than removed: the rest follows the removed one.
        ("a\nb\n", "A\nM\n", &["-a", "+A", "+M"], "A\nM\nb\n", "a\n"),
    ];
    for (old, new, lines, staged, rest) in cases {
        let r = TestRepo::new("place");
        r.write("f", old);
        r.commit_all();
        r.write("f", new);
        stage_these(&r, "f", lines);
        assert_eq!(in_index(&r, "f").unwrap(), staged, "{lines:?}");
        unstage_these(&r, "f", lines);
        assert_eq!(in_index(&r, "f").unwrap(), old, "{lines:?}");
        r.git(&["add", "f"]);
        unstage_these(&r, "f", lines);
        assert_eq!(in_index(&r, "f").unwrap(), rest, "{lines:?}");
    }
}

#[test]
fn a_hunk_goes_to_its_own_place_among_equal_lines() {
    let block = "same\nsame\nsame\nsame\nsame\nsame\nsame\nsame\nsame\nsame\n";
    let r = TestRepo::new("hunk-place");
    r.write("f", format!("{block}{block}{block}"));
    r.commit_all();
    r.write("f", format!("top\n{block}one\n{block}two\n{block}"));
    let diff = seen(&r, b"f", Area::Unstaged);
    carry_over(&r.reader(), &diff, Pick::Hunk(1)).unwrap();
    let expected = format!("{block}one\n{block}{block}");
    assert_eq!(in_index(&r, "f").unwrap(), expected);

    // Seen before the index changed: the places are no longer right.
    let again = carry_over(&r.reader(), &diff, Pick::Hunk(2));
    assert_eq!(again, Err(StageError::Stale));
    assert_eq!(in_index(&r, "f").unwrap(), expected);
}

#[test]
fn the_start_and_the_end_of_a_file() {
    let cases: [(&str, &str, &[&str], &str); 9] = [
        ("a\nb\n", "0\na\nb\n9\n", &["+0"], "0\na\nb\n"),
        ("a\nb\n", "0\na\nb\n9\n", &["+9"], "a\nb\n9\n"),
        ("a\nb\n", "b\n", &["-a"], "b\n"),
        // No final line break, before or after.
        ("a\nb", "a\nb\nc\n", &["+c"], "a\nb\nc\n"),
        ("a\nb\n", "a\nb\nc", &["+c"], "a\nb\nc"),
        ("a\nb", "a", &["-b"], "a\n"),
        ("a\nb\n", "A\nb", &["-a", "+A"], "A\nb\n"),
        ("a\nb", "A\nb\n", &["-a", "+A"], "A\nb"),
        // The added line break is the one the other lines have.
        ("a\r\nb", "a\r\nb\r\nc\r\n", &["+c\r"], "a\r\nb\r\nc\r\n"),
    ];
    for (old, new, lines, expected) in cases {
        let r = TestRepo::new("ends");
        r.write("f", old);
        r.commit_all();
        r.write("f", new);
        stage_these(&r, "f", lines);
        let what = format!("{old:?} to {new:?}, {lines:?}");
        assert_eq!(in_index(&r, "f").unwrap(), expected, "{what}");
        let diff = seen(&r, b"f", Area::Staged);
        carry_over(&r.reader(), &diff, Pick::Hunk(0)).unwrap();
        assert_eq!(in_index(&r, "f").unwrap(), old, "{what}");
    }
}

/// The places of all changed lines that start with this letter, in any case.
fn changed(diff: &FileDiff, letter: u8) -> Vec<LineAt> {
    let Content::Text { hunks, .. } = &diff.content else {
        panic!("no hunks: {diff:?}");
    };
    let is_it = |at: &LineAt| {
        let line = &hunks[at.hunk].lines[at.line];
        line.bytes[0].eq_ignore_ascii_case(&letter)
    };
    changes(hunks).into_iter().filter(is_it).collect()
}

#[test]
fn every_line_ending_is_stored_as_git_add_does() {
    // Per case: attributes, `core.autocrlf`, then the file before, with only
    // `b` changed, and with `d` changed too.
    let cases = [
        (
            "",
            "false",
            [
                "a\r\nb\r\nc\r\nd\r\n",
                "a\r\nB\r\nc\r\nd\r\n",
                "a\r\nB\r\nc\r\nD\r\n",
            ],
        ),
        (
            "",
            "false",
            [
                "a\r\nb\nc\r\nd\n",
                "a\r\nB\r\nc\r\nd\n",
                "a\r\nB\r\nc\r\nD\n",
            ],
        ),
        (
            "",
            "true",
            [
                "a\nb\nc\nd\n",
                "a\r\nB\r\nc\r\nd\r\n",
                "a\r\nB\r\nc\r\nD\r\n",
            ],
        ),
        (
            "",
            "input",
            ["a\nb\nc\nd\n", "a\r\nB\nc\nd\r\n", "a\r\nB\nc\nD\r\n"],
        ),
        (
            "* text eol=crlf\n",
            "false",
            [
                "a\r\nb\r\nc\r\nd\r\n",
                "a\r\nB\r\nc\r\nd\r\n",
                "a\r\nB\r\nc\r\nD\r\n",
            ],
        ),
        (
            "* text eol=crlf\n",
            "false",
            ["a\r\nb\r\nc\r\nd", "a\r\nB\r\nc\r\nd", "a\r\nB\r\nc\r\nD"],
        ),
        (
            "",
            "false",
            ["a\r\nb\r\nc\r\nd", "a\r\nB\r\nc\r\nd", "a\r\nB\r\nc\r\nD"],
        ),
    ];
    for (attributes, autocrlf, [old, part, new]) in cases {
        let what = format!("{attributes:?} {autocrlf} {old:?}");
        let r = TestRepo::new("endings");
        r.global_config(&format!("[core]\n\tautocrlf = {autocrlf}\n"));
        r.write(".gitattributes", attributes);
        r.write("f", old);
        r.commit_all();
        // What Git itself stores for each of the three.
        let committed = in_index(&r, "f").unwrap();
        r.write("f", part);
        r.git(&["add", "f"]);
        let with_part = in_index(&r, "f").unwrap();
        r.write("f", new);
        r.git(&["add", "f"]);
        let whole = in_index(&r, "f").unwrap();
        r.git(&["reset", "--quiet"]);

        for (letter, expected) in [(b'b', &with_part), (b'd', &whole)] {
            let diff = seen(&r, b"f", Area::Unstaged);
            let lines = changed(&diff, letter);
            carry_over(&r.reader(), &diff, Pick::Lines(&lines)).unwrap();
            assert_eq!(in_index(&r, "f").as_ref(), Some(expected), "{what}");
        }
        for (letter, expected) in [(b'd', &with_part), (b'b', &committed)] {
            let diff = seen(&r, b"f", Area::Staged);
            let lines = changed(&diff, letter);
            carry_over(&r.reader(), &diff, Pick::Lines(&lines)).unwrap();
            assert_eq!(in_index(&r, "f").as_ref(), Some(expected), "{what}");
        }
    }
}

#[test]
fn windows_line_endings_stay_as_git_stores_them() {
    let r = TestRepo::new("crlf");
    r.write("raw", "a\r\nb\r\nc\r\n");
    r.commit_all();
    r.write("raw", "a\r\nB\r\nc\r\nd\r\n");
    stage_these(&r, "raw", &["-b\r", "+B\r"]);
    assert_eq!(in_index(&r, "raw").unwrap(), "a\r\nB\r\nc\r\n");

    r.write(".gitattributes", "even text=auto\n");
    r.write("even", "a\r\nb\r\n");
    r.git(&["add", "even"]);
    r.git(&["commit", "--quiet", "--message=even"]);
    r.write("even", "a\r\nb\r\nc\r\nd\r\n");
    stage_these(&r, "even", &["+d"]);
    assert_eq!(in_index(&r, "even").unwrap(), "a\nb\nd\n");
}

#[test]
fn lines_of_an_untracked_file() {
    let r = TestRepo::new("untracked-lines");
    r.write(".gitattributes", "even text=auto\n");
    r.commit_all();
    r.write("f", "a\nb\nc\n");
    r.write("even", "a\r\nb\r\n");
    fs::set_permissions(r.repo.join("f"), fs::Permissions::from_mode(0o755)).unwrap();
    stage_these(&r, "f", &["+b"]);
    stage_these(&r, "even", &["+b\r"]);
    let of = |name: &str| index(&r).into_iter().find(|(_, path, _)| path == name);
    assert_eq!(of("f"), Some(("100755".into(), "f".into(), "b\n".into())));
    assert_eq!(in_index(&r, "even").unwrap(), "b\n");
    // Taking the last line out again leaves the file untracked.
    unstage_these(&r, "f", &["+b"]);
    assert_eq!(in_index(&r, "f"), None);

    // A filter that changes the lines: the places would not be the same.
    r.global_config("[filter \"up\"]\n\tclean = \"sort -r\"\n");
    r.write(".gitattributes", "g filter=up\n");
    r.write("g", "a\nb\n");
    let before = index(&r);
    let refused = try_do(&r, "g", Area::Unstaged, &["+a"]);
    assert_eq!(refused, Err(NoPick::StoredDifferently.into()));
    assert_eq!(index(&r), before);
}

#[test]
fn lines_of_a_deleted_file() {
    let r = TestRepo::new("deleted-lines");
    r.write("f", "a\nb\nc\n");
    r.commit_all();
    fs::remove_file(r.repo.join("f")).unwrap();
    stage_these(&r, "f", &["-b"]);
    assert_eq!(in_index(&r, "f").unwrap(), "a\nc\n");
    stage_these(&r, "f", &["-a", "-c"]);
    assert_eq!(in_index(&r, "f"), None);
    unstage_these(&r, "f", &["-b"]);
    assert_eq!(in_index(&r, "f").unwrap(), "b\n");
}

#[test]
fn whole_files_of_every_kind_there_and_back() {
    let r = TestRepo::new("whole");
    for name in ["edited", "gone", "mode", "becomes-link", "binary"] {
        r.write(name, format!("{name}\n1\n2\n3\n"));
    }
    r.write("bystander", "1\n");
    r.commit_all();
    let committed = index(&r);
    r.write("edited", "other\n");
    fs::remove_file(r.repo.join("gone")).unwrap();
    fs::set_permissions(r.repo.join("mode"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::remove_file(r.repo.join("becomes-link")).unwrap();
    symlink("mode", r.repo.join("becomes-link")).unwrap();
    r.write("binary", b"\0\x01");
    r.write("new", "new\n");
    r.write("empty", "");
    r.write("bystander", "2\n");

    let names = [
        "edited",
        "gone",
        "mode",
        "becomes-link",
        "binary",
        "new",
        "empty",
    ];
    for name in names {
        stage_these(&r, name, &[]);
        let change = r.change(name);
        assert!(change.staged.is_some(), "{change:?}");
        assert_eq!(change.unstaged, None, "{change:?}");
        assert_eq!(r.change("bystander").staged, None);
        unstage_these(&r, name, &[]);
        assert_eq!(index(&r), committed, "{name}");
    }
}

#[test]
fn a_renamed_file_is_unstaged_with_both_names() {
    let r = TestRepo::new("renamed");
    r.write("old", "1\n2\n3\n4\n5\n6\n");
    r.commit_all();
    let committed = index(&r);
    r.git(&["mv", "old", "new"]);
    r.write("new", "1\n2\n3\n4\n5\nsix\n");
    r.git(&["add", "new"]);
    // Its lines alone: the new name stays staged.
    unstage_these(&r, "new", &["-6", "+six"]);
    assert_eq!(in_index(&r, "new").unwrap(), "1\n2\n3\n4\n5\n6\n");
    assert_eq!(in_index(&r, "old"), None);
    unstage_these(&r, "new", &[]);
    assert_eq!(index(&r), committed);
}

#[test]
fn a_renamed_file_is_staged_with_both_names() {
    let text = "1\n2\n3\n4\n5\n6\n";
    let r = TestRepo::new("rename-staged");
    r.write("old", text);
    r.commit_all();
    // The new name is staged already, and then the file changed again.
    r.git(&["mv", "old", "new"]);
    r.write("new", format!("{text}7\n"));
    assert_eq!(r.change("new").staged, Some(Kind::Renamed));
    stage_these(&r, "new", &[]);
    let expected = |r: &TestRepo| {
        assert_eq!(in_index(r, "old"), None);
        assert_eq!(in_index(r, "new").unwrap(), format!("{text}7\n"));
        assert_eq!(index(r).len(), 1);
    };
    expected(&r);

    // Git knows of the new name, but nothing of it is staged.
    let r = TestRepo::new("rename-intended");
    r.write("old", text);
    r.commit_all();
    fs::rename(r.repo.join("old"), r.repo.join("new")).unwrap();
    r.write("new", format!("{text}7\n"));
    r.git(&["add", "--intent-to-add", "new"]);
    let change = r.change("new");
    assert_eq!(
        (change.staged, change.unstaged),
        (None, Some(Kind::Renamed))
    );
    let refused = try_do(&r, "new", Area::Unstaged, &["+7"]);
    assert_eq!(refused, Err(NoPick::Renamed.into()));
    stage_these(&r, "new", &[]);
    expected(&r);
}

#[test]
fn a_deleted_file_whose_folder_became_a_link() {
    let r = TestRepo::new("behind-link");
    r.write("folder/empty", "");
    r.write("folder/binary", b"\0\x01");
    r.write("folder/moved", "1\n2\n3\n4\n5\n6\n");
    r.commit_all();
    fs::rename(r.repo.join("folder"), r.repo.join("other")).unwrap();
    symlink("other", r.repo.join("folder")).unwrap();
    r.git(&["add", "--intent-to-add", "other/moved"]);
    assert_eq!(r.change("other/moved").unstaged, Some(Kind::Renamed));
    for name in ["folder/empty", "folder/binary", "other/moved"] {
        try_do(&r, name, Area::Unstaged, &[]).unwrap();
    }
    let names: Vec<String> = index(&r).into_iter().map(|(_, name, _)| name).collect();
    assert_eq!(names, ["other/moved"]);
}

#[test]
fn staging_runs_only_the_hook_for_a_changed_index() {
    let r = TestRepo::new("stage-hooks");
    r.write("f", "1\n");
    r.commit_all();
    r.write("f", "1\n2\n");
    let ran = r.root.join("ran");
    let body = format!("echo \"${{0##*/}} $GIT_INDEX_FILE\" >> '{}'", ran.display());
    let note = r.script("note", &body);
    for hook in ["post-index-change", "pre-commit", "reference-transaction"] {
        script(&r.repo.join(".git/hooks").join(hook), &body);
    }
    r.config(&format!("[core]\n\tfsmonitor = {}\n", note.display()));
    for (area, lines) in [
        (Area::Unstaged, &["+2"][..]),
        (Area::Staged, &["+2"]),
        (Area::Unstaged, &[]),
        (Area::Staged, &[]),
    ] {
        try_do(&r, "f", area, lines).unwrap();
        // It sees the private index, before that becomes the real one.
        let log = fs::read_to_string(&ran).unwrap();
        for line in log.lines() {
            let on_copy = line.starts_with("post-index-change .git/rook-index-");
            assert!(on_copy, "{line}");
        }
        fs::remove_file(&ran).unwrap();
    }
}

#[test]
fn stage_all_takes_every_kind_of_change_and_leaves_out_what_it_must() {
    let r = TestRepo::new("stage-all");
    let text = "1\n2\n3\n4\n5\n6\n";
    for name in ["edited", "gone", "partly", "becomes-folder", "old"] {
        r.write(name, format!("{name}\n{text}"));
    }
    r.commit_all();
    r.write("edited", "new\n");
    fs::remove_file(r.repo.join("gone")).unwrap();
    r.write("partly", "one\n");
    r.git(&["add", "partly"]);
    r.write("partly", "two\n");
    fs::remove_file(r.repo.join("becomes-folder")).unwrap();
    r.write("becomes-folder/inner", "in\n");
    fs::rename(r.repo.join("old"), r.repo.join("moved")).unwrap();
    r.git(&["add", "--intent-to-add", "moved"]);
    r.write("-n", "odd name\n");
    r.write("folder/.rook-discard-0a", "the owner's old file\n");
    r.nested("nested");

    let mut left_out = stage_all(&r.reader(), &r.status().changes, &[]).unwrap();
    left_out.sort();
    let expected = [&b"folder/.rook-discard-0a"[..], b"nested/"];
    assert_eq!(left_out, expected.map(Name::new));
    let moved = format!("old\n{text}");
    let content = [
        ("-n", "odd name\n"),
        ("becomes-folder/inner", "in\n"),
        ("edited", "new\n"),
        ("moved", moved.as_str()),
        ("partly", "two\n"),
    ];
    let staged = index(&r).into_iter().map(|(_, name, text)| (name, text));
    let expected = content.map(|(name, text)| (name.to_string(), text.to_string()));
    assert_eq!(staged.collect::<Vec<_>>(), expected);
}

#[test]
fn unstage_all_goes_back_to_the_last_commit_only_as_shown() {
    let r = TestRepo::new("unstage-all");
    for name in ["edited", "gone", "partly", "old"] {
        r.write(name, format!("{name}\n1\n2\n3\n4\n5\n6\n"));
    }
    r.commit_all();
    let committed = index(&r);
    r.write("edited", "new\n");
    r.write("added", "added\n");
    fs::remove_file(r.repo.join("gone")).unwrap();
    fs::rename(r.repo.join("old"), r.repo.join("moved")).unwrap();
    r.write("partly", "one\n");
    r.git(&["add", "--all"]);
    r.write("partly", "two\n");

    let shown = r.status().changes;
    r.write("edited", "newer\n");
    let before = state(&r);
    assert_eq!(
        unstage_all(&r.reader(), &shown, &[]),
        Err(StageError::Stale)
    );
    assert_eq!(state(&r), before);

    let left_out = unstage_all(&r.reader(), &r.status().changes, &[]).unwrap();
    assert_eq!(left_out, []);
    assert_eq!(index(&r), committed);
    // The folder keeps what was there.
    assert_eq!(fs::read(r.repo.join("partly")).unwrap(), b"two\n");
    assert_eq!(fs::read(r.repo.join("edited")).unwrap(), b"newer\n");
}

#[test]
fn stage_all_takes_no_file_that_was_not_shown_and_none_in_conflict() {
    let r = TestRepo::new("stage-all-seen");
    r.write("f", "1\n");
    r.commit_all();
    r.write("f", "2\n");
    let shown = r.status().changes;
    r.write("appeared", "secret\n");
    assert_eq!(stage_all(&r.reader(), &shown, &[]), Ok(Vec::new()));
    assert_eq!(in_index(&r, "f").unwrap(), "2\n");
    assert_eq!(in_index(&r, "appeared"), None);

    // One of those shown is another change now.
    r.write("f", "3\n");
    let shown = r.status().changes;
    fs::remove_file(r.repo.join("f")).unwrap();
    let before = state(&r);
    let refused = stage_all(&r.reader(), &shown, &[]);
    assert_eq!(refused, Err(StageError::Stale));
    assert_eq!(state(&r), before);

    let r = TestRepo::new("stage-all-conflict");
    r.write("f", "1\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create=other"]);
    r.write("f", "theirs\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    r.write("f", "ours\n");
    r.commit_all();
    r.try_git(&["merge", "other"]).unwrap_err();
    // An open file that is left out holds nothing up, as long as it is the same.
    let open = [seen(&r, b"f", Area::Unstaged)];
    let left_out = stage_all(&r.reader(), &r.status().changes, &open).unwrap();
    assert_eq!(left_out, [Name::new(b"f")]);
    assert!(r.change("f").conflict.is_some());
}

#[test]
fn stage_all_leaves_out_a_repository_in_the_place_of_a_file() {
    let r = TestRepo::new("stage-all-in-place");
    r.write("place", "1\n");
    r.write("f", "1\n");
    r.commit_all();
    fs::remove_file(r.repo.join("place")).unwrap();
    r.nested("place");
    r.write("f", "2\n");
    let change = r.change("place");
    assert!(change.submodule && change.unstaged == Some(Kind::TypeChanged));
    let left_out = stage_all(&r.reader(), &r.status().changes, &[]).unwrap();
    assert_eq!(left_out, [Name::new(b"place")]);
    assert_eq!(in_index(&r, "place").unwrap(), "1\n");
    assert_eq!(in_index(&r, "f").unwrap(), "2\n");
}

/// What the screen is told before a click is what a click would answer.
#[test]
fn a_diff_says_itself_why_it_can_not_be_picked_from() {
    let r = TestRepo::new("says-why");
    r.write("mode", "1\n");
    r.commit_all();
    fs::set_permissions(r.repo.join("mode"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("mode", r.repo.join("link")).unwrap();
    r.nested("nested");
    r.write("f", "a\n");
    let lines = |why: NoPick| Some(StageError::Cannot(Why::Lines(why)));
    let nested = Some(StageError::Cannot(Why::NestedRepository));
    let cases = [
        ("mode", None, lines(NoPick::NoLines)),
        ("link", None, lines(NoPick::KindChanged)),
        ("nested/", nested, lines(NoPick::NoLines)),
        ("f", None, None),
    ];
    for (name, file, lines) in cases {
        let diff = seen(&r, name.as_bytes(), Area::Unstaged);
        assert_eq!((no_file(&diff), no_lines(&diff)), (file, lines), "{name}");
        let staged = carry_over(&r.reader(), &diff, Pick::File);
        assert_eq!(staged.err(), no_file(&diff), "{name}");
    }
}

#[test]
fn a_changed_mode_is_not_staged_with_a_line() {
    let r = TestRepo::new("mode-and-line");
    r.write("f", "a\n");
    r.commit_all();
    r.write("f", "a\nb\n");
    fs::set_permissions(r.repo.join("f"), fs::Permissions::from_mode(0o755)).unwrap();
    stage_these(&r, "f", &["+b"]);
    let expected = ("100644".to_string(), "f".to_string(), "a\nb\n".to_string());
    assert_eq!(index(&r), [expected]);
}

#[test]
fn odd_file_names_are_only_names() {
    let names: [&[u8]; 7] = [
        b"-n",
        b"--cacheinfo",
        b"*",
        b":(top)x",
        b"line\nbreak,comma",
        b"not-utf8-\xff",
        b"\"quoted\"\\",
    ];
    let r = TestRepo::new("odd-stage-names");
    r.write("other", "1\n");
    for name in names {
        r.write(Name::new(name), "1\n");
    }
    r.commit_all();
    r.write("other", "1\n2\n3\n");
    for name in names {
        r.write(Name::new(name), "1\n2\n3\n");
        for lines in [&["+3"][..], &["+2"]] {
            let diff = seen(&r, name, Area::Unstaged);
            let places = at(&diff, lines);
            carry_over(&r.reader(), &diff, Pick::Lines(&places)).unwrap();
        }
        let diff = seen(&r, name, Area::Staged);
        assert_eq!(diff.change.unstaged, None, "{diff:?}");
        carry_over(&r.reader(), &diff, Pick::File).unwrap();
        let diff = seen(&r, name, Area::Unstaged);
        assert_eq!(diff.change.staged, None, "{diff:?}");
        carry_over(&r.reader(), &diff, Pick::File).unwrap();
        assert_eq!(r.change("other").staged, None);
    }
}

#[test]
fn a_file_is_not_the_folder_that_took_its_name() {
    let r = TestRepo::new("folder-stage");
    r.write("x", "1\n");
    r.commit_all();
    fs::remove_file(r.repo.join("x")).unwrap();
    r.write("x/inner", "1\n");
    // Adding the inner file would also remove `x`, which nobody asked for.
    for lines in [&[] as &[&str], &["+1"]] {
        let refused = try_do(&r, "x/inner", Area::Unstaged, lines);
        assert!(matches!(refused, Err(StageError::Git(_))), "{refused:?}");
        assert_eq!(in_index(&r, "x").unwrap(), "1\n");
    }
    try_do(&r, "x", Area::Unstaged, &[]).unwrap();
    assert!(index(&r).is_empty());
    try_do(&r, "x/inner", Area::Unstaged, &[]).unwrap();
    assert_eq!(in_index(&r, "x/inner").unwrap(), "1\n");
}

#[test]
fn what_cannot_be_done_safely_is_refused_with_a_reason() {
    let r = TestRepo::new("refused");
    r.write("binary", b"\0\x01");
    r.write("mode", "1\n");
    r.write("becomes-link", "1\n");
    symlink("mode", r.repo.join("link")).unwrap();
    r.commit_all();
    r.write("binary", b"\0\x02");
    fs::set_permissions(r.repo.join("mode"), fs::Permissions::from_mode(0o755)).unwrap();
    for name in ["becomes-link", "link"] {
        fs::remove_file(r.repo.join(name)).unwrap();
        symlink("binary", r.repo.join(name)).unwrap();
    }
    r.nested("nested");
    r.write("long", "line\n".repeat(super::super::patch::LINE_LIMIT + 1));
    r.write("f", "a\n");

    let before = state(&r);
    let cases = [
        ("binary", Pick::Hunk(0), Why::Lines(NoPick::NoLines)),
        ("mode", Pick::Hunk(0), Why::Lines(NoPick::NoLines)),
        (
            "becomes-link",
            Pick::Hunk(0),
            Why::Lines(NoPick::KindChanged),
        ),
        ("link", Pick::Hunk(0), Why::Lines(NoPick::KindChanged)),
        ("nested/", Pick::File, Why::NestedRepository),
        ("nested/", Pick::Hunk(0), Why::Lines(NoPick::NoLines)),
        ("long", Pick::Hunk(0), Why::Lines(NoPick::CutOff)),
        ("f", Pick::Lines(&[]), Why::Lines(NoPick::NotAChange)),
        ("f", Pick::Hunk(1), Why::Lines(NoPick::NotAChange)),
        (
            "f",
            Pick::Lines(&[LineAt { hunk: 0, line: 1 }]),
            Why::Lines(NoPick::NotAChange),
        ),
    ];
    for (name, pick, why) in cases {
        let diff = seen(&r, name.as_bytes(), Area::Unstaged);
        let refused = carry_over(&r.reader(), &diff, pick);
        assert_eq!(refused, Err(StageError::Cannot(why)), "{name} {pick:?}");
    }
    assert_eq!(state(&r), before);
}

#[test]
fn a_context_line_is_not_a_change() {
    let r = TestRepo::new("context");
    r.write("f", "a\nb\n");
    r.commit_all();
    r.write("f", "a\nb\nc\n");
    let refused = try_do(&r, "f", Area::Unstaged, &[" a", "+c"]);
    assert_eq!(refused, Err(NoPick::NotAChange.into()));
}

#[test]
fn a_conflicted_file_keeps_its_sides() {
    let r = TestRepo::new("conflict-stage");
    r.write("f", "1\n");
    r.commit_all();
    r.git(&["checkout", "--quiet", "-b", "other"]);
    r.write("f", "theirs\n");
    r.commit_all();
    r.git(&["checkout", "--quiet", "main"]);
    r.write("f", "ours\n");
    r.commit_all();
    r.try_git(&["merge", "other"]).unwrap_err();
    let before = state(&r);
    for pick in [Pick::File, Pick::Hunk(0)] {
        let mut diff = seen(&r, b"f", Area::Unstaged);
        let refused = carry_over(&r.reader(), &diff, pick);
        assert_eq!(refused, Err(StageError::Cannot(Why::Conflicted)));
        // In conflict only since the status was read.
        diff.change = Change {
            conflict: None,
            unstaged: Some(Kind::Modified),
            ..diff.change
        };
        let refused = carry_over(&r.reader(), &diff, pick);
        assert_eq!(refused, Err(StageError::Stale));
    }
    assert_eq!(state(&r), before);
}

#[test]
fn a_submodules_new_commit_is_staged_as_a_whole() {
    let r = TestRepo::new("submodule-stage");
    let folder = r.nested("sub");
    r.git(&["add", "sub"]);
    r.git(&["commit", "--quiet", "--message=with submodule"]);
    let old = in_index(&r, "sub").unwrap();
    let new_commit = ["commit", "--quiet", "--allow-empty", "--message=next"];
    r.try_git_in(&folder, &new_commit).unwrap();
    try_do(&r, "sub", Area::Unstaged, &[]).unwrap();
    assert_ne!(in_index(&r, "sub").unwrap(), old);
    try_do(&r, "sub", Area::Staged, &[]).unwrap();
    assert_eq!(in_index(&r, "sub").unwrap(), old);
}

#[test]
fn a_file_changed_after_it_was_shown_is_not_staged() {
    let r = TestRepo::new("stale");
    r.write("f", "a\n");
    r.commit_all();
    r.write("f", "a\nb\n");
    let diff = seen(&r, b"f", Area::Unstaged);
    r.write("f", "a\nsecret\n");
    let before = state(&r);
    for pick in [Pick::File, Pick::Hunk(0)] {
        let refused = carry_over(&r.reader(), &diff, pick);
        assert_eq!(refused, Err(StageError::Stale));
    }
    assert_eq!(state(&r), before);
}

#[test]
fn a_file_staged_again_after_it_was_shown_is_not_unstaged() {
    let r = TestRepo::new("stale-staged");
    r.write("f", "a\n");
    r.commit_all();
    r.write("f", "a\nb\n");
    r.git(&["add", "f"]);
    let diff = seen(&r, b"f", Area::Staged);
    let lines = at(&diff, &["+b"]);
    r.write("f", "a\nb\nlater\n");
    r.git(&["add", "f"]);
    let before = state(&r);
    for pick in [Pick::File, Pick::Lines(&lines)] {
        let refused = carry_over(&r.reader(), &diff, pick);
        assert_eq!(refused, Err(StageError::Stale));
    }
    assert_eq!(state(&r), before);
}

#[test]
fn a_file_changed_while_git_reads_it_is_not_staged() {
    let r = TestRepo::new("stale-meanwhile");
    r.write("f", "a\n");
    r.write("g", "a\n");
    r.commit_all();
    r.write("f", "a\nb\n");
    r.write("new", "a\nb\n");
    let before = state(&r);
    // The change comes after Rook's first check and before Git's own reading.
    let git =
        r.git_after("case \"$*\" in *update-index*) echo secret >> f; echo secret >> new;; esac");
    let reader = Reader::new(&git, &r.repo);
    for (name, pick) in [
        ("f", Pick::File),
        ("new", Pick::File),
        ("new", Pick::Hunk(0)),
    ] {
        let diff = seen(&r, name.as_bytes(), Area::Unstaged);
        let refused = carry_over(&reader, &diff, pick);
        let is_refused = matches!(
            refused,
            Err(StageError::Stale | StageError::Cannot(Why::Lines(NoPick::StoredDifferently)))
        );
        assert!(is_refused, "{name}: {refused:?}");
    }
    let open = [seen(&r, b"f", Area::Unstaged)];
    let refused = stage_all(&reader, &r.status().changes, &open);
    assert_eq!(refused, Err(StageError::Stale));
    assert_eq!(state(&r), before);
}

#[test]
fn another_gits_lock_is_refused_and_stays() {
    let r = TestRepo::new("stage-lock");
    r.write("f", "a\n");
    r.commit_all();
    r.write("f", "a\nb\n");
    let lock = r.repo.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let before = state(&r);
    for lines in [&[] as &[&str], &["+b"]] {
        let refused = try_do(&r, "f", Area::Unstaged, lines);
        let locked = GitError::IndexLocked(lock.clone());
        assert_eq!(refused, Err(StageError::Git(locked)));
    }
    assert_eq!(state(&r), before);
}

#[test]
fn the_first_file_of_a_new_repository() {
    let r = TestRepo::with_format("first-file", "--object-format=sha256");
    r.write("f", "a\nb\n");
    stage_these(&r, "f", &["+b"]);
    assert_eq!(in_index(&r, "f").unwrap(), "b\n");
    unstage_these(&r, "f", &[]);
    assert!(index(&r).is_empty());
}

#[test]
fn a_hunk_that_does_not_fit_gives_nothing() {
    let line = |kind, bytes: &[u8]| Line {
        kind,
        old: None,
        new: None,
        bytes: bytes.to_vec(),
        no_newline: false,
    };
    let hunk = |old_start, old_lines, lines| Hunk {
        old_start,
        old_lines,
        new_start: 1,
        new_lines: 1,
        lines,
        cut: false,
    };
    let removed = || vec![line(LineKind::Removed, b"b")];
    let fits = [hunk(2, 1, removed())];
    let new = merged(b"a\nb\n", &fits, &changes(&fits));
    assert_eq!(new.as_deref(), Some(&b"a\n"[..]));
    let misfits: [(&[u8], u32); 5] = [
        (b"a\nb\n", 1),
        (b"a\nb\n", 3),
        (b"a\nb\n", 9),
        (b"a\nb\n", 0),
        // The same text, but without its line break.
        (b"a\nb", 2),
    ];
    for (old, start) in misfits {
        let hunks = [hunk(start, 1, removed())];
        assert_eq!(merged(old, &hunks, &changes(&hunks)), None, "{hunks:?}");
    }
}

#[test]
fn stage_all_takes_no_file_of_rooks_own() {
    let r = TestRepo::new("stage-all-own");
    r.write("mine", "1\n");
    r.write("folder/.rook-write-0a", "the owner's old file\n");

    let left_out = stage_all(&r.reader(), &r.status().changes, &[]).unwrap();
    assert_eq!(left_out, [Name::new(b"folder/.rook-write-0a")]);
    let staged: Vec<String> = index(&r).into_iter().map(|(_, name, _)| name).collect();
    assert_eq!(staged, ["mine"]);
}
