//! Forgetting a chosen folder: what goes, what stays, and when it is refused.
//! Nothing here starts a process.

use std::sync::mpsc;

use super::super::folders::{Chosen, FolderPick};
use super::*;

/// A chosen folder outside the projects folder, with one file in it.
struct Case {
    room: Room,
    chats: Chats,
    folder: PathBuf,
    project: i64,
}

fn chosen(chats: &Chats, folder: &Path) -> i64 {
    match chats.add_project(folder).unwrap() {
        Chosen::Picked { project, .. } => project,
        Chosen::Project { name } => panic!("{name} is a project by its name"),
    }
}

fn case(name: &str) -> Case {
    let room = Room::new(name);
    let folder = room.home().join("work/site");
    room.scratch.dir(&folder);
    room.scratch.file(&folder.join("page.html"), "");
    let chats = room.chats();
    let project = chosen(&chats, &folder);
    Case {
        room,
        chats,
        folder,
        project,
    }
}

impl Case {
    fn chat(&self) -> i64 {
        let pick = FolderPick::Picked {
            project: self.project,
        };
        // Never one there is already.
        let taken: Vec<_> = self.chats.sessions().unwrap();
        let taken: Vec<_> = taken.iter().map(|chat| chat.session).collect();
        self.chats.create(&pick, &taken).unwrap()
    }

    fn is_offered(&self) -> bool {
        !self.chats.projects().unwrap().picked.is_empty()
    }

    /// One whole answer, with its thread over.
    fn talks(&self, id: i64) {
        self.room.stage.plays(complete("yes"));
        self.room.end_of(self.chats.send(id, "go".into()).unwrap());
        self.room.rests(&self.chats, id);
    }
}

#[test]
fn a_forgotten_folder_is_offered_no_more_and_no_file_or_chat_goes() {
    let case = case("forget");
    let id = case.chat();
    case.talks(id);

    case.chats.forget_project(case.project, &[id]).unwrap();

    assert!(!case.is_offered());
    let pick = FolderPick::Picked {
        project: case.project,
    };
    assert_eq!(
        kind(case.chats.create(&pick, &[])),
        ErrorKind::FolderMissing
    );
    assert_eq!(case.room.saved(id).len(), 2);
    assert!(case.folder.join("page.html").is_file());

    // The chat says why, and nothing is sent in it.
    let view = case.chats.open(Some(id)).unwrap().folder;
    assert!(view.missing);
    assert_eq!(view.picked, None);
    let why = "not a folder you allow for chats, or not any more";
    assert!(view.problem.unwrap().contains(why));
    for refused in [case.chats.send(id, "more".into()), case.chats.retry(id)] {
        let error = refused.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Refused);
        assert!(error.message.contains(why), "{}", error.message);
    }
    assert_eq!(kind(case.chats.project_folder(id)), ErrorKind::Refused);
    assert_eq!(case.room.stage.log().prompts.len(), 1);

    // Choosing the folder again is a new yes, under a new number.
    assert_ne!(chosen(&case.chats, &case.folder), case.project);
    assert!(!case.chats.open(Some(id)).unwrap().folder.missing);
}

#[test]
fn a_chat_of_a_forgotten_folder_can_be_relinked() {
    let case = case("forgetrelink");
    let id = case.chat();
    case.chats.forget_project(case.project, &[id]).unwrap();

    let pick = FolderPick::Project { name: "app".into() };
    let from = case.folder.display().to_string();
    case.chats.relink(id, &from, &pick).unwrap();

    assert!(!case.chats.open(Some(id)).unwrap().folder.missing);
    case.talks(id);
}

#[test]
fn one_forgotten_already_is_no_error_and_no_other_goes() {
    let case = case("forgettwice");
    let other = case.room.home().join("work/other");
    case.room.scratch.dir(&other);
    let kept = chosen(&case.chats, &other);

    case.chats.forget_project(case.project, &[]).unwrap();
    case.chats.forget_project(case.project, &[]).unwrap();

    let left = case.chats.projects().unwrap().picked;
    assert!(matches!(left[..], [Chosen::Picked { project, .. }] if project == kept));
}

#[test]
fn nothing_is_forgotten_while_rook_is_closing() {
    let case = case("forgetclosing");
    case.chats.close();
    let refused = case.chats.forget_project(case.project, &[]);
    assert_eq!(kind(refused), ErrorKind::Closing);
    assert!(case.is_offered());
}

#[test]
fn a_folder_is_not_forgotten_while_a_chat_of_it_is_at_work() {
    let case = case("forgetbusy");
    let (idle, id) = (case.chat(), case.chat());
    let bound = [idle, id];
    case.room.stage.plays([Does::Say("half"), Does::Wait]);
    let answer = case.chats.send(id, "go".into()).unwrap();
    case.room.hears(answer, "half");
    let refused = case.chats.forget_project(case.project, &bound);
    assert_eq!(kind(refused), ErrorKind::Busy);
    assert!(case.is_offered());

    assert!(case.chats.stop(id, answer));
    case.room.rests(&case.chats, id);
    let undo = case.chats.inner.begin_undo(SessionId(idle)).unwrap();
    let refused = case.chats.forget_project(case.project, &bound);
    assert_eq!(kind(refused), ErrorKind::Busy);
    assert!(case.is_offered());

    drop(undo);
    case.chats.forget_project(case.project, &bound).unwrap();
}

#[test]
fn an_answer_in_a_chat_of_another_folder_does_not_keep_it() {
    let case = case("forgetother");
    let elsewhere = case.room.session();
    case.room.stage.plays([Does::Say("half"), Does::Wait]);
    let answer = case.chats.send(elsewhere, "go".into()).unwrap();
    case.room.hears(answer, "half");

    case.chats.forget_project(case.project, &[]).unwrap();
    assert!(case.chats.stop(elsewhere, answer));
}

#[test]
fn nothing_is_forgotten_unless_the_owner_was_told_of_exactly_its_chats() {
    let case = case("forgetchanged");
    let (one, two) = (case.chat(), case.chat());
    let elsewhere = case.room.session();
    for shown in [
        vec![],
        vec![one],
        vec![one, elsewhere],
        vec![one, two, elsewhere],
    ] {
        let refused = case.chats.forget_project(case.project, &shown);
        assert_eq!(kind(refused), ErrorKind::Changed, "{shown:?}");
        assert!(case.is_offered());
    }
    // In whatever order.
    case.chats
        .forget_project(case.project, &[two, one])
        .unwrap();
    assert!(!case.is_offered());
}

#[test]
fn the_conversation_kept_for_the_folder_is_ended_and_no_other() {
    let case = case("forgetkept");
    let elsewhere = case.room.session();
    let id = case.chat();
    case.talks(elsewhere);
    let other = case.room.home().join("work/other");
    case.room.scratch.dir(&other);
    let unused = chosen(&case.chats, &other);
    case.chats.forget_project(unused, &[]).unwrap();
    assert_eq!(case.room.stage.log().ended, 0);

    case.talks(id);
    let before = case.room.stage.log().ended;
    case.chats.forget_project(case.project, &[id]).unwrap();
    assert_eq!(case.room.stage.log().ended - before, 1);
    assert!(case.chats.inner.lock().kept.is_none());
}

#[test]
fn a_send_that_a_forget_overtakes_saves_and_asks_nothing() {
    let case = case("forgetsend");
    let id = case.chat();
    let stage = case.room.stage.clone();
    let (reached, at_engine) = mpsc::channel();
    let (go, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    // The engine is picked after the folder was looked at, before the answer begins.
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
        let send = scope.spawn(|| chats.send(id, "go".into()));
        at_engine.recv_timeout(Duration::from_secs(10)).unwrap();
        chats.forget_project(case.project, &[id]).unwrap();
        go.send(()).unwrap();
        assert_eq!(kind(send.join().unwrap()), ErrorKind::Refused);
    });
    assert!(case.room.saved(id).is_empty());
    assert!(case.room.stage.log().prompts.is_empty());
}
