//! What the Git page asks the chats: whether a model works in a repository's
//! folder, above it or below it, which chat is a repository's, and which
//! repository is a chat's.

use super::super::folders::{Doing, FolderPick};
use super::*;
use crate::git::chats::{RepositoryChat, of_chat, of_repository};

impl Room {
    /// `~/Documents/Projects`, by its real path.
    fn real_projects(&self) -> PathBuf {
        self.home()
            .join("Documents/Projects")
            .canonicalize()
            .unwrap()
    }

    /// A project folder beside "app", by its real path.
    fn beside(&self, name: &str) -> PathBuf {
        let path = self.home().join("Documents/Projects").join(name);
        self.scratch.dir(&path);
        path.canonicalize().unwrap()
    }

    /// Makes the projects folder a link to another one, as to another disk.
    fn links_projects(&self) {
        let named = self.home().join("Documents/Projects");
        let elsewhere = self.home().join("disk");
        fs::rename(&named, &elsewhere).unwrap();
        self.scratch.adopt(&elsewhere);
        self.scratch.link(&elsewhere, &named);
    }
}

/// Starts an answer in `id` that stays unfinished until `Stage::go`.
fn answering(room: &Room, chats: &Chats, id: i64) -> i64 {
    room.stage
        .plays([Does::Say("half"), Does::Wait, Does::Done(None)]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.hears(answer, "half");
    answer
}

#[test]
fn a_model_works_in_its_folder_above_it_and_below_it_and_nowhere_else() {
    let room = Room::new("gitworks");
    let chats = room.chats();
    let app = room.real_projects().join("app");
    let other = room.beside("app-x");
    let id = room.session();
    assert!(!chats.works_in(&app), "nothing is written yet");

    let answer = answering(&room, &chats, id);
    assert!(chats.works_in(&app), "the same folder");
    assert!(chats.works_in(&app.join("inner")), "one below the chat's");
    assert!(
        chats.works_in(&room.real_projects()),
        "one above the chat's"
    );
    // Its name starts alike, but it is another folder.
    assert!(!chats.works_in(&other));

    room.stage.go();
    room.end_of(answer);
    assert!(!chats.works_in(&app), "the answer has ended");
}

#[test]
fn a_home_chat_works_above_every_repository() {
    let room = Room::new("gitworkshome");
    let chats = room.chats();
    let id = chats.create(&FolderPick::Home, &[]).unwrap();
    let answer = answering(&room, &chats, id);
    assert!(chats.works_in(&room.real_projects().join("app")));
    assert!(chats.stop(id, answer));
    assert!(!chats.works_in(&room.real_projects().join("app")));
}

#[test]
fn a_model_that_waits_at_a_card_works_there() {
    let room = Room::new("gitcard");
    let chats = room.chats();
    let app = room.real_projects().join("app");
    room.scratch.file(&app.join("note.txt"), "a note");
    let id = room.session();
    room.stage
        .plays([Does::Read("note.txt".into()), Does::Done(None)]);
    chats.send(id, "read".into()).unwrap();
    room.events(|events| events.iter().any(|e| matches!(e.what, What::Ask { .. })));
    let waiting = chats.sessions().unwrap()[0].doing;
    assert_eq!(waiting, Doing::Asking);
    assert!(chats.works_in(&app));
}

#[test]
fn links_dont_hide_a_model_at_work() {
    let room = Room::new("gitworkslink");
    room.links_projects();
    let chats = room.chats();
    // The chat's folder is named through the link; the repository is not.
    let real = room.real_projects().join("app");
    assert_ne!(real, room.scratch.project());
    let id = room.session();
    answering(&room, &chats, id);
    assert!(chats.works_in(&real));
}

#[test]
fn a_chats_repository_is_the_one_that_is_really_its_folder() {
    let room = Room::new("gitchatrepo");
    room.links_projects();
    let chats = room.chats();
    let app = room.real_projects().join("app");
    let repositories = [app.clone()];
    let id = room.session();
    let found = of_chat(&repositories, &chats, id).unwrap();
    assert_eq!(found, crate::git::screen::id_of(&app));

    let refused = |repositories: &[PathBuf], id| of_chat(repositories, &chats, id).unwrap_err();
    assert!(refused(&[], id).message.contains("not a Git repository"));
    let home = chats.create(&FolderPick::Home, &[]).unwrap();
    assert!(refused(&repositories, home).message.contains("Home chat"));

    // A folder that has gone, and one that now leads to another repository.
    let other = room.beside("other");
    let gone = room.session_in(room.home().join("Documents/Projects/gone"));
    assert!(refused(&repositories, gone).message.contains("missing"));
    room.scratch
        .link(&other, &room.real_projects().join("gone"));
    let message = refused(&[other], gone).message;
    assert!(message.contains("leads to"), "{message}");
}

#[test]
fn a_repositorys_chat_is_the_one_used_last_in_its_folder() {
    let room = Room::new("gitrepochat");
    room.links_projects();
    let chats = room.chats();
    let app = room.real_projects().join("app");
    room.beside("other");
    let found = |session| RepositoryChat {
        session,
        pick: FolderPick::Project { name: "app".into() },
    };
    // Neither a Home chat nor one of another project is it.
    chats.create(&FolderPick::Home, &[]).unwrap();
    let pick = FolderPick::Project {
        name: "other".into(),
    };
    chats.create(&pick, &[]).unwrap();
    assert_eq!(of_repository(&chats, &app).unwrap(), found(None));

    let first = room.session();
    thread::sleep(Duration::from_millis(5));
    let second = room.session();
    assert_eq!(of_repository(&chats, &app).unwrap(), found(Some(second)));
    assert_ne!(first, second);
}

#[test]
fn a_repository_deeper_than_the_projects_has_no_chat() {
    let room = Room::new("gitdeep");
    let chats = room.chats();
    let deep = room.real_projects().join("app/inner");
    let message = of_repository(&chats, &deep).unwrap_err().message;
    assert!(message.contains("not directly in"), "{message}");
}
