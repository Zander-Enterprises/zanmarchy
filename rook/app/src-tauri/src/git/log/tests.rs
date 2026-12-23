//! Reading the history and single commits of temporary repositories.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use super::super::diff::{Content, FILE_LIMIT};
use super::super::patch::LineKind;
use super::super::run::Options;
use super::super::test_repo::TestRepo;
use super::*;

fn named(name: &str) -> Name {
    Name::new(name.as_bytes())
}

fn head(r: &TestRepo) -> String {
    newest(&r.reader(), &Place::Current).unwrap().unwrap()
}

fn first(r: &TestRepo) -> Commit {
    commit(&r.reader(), &head(r)).unwrap()
}

fn paths(commit: &Commit) -> Vec<String> {
    commit.files.iter().map(|f| f.path.shown()).collect()
}

fn diff_of(r: &TestRepo, commit: &Commit, name: &str) -> CommittedDiff {
    let file = commit.files.iter().find(|f| f.path == named(name)).unwrap();
    commit_diff(&r.reader(), commit, file).unwrap().unwrap()
}

/// A clone in `name` that leaves something out.
fn clone(r: &TestRepo, less: &'static str, name: &str) -> PathBuf {
    let args = Args::new("clone")
        .opt("--quiet")
        .opt(less)
        .url(format!("file://{}", r.repo.display()))
        .path(name);
    r.git.change(&r.root, &args).unwrap();
    r.root.join(name)
}

/// `count` commits on `main` from one call: one `git` for each would take
/// minutes.
pub(in crate::git) fn many(r: &TestRepo, count: usize) {
    let mut stream = String::new();
    for n in 0..count {
        let title = format!("number {n}");
        let time = 1_700_000_000 + n;
        write!(
            stream,
            "commit refs/heads/main\ncommitter Test <test@example.com> {time} +0000\ndata {}\n{title}\n",
            title.len()
        )
        .unwrap();
    }
    let file = r.root.join("stream");
    fs::write(&file, stream).unwrap();
    let body = format!("exec git fast-import --quiet < '{}'", file.display());
    let import = r.script("import", &body);
    let run = r
        .git
        .helper("sh", &[import.as_os_str()], &r.repo, Options::default());
    run.unwrap();
}

#[test]
fn no_commits_mean_no_history() {
    let r = TestRepo::new("log-none");
    assert_eq!(newest(&r.reader(), &Place::Current), Ok(None));
    let gone = Place::Local(named("gone"));
    assert_eq!(newest(&r.reader(), &gone), Ok(None));
}

#[test]
fn pages_of_a_long_history_fit_together_while_it_grows() {
    let r = TestRepo::new("log-pages");
    many(&r, 3000);
    let start = head(&r);
    let reader = r.reader();
    let newer = page(&reader, &start, 0, 100).unwrap();
    assert_eq!((newer.commits.len(), newer.more), (100, true));
    assert_eq!(newer.commits[0].title, "number 2999");

    // A commit between two pages neither shifts nor repeats anything.
    r.git(&["commit", "--quiet", "--allow-empty", "--message=late"]);
    let next = page(&reader, &start, 100, 100).unwrap();
    assert_eq!(next.commits[0].title, "number 2899");
    assert_eq!(newer.commits[99].parents, [next.commits[0].id.clone()]);

    let last = page(&reader, &start, 2990, 100).unwrap();
    assert_eq!((last.commits.len(), last.more), (10, false));
    assert_eq!(last.commits[9].parents, Vec::<String>::new());
    let full = page(&reader, &start, 2900, 100).unwrap();
    assert_eq!((full.commits.len(), full.more), (100, false));
    let after = page(&reader, &start, 3000, 100).unwrap();
    assert_eq!(after, Page::default());
    // However many are asked for.
    let most = page(&reader, &start, 0, usize::MAX).unwrap();
    assert_eq!((most.commits.len(), most.more), (PAGE_LIMIT, true));

    // Git itself stops after the page, and one more to know that there is one.
    let printed = r.root.join("printed");
    let git = r.git_after(&format!(
        "case \"$*\" in *' log '*) git \"$@\" > '{0}'; exec cat '{0}';; esac",
        printed.display()
    ));
    page(&Reader::new(&git, &r.repo), &start, 0, 100).unwrap();
    let printed = fs::read_to_string(printed).unwrap();
    assert_eq!(printed.matches("number ").count(), 101);
}

#[test]
fn merges_and_names_are_in_the_history() {
    let r = TestRepo::new("log-merge");
    r.write("f", "1\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    r.write("side", "1\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "main"]);
    r.write("f", "2\n");
    r.commit_all();
    r.git(&["merge", "--quiet", "--no-edit", "topic"]);
    r.git(&["tag", "a,b"]);
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    r.git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ]);
    // None of these settings may change what is read.
    r.config("[log]\n\tshowSignature = true\n\tdecorate = no\n");
    r.config("[log]\n\texcludeDecoration = refs/tags/\n");

    let found = page(&r.reader(), &head(&r), 0, 10).unwrap();
    assert_eq!(found.commits.len(), 4);
    let merge = &found.commits[0];
    assert_eq!(merge.title, "Merge branch 'topic'");
    assert_eq!(merge.parents.len(), 2);
    let marks = [
        Mark::Head,
        Mark::Local(named("main")),
        Mark::Tag(named("a,b")),
        Mark::Remote(named("origin/main")),
    ];
    assert_eq!(merge.marks.len(), marks.len(), "{:?}", merge.marks);
    for mark in marks {
        assert!(merge.marks.contains(&mark), "{mark:?}");
    }
    assert!(!merge.is_cut_off);
    assert_eq!(merge.author.email, "test@example.com");
    assert!(merge.time.is_some());

    // Compared with the first parent: what the merge brought in.
    assert_eq!(paths(&first(&r)), ["side"]);
}

#[test]
fn text_from_others_is_only_ever_plain_text() {
    let r = TestRepo::new("log-hostile");
    r.git(&[
        "commit",
        "--quiet",
        "--allow-empty",
        "--author=E\u{202e}vil <a\u{1b}[31m@example.com>",
        "--message=ti\u{1b}[2Jtle\n\nbo\u{202e}dy\ttab\nlast",
    ]);
    let seen = first(&r);
    assert_eq!(seen.entry.author.name, "E\\u{202e}vil");
    assert_eq!(seen.entry.author.email, "a\\u{1b}[31m@example.com");
    assert_eq!(seen.entry.title, "ti\\u{1b}[2Jtle");
    let message = "ti\\u{1b}[2Jtle\n\nbo\\u{202e}dy\ttab\nlast";
    assert_eq!(seen.message, message);
    assert!(!seen.message_is_cut);
    // Only ids: these would mean another commit later, or are options.
    for id in ["HEAD", "main", "--all", "", "abc123"] {
        assert!(page(&r.reader(), id, 0, 1).is_err(), "{id}");
        assert!(commit(&r.reader(), id).is_err(), "{id}");
    }
}

#[test]
fn a_long_message_is_cut() {
    let (whole, is_cut) = message("x".repeat(MESSAGE_LIMIT).as_bytes());
    assert_eq!((whole.len(), is_cut), (MESSAGE_LIMIT, false));
    let (part, is_cut) = message("x".repeat(MESSAGE_LIMIT + 1).as_bytes());
    assert_eq!((part.len(), is_cut), (MESSAGE_LIMIT, true));

    // Longer than Rook reads at all.
    let r = TestRepo::new("log-long");
    let file = r.root.join("text");
    fs::write(&file, format!("title\n\n{}", "word\n".repeat(600_000))).unwrap();
    let args = Args::new("commit")
        .opt("--quiet")
        .opt("--allow-empty")
        .opt_value("--file", &file);
    r.git.change(&r.repo, &args).unwrap();
    let seen = first(&r);
    assert_eq!(seen.entry.title, "title");
    assert!(seen.message_is_cut && seen.message.len() <= MESSAGE_LIMIT);
}

#[test]
fn a_page_that_is_too_large_ends_early_but_never_stays_empty() {
    let record = |id: &str| format!("{id}\0\0n\0e\01\0\0title\0");
    let raw = [record("aa"), record("bb")].concat();
    let whole = parse_page(raw.as_bytes(), false, 10).unwrap();
    assert_eq!((whole.commits.len(), whole.more), (2, false));
    let part = &raw.as_bytes()[..record("aa").len() + 4];
    let cut = parse_page(part, true, 10).unwrap();
    assert_eq!((cut.commits.len(), cut.more), (1, true));
    assert!(parse_page(part, false, 10).is_err());
    assert!(parse_page(b"aa\0", true, 10).is_err());
}

#[test]
fn a_commit_has_its_files_and_their_diffs() {
    let r = TestRepo::new("log-files");
    r.write("changed", "1\n2\n3\n");
    r.write("old", "a\nb\nc\nd\n");
    r.write("gone", "1\n");
    r.commit_all();
    // The first one has no parent, so all its files are new.
    let root = first(&r);
    assert_eq!(paths(&root), ["changed", "gone", "old"]);
    assert!(root.files.iter().all(|f| f.kind == Kind::Added));
    let Content::Text { hunks, .. } = diff_of(&r, &root, "changed").content else {
        panic!("not text");
    };
    assert!(hunks[0].lines.iter().all(|l| l.kind == LineKind::Added));

    r.write("changed", "1\nTWO\n3\n");
    r.git(&["mv", "old", "renamed"]);
    r.git(&["rm", "--quiet", "gone"]);
    r.write("binary", b"\0\x01\x02");
    r.write(
        "large",
        "x".repeat(usize::try_from(FILE_LIMIT).unwrap() + 1),
    );
    r.nested("module");
    r.commit_all();
    // What is on the disk now does not matter.
    r.write("changed", "later\n");
    let seen = first(&r);
    let kinds: Vec<(String, Kind)> = seen
        .files
        .iter()
        .map(|f| (f.path.shown(), f.kind))
        .collect();
    let expected = [
        ("binary", Kind::Added),
        ("changed", Kind::Modified),
        ("gone", Kind::Deleted),
        ("large", Kind::Added),
        ("module", Kind::Added),
        ("renamed", Kind::Renamed),
    ];
    assert_eq!(kinds, expected.map(|(name, kind)| (name.to_string(), kind)));
    assert_eq!(seen.total, 6);

    let Content::Text { hunks, .. } = diff_of(&r, &seen, "changed").content else {
        panic!("not text");
    };
    let changed: Vec<&[u8]> = hunks[0]
        .lines
        .iter()
        .filter(|l| l.kind != LineKind::Context)
        .map(|l| l.bytes.as_slice())
        .collect();
    assert_eq!(changed, [&b"2"[..], &b"TWO"[..]]);
    assert_eq!(diff_of(&r, &seen, "renamed").from, Some(named("old")));
    let content = |name| diff_of(&r, &seen, name).content;
    assert!(matches!(content("binary"), Content::Binary(_)));
    assert!(matches!(content("large"), Content::TooLarge(_)));
    let module = content("module");
    let Content::Submodule { old, new } = &module else {
        panic!("{module:?}");
    };
    assert!(old.is_none() && new.is_some());
}

/// `log.showSignature` would start `gpg` once for each signed commit.
#[test]
fn reading_the_history_checks_no_signatures() {
    let r = TestRepo::new("log-signed");
    let ran = r.root.join("ran");
    let gpg = r.script(
        "gpg",
        &format!(
            "echo > '{}'\ncat > /dev/null\nprintf '\\n[GNUPG:] SIG_CREATED D\\n' >&2\n\
             printf -- '-----BEGIN PGP SIGNATURE-----\\n\\nx\\n-----END PGP SIGNATURE-----\\n'",
            ran.display()
        ),
    );
    r.global_config(&format!(
        "[gpg]\n\tprogram = {}\n[log]\n\tshowSignature = true\n",
        gpg.display()
    ));
    r.git(&[
        "commit",
        "--quiet",
        "--allow-empty",
        "--gpg-sign=key",
        "--message=test",
    ]);
    fs::remove_file(&ran).unwrap();
    assert_eq!(
        page(&r.reader(), &head(&r), 0, 10).unwrap().commits.len(),
        1
    );
    assert_eq!(first(&r).entry.title, "test");
    assert!(!ran.exists());
}

/// The history shows commits as they were made.
#[test]
fn a_replaced_commit_is_shown_as_it_was() {
    let r = TestRepo::new("log-replace");
    r.write("f", "1\n");
    r.commit_all();
    let id = head(&r);
    r.git(&["commit", "--quiet", "--allow-empty", "--message=other"]);
    r.git(&["replace", "HEAD~1", "HEAD"]);
    assert_eq!(commit(&r.reader(), &id).unwrap().entry.title, "test");
}

#[test]
fn a_shallow_copy_says_where_it_ends() {
    let r = TestRepo::new("log-shallow");
    for text in ["1\n", "2\n", "3\n"] {
        r.write("f", text);
        r.commit_all();
    }
    let path = clone(&r, "--depth=2", "shallow");
    let reader = Reader::new(&r.git, &path);
    let found = page(&reader, &head(&r), 0, 10).unwrap();
    let ends: Vec<bool> = found.commits.iter().map(|c| c.is_cut_off).collect();
    assert_eq!(ends, [false, true]);
    // Not "everything is new": nobody here knows what it changed.
    let last = commit(&reader, &found.commits[1].id).unwrap();
    assert!(last.entry.is_cut_off && last.files.is_empty());
}

#[test]
fn a_partial_clone_lists_files_and_fetches_nothing() {
    let r = TestRepo::new("log-partial");
    for text in ["1\n", "2\n", "3\n"] {
        r.write("f", text);
        r.commit_all();
    }
    r.config("[uploadpack]\n\tallowFilter = true\n");
    let path = clone(&r, "--filter=blob:none", "partial");
    let reader = Reader::new(&r.git, &path);
    let found = page(&reader, &head(&r), 0, 10).unwrap();
    let older = commit(&reader, &found.commits[1].id).unwrap();
    assert_eq!(paths(&older), ["f"]);
    // Twice: a fetch the first time would make the second one work.
    for _ in 0..2 {
        assert!(commit_diff(&reader, &older, &older.files[0]).is_err());
    }
}
