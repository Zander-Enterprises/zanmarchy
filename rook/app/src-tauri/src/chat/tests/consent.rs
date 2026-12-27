//! The owner's yes to the cloud model: asked, given, taken back, and looked at
//! before each request (#253). The engine, the gateway and the cloud server are
//! stand-ins; the relay is real.

use std::sync::mpsc;

use super::super::folders::FolderPick;
use super::super::view::Message;
use super::cloud::goes_to_the_cloud;
use super::*;
use crate::cloud::relay::Relay;
use crate::cloud::testing::{ask, gateway, upstream};
use crate::confirm::TIME_TO_ANSWER;

const STOPPED: &str = "you stopped sending this project to the cloud";

/// Whether the store holds a yes for the folder that is at `path`.
fn is_allowed(room: &Room, path: &Path) -> bool {
    let store = Store::open(&room.db()).unwrap();
    store.cloud_allowed(path).unwrap_or(false)
}

fn allows(chats: &Chats, id: i64) {
    let question = chats.ask_cloud(id).unwrap();
    chats.allow_cloud(id, Some(&question.token)).unwrap();
}

fn refused(result: Result<(), ChatError>, kind: ErrorKind, words: &str) {
    let error = result.unwrap_err();
    assert_eq!(error.kind, kind, "{error:?}");
    assert!(error.message.contains(words), "{error:?}");
}

/// Sends in chat `id` and leaves the answer being written.
fn writes(room: &Room, chats: &Chats, id: i64) -> i64 {
    room.stage
        .plays([Does::Say("part"), Does::Wait, Does::Done(None)]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.hears(answer, "part");
    answer
}

/// The same, in the cloud.
fn writes_in_the_cloud(room: &Room, chats: &Chats, id: i64) -> i64 {
    goes_to_the_cloud(room, id);
    writes(room, chats, id)
}

/// A second project, and a chat in it.
fn other_project(room: &Room) -> (PathBuf, i64) {
    let other = room.home().join("Documents/Projects/other");
    room.scratch.dir(&other);
    (other.clone(), room.session_in(other))
}

/// Moves the folder at `path` aside, so that another can take its place.
fn move_aside(room: &Room, path: &Path) -> PathBuf {
    let aside = path.with_extension("moved");
    fs::rename(path, &aside).unwrap();
    room.scratch.adopt(&aside);
    aside
}

fn sql(room: &Room, statement: &str) {
    let db = rusqlite::Connection::open(room.db()).unwrap();
    db.execute_batch(statement).unwrap();
}

fn server_in(room: &Room, folder: PathBuf) {
    *room.cloud_server.lock().unwrap() = Some(folder);
}

fn server(room: &Room) -> Option<PathBuf> {
    room.cloud_server.lock().unwrap().clone()
}

#[test]
fn only_the_token_of_the_question_records_a_yes_and_only_once() {
    let room = Room::new("yes-token");
    let chats = room.chats();
    let id = room.session();
    let app = room.scratch.project();

    let question = chats.ask_cloud(id).unwrap();
    let asked = &question.description;
    assert!(asked.contains("app") && asked.contains("DeepSeek Flash"));
    assert!(!is_allowed(&room, &app), "asking is no yes");
    let missing = chats.allow_cloud(id, None);
    refused(missing, ErrorKind::Refused, "needs your confirmation");
    let guessed = chats.allow_cloud(id, Some("guess"));
    refused(guessed, ErrorKind::Refused, "already used");
    assert!(!is_allowed(&room, &app));

    chats.allow_cloud(id, Some(&question.token)).unwrap();
    assert!(is_allowed(&room, &app));
    chats.withdraw_cloud(id).unwrap();
    let again = chats.allow_cloud(id, Some(&question.token));
    refused(again, ErrorKind::Refused, "already used");

    // Withdrawing drops a question that still waits.
    let waiting = chats.ask_cloud(id).unwrap();
    chats.withdraw_cloud(id).unwrap();
    let dropped = chats.allow_cloud(id, Some(&waiting.token));
    refused(dropped, ErrorKind::Refused, "already used");
    assert!(!is_allowed(&room, &app));
}

#[test]
fn home_is_never_asked_about_or_sent_to_the_cloud() {
    let room = Room::new("yes-home");
    let chats = room.chats();
    let mut store = Store::open(&room.db()).unwrap();
    let home = Folder::Home(room.home());
    let id = store.create_session(&home, "").unwrap().0;

    let asked = chats.ask_cloud(id).map(drop);
    refused(asked, ErrorKind::Refused, "Home chats stay on this PC");
    let allowed = chats.allow_cloud(id, None);
    refused(allowed, ErrorKind::Refused, "Home chats");
    refused(chats.withdraw_cloud(id), ErrorKind::Refused, "Home chats");
    // Even a Home chat that the store calls cloud.
    goes_to_the_cloud(&room, id);
    let sent = chats.send(id, "go".into()).map(drop);
    refused(sent, ErrorKind::Refused, "Home chats stay on this PC");
    assert!(room.saved(id).is_empty() && room.stage.log().starts.is_empty());
    assert!(!chats.may_send_to_cloud(id));
}

#[test]
fn a_chat_that_is_not_there_is_not_asked_about() {
    let room = Room::new("yes-nochat");
    let chats = room.chats();
    refused(chats.ask_cloud(99).map(drop), ErrorKind::NoSession, "");
    refused(chats.allow_cloud(99, None), ErrorKind::NoSession, "");
    refused(chats.withdraw_cloud(99), ErrorKind::NoSession, "");
    assert!(!chats.may_send_to_cloud(99));
}

#[test]
fn the_question_of_one_project_is_no_yes_for_another() {
    let room = Room::new("yes-other");
    let chats = room.chats();
    let id = room.session();
    let (other, there) = other_project(&room);

    let question = chats.ask_cloud(id).unwrap();
    let crossed = chats.allow_cloud(there, Some(&question.token));
    refused(crossed, ErrorKind::Refused, "for something else");
    // It is used up, too.
    let late = chats.allow_cloud(id, Some(&question.token));
    refused(late, ErrorKind::Refused, "already used");
    assert!(!is_allowed(&room, &other) && !is_allowed(&room, &room.scratch.project()));
}

/// Between the check and the record a withdrawal could end, and the yes would
/// be written after it. So both happen under the lock that it takes.
#[test]
fn a_yes_is_checked_under_the_lock_that_a_withdrawal_takes() {
    let room = Room::new("yes-locked");
    let chats = room.chats();
    let id = room.session();
    let question = chats.ask_cloud(id).unwrap();
    let locked = Arc::new(Mutex::new(Vec::new()));
    let (seen, inner) = (Arc::clone(&locked), Arc::downgrade(&chats.inner));
    chats.inner.asked.at_each_check(move || {
        let inner = inner.upgrade().unwrap();
        seen.lock().unwrap().push(inner.now.try_lock().is_err());
    });
    chats.allow_cloud(id, Some(&question.token)).unwrap();
    assert_eq!(*locked.lock().unwrap(), [true]);
}

#[test]
fn a_late_yes_is_refused() {
    let room = Room::new("yes-late");
    let chats = room.chats();
    let id = room.session();
    let question = chats.ask_cloud(id).unwrap();
    chats
        .inner
        .asked
        .age(TIME_TO_ANSWER + Duration::from_secs(1));
    let late = chats.allow_cloud(id, Some(&question.token));
    refused(late, ErrorKind::Refused, "has expired");
    assert!(!is_allowed(&room, &room.scratch.project()));
}

#[test]
fn a_folder_that_changed_after_the_question_gets_no_yes() {
    let room = Room::new("yes-changed");
    let chats = room.chats();
    let id = room.session();
    let app = room.scratch.project();
    room.scratch.dir(&app);

    let question = chats.ask_cloud(id).unwrap();
    move_aside(&room, &app);
    let gone = chats.allow_cloud(id, Some(&question.token));
    refused(gone, ErrorKind::FolderMissing, "");
    let asked = chats.ask_cloud(id).map(drop);
    refused(asked, ErrorKind::FolderMissing, "");

    fs::create_dir(&app).unwrap();
    let replaced = chats.allow_cloud(id, Some(&question.token));
    refused(replaced, ErrorKind::Refused, "was replaced");
    assert!(!is_allowed(&room, &app));
}

#[test]
fn a_request_needs_a_cloud_answer_being_written_and_the_yes() {
    let room = Room::new("yes-send");
    let chats = room.chats();
    let id = room.session();
    let beside = room.session();
    allows(&chats, id);
    assert!(!chats.may_send_to_cloud(id), "no answer is being written");

    let local = writes(&room, &chats, id);
    assert!(!chats.may_send_to_cloud(id), "the answer is a local one");
    assert!(chats.stop(id, local));
    chats.withdraw_cloud(id).unwrap();

    let answer = writes_in_the_cloud(&room, &chats, id);
    sql(&room, "DELETE FROM cloud_allowed");
    assert!(!chats.may_send_to_cloud(id), "there is no yes");
    allows(&chats, id);
    assert!(chats.may_send_to_cloud(id));
    assert!(!chats.may_send_to_cloud(beside), "another chat's answer");
    assert!(chats.stop(id, answer));
    assert!(!chats.may_send_to_cloud(id), "it was stopped");
}

#[test]
fn nothing_is_sent_once_the_folder_or_the_store_is_not_as_it_was() {
    let room = Room::new("yes-folder");
    let chats = room.chats();
    let id = room.session();
    let app = room.scratch.project();
    room.scratch.dir(&app);
    allows(&chats, id);
    writes_in_the_cloud(&room, &chats, id);
    assert!(chats.may_send_to_cloud(id));

    let aside = move_aside(&room, &app);
    assert!(!chats.may_send_to_cloud(id), "the folder is gone");
    fs::create_dir(&app).unwrap();
    assert!(!chats.may_send_to_cloud(id), "another folder is there");
    fs::remove_dir(&app).unwrap();
    fs::rename(&aside, &app).unwrap();
    assert!(chats.may_send_to_cloud(id));

    // The same folder, reached by another way than when the owner asked.
    let projects = app.parent().unwrap();
    let moved = move_aside(&room, projects);
    room.scratch.link(&moved, projects);
    assert!(!chats.may_send_to_cloud(id), "it leads elsewhere");
    fs::remove_file(projects).unwrap();
    fs::rename(&moved, projects).unwrap();
    assert!(chats.may_send_to_cloud(id));

    sql(&room, "ALTER TABLE cloud_allowed RENAME TO away");
    assert!(!chats.may_send_to_cloud(id), "the yes can't be read");
    sql(&room, "ALTER TABLE away RENAME TO cloud_allowed");
    assert!(chats.may_send_to_cloud(id));
    sql(&room, "ALTER TABLE sessions RENAME TO away");
    assert!(!chats.may_send_to_cloud(id), "the chat can't be read");
    sql(&room, "ALTER TABLE away RENAME TO sessions");
}

/// The folder is looked at without the lock, so the owner can be quicker.
#[test]
fn an_answer_stopped_while_the_folder_is_looked_at_sends_nothing() {
    let room = Room::new("yes-race");
    let (reached, at_folder) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let armed = Arc::new(AtomicBool::new(false));
    let is_armed = Arc::clone(&armed);
    let var = room.scratch.var(&[]);
    let chats = Chats::new(Desk {
        var: Box::new(move |name| {
            if is_armed.swap(false, Ordering::SeqCst) {
                reached.send(()).unwrap();
                wait.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
            }
            var(name)
        }),
        ..room.desk()
    })
    .unwrap();
    let id = room.session();
    allows(&chats, id);
    let answer = writes_in_the_cloud(&room, &chats, id);
    assert!(chats.may_send_to_cloud(id));

    armed.store(true, Ordering::SeqCst);
    let may = thread::scope(|scope| {
        let asking = scope.spawn(|| chats.may_send_to_cloud(id));
        at_folder.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(chats.stop(id, answer));
        go.send(()).unwrap();
        asking.join().unwrap()
    });
    assert!(!may);
}

#[test]
fn withdrawing_mid_answer_ends_it_and_nothing_more_is_sent() {
    let room = Room::new("yes-withdraw");
    let chats = Arc::new(room.chats());
    let id = room.session();
    let app = room.scratch.project();
    room.scratch.dir(&app);
    allows(&chats, id);
    let answer = writes_in_the_cloud(&room, &chats, id);
    server_in(&room, app.clone());
    let stand = gateway();
    let mut with = upstream(&stand, true);
    let theirs = Arc::clone(&chats);
    with.may_send = Box::new(move || theirs.may_send_to_cloud(id));
    let relay = Relay::start(with).unwrap();
    assert_eq!(ask(&relay), 200);
    assert_eq!(stand.seen.lock().unwrap().len(), 1);

    chats.withdraw_cloud(id).unwrap();
    let (state, _, why) = room.end_of(answer);
    assert_eq!((state, why.as_str()), (State::Stopped, STOPPED));
    room.engine_did(|log| log.stops == 1);
    assert_eq!(ask(&relay), 403);
    assert_eq!(stand.seen.lock().unwrap().len(), 1);
    assert_eq!(server(&room), None);
    assert!(!is_allowed(&room, &app));
    // The relay was closed while the yes still stood: before all the rest.
    assert_eq!(*room.cloud_closed.lock().unwrap(), [1]);
    let kept: Vec<Message> = room.saved(id).into_iter().map(Message::from).collect();
    assert_eq!(kept.last().unwrap().state, State::Stopped);
}

#[test]
fn withdrawing_one_project_leaves_the_others_and_local_answers() {
    let room = Room::new("yes-only");
    let chats = room.chats();
    let id = room.session();
    let (other, there) = other_project(&room);
    room.scratch.dir(&room.scratch.project());
    allows(&chats, id);
    allows(&chats, there);
    writes_in_the_cloud(&room, &chats, there);
    server_in(&room, other.clone());

    chats.withdraw_cloud(id).unwrap();
    assert!(chats.may_send_to_cloud(there));
    assert_eq!(server(&room), Some(other.clone()));
    assert!(is_allowed(&room, &other));

    // A local answer in the project goes on.
    chats.withdraw_cloud(there).unwrap();
    store_local(&room, id);
    let local = writes(&room, &chats, id);
    chats.withdraw_cloud(id).unwrap();
    room.stage.go();
    assert_eq!(room.end_of(local).0, State::Complete);
}

fn store_local(room: &Room, id: i64) {
    let mut store = Store::open(&room.db()).unwrap();
    store.set_session_cloud(SessionId(id), false).unwrap();
}

#[test]
fn a_server_whose_project_cannot_be_told_is_stopped() {
    let room = Room::new("yes-gone");
    let chats = room.chats();
    let id = room.session();
    let app = room.scratch.project();
    room.scratch.dir(&app);
    allows(&chats, id);
    let (other, _) = other_project(&room);
    server_in(&room, other);

    let aside = move_aside(&room, &app);
    chats.withdraw_cloud(id).unwrap();
    assert_eq!(server(&room), None);
    // The yes went, though the folder was not there to be looked at.
    fs::rename(&aside, &app).unwrap();
    assert!(!is_allowed(&room, &app));
}

#[test]
fn a_store_that_fails_still_ends_the_answer_and_says_so() {
    let room = Room::new("yes-broken");
    let chats = room.chats();
    let id = room.session();
    let app = room.scratch.project();
    room.scratch.dir(&app);
    allows(&chats, id);
    let answer = writes_in_the_cloud(&room, &chats, id);
    server_in(&room, app);

    sql(&room, "DROP TABLE cloud_allowed");
    let failed = chats.withdraw_cloud(id);
    refused(failed, ErrorKind::Store, "the project is still allowed");
    assert_eq!(room.end_of(answer).0, State::Stopped);
    assert_eq!(server(&room), None);
    assert!(!chats.may_send_to_cloud(id));
}

#[test]
fn a_worktree_counts_as_its_project() {
    let room = Room::new("yes-worktree");
    let app = room.repository();
    let chats = room.chats();
    let pick = FolderPick::NewWorktree {
        project: "app".into(),
        task: "x".into(),
    };
    let tree = chats.create(&pick, &[]).unwrap();
    let kept = room.home().join("Documents/Projects/.rook-worktrees/app/x");
    let id = room.session();

    let question = chats.ask_cloud(tree).unwrap();
    assert!(question.description.contains("the project app to"));
    chats.allow_cloud(tree, Some(&question.token)).unwrap();
    assert!(is_allowed(&room, &app) && !is_allowed(&room, &kept));
    let answer = writes_in_the_cloud(&room, &chats, tree);
    assert!(chats.may_send_to_cloud(tree));
    server_in(&room, kept);

    // Withdrawn from a chat of the project itself.
    chats.withdraw_cloud(id).unwrap();
    assert_eq!(room.end_of(answer).0, State::Stopped);
    assert_eq!(server(&room), None);
}
