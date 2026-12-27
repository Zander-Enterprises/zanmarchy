//! Removing a chat's worktree: what refuses it, what the question holds, and
//! that no chat starts work in the folder while it goes.

use std::panic::AssertUnwindSafe;
use std::sync::mpsc;

use super::super::folders::FolderPick;
use super::worktrees::{git_of, new_worktree};
use super::*;
use crate::confirm::Confirmations;
use crate::git::run::{Args, Git};
use crate::git::screen::{Problem, ProblemKind, id_of};
use crate::git::worktrees::remove::{Asked, Removed, Tree, ask, remove, tree_of};

/// A chat in the worktree "x" of the project "app".
struct Case {
    room: Room,
    chats: Chats,
    git: Arc<Git>,
    app: PathBuf,
    folder: PathBuf,
    id: i64,
    confirmations: Confirmations,
}

fn case(name: &str) -> Case {
    case_of(Room::new(name))
}

fn case_of(room: Room) -> Case {
    let app = room.repository().canonicalize().unwrap();
    room.scratch
        .file(&app.join(".gitignore"), "*.env\ncache/\n");
    room.run(&app, Args::new("add").opt("--all"));
    let commit = Args::new("commit").opt("--quiet");
    room.run(&app, commit.opt("--message=Ignore <some>"));
    let chats = room.chats();
    let id = chats.create(&new_worktree("x"), &[]).unwrap();
    Case {
        folder: room.kept("x").canonicalize().unwrap(),
        git: git_of(room.home()),
        confirmations: Confirmations::new(),
        app,
        chats,
        id,
        room,
    }
}

impl Case {
    fn tree(&self) -> Tree {
        tree_of(&self.room.home(), &self.folder).unwrap()
    }

    fn ask(&self) -> Result<Asked, Problem> {
        ask(&self.git, &self.confirmations, &self.chats, &self.tree())
    }

    fn remove(&self, token: &str) -> Result<Removed, Problem> {
        let tree = self.tree();
        remove(&self.git, &self.confirmations, &self.chats, &tree, token)
    }

    fn write(&self, name: &str, text: &str) {
        self.room.scratch.file(&self.folder.join(name), text);
    }

    fn run(&self, args: Args) {
        self.room.run(&self.folder, args);
    }

    /// The worktree's own Git folder.
    fn git_folder(&self) -> PathBuf {
        self.app.join(".git/worktrees/x")
    }

    fn has_branch(&self) -> bool {
        self.app.join(".git/refs/heads/rook/x").exists()
    }
}

fn says<T: std::fmt::Debug>(result: Result<T, Problem>, kind: ProblemKind, words: &str) {
    let problem = result.unwrap_err();
    assert_eq!(problem.kind, kind, "{problem:?}");
    assert!(
        problem.message.contains(words),
        "{words:?}: {}",
        problem.message
    );
}

#[test]
fn only_a_chats_worktree_can_be_removed() {
    let case = case("rmshape");
    let home = case.room.home();
    let none = |path: &Path| {
        let found = tree_of(&home, path);
        assert!(found.is_err(), "{path:?}");
    };
    assert!(tree_of(&home, &case.folder).is_ok());
    // A project, and the home folder.
    none(&case.app);
    none(&home);
    // A link to the worktree, in a place of the same shape.
    let elsewhere = home.join("other/.rook-worktrees/app/x");
    case.room.scratch.link(&case.folder, &elsewhere);
    none(&elsewhere);
    // Another worktree of the project, kept elsewhere, and a team job's copy.
    for place in [home.join("outside"), home.join("jobs/1/whole")] {
        case.room.scratch.dir(place.parent().unwrap());
        let add = Args::new("worktree").opt("add").opt("--quiet");
        case.room.run(&case.app, add.opt("--detach").path(&place));
        none(&place.canonicalize().unwrap());
    }
    // A plain folder of the shape, and one that borrows the real one's `.git`.
    let plain = case.room.kept("plain");
    case.room.scratch.dir(&plain);
    none(&plain.canonicalize().unwrap());
    let borrowed = fs::read_to_string(case.folder.join(".git")).unwrap();
    case.room.scratch.file(&plain.join(".git"), &borrowed);
    none(&plain.canonicalize().unwrap());
}

#[test]
fn after_a_yes_the_folder_goes_and_the_branch_stays() {
    let case = case("rmyes");
    case.write("secret.env", "1");
    case.write("cache/one", "1");
    case.write("cache/two", "2");

    let asked = case.ask().unwrap();

    assert_eq!((asked.project.as_str(), asked.name.as_str()), ("app", "x"));
    assert_eq!(asked.branch, "rook/x");
    assert_eq!(asked.title, "Ignore <some>");
    assert_eq!(asked.ignored, ["cache/", "secret.env"]);
    assert_eq!(asked.more, 0);
    assert!(case.folder.exists(), "asking changes nothing");

    let removed = case.remove(&asked.token).unwrap();

    assert_eq!(removed.branch, "rook/x");
    assert_eq!(removed.repository, id_of(&case.app));
    assert!(!case.folder.exists() && !case.git_folder().exists());
    assert!(case.has_branch() && case.app.join("note.txt").exists());
    let mut all = case.chats.sessions().unwrap().into_iter();
    assert!(
        all.find(|one| one.session == case.id)
            .unwrap()
            .folder
            .missing
    );
}

#[test]
fn the_question_names_twenty_ignored_files_and_counts_the_rest() {
    let case = case("rmmany");
    assert_eq!(case.ask().unwrap().ignored, Vec::<String>::new());
    for number in 10..33 {
        case.write(&format!("{number}.env"), "1");
    }
    let asked = case.ask().unwrap();
    assert_eq!(asked.ignored.len(), 20);
    assert_eq!((asked.ignored[0].as_str(), asked.more), ("10.env", 3));
}

/// A name, what spoils the worktree, and what the owner is told of it.
type Spoil = (&'static str, fn(&Case), &'static str);

/// Each thing that could be lost.
fn spoils() -> Vec<Spoil> {
    fn index(case: &Case, mark: &'static str) {
        case.run(Args::new("update-index").opt(mark).opt("note.txt"));
    }
    fn begun(case: &Case, file: &str) {
        let head = fs::read_to_string(case.app.join(".git/refs/heads/rook/x")).unwrap();
        case.room.scratch.file(&case.git_folder().join(file), &head);
    }
    vec![
        ("changed", |c| c.write("note.txt", "new"), "1 file"),
        (
            "staged",
            |c| {
                c.write("note.txt", "new");
                c.run(Args::new("add").opt("--all"));
            },
            "1 file",
        ),
        (
            "untracked",
            |c| {
                c.write("new/one", "1");
                c.write("new/two", "2");
            },
            "2 files",
        ),
        (
            "assumed",
            |c| index(c, "--assume-unchanged"),
            "not to look at",
        ),
        ("skipped", |c| index(c, "--skip-worktree"), "not to look at"),
        (
            "detached",
            |c| c.run(Args::new("checkout").opt("--quiet").opt("--detach")),
            "on no branch",
        ),
        (
            "orphan",
            |c| {
                c.run(
                    Args::new("checkout")
                        .opt("--quiet")
                        .opt("--orphan")
                        .opt("new"),
                )
            },
            "no commit",
        ),
        ("merge", |c| begun(c, "MERGE_HEAD"), "merge is half"),
        (
            "pick",
            |c| begun(c, "CHERRY_PICK_HEAD"),
            "cherry-pick is half",
        ),
        ("revert", |c| begun(c, "REVERT_HEAD"), "revert is half"),
        ("bisect", |c| begun(c, "BISECT_LOG"), "bisect is half"),
        (
            "rebase",
            |c| begun(c, "rebase-merge/done"),
            "rebase is half",
        ),
        ("locked", |c| begun(c, "locked"), "locked"),
    ]
}

#[test]
fn what_could_be_lost_is_refused_at_the_question_and_again_after_the_yes() {
    for (name, spoil, words) in spoils() {
        let case = case(&format!("rm{name}"));
        let asked = case.ask().unwrap();
        spoil(&case);
        says(case.remove(&asked.token), ProblemKind::Refused, words);
        assert!(case.folder.join("note.txt").exists(), "{name}");
        says(case.ask(), ProblemKind::Refused, words);
    }
}

#[test]
fn what_changed_since_the_question_is_asked_again() {
    let case = case("rmagain");
    case.write("secret.env", "1");
    let changes: [fn(&Case); 3] = [
        |c| c.write("other.env", "2"),
        |c| {
            let commit = Args::new("commit").opt("--quiet").opt("--allow-empty");
            c.run(commit.opt("--message=More"));
        },
        |c| c.run(Args::new("checkout").opt("--quiet").opt("-b").opt("aside")),
    ];
    for change in changes {
        let asked = case.ask().unwrap();
        change(&case);
        let answer = case.remove(&asked.token);
        says(answer, ProblemKind::AskAgain, "changed");
        assert!(case.folder.join("secret.env").exists());
    }
    // The content of a file that was named may change.
    let asked = case.ask().unwrap();
    case.write("secret.env", "another");
    case.remove(&asked.token).unwrap();
}

#[test]
fn a_yes_counts_once_and_only_for_its_worktree() {
    let case = case("rmtoken");
    let asked = case.ask().unwrap();
    says(case.remove("made-up"), ProblemKind::AskAgain, "confirm");
    case.chats.create(&new_worktree("y"), &[]).unwrap();
    let other = case.room.kept("y").canonicalize().unwrap();
    let other = tree_of(&case.room.home(), &other).unwrap();
    let answer = remove(
        &case.git,
        &case.confirmations,
        &case.chats,
        &other,
        &asked.token,
    );
    says(answer, ProblemKind::AskAgain, "confirm");
    // That try used it up.
    says(case.remove(&asked.token), ProblemKind::AskAgain, "confirm");
    assert!(case.folder.exists() && case.room.kept("y").exists());
}

#[test]
fn what_git_refuses_is_told_in_gits_words() {
    let case = case("rmgit");
    let asked = case.ask().unwrap();
    // As a submodule leaves it, which Git never removes.
    case.room.scratch.dir(&case.git_folder().join("modules"));
    let problem = case.remove(&asked.token).unwrap_err();
    assert!(problem.message.contains("submodules"), "{problem:?}");
    assert!(problem.message.contains("still there"), "{problem:?}");
    assert!(case.folder.join("note.txt").exists() && case.has_branch());
}

#[test]
fn a_removal_that_stops_halfway_says_what_is_still_there() {
    let case = case("rmhalf");
    case.write("cache/kept/one", "1");
    let closed = case.folder.join("cache/kept");
    let asked = case.ask().unwrap();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o500)).unwrap();

    let problem = case.remove(&asked.token).unwrap_err();

    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        problem.message.contains("no longer a worktree"),
        "{problem:?}"
    );
    // Git forgets the worktree even so, so it is none to Rook either.
    assert!(!case.git_folder().exists());
    assert!(tree_of(&case.room.home(), &case.folder).is_err());
    assert!(closed.join("one").exists() && case.has_branch());
}

#[test]
fn a_repository_in_an_ignored_folder_goes_with_it_and_only_the_folder_is_named() {
    let case = case("rmnested");
    let nested = case.folder.join("cache/nested");
    case.room.scratch.dir(&nested);
    case.room.run(&nested, Args::new("init").opt("--quiet"));
    let asked = case.ask().unwrap();
    assert_eq!(asked.ignored, ["cache/"]);
    case.remove(&asked.token).unwrap();
    assert!(!nested.exists());
}

/// Runs the commands that `message` gives, on the marked file.
fn follow(case: &Case, message: &str) {
    for command in message.split('`').skip(1).step_by(2) {
        let mut args = Args::new("update-index");
        for flag in command.split(' ').skip(2) {
            args = args.opt(match flag {
                "--no-assume-unchanged" => "--no-assume-unchanged",
                "--no-skip-worktree" => "--no-skip-worktree",
                other => panic!("{other}"),
            });
        }
        case.run(args.opt("note.txt"));
    }
}

#[test]
fn the_advised_command_clears_the_mark_that_was_found() {
    let marks: [&[&'static str]; 3] = [
        &["--assume-unchanged"],
        &["--skip-worktree"],
        &["--assume-unchanged", "--skip-worktree"],
    ];
    for (number, marks) in marks.into_iter().enumerate() {
        let case = case(&format!("rmadvice{number}"));
        for mark in marks {
            case.run(Args::new("update-index").opt(mark).opt("note.txt"));
        }
        follow(&case, &case.ask().unwrap_err().message);
        case.ask().unwrap();
    }
}

#[test]
fn a_sparse_worktree_is_told_how_to_bring_its_files_back() {
    let case = case("rmsparse");
    let set = Args::new("sparse-checkout").opt("set").opt("--no-cone");
    case.run(set.opt("/note.txt"));
    let problem = case.ask().unwrap_err();
    assert!(
        problem.message.contains("git sparse-checkout disable"),
        "{problem:?}"
    );
    assert!(!problem.message.contains("update-index"), "{problem:?}");
    case.run(Args::new("sparse-checkout").opt("disable"));
    case.ask().unwrap();
}

/// A `git` that writes a file in the folder just before it removes it.
fn git_that_writes_first(case: &Case, late: &Path) -> Arc<Git> {
    let home = case.room.home();
    let script = home.join("late-git");
    let text = format!(
        "#!/bin/sh\ncase \" $* \" in *\" worktree remove \"*) echo late >'{}' ;; esac\n\
         exec git \"$@\"\n",
        late.display()
    );
    crate::test_program::write(&script, &text);
    let env = [
        ("HOME", home.clone()),
        ("XDG_CONFIG_HOME", home.join(".config")),
        ("GIT_CONFIG_NOSYSTEM", "1".into()),
    ];
    let env = env.map(|(name, value)| (name.into(), value.into_os_string()));
    Arc::new(Git::with_env(script, env.to_vec()).unwrap())
}

#[test]
fn a_file_that_appears_before_git_runs_is_refused_whatever_the_settings_say() {
    let settings = [
        ("status.showUntrackedFiles", "no"),
        ("core.untrackedCache", "true"),
    ];
    for (number, (key, value)) in settings.into_iter().enumerate() {
        let mut case = case(&format!("rmlate{number}"));
        case.run(Args::new("config").opt(key).opt(value));
        // Git's own status, which may fill its cache.
        case.run(Args::new("add").opt("--all"));
        let late = case.folder.join("late.txt");
        case.git = git_that_writes_first(&case, &late);
        let asked = case.ask().unwrap();
        let problem = case.remove(&asked.token).unwrap_err();
        assert!(problem.message.contains("still there"), "{problem:?}");
        assert!(late.exists(), "{key}");
    }
}

#[test]
fn no_hook_runs_while_a_worktree_is_removed() {
    let case = case("rmhook");
    let ran = case.room.home().join("ran");
    let hook = case.app.join(".git/hooks/post-index-change");
    case.room.scratch.dir(hook.parent().unwrap());
    crate::test_program::write(&hook, &format!("#!/bin/sh\ntouch '{}'\n", ran.display()));
    let asked = case.ask().unwrap();
    // Written again, so that Git's own status before the removal saves the index.
    thread::sleep(Duration::from_millis(20));
    case.write("note.txt", "a note");
    case.remove(&asked.token).unwrap();
    assert!(!ran.exists());
}

/// Both steps are refused as long as the chat is at work, with these words.
fn refused_at_work(case: &Case, token: &str, words: &str) {
    says(case.ask(), ProblemKind::Refused, words);
    says(case.remove(token), ProblemKind::Refused, words);
    assert!(case.folder.join("note.txt").exists());
}

#[test]
fn a_chat_that_answers_or_waits_there_keeps_the_worktree() {
    let case = case("rmbusy");
    let (chats, stage) = (&case.chats, &case.room.stage);
    let asked = case.ask().unwrap();
    stage.plays([Does::Say("x"), Does::Wait, Does::Done(None)]);
    let answer = chats.send(case.id, "go".into()).unwrap();
    case.room.hears(answer, "x");
    refused_at_work(&case, &asked.token, "stop the answer first");
    stage.go();
    case.room.end_of(answer);
    case.room.rests(chats, case.id);

    stage.plays([Does::Write(1), Does::Done(None)]);
    let answer = chats.send(case.id, "write".into()).unwrap();
    case.room
        .events(|events| events.iter().any(|e| matches!(e.what, What::Ask { .. })));
    refused_at_work(&case, &asked.token, "stop the answer first");
    let card = chats.open(Some(case.id)).unwrap().card.unwrap();
    assert!(chats.decide(case.id, answer, card.number, Decision::Deny));
    case.room.end_of(answer);
    case.room.rests(chats, case.id);
    let asked = case.ask().unwrap();
    case.remove(&asked.token).unwrap();
}

#[test]
fn a_stopped_answer_that_still_ends_keeps_the_worktree() {
    let case = case("rmending");
    let stage = &case.room.stage;
    let asked = case.ask().unwrap();
    stage.plays([Does::Say("x"), Does::WaitDeaf, Does::Say("late")]);
    let answer = case.chats.send(case.id, "go".into()).unwrap();
    case.room.hears(answer, "x");
    case.room.engine_did(|log| log.waits == 1);
    assert!(case.chats.stop(case.id, answer));
    refused_at_work(&case, &asked.token, "still ending");
    stage.go();
    case.room.rests(&case.chats, case.id);
    case.ask().unwrap();
}

#[test]
fn a_home_chat_that_answers_counts_and_another_projects_chat_does_not() {
    let case = case("rmothers");
    let stage = &case.room.stage;
    // A chat in the project itself, beside the worktree.
    let beside = case.room.session();
    let home = case.chats.create(&FolderPick::Home, &[]).unwrap();
    for (chat, is_there) in [(beside, false), (home, true)] {
        stage.plays([Does::Say("x"), Does::Wait, Does::Done(None)]);
        let answer = case.chats.send(chat, "go".into()).unwrap();
        case.room.hears(answer, "x");
        assert_eq!(case.ask().is_err(), is_there, "{chat}");
        stage.go();
        case.room.end_of(answer);
        case.room.rests(&case.chats, chat);
    }
}

#[test]
fn an_undo_under_way_keeps_the_worktree() {
    let case = case("rmundo");
    let asked = case.ask().unwrap();
    let id = SessionId(case.id);
    case.chats
        .inner
        .lock()
        .live
        .entry(id)
        .or_default()
        .is_undoing = true;
    refused_at_work(&case, &asked.token, "undoing");
}

#[test]
fn while_a_folder_is_claimed_no_chat_starts_work_in_it() {
    let case = case("rmclaim");
    let chats = &case.chats;
    let home = chats.create(&FolderPick::Home, &[]).unwrap();
    let beside = case.room.session();
    let claim = chats.claim_folder(&case.folder).unwrap();

    for chat in [case.id, home] {
        let refused = chats.send(chat, "go".into()).unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Busy, "{refused:?}");
        assert!(case.room.saved(chat).is_empty());
    }
    let undo = chats.inner.begin_undo(SessionId(case.id));
    assert_eq!(undo.err().unwrap().kind, ErrorKind::Busy);
    case.room.stage.plays(complete("yes"));
    case.room.end_of(chats.send(beside, "go".into()).unwrap());

    drop(claim);
    drop(chats.inner.begin_undo(SessionId(case.id)).unwrap());
    case.room.stage.plays(complete("yes"));
    case.room.end_of(chats.send(case.id, "go".into()).unwrap());
}

#[test]
fn a_send_that_a_removal_overtakes_saves_and_asks_nothing() {
    let case = case("rmsend");
    let stage = case.room.stage.clone();
    let (reached, at_engine) = mpsc::channel();
    let (go, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    // The engine is picked between the two looks at whether an answer may begin.
    let chats = Chats::new(Desk {
        engine: Box::new(move |pinned| {
            reached.send(()).unwrap();
            wait.lock().unwrap().recv().unwrap();
            Ok(stage.chosen(pinned))
        }),
        ..case.room.desk()
    })
    .unwrap();
    thread::scope(|scope| {
        let send = scope.spawn(|| chats.send(case.id, "go".into()));
        at_engine.recv().unwrap();
        let claim = chats.claim_folder(&case.folder).unwrap();
        go.send(()).unwrap();
        assert_eq!(kind(send.join().unwrap()), ErrorKind::Busy);
        drop(claim);
    });
    assert!(case.room.saved(case.id).is_empty());
    assert!(case.room.stage.log().prompts.is_empty());
}

#[test]
fn the_conversation_kept_for_the_folder_is_ended_first_and_no_other() {
    let case = case("rmkept");
    let beside = case.room.session();
    for (chat, ends) in [(beside, 0), (case.id, 1)] {
        case.room.stage.plays(complete("yes"));
        case.room
            .end_of(case.chats.send(chat, "go".into()).unwrap());
        case.room.rests(&case.chats, chat);
        let before = case.room.stage.log().ended;
        drop(case.chats.claim_folder(&case.folder).unwrap());
        assert_eq!(case.room.stage.log().ended - before, ends, "{chat}");
    }
}

#[test]
fn a_conversation_that_panics_as_it_ends_leaves_no_folder_claimed() {
    let case = case("rmpanic");
    case.room.stage.plays(complete("yes"));
    case.room
        .end_of(case.chats.send(case.id, "go".into()).unwrap());
    case.room.rests(&case.chats, case.id);
    case.room.stage.panics_once_ended();
    let claimed = || drop(case.chats.claim_folder(&case.folder));
    assert!(std::panic::catch_unwind(AssertUnwindSafe(claimed)).is_err());
    assert!(case.chats.inner.lock().claimed.is_empty());
}

#[test]
fn closing_rook_removes_nothing() {
    let case = case("rmclosing");
    let asked = case.ask().unwrap();
    case.chats.close();
    says(case.remove(&asked.token), ProblemKind::Refused, "closing");
    assert!(case.folder.exists());
}
