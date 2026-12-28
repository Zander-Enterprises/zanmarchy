//! Sessions and their folders, in the fake home: what the picker offers, that a
//! session works in exactly its folder, and what a relink does and refuses.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::sync::mpsc;

use super::super::folders::{FolderPick, SessionView};
use super::*;

impl Room {
    fn projects(&self) -> PathBuf {
        self.home().join("Documents/Projects")
    }

    /// Makes a project folder.
    fn makes(&self, name: &str) -> PathBuf {
        let path = self.projects().join(name);
        self.scratch.dir(&path);
        path
    }

    fn folder_of(&self, id: i64) -> Folder {
        let store = Store::open(&self.db()).unwrap();
        store.session(SessionId(id)).unwrap().unwrap().folder
    }

    fn count(&self) -> usize {
        Store::open(&self.db()).unwrap().sessions().unwrap().len()
    }
}

fn named(name: &str) -> FolderPick {
    FolderPick::Project { name: name.into() }
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

fn listed(chats: &Chats, id: i64) -> SessionView {
    let mut all = chats.sessions().unwrap().into_iter();
    all.find(|session| session.session == id).unwrap()
}

#[test]
fn the_picker_offers_only_real_folders_directly_in_projects() {
    let room = Room::new("offers");
    let projects = room.projects();
    room.makes("Zebra");
    room.makes("banana/inner");
    room.makes(".hidden");
    room.scratch.file(&projects.join("notes.txt"), "");
    // Each of these is left out, and counted.
    let outside = room.home().join("private");
    room.scratch.dir(&outside);
    room.scratch.link(&outside, &projects.join("outside"));
    room.scratch.link(&room.home(), &projects.join("home"));
    room.scratch
        .link(&projects.join("Zebra"), &projects.join("alias"));
    room.scratch
        .link(&projects.join("nothing"), &projects.join("dead"));
    room.makes("two\nlines");
    room.makes("turned\u{202e}around");
    let not_text = projects.join(OsStr::from_bytes(b"caf\xe9"));
    room.scratch.dir(&not_text);

    let offered = room.chats().projects().unwrap();
    assert_eq!(offered.names, ["app", "banana", "Zebra"]);
    assert_eq!(offered.left_out, 7);
    assert_eq!(offered.path, text(&projects));
}

#[test]
fn a_folder_that_cant_be_read_is_not_offered() {
    let room = Room::new("locked");
    let locked = room.makes("locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let is_readable = fs::read_dir(&locked).is_ok();
    let offered = room.chats().projects().unwrap();
    // As root, which can read it all the same, this shows nothing.
    assert_eq!(offered.names.contains(&"locked".into()), is_readable);
    assert_eq!(offered.left_out, usize::from(!is_readable));
}

#[test]
fn a_new_session_gets_exactly_the_picked_folder_and_the_engine_starts_there() {
    let room = Room::new("picked");
    let chats = room.chats();
    let other = room.makes("other");
    for (pick, folder) in [
        (named("other"), Folder::Project(other)),
        (named("app"), Folder::Project(room.scratch.project())),
        (FolderPick::Home, Folder::Home(room.home())),
    ] {
        let id = chats.create(&pick, &[]).unwrap();
        assert_eq!(room.folder_of(id), folder);
        room.stage.plays(complete("yes"));
        let answer = chats.send(id, "go".into()).unwrap();
        assert_eq!(room.end_of(answer).0, State::Complete);
        assert_eq!(room.stage.log().starts.last().unwrap(), folder.path());
        // The one that opens after a restart.
        assert_eq!(chats.open(None).unwrap().session, id);
    }
}

#[test]
fn what_isnt_a_project_folder_starts_no_session() {
    let room = Room::new("badpick");
    let chats = room.chats();
    let projects = room.projects();
    let outside = room.home().join("private");
    room.scratch.dir(&outside);
    room.scratch.dir(&projects.join("app/inner"));
    room.scratch.link(&outside, &projects.join("outside"));
    room.scratch
        .link(&projects.join("app"), &projects.join("alias"));
    room.scratch.file(&projects.join("notes.txt"), "");
    let (absolute, up) = (text(&outside), "../../private");
    for name in ["", ".", "..", up, "app/inner", "app/", absolute.as_str()] {
        assert_eq!(kind(chats.create(&named(name), &[])), ErrorKind::Refused);
    }
    for name in ["outside", "alias", "notes.txt", "nothing"] {
        assert_eq!(
            kind(chats.create(&named(name), &[])),
            ErrorKind::FolderMissing
        );
    }
    assert_eq!(room.count(), 0);
}

#[test]
fn a_folder_that_changes_after_it_was_offered_is_looked_at_again() {
    let room = Room::new("changes");
    let chats = room.chats();
    let folder = room.makes("changes");
    assert_eq!(chats.projects().unwrap().names, ["app", "changes"]);
    fs::remove_dir(&folder).unwrap();
    assert_eq!(
        kind(chats.create(&named("changes"), &[])),
        ErrorKind::FolderMissing
    );
    room.scratch.link(&room.home(), &folder);
    assert_eq!(
        kind(chats.create(&named("changes"), &[])),
        ErrorKind::FolderMissing
    );
    assert_eq!(room.count(), 0);
}

#[test]
fn a_projects_folder_that_is_missing_or_a_link() {
    let room = Room::new("projectslink");
    let chats = room.chats();
    let projects = room.projects();
    fs::remove_dir(room.scratch.project()).unwrap();
    fs::remove_dir(&projects).unwrap();
    assert_eq!(kind(chats.projects()), ErrorKind::FolderMissing);
    // Home needs no projects.
    let home = chats.create(&FolderPick::Home, &[]).unwrap();
    assert!(!chats.open(Some(home)).unwrap().folder.missing);

    // To another place: its folders are the projects.
    let elsewhere = room.scratch.root.join("disk");
    room.scratch.dir(&elsewhere.join("app"));
    room.scratch.link(&elsewhere, &projects);
    let offered = chats.projects().unwrap();
    assert_eq!(offered.names, ["app"]);
    assert_eq!(
        (offered.path, offered.real),
        (text(&projects), text(&elsewhere))
    );
    let id = chats.create(&named("app"), &[]).unwrap();
    assert_eq!(room.folder_of(id), Folder::Project(projects.join("app")));
    assert!(!chats.open(Some(id)).unwrap().folder.missing);
    room.stage.plays(complete("yes"));
    room.end_of(chats.send(id, "go".into()).unwrap());
    assert_eq!(room.stage.log().starts, [elsewhere.join("app")]);

    // To the home folder or above it: a "project" could be, or hold, all of it.
    for above in [room.home(), room.scratch.root.clone()] {
        room.scratch.dir(&above.join("app"));
        fs::remove_file(&projects).unwrap();
        room.scratch.link(&above, &projects);
        assert_eq!(kind(chats.projects()), ErrorKind::Refused);
        assert_eq!(kind(chats.create(&named("app"), &[])), ErrorKind::Refused);
        assert!(chats.open(Some(id)).unwrap().folder.missing);
        assert_eq!(kind(chats.send(id, "go".into())), ErrorKind::Refused);
    }
    assert_eq!(room.stage.log().prompts.len(), 1);
}

/// The model never gets a value of Git's settings, but the owner needs it to
/// mend the folder.
#[test]
fn the_owner_is_told_which_value_of_gits_settings_keeps_a_folder_closed() {
    let room = Room::new("git-value");
    let folder = room.makes("odd");
    let config = "[core]\n\thooksPath = ~sesame/hooks\n";
    room.scratch.repository(&folder, config);
    let error = room.chats().create(&named("odd"), &[]).unwrap_err();
    let said = "a value in Git's settings means. The value is \"~sesame/hooks\".";
    assert!(error.message.ends_with(said), "{}", error.message);
}

#[test]
fn a_relink_goes_on_in_the_new_folder_with_the_whole_history() {
    let room = Room::new("relink");
    let chats = room.chats();
    let old = room.makes("old");
    let id = chats.create(&named("old"), &[]).unwrap();
    room.stage.plays(complete("the answer"));
    room.end_of(chats.send(id, "the question".into()).unwrap());
    // The conversation is kept a moment after the end is told.
    let began = Instant::now();
    while chats.inner.lock().kept.is_none() {
        assert!(began.elapsed() < Duration::from_secs(10), "it isn't kept");
        thread::sleep(Duration::from_millis(5));
    }
    fs::remove_dir(&old).unwrap();
    let new = room.makes("new");

    let before = chats.open(Some(id)).unwrap();
    assert!(before.folder.missing);
    assert_eq!(kind(chats.send(id, "x".into())), ErrorKind::FolderMissing);
    // Never the home folder in its place, nor anything else.
    assert_eq!(room.folder_of(id), Folder::Project(old.clone()));
    assert_eq!(room.stage.log().starts, [old.as_path()]);

    let mut store = Store::open(&room.db()).unwrap();
    assert!(store.set_session_cloud(SessionId(id), true).unwrap());
    chats.relink(id, &text(&old), &named("new")).unwrap();
    // A yes for the new project is no yes for what was said of the old one.
    assert!(!store.session(SessionId(id)).unwrap().unwrap().cloud);
    // What the engine kept of the old folder is gone at once.
    assert_eq!(room.stage.log().ended, 1);
    let after = chats.open(Some(id)).unwrap();
    assert_eq!(
        (after.folder.kind, after.folder.missing),
        ("project", false)
    );
    assert_eq!(after.folder.path, text(&new));
    assert_eq!(after.messages, before.messages);

    room.stage.plays(complete("yes"));
    let answer = chats.send(id, "and now?".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    let log = room.stage.log();
    assert_eq!(log.starts, [old, new]);
    let (start, _, prompt) = log.prompts.last().unwrap();
    assert_eq!(*start, 2);
    assert!(prompt.contains("the question") && prompt.contains("the answer"));
}

#[test]
fn after_a_relink_the_cloud_gets_nothing_said_before_it() {
    let room = Room::new("relinkcloud");
    let chats = room.chats();
    let old = room.makes("old");
    let id = chats.create(&named("old"), &[]).unwrap();
    super::cloud::goes_to_the_cloud(&room, id);
    room.stage.plays(complete("OLD-ANSWER"));
    room.end_of(chats.send(id, "OLD-QUESTION".into()).unwrap());
    // A question of the old folder that was left without an answer.
    room.stage.plays([Does::Crash]);
    room.end_of(chats.send(id, "OLD-UNANSWERED".into()).unwrap());

    fs::remove_dir(&old).unwrap();
    room.makes("new");
    chats.relink(id, &text(&old), &named("new")).unwrap();
    super::cloud::goes_to_the_cloud(&room, id);
    let error = chats.retry(id).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Refused, "{}", error.message);
    // Said in the new folder, so it goes along.
    let mut store = Store::open(&room.db()).unwrap();
    let asked = crate::store::Role::User;
    store
        .add_message(SessionId(id), asked, "NEW-QUESTION", None)
        .unwrap();

    room.stage.plays(complete("ok"));
    let answer = chats.send(id, "and now?".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    let prompt = room.stage.log().prompts.pop().unwrap().2;
    assert!(!prompt.contains("OLD-"), "{prompt}");
    assert!(prompt.contains("NEW-QUESTION"), "{prompt}");
    // The old answers keep their label.
    let view = chats.open(Some(id)).unwrap();
    assert!(view.messages.iter().all(|m| m.cloud));
}

#[test]
fn a_send_that_a_relink_overtakes_saves_and_asks_nothing() {
    let room = Room::new("relinksend");
    let old = room.makes("old");
    let new = room.makes("new");
    let stage = room.stage.clone();
    let (reached, at_engine) = mpsc::channel();
    let (go, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    // The engine is picked between the two looks at the session.
    let chats = Chats::new(Desk {
        engine: Box::new(move |pinned| {
            reached.send(()).unwrap();
            wait.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
            Ok(stage.chosen(pinned))
        }),
        ..room.desk()
    })
    .unwrap();
    let id = chats.create(&named("old"), &[]).unwrap();
    let error = thread::scope(|scope| {
        let send = scope.spawn(|| chats.send(id, "go".into()));
        at_engine.recv_timeout(Duration::from_secs(10)).unwrap();
        // The old folder must be gone to relink, and comes back before the second look.
        fs::remove_dir(&old).unwrap();
        chats.relink(id, &text(&old), &named("new")).unwrap();
        fs::create_dir(&old).unwrap();
        go.send(()).unwrap();
        send.join().unwrap().unwrap_err()
    });
    assert_eq!(error.kind, ErrorKind::Refused);
    assert_eq!(
        error.message,
        "this conversation has another folder now, so nothing was done. Try again"
    );
    assert!(room.saved(id).is_empty());
    assert!(room.events(|_| true).is_empty());
    assert!(room.stage.log().starts.is_empty());
    assert!(room.stage.log().prompts.is_empty());

    // Nothing holds this one up.
    go.send(()).unwrap();
    room.stage.plays(complete("yes"));
    let answer = chats.send(id, "again".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    let log = room.stage.log();
    assert_eq!(log.starts, [new]);
    assert_eq!(room.saved(id).len(), 2);
    assert_eq!(room.saved(id)[0].content, "again");
}

#[test]
fn a_relink_is_only_for_a_project_whose_folder_has_gone() {
    let room = Room::new("norelink");
    let chats = room.chats();
    let (old, there) = (room.projects().join("old"), room.scratch.project());
    room.scratch.dir(&room.home().join("private"));
    room.scratch
        .link(&room.home().join("private"), &room.projects().join("link"));
    let gone = room.session_in(old.clone());

    // Not to Home, to a link, up, or to nothing.
    let home = text(&room.home());
    for name in ["", "..", "../..", home.as_str(), "link", "nothing"] {
        let result = chats.relink(gone, &text(&old), &named(name));
        assert!(result.is_err(), "{name:?}");
    }
    // Not if the owner saw another old folder than the one it has.
    let result = chats.relink(gone, &text(&there), &named("app"));
    assert_eq!(kind(result), ErrorKind::Refused);
    assert_eq!(room.folder_of(gone), Folder::Project(old));

    // Not while its folder is there.
    room.makes("other");
    let fine = room.session();
    let result = chats.relink(fine, &text(&there), &named("other"));
    assert_eq!(kind(result), ErrorKind::Refused);
    assert_eq!(room.folder_of(fine), Folder::Project(there));

    // Never a Home session, even one whose folder is missing.
    let nowhere = room.scratch.root.join("nowhere");
    let at_home = {
        let mut store = Store::open(&room.db()).unwrap();
        let folder = Folder::Home(nowhere.clone());
        store.create_session(&folder, "").unwrap().0
    };
    let result = chats.relink(at_home, &text(&nowhere), &named("app"));
    assert_eq!(kind(result), ErrorKind::Refused);
    assert_eq!(room.folder_of(at_home), Folder::Home(nowhere));
    let none = chats.relink(99, "", &named("app"));
    assert_eq!(kind(none), ErrorKind::NoSession);
}

#[test]
fn no_relink_while_an_answer_is_written() {
    let room = Room::new("busyrelink");
    let chats = room.chats();
    let old = room.makes("old");
    let id = chats.create(&named("old"), &[]).unwrap();
    room.stage.plays([Does::Say("x"), Does::Wait]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.hears(answer, "x");
    fs::remove_dir(&old).unwrap();
    let busy = chats.relink(id, &text(&old), &named("app"));
    assert_eq!(kind(busy), ErrorKind::Busy);
    assert!(chats.stop(id, answer));
    chats.relink(id, &text(&old), &named("app")).unwrap();
}

#[test]
fn a_project_replaced_by_a_link_to_elsewhere_is_not_used_until_it_is_back() {
    let room = Room::new("replaced");
    let chats = room.chats();
    let folder = room.makes("swapped");
    let id = chats.create(&named("swapped"), &[]).unwrap();
    room.stage.plays(complete("yes"));
    room.end_of(chats.send(id, "one".into()).unwrap());

    fs::remove_dir(&folder).unwrap();
    // To another project or a hidden folder beside it as little as to a place
    // outside.
    let outside = room.home().join("private");
    room.scratch.dir(&outside);
    for target in [outside, room.makes("sibling"), room.makes(".hidden")] {
        room.scratch.link(&target, &folder);
        for result in [chats.send(id, "two".into()), chats.retry(id)] {
            assert_eq!(kind(result), ErrorKind::Refused);
        }
        for view in [
            chats.open(Some(id)).unwrap().folder,
            listed(&chats, id).folder,
        ] {
            assert!(view.missing);
            let problem = view.problem.unwrap();
            let why = format!("leads to {} and", text(&target));
            assert!(problem.contains(&why), "{problem}");
        }
        fs::remove_file(&folder).unwrap();
    }
    assert_eq!(room.stage.log().prompts.len(), 1);

    fs::create_dir(&folder).unwrap();
    let view = chats.open(Some(id)).unwrap().folder;
    assert_eq!((view.missing, view.problem), (false, None));
    room.stage.plays(complete("yes"));
    let answer = chats.send(id, "three".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
}

#[test]
fn a_project_replaced_by_a_link_to_a_sibling_can_be_relinked() {
    let room = Room::new("siblinglink");
    let chats = room.chats();
    let folder = room.makes("moved");
    let id = chats.create(&named("moved"), &[]).unwrap();
    fs::remove_dir(&folder).unwrap();
    let sibling = room.makes("sibling");
    room.scratch.link(&sibling, &folder);
    chats.relink(id, &text(&folder), &named("sibling")).unwrap();
    assert_eq!(room.folder_of(id), Folder::Project(sibling));
    assert!(!chats.open(Some(id)).unwrap().folder.missing);
}

#[test]
fn a_retry_after_a_relink_asks_in_the_new_folder() {
    let room = Room::new("relinkretry");
    let chats = room.chats();
    let old = room.makes("old");
    let id = chats.create(&named("old"), &[]).unwrap();
    room.stage.plays([Does::Crash]);
    room.end_of(chats.send(id, "the question".into()).unwrap());
    fs::remove_dir(&old).unwrap();
    assert_eq!(kind(chats.retry(id)), ErrorKind::FolderMissing);
    chats.relink(id, &text(&old), &named("app")).unwrap();
    room.stage.plays(complete("yes"));
    let answer = chats.retry(id).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    let log = room.stage.log();
    assert_eq!(log.starts.last().unwrap(), &room.scratch.project());
    assert!(log.prompts.last().unwrap().2.contains("the question"));
}

#[test]
fn a_home_session_from_another_home_folder_is_not_used() {
    let room = Room::new("oldhome");
    let chats = room.chats();
    let there = room.scratch.root.join("oldhome");
    room.scratch.dir(&there);
    for old in [there, room.scratch.root.join("gone")] {
        let id = {
            let mut store = Store::open(&room.db()).unwrap();
            store
                .create_session(&Folder::Home(old.clone()), "")
                .unwrap()
                .0
        };
        for view in [
            chats.open(Some(id)).unwrap().folder,
            listed(&chats, id).folder,
        ] {
            assert!(view.missing);
            let problem = view.problem.unwrap();
            let why = format!("your home folder is {} now", text(&room.home()));
            assert!(problem.contains(&why), "{problem}");
        }
        assert!(chats.send(id, "go".into()).is_err());
        assert!(room.saved(id).is_empty());
    }
    assert!(room.stage.log().starts.is_empty());
}

#[test]
fn an_unused_session_is_taken_again_unless_it_holds_unsent_text() {
    let room = Room::new("reuse");
    let chats = room.chats();
    let first = chats.create(&named("app"), &[]).unwrap();
    assert_eq!(chats.create(&named("app"), &[]).unwrap(), first);
    let at_home = chats.create(&FolderPick::Home, &[]).unwrap();
    assert_ne!(at_home, first);
    let second = chats.create(&named("app"), &[first]).unwrap();
    assert_ne!(second, first);

    room.stage.plays(complete("yes"));
    room.end_of(chats.send(second, "go".into()).unwrap());
    assert_eq!(chats.create(&named("app"), &[]).unwrap(), first);
    assert_eq!(room.count(), 3);
}

#[test]
fn the_list_names_each_session_and_says_what_it_does() {
    let room = Room::new("list");
    let chats = room.chats();
    let note = room.scratch.project().join("note.txt");
    room.scratch.file(&note, "x");
    let quiet = chats.create(&FolderPick::Home, &[]).unwrap();
    let busy = chats.create(&named("app"), &[]).unwrap();
    room.stage
        .plays([Does::Say("x"), Does::Wait, Does::Read("note.txt".into())]);
    let answer = chats.send(busy, "fix\n the bar".into()).unwrap();
    room.hears(answer, "x");

    let list = chats.sessions().unwrap();
    let ids: Vec<_> = list.iter().map(|session| session.session).collect();
    assert_eq!(ids, [busy, quiet]);
    assert_eq!(list[0].title.0, "fix the bar");
    assert_eq!(list[0].folder.path, text(&room.scratch.project()));
    assert_eq!(list[0].doing, Doing::Answering);
    assert_eq!(list[1].title.0, "");
    assert_eq!(list[1].folder.kind, "home");
    assert_eq!(list[1].doing, Doing::Nothing);
    // Its words don't reach a log by accident.
    assert!(!format!("{list:?}").contains("the bar"));

    room.stage.go();
    room.events(|events| events.iter().any(|e| matches!(e.what, What::Ask { .. })));
    assert_eq!(listed(&chats, busy).doing, Doing::Asking);
    // Another session's number doesn't stop it.
    assert!(!chats.stop(quiet, answer));
    assert!(chats.stop(busy, answer));
    assert_eq!(listed(&chats, busy).doing, Doing::Nothing);
    for (doing, name) in [
        (Doing::Nothing, "nothing"),
        (Doing::Answering, "answering"),
        (Doing::Asking, "asking"),
    ] {
        assert_eq!(serde_json::to_value(doing).unwrap(), name);
    }
}
