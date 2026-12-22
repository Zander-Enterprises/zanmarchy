//! Listing, creating and deleting branches on temporary repositories.

use std::time::Instant;

use super::super::confirm::Refused;
use super::super::switch::{SwitchError, switch};
use super::super::test_repo::{TestRepo, script, wait_for};
use super::*;

const ORIGIN: &str =
    "[remote \"origin\"]\n\turl = /nowhere\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n";

/// `main` with one commit, and `topic` with two more.
fn with_topic(name: &str) -> TestRepo {
    let r = TestRepo::new(name);
    r.write("f", "1\n");
    r.commit_all();
    r.git(&["switch", "--quiet", "--create", "topic"]);
    commits(&r, 2);
    r.git(&["switch", "--quiet", "main"]);
    r
}

fn commits(r: &TestRepo, count: usize) {
    for _ in 0..count {
        r.git(&["commit", "--quiet", "--allow-empty", "--message=more"]);
    }
}

fn named(name: &str) -> Name {
    Name::new(name.as_bytes())
}

fn at(r: &TestRepo, name: &str) -> Option<String> {
    commit_at(&r.reader(), &whole_local(&named(name))).unwrap()
}

fn all(r: &TestRepo) -> Vec<Branch> {
    let found = branches(&r.reader(), Some("main")).unwrap();
    assert!(!found.more);
    found.branches
}

fn one(r: &TestRepo, name: &str) -> Branch {
    let found = all(r).into_iter().find(|b| b.name == named(name));
    found.unwrap_or_else(|| panic!("{name} is not listed"))
}

/// Asks and deletes at once.
fn delete_now(r: &TestRepo, name: &str) -> Result<Deleted, BranchError> {
    let confirmations = Confirmations::new();
    let asked = ask_to_delete(&r.reader(), &confirmations, &named(name))?;
    let token = Some(asked.question.token.as_str());
    delete(&r.reader(), &confirmations, token, &named(name))
}

/// A refusal to ask, and proof that the branch is still there.
fn refusal(r: &TestRepo, name: &str) -> BranchError {
    let before = at(r, name);
    let refused = ask_to_delete(&r.reader(), &Confirmations::new(), &named(name));
    assert_eq!(at(r, name), before);
    refused.unwrap_err()
}

fn count(r: &TestRepo) -> u64 {
    let asked = ask_to_delete(&r.reader(), &Confirmations::new(), &named("topic"));
    asked.unwrap().only_here
}

#[test]
fn the_list_says_what_each_branch_is() {
    let r = with_topic("branch-list");
    r.config(ORIGIN);
    r.git(&["update-ref", "refs/remotes/origin/topic", "topic~1"]);
    r.git(&["update-ref", "refs/remotes/origin/old", "main"]);
    r.git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/topic",
    ]);
    r.git(&[
        "branch",
        "--quiet",
        "--set-upstream-to=origin/topic",
        "topic",
    ]);
    r.git(&["branch", "--quiet", "--track", "old", "origin/old"]);
    r.git(&["update-ref", "-d", "refs/remotes/origin/old"]);
    r.git(&["worktree", "add", "--quiet", "../linked", "old"]);

    let names: Vec<String> = all(&r).iter().map(|b| b.name.shown()).collect();
    assert_eq!(names, ["main", "old", "topic", "origin/topic"]);

    let main = one(&r, "main");
    assert!(main.is_current && main.is_default && !main.is_remote);
    assert_eq!((main.title.as_str(), main.open_in), ("test", None));
    assert_eq!(Some(main.commit), at(&r, "main"));
    assert!(main.time.is_some());

    let topic = one(&r, "topic");
    assert!(!topic.is_current && !topic.is_default);
    let upstream = topic.upstream.unwrap();
    assert_eq!(upstream.name, named("origin/topic"));
    let distance = Distance {
        ahead: 1,
        behind: 0,
    };
    assert_eq!(upstream.standing, Standing::Known(distance));

    // Its upstream is gone, and another working folder has it open.
    let old = one(&r, "old");
    assert_eq!(old.upstream.unwrap().standing, Standing::Gone);
    let folder = r.root.join("linked").canonicalize().unwrap();
    let folder = Name::new(folder.as_os_str().as_encoded_bytes());
    assert_eq!(old.open_in, Some(folder));
    assert!(one(&r, "origin/topic").is_remote);

    // When counting takes too long, the list comes without it.
    let git = r.git_after("case \"$*\" in *upstream:track*) exec sleep 60;; esac");
    let reader = Reader::new(&git, &r.repo);
    let found = branches_within(Duration::from_secs(5), &reader, Some("main")).unwrap();
    let topic = found.branches.iter().find(|b| b.name == named("topic"));
    let upstream = topic.unwrap().upstream.as_ref().unwrap();
    assert_eq!(upstream.name, named("origin/topic"));
    assert_eq!(upstream.standing, Standing::NotKnown);
}

#[test]
fn no_commits_mean_no_branches() {
    let r = TestRepo::new("branch-none");
    assert_eq!(all(&r), []);
    let made = create(&r.reader(), "topic", &Place::Current);
    assert_eq!(made, Err(BranchError::NoCommits));
}

#[test]
fn a_long_list_is_cut_and_says_so() {
    let line = |name: &str| format!("refs/heads/{name}\0aa\0 \0\0\0\0\01\0title\0\n");
    let raw = [line("a"), line("b"), line("c")].concat();
    let names = |found: &Branches| -> Vec<String> {
        found.branches.iter().map(|b| b.name.shown()).collect()
    };
    let whole = parse(raw.as_bytes(), false, None, 3).unwrap();
    assert_eq!((names(&whole).len(), whole.more), (3, false));
    let limited = parse(raw.as_bytes(), false, None, 2).unwrap();
    assert_eq!(names(&limited), ["a", "b"]);
    assert!(limited.more);
    // Git's answer was longer than Rook reads, and ends inside a name.
    let part = &raw.as_bytes()[..line("a").len() + 12];
    let cut = parse(part, true, None, 3).unwrap();
    assert_eq!(names(&cut), ["a"]);
    assert!(cut.more);
    assert!(parse(part, false, None, 3).is_err());
}

#[test]
fn titles_and_names_are_only_ever_plain_text() {
    let r = TestRepo::new("branch-hostile");
    r.git(&[
        "commit",
        "--quiet",
        "--allow-empty",
        "--message=a\u{1b}[31m\u{202e}b",
    ]);
    r.git(&["update-ref", "refs/heads/x\u{202e}y", "HEAD"]);
    let found = one(&r, "x\u{202e}y");
    assert_eq!(found.name.shown(), "x\\u{202e}y");
    assert_eq!(found.title, "a\\u{1b}[31m\\u{202e}b");
    let long = title_of("x".repeat(TITLE_LIMIT + 1).as_bytes());
    assert_eq!(long.chars().count(), TITLE_LIMIT + 1);
    assert!(long.ends_with('…'));
}

#[test]
fn a_branch_starts_where_it_was_told_to() {
    let r = with_topic("branch-create");
    r.config(ORIGIN);
    r.git(&["update-ref", "refs/remotes/origin/far", "topic~1"]);
    // Tags with the names of the branch and of a whole ref.
    r.git(&["tag", "topic", "main"]);
    r.git(&["tag", "refs/heads/gone", "main"]);
    let reader = r.reader();

    create(&reader, "here", &Place::Current).unwrap();
    assert_eq!(at(&r, "here"), at(&r, "main"));
    create(&reader, "there", &Place::Local(named("topic"))).unwrap();
    assert_eq!(at(&r, "there"), at(&r, "topic"));
    assert_ne!(at(&r, "there"), at(&r, "main"));
    // Only a branch of the same name follows the remote one.
    let far = Place::Remote(named("origin/far"));
    create(&reader, "far", &far).unwrap();
    create(&reader, "mine", &far).unwrap();
    assert_eq!(at(&r, "far"), at(&r, "mine"));
    assert_eq!(one(&r, "far").upstream.unwrap().name, named("origin/far"));
    assert_eq!(one(&r, "mine").upstream, None);
    // It never switches.
    assert!(one(&r, "main").is_current);

    let gone = create(&reader, "new", &Place::Local(named("gone")));
    assert_eq!(gone, Err(BranchError::NoSuchBranch));
    // A name in use is refused, and its branch stays where it is.
    let before = at(&r, "topic");
    assert!(create(&reader, "topic", &Place::Current).is_err());
    assert_eq!(at(&r, "topic"), before);
}

#[test]
fn bad_names_are_refused() {
    let r = with_topic("branch-names");
    // So that `@{-1}` is `topic`.
    r.git(&["switch", "--quiet", "topic"]);
    r.git(&["switch", "--quiet", "main"]);
    let before = all(&r).len();
    let bad = [
        "",
        "-d",
        "--force",
        "+x",
        "a b",
        "a..b",
        "a.lock",
        "a/",
        ".a",
        "a~1",
        "a^",
        "a:b",
        "a*",
        "a?",
        "a[b",
        "a\\b",
        "a\nb",
        "a\0b",
        "a\u{202e}b",
        "@",
        "HEAD",
        "@{-1}",
    ];
    for name in bad {
        let made = create(&r.reader(), name, &Place::Current);
        assert_eq!(made, Err(BranchError::BadName), "{name:?}");
    }
    assert_eq!(all(&r).len(), before);
    for name in ["ordner/größe", "it's", "a,b"] {
        create(&r.reader(), name, &Place::Current).unwrap();
        assert!(at(&r, name).is_some(), "{name}");
    }
}

#[test]
fn nothing_is_deleted_without_a_fresh_confirmation() {
    let r = with_topic("branch-confirm");
    let reader = r.reader();
    let topic = named("topic");
    let confirmations = Confirmations::new();
    let ask = |name: &Name| ask_to_delete(&reader, &confirmations, name).unwrap();
    let with = |token: &str| delete(&reader, &confirmations, Some(token), &topic);
    let refused = |why| Err(BranchError::Git(GitError::Refused(why)));

    let without = delete(&reader, &confirmations, None, &topic);
    assert_eq!(without, refused(Refused::NotConfirmed));
    assert_eq!(with("made up"), refused(Refused::Unknown));
    // One that was given for another branch.
    r.git(&["branch", "other"]);
    let other = ask(&named("other")).question.token;
    assert_eq!(with(&other), refused(Refused::OtherAction));

    // A new commit makes it void, and so does another last commit, although
    // just as many are only there.
    r.git(&["switch", "--quiet", "topic"]);
    for words in [
        ["commit", "--quiet", "--allow-empty", "--message=new"],
        ["commit", "--amend", "--allow-empty", "--message=changed"],
    ] {
        r.git(&["switch", "--quiet", "main"]);
        let asked = ask(&topic);
        r.git(&["switch", "--quiet", "topic"]);
        r.git(&words);
        r.git(&["switch", "--quiet", "main"]);
        let is_amended = words[1] == "--amend";
        assert_eq!(count(&r) == asked.only_here, is_amended);
        let old = asked.question.token;
        assert_eq!(with(&old), refused(Refused::StateChanged), "{words:?}");
    }
    r.git(&["branch", "--quiet", "--force", "topic", "topic~2"]);

    // So does the loss of the only other branch with its commits.
    r.git(&["branch", "copy", "topic"]);
    let asked = ask(&topic);
    assert_eq!(asked.only_here, 0);
    r.git(&["update-ref", "-d", "refs/heads/copy"]);
    let old = asked.question.token;
    assert_eq!(with(&old), refused(Refused::StateChanged));

    // And another working folder that opened it.
    let old = ask(&topic).question.token;
    r.git(&["worktree", "add", "--quiet", "../linked", "topic"]);
    assert_eq!(with(&old), refused(Refused::StateChanged));
    r.git(&["worktree", "remove", "../linked"]);

    assert!(at(&r, "topic").is_some());
    let asked = ask(&topic);
    let token = asked.question.token;
    assert_eq!(with(&token).unwrap().commit, asked.commit);
    assert_eq!(at(&r, "topic"), None);
    // It counts once.
    r.git(&["branch", "topic", "main"]);
    assert_eq!(with(&token), refused(Refused::Unknown));
    assert!(at(&r, "topic").is_some());
}

/// Git compares the commit itself, for a change after Rook's last look.
#[test]
fn a_commit_in_the_last_moment_saves_the_branch() {
    let r = with_topic("branch-race");
    let git = r.git_after(
        "case \"$*\" in *update-ref*) git update-ref refs/heads/topic main || exit;; esac",
    );
    let reader = Reader::new(&git, &r.repo);
    let confirmations = Confirmations::new();
    let topic = named("topic");
    let asked = ask_to_delete(&reader, &confirmations, &topic).unwrap();
    let token = Some(asked.question.token.as_str());
    assert!(delete(&reader, &confirmations, token, &topic).is_err());
    assert_eq!(at(&r, "topic"), at(&r, "main"));
}

#[test]
fn the_question_counts_what_would_be_lost() {
    let r = with_topic("branch-count");
    let asked = ask_to_delete(&r.reader(), &Confirmations::new(), &named("topic")).unwrap();
    assert_eq!(asked.only_here, 2);
    let shown = asked.question.description;
    assert!(shown.contains("2 commits are only there"), "{shown}");
    assert!(shown.contains(&asked.commit), "{shown}");
    assert!(shown.contains("not its upstream or its description"));

    // Each of these keeps commits. A tag of the same name is not the branch.
    r.git(&["tag", "topic", "topic~1"]);
    assert_eq!(count(&r), 1);
    r.git(&[
        "update-ref",
        "refs/remotes/origin/topic",
        "refs/heads/topic",
    ]);
    assert_eq!(count(&r), 0);
    r.git(&["update-ref", "-d", "refs/remotes/origin/topic"]);
    r.git(&["branch", "topics", "refs/heads/topic"]);
    assert_eq!(count(&r), 0);
    r.git(&["update-ref", "-d", "refs/heads/topics"]);
    assert_eq!(count(&r), 1);

    // The stash does not count as a place that keeps them.
    r.git(&["update-ref", "refs/stash", "refs/heads/topic"]);
    assert_eq!(count(&r), 1);
}

/// Both can pretend that a commit is merged.
#[test]
fn replaced_and_grafted_commits_do_not_hide_a_loss() {
    let r = with_topic("branch-replace");
    // Its own message: the same one could make it the same commit as topic's.
    r.git(&["commit", "--quiet", "--allow-empty", "--message=main"]);
    r.git(&["replace", "--graft", "main", "topic"]);
    assert_eq!(count(&r), 2);
    r.git(&["replace", "--delete", "main"]);
    let id = |name| at(&r, name).unwrap();
    let graft = format!("{} {}\n", id("main"), id("topic"));
    r.write(".git/info/grafts", graft);
    assert_eq!(count(&r), 2);
}

#[test]
fn branches_in_use_are_not_deleted() {
    let r = with_topic("branch-in-use");
    r.git(&["switch", "--quiet", "topic"]);
    assert_eq!(refusal(&r, "topic"), BranchError::Current);
    assert_eq!(refusal(&r, "main"), BranchError::Default);
    assert_eq!(refusal(&r, "gone"), BranchError::NoSuchBranch);

    r.git(&["branch", "linked"]);
    r.git(&["worktree", "add", "--quiet", "../linked", "linked"]);
    let refused = refusal(&r, "linked");
    let is_open = matches!(refused, BranchError::OpenElsewhere(_));
    assert!(is_open, "{refused:?}");
    // Asked from there, the one that the main folder has open.
    let linked = r.root.join("linked");
    let there = Reader::new(&r.git, &linked);
    let refused = ask_to_delete(&there, &Confirmations::new(), &named("topic")).unwrap_err();
    let folder = r.repo.canonicalize().unwrap();
    let folder = Name::new(folder.as_os_str().as_encoded_bytes());
    assert_eq!(refused, BranchError::OpenElsewhere(folder));

    // Another name for a branch, and the branch that it leads to.
    r.git(&["branch", "real"]);
    r.git(&["symbolic-ref", "refs/heads/alias", "refs/heads/real"]);
    let alias = BranchError::PointedAtBy(named("refs/heads/alias"));
    assert_eq!(refusal(&r, "real"), alias);
    let real = BranchError::PointsTo(named("refs/heads/real"));
    assert_eq!(refusal(&r, "alias"), real);
}

/// HEAD is on no branch then, but the end of the rebase needs it.
#[test]
fn a_branch_in_a_rebase_or_bisect_is_not_deleted() {
    let r = TestRepo::new("branch-rebase");
    r.write("f", "1\n");
    r.commit_all();
    r.git(&["branch", "topic"]);
    r.write("f", "2\n");
    r.commit_all();
    r.git(&["worktree", "add", "--quiet", "../linked", "topic"]);
    let linked = r.root.join("linked");
    fs::write(linked.join("f"), "3\n").unwrap();
    let there = |words: &[&'static str]| r.try_git_in(&linked, words);
    there(&["commit", "--quiet", "--all", "--message=topic"]).unwrap();
    // With only one commit to look at, a bisect would end at once.
    for _ in 0..3 {
        there(&["commit", "--quiet", "--allow-empty", "--message=more"]).unwrap();
    }
    // Git's own list of worktrees says that nobody has it open.
    let is_kept = |operation: &str| {
        let refused = refusal(&r, "topic");
        assert_eq!(refused, BranchError::InAnOperation, "{operation}");
        let switched = switch(&r.reader(), &named("topic"));
        assert_eq!(switched, Err(SwitchError::Branch(refused)), "{operation}");
    };
    for backend in ["--merge", "--apply"] {
        assert!(there(&["rebase", backend, "main"]).is_err());
        is_kept(backend);
        there(&["rebase", "--abort"]).unwrap();
    }
    there(&["bisect", "start", "topic", "main~1"]).unwrap();
    is_kept("bisect");
}

#[test]
fn the_default_branch_of_any_remote_stays() {
    let r = with_topic("branch-default");
    // Neither remote answers. One said earlier what its default branch is.
    r.config(ORIGIN);
    r.config("[remote \"other\"]\n\turl = /nowhere\n");
    r.git(&["update-ref", "refs/remotes/other/topic", "topic"]);
    r.git(&[
        "symbolic-ref",
        "refs/remotes/other/HEAD",
        "refs/remotes/other/topic",
    ]);
    assert_eq!(refusal(&r, "topic"), BranchError::Default);
    // Not known for `origin`, so both usual names count.
    r.git(&["branch", "master"]);
    assert_eq!(refusal(&r, "master"), BranchError::Default);
    r.git(&["branch", "free"]);
    delete_now(&r, "free").unwrap();
}

/// `ssh` never answers here, and notes which server it was started for.
#[test]
fn remotes_are_asked_side_by_side_and_the_owner_can_stop_that() {
    let mut r = with_topic("branch-slow");
    let bin = r.stand_ins();
    let mut asked = Vec::new();
    let mut body = String::new();
    for name in ["one", "two"] {
        r.config(&format!(
            "[remote \"{name}\"]\n\turl = ssh://{name}.example/x\n"
        ));
        let file = r.root.join(name);
        body += &format!(
            "case \"$*\" in *{name}.example*) echo > '{}';; esac\n",
            file.display()
        );
        asked.push(file);
    }
    script(&bin.join("ssh"), &format!("{body}exec sleep 60"));

    let cancel = Cancel::new();
    let result = std::thread::scope(|scope| {
        let reader = r.reader().cancel(&cancel);
        let running =
            scope.spawn(move || ask_to_delete(&reader, &Confirmations::new(), &named("topic")));
        // Both at the same time: neither ends before the stop.
        let start = Instant::now();
        asked.iter().for_each(|file| wait_for(file));
        assert!(start.elapsed() < ASK_LIMIT);
        cancel.cancel();
        running.join().unwrap()
    });
    let stopped = BranchError::Git(GitError::Cancelled);
    assert_eq!(result.unwrap_err(), stopped);
}

#[test]
fn only_the_local_branch_goes_and_it_can_come_back() {
    let r = with_topic("branch-delete");
    r.config(ORIGIN);
    r.git(&["update-ref", "refs/remotes/origin/it's", "topic"]);
    r.git(&["branch", "--quiet", "--track", "it's", "origin/it's"]);
    r.git(&["tag", "it's", "main"]);
    let commit = at(&r, "it's").unwrap();
    let past = r.repo.join(".git/logs/refs/heads/it's");
    assert!(past.exists());

    let deleted = delete_now(&r, "it's").unwrap();
    assert_eq!(deleted.commit, commit);
    assert!(deleted.about.contains("Until Git cleans up"));
    // Git's record of where it was goes too, so only the command is left.
    assert!(!past.exists());
    assert_eq!(at(&r, "it's"), None);
    let still = |whole| commit_at(&r.reader(), &named(whole)).unwrap();
    assert!(still("refs/tags/it's").is_some());
    assert_eq!(still("refs/remotes/origin/it's"), Some(commit.clone()));

    // The command that was shown, as a shell reads it.
    assert_eq!(
        deleted.bring_back,
        format!(r"git branch 'it'\''s' {commit}")
    );
    let again = r.root.join("again");
    script(&again, &deleted.bring_back);
    let run = r
        .git
        .helper("sh", &[again.as_os_str()], &r.repo, Options::default());
    run.unwrap();
    assert_eq!(at(&r, "it's"), Some(commit));
    // The old one's settings went with it.
    assert_eq!(one(&r, "it's").upstream, None);
}

#[test]
fn a_name_that_cannot_be_typed_is_not_in_the_command() {
    let shown = bring_back(&named("a\u{202e}b"), "aa");
    assert_eq!(shown, "git branch 'a-new-name' aa");
    assert_eq!(bring_back(&named("$(x)"), "aa"), "git branch '$(x)' aa");
    // fish reads a `\` between quotes in its own way.
    for name in [r"a\b", "a\nb", "a\tb"] {
        assert_eq!(quoted(&named(name)), None, "{name:?}");
    }
}
