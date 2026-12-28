//! The chat without a window, against a stand-in engine and with a fake home.
//! Nothing here starts a process.

mod cards;
mod chat_memory;
mod chosen;
mod cloud;
mod consent;
mod delete;
pub mod engine;
mod folders;
mod forget;
mod git;
mod models;
mod modes;
mod notes;
mod others;
mod remember;
mod remove;
mod rename;
mod roles;
mod search;
mod worktrees;
mod writes;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::json;

use super::folders::Doing;
use super::view::{CardChange, CardFile, CardLines, ChangedFile, FolderView, can_allow};
use super::*;
use crate::change::{Ending, Form, Unshown};
use crate::git::patch::{Hunk, Line, LineKind};
use crate::policy::Action;
use crate::policy::testing::Scratch;
use crate::store;
use crate::store::notes::{NotesUsed, Remembered};
use engine::{ASKED, Does, MAX_MESSAGE, Stage};

/// A fake home with a project, a store in it, and the engine's stage.
pub struct Room {
    scratch: Scratch,
    pub stage: Stage,
    told: Arc<(Mutex<Vec<ChatEvent>>, Condvar)>,
    /// While this is locked, the listener is stuck.
    ears: Arc<Mutex<()>>,
    memory_off: Arc<AtomicBool>,
    /// The folder a pretend cloud server works in, until it is stopped.
    cloud_server: Arc<Mutex<Option<PathBuf>>>,
    /// How many yeses the store held each time its relay was closed.
    cloud_closed: Arc<Mutex<Vec<i64>>>,
    /// What the relay of the last cloud engine would ask before a request.
    may_send: Arc<Mutex<Option<MaySend>>>,
}

/// How many projects the store at `db` holds a yes for.
fn yeses(db: &Path) -> i64 {
    let db = rusqlite::Connection::open(db).unwrap();
    let count = "SELECT count(*) FROM cloud_allowed";
    db.query_row(count, [], |row| row.get(0)).unwrap_or(-1)
}

impl Room {
    pub fn new(name: &str) -> Room {
        let scratch = Scratch::new(&format!("chat-{name}"));
        let room = Room {
            stage: Stage::default(),
            told: Arc::default(),
            ears: Arc::default(),
            memory_off: Arc::default(),
            cloud_server: Arc::default(),
            cloud_closed: Arc::default(),
            may_send: Arc::default(),
            scratch,
        };
        // The scratch folder removes only what it made itself.
        room.scratch.file(&room.db(), "");
        let private = fs::Permissions::from_mode(0o700);
        fs::set_permissions(room.scratch.data(), private).unwrap();
        room
    }

    pub fn home(&self) -> PathBuf {
        self.scratch.home()
    }

    fn db(&self) -> PathBuf {
        self.scratch.data().join(store::file::FILE_NAME)
    }

    /// Has a file Rook may make in the project removed with the room.
    pub fn may_make(&self, name: &str) {
        self.scratch.adopt(&self.scratch.project().join(name));
    }

    pub fn desk(&self) -> Desk {
        let (db, stage) = (self.db(), self.stage.clone());
        let (told, ears) = (Arc::clone(&self.told), Arc::clone(&self.ears));
        let (cloud, may_send) = (self.stage.clone(), Arc::clone(&self.may_send));
        Desk {
            cloud: Box::new(move |ask| {
                *may_send.lock().unwrap() = Some(ask);
                cloud.cloud_chosen()
            }),
            open_store: Box::new(move || Store::open(&db)),
            engine: Box::new(move |pinned| Ok(stage.chosen(pinned))),
            var: Box::new(self.scratch.var(&[])),
            memory_on: {
                let off = Arc::clone(&self.memory_off);
                Box::new(move || !off.load(Ordering::SeqCst))
            },
            tell: Box::new(move |event| {
                drop(ears.lock().unwrap());
                told.0.lock().unwrap().push(event.clone());
                told.1.notify_all();
            }),
            save_every: Duration::ZERO,
            git: {
                let home = self.home();
                Box::new(move || Ok(worktrees::git_of(home.clone())))
            },
            close_cloud: {
                let (server, closed, db) = (
                    Arc::clone(&self.cloud_server),
                    Arc::clone(&self.cloud_closed),
                    self.db(),
                );
                Box::new(move |is_meant| {
                    let server = server.lock().unwrap();
                    if server.as_ref().is_some_and(|folder| is_meant(folder)) {
                        closed.lock().unwrap().push(yeses(&db));
                    }
                })
            },
            stop_cloud: {
                let server = Arc::clone(&self.cloud_server);
                Box::new(move |is_meant| {
                    server.lock().unwrap().take_if(|folder| is_meant(folder));
                })
            },
        }
    }

    pub fn chats(&self) -> Chats {
        Chats::new(self.desk()).unwrap()
    }

    /// A new session in the project.
    pub fn session(&self) -> i64 {
        self.session_in(self.scratch.project())
    }

    /// A new session bound to `project`, whatever is there.
    pub fn session_in(&self, project: PathBuf) -> i64 {
        let folder = Folder::Project(project);
        let mut store = Store::open(&self.db()).unwrap();
        store.create_session(&folder, "").unwrap().0
    }

    /// What the store holds, read afresh.
    pub fn saved(&self, id: i64) -> Vec<store::Message> {
        let store = Store::open(&self.db()).unwrap();
        store.messages(SessionId(id)).unwrap()
    }

    /// Waits until the events so far satisfy `enough`, and returns them.
    fn events(&self, enough: impl Fn(&[ChatEvent]) -> bool) -> Vec<ChatEvent> {
        let limit = Duration::from_secs(10);
        let told = self.told.0.lock().unwrap();
        let (told, late) = self
            .told
            .1
            .wait_timeout_while(told, limit, |told| !enough(told))
            .unwrap();
        assert!(!late.timed_out(), "the events never came: {told:?}");
        told.clone()
    }

    /// Waits for the end of `answer`: how it ended, by which model, and why.
    fn end_of(&self, answer: i64) -> (State, Option<String>, String) {
        let find = |events: &[ChatEvent]| {
            events.iter().find_map(|event| match &event.what {
                What::Ended {
                    answer: ended,
                    state,
                    model,
                    problem,
                    ..
                } if *ended == answer => {
                    let problem = problem.clone().map(|problem| problem.0);
                    Some((*state, model.clone(), problem.unwrap_or_default()))
                }
                _ => None,
            })
        };
        find(&self.events(|events| find(events).is_some())).unwrap()
    }

    /// Waits until `text` was sent for `answer`.
    fn hears(&self, answer: i64, text: &str) {
        self.events(|events| said(events, answer) == text);
    }

    /// Waits until the window has all that is queued for the chat. Not for one
    /// that is closed, whose window is gone.
    fn hears_all(&self, chats: &Chats, id: i64) {
        let now = chats.inner.lock();
        let (closing, last) = (now.closing, now.live[&SessionId(id)].seq);
        drop(now);
        if closing {
            return;
        }
        self.events(|events| events.iter().any(|e| e.session == id && e.seq == last));
    }

    /// Waits until the engine did what `enough` looks for.
    fn engine_did(&self, enough: impl Fn(&engine::Log) -> bool) {
        for _ in 0..1000 {
            if enough(&self.stage.log()) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("the engine never did it: {:?}", self.stage.log());
    }
}

/// The text of `answer` in `events`.
fn said(events: &[ChatEvent], answer: i64) -> String {
    let text = |event: &ChatEvent| match &event.what {
        What::Text { answer: by, text } if *by == answer => Some(text.0.clone()),
        _ => None,
    };
    events.iter().filter_map(text).collect()
}

fn complete(text: &'static str) -> [Does; 2] {
    [Does::Say(text), Does::Done(Some("m"))]
}

/// `text` as the engine's log has it, sent to its start number `start`.
fn prompt(start: usize, text: &str) -> (usize, String, String) {
    (start, ASKED.to_string(), text.to_string())
}

fn kind<T>(result: Result<T, ChatError>) -> ErrorKind {
    match result {
        Ok(_) => panic!("it should be refused"),
        Err(error) => error.kind,
    }
}

#[test]
fn an_answer_is_streamed_in_order_and_saved_with_the_model_that_gave_it() {
    let room = Room::new("stream");
    let chats = room.chats();
    let id = room.session();
    // The engine reports another model than the one it was asked for.
    room.stage.plays([
        Does::Say("one "),
        Does::Wait,
        Does::Say("two "),
        Does::Wait,
        Does::Say("three"),
        Does::Done(Some("other-model")),
    ]);
    let answer = chats.send(id, "count".into()).unwrap();
    room.hears(answer, "one ");
    room.stage.go();
    room.hears(answer, "one two ");
    room.stage.go();
    let end = room.end_of(answer);
    assert_eq!(
        end,
        (State::Complete, Some("other-model".into()), String::new())
    );

    let events = room.events(|_| true);
    assert_eq!(said(&events, answer), "one two three");
    let numbers: Vec<_> = events.iter().map(|event| event.seq).collect();
    assert_eq!(numbers, (1..=numbers.len() as u64).collect::<Vec<_>>());
    let What::Started {
        question: Some(question),
        answer: started,
    } = &events[0].what
    else {
        panic!("{events:?}");
    };
    assert_eq!(question.text.0, "count");
    assert_eq!((started.id, started.state), (answer, State::Running));

    let saved = room.saved(id);
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].content, "count");
    assert_eq!(saved[1].content, "one two three");
    assert_eq!(saved[1].state, Progress::Complete);
    assert_eq!(saved[1].engine.as_deref(), Some("stand-in"));
    assert_eq!(saved[1].model.as_deref(), Some("other-model"));
    let log = room.stage.log();
    assert_eq!(log.starts, [room.scratch.project()]);
    assert_eq!(log.prompts, [prompt(1, "count")]);
}

/// An event that woke nobody would wait until something else did. Here the test
/// is the thread that hands events on.
#[test]
fn a_queued_event_wakes_the_thread_that_hands_it_on() {
    let now = Mutex::new(Now::default());
    let mut waiting = now.lock().unwrap();
    let changed = Arc::clone(&waiting.changed);
    thread::scope(|scope| {
        // It gets the lock only once the wait below has let go of it, so its
        // wake can't come too early.
        scope.spawn(|| {
            let event = What::Answered {
                answer: 1,
                number: 1,
            };
            now.lock().unwrap().tell(SessionId(1), event);
        });
        while waiting.events.is_empty() {
            let woken = changed.wait_timeout(waiting, Duration::from_secs(10));
            let (now, timeout) = woken.unwrap();
            assert!(!timeout.timed_out(), "nothing woke it");
            waiting = now;
        }
    });
}

#[test]
fn an_engine_that_names_no_model_gets_none() {
    let room = Room::new("nameless");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([Does::Say("hi"), Does::Done(None)]);
    let answer = chats.send(id, "hello".into()).unwrap();
    assert_eq!(room.end_of(answer).1, None);
    assert_eq!(room.saved(id)[1].model, None);
}

#[test]
fn a_stop_keeps_the_part_and_reaches_the_engine() {
    let room = Room::new("stop");
    let chats = room.chats();
    let id = room.session();
    room.stage
        .plays([Does::Say("half"), Does::Wait, Does::Say(" more")]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.hears(answer, "half");
    assert!(chats.stop(id, answer));
    assert_eq!(room.stage.log().stops, 1);
    let end = room.end_of(answer);
    assert_eq!(end, (State::Stopped, None, String::new()));
    let last = room.saved(id).pop().unwrap();
    assert_eq!(
        (last.content.as_str(), last.state),
        ("half", Progress::Stopped)
    );
    // The conversation is given up as well.
    room.engine_did(|log| log.ended == 1);
    assert_eq!(said(&room.events(|_| true), answer), "half");
}

#[test]
fn a_late_stop_changes_nothing_and_ends_no_other_answer() {
    let room = Room::new("latestop");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays(complete("done"));
    let first = chats.send(id, "a".into()).unwrap();
    room.end_of(first);
    assert!(!chats.stop(id, first));

    room.stage
        .plays([Does::Say("next"), Does::Wait, Does::Done(None)]);
    let second = chats.send(id, "b".into()).unwrap();
    room.hears(second, "next");
    assert!(!chats.stop(id, first));
    room.stage.go();
    assert_eq!(room.end_of(second).0, State::Complete);
    assert_eq!(room.saved(id)[1].state, Progress::Complete);
    assert_eq!(room.stage.log().stops, 0);
}

#[test]
fn a_stop_that_races_the_end_leaves_one_end() {
    let room = Room::new("race");
    let chats = room.chats();
    let id = room.session();
    for _ in 0..50 {
        room.stage
            .plays([Does::Say("x"), Does::Wait, Does::Done(Some("m"))]);
        let answer = chats.send(id, "go".into()).unwrap();
        room.hears(answer, "x");
        let together = Barrier::new(2);
        let stopped = thread::scope(|scope| {
            scope.spawn(|| {
                together.wait();
                room.stage.go();
            });
            together.wait();
            chats.stop(id, answer)
        });
        let state = room.end_of(answer).0;
        let expected = if stopped {
            State::Stopped
        } else {
            State::Complete
        };
        assert_eq!(state, expected);
        let last = room.saved(id).pop().unwrap();
        assert_eq!(State::from(last.state), state);
        let ends = |event: &&ChatEvent| matches!(event.what, What::Ended { answer: by, .. } if by == answer);
        assert_eq!(room.events(|_| true).iter().filter(ends).count(), 1);
        // A `go` that came after the stop must not end the next wait.
        room.stage.clear_go();
    }
}

#[test]
fn a_stop_before_the_engine_has_started_sends_it_nothing() {
    let room = Room::new("slowstart");
    room.stage.starts_slowly();
    let chats = room.chats();
    let id = room.session();
    let answer = chats.send(id, "go".into()).unwrap();
    room.engine_did(|log| log.waits == 1);
    // It doesn't wait for the engine.
    assert!(chats.stop(id, answer));
    assert_eq!(room.end_of(answer).0, State::Stopped);
    room.stage.go();
    room.engine_did(|log| log.ended == 1);
    assert!(room.stage.log().prompts.is_empty());
}

#[test]
fn a_question_that_is_stopped_while_the_engine_waits_is_never_sent() {
    let room = Room::new("slowsend");
    let chats = room.chats();
    let id = room.session();
    // The first goes to a new conversation, the third to one that is kept.
    for sent in [0, 1] {
        room.stage.sends_slowly(true);
        let waits = room.stage.log().waits;
        let answer = chats.send(id, "never".into()).unwrap();
        room.engine_did(|log| log.waits == waits + 1);
        assert!(chats.stop(id, answer));
        room.stage.go();
        room.engine_did(|log| log.ended == sent + 1);
        assert_eq!(room.end_of(answer).0, State::Stopped);
        assert_eq!(room.stage.log().prompts.len(), sent);

        room.stage.sends_slowly(false);
        room.stage.plays(complete("yes"));
        room.end_of(chats.send(id, "go".into()).unwrap());
    }
}

#[test]
fn a_folder_that_changes_while_the_engine_waits_gets_no_question() {
    let room = Room::new("folderwaits");
    let chats = room.chats();
    let projects = room.scratch.home().join("Documents/Projects");
    let (folder, other) = (projects.join("moves"), projects.join("other"));
    room.scratch.dir(&other);
    for (is_retry, is_gone) in [(false, true), (false, false), (true, true), (true, false)] {
        room.scratch.dir(&folder);
        let id = room.session_in(folder.clone());
        if is_retry {
            room.stage.plays([Does::Crash]);
            room.end_of(chats.send(id, "go".into()).unwrap());
        }
        let before = room.stage.log();
        room.stage.sends_slowly(true);
        let answer = match is_retry {
            true => chats.retry(id).unwrap(),
            false => chats.send(id, "go".into()).unwrap(),
        };
        room.engine_did(|log| log.waits == before.waits + 1);
        fs::remove_dir(&folder).unwrap();
        if !is_gone {
            room.scratch.link(&other, &folder);
        }
        room.stage.go();
        let (state, _, problem) = room.end_of(answer);
        let why = if is_gone { "missing" } else { "somewhere else" };
        assert_eq!(state, State::Failed);
        assert!(problem.contains(why), "{problem}");
        assert_eq!(room.stage.log().prompts.len(), before.prompts.len());
        room.stage.sends_slowly(false);
        if !is_gone {
            // Another project is no folder of this conversation: no retry there.
            assert_eq!(kind(chats.retry(id)), ErrorKind::Refused);
            fs::remove_file(&folder).unwrap();
        }
    }
}

#[test]
fn a_project_that_leads_to_home_is_refused() {
    let room = Room::new("folderhome");
    let chats = room.chats();
    let folder = room.scratch.home().join("Documents/Projects/swapped");
    room.scratch.dir(&folder);
    let id = room.session_in(folder.clone());
    room.stage.plays([Does::Crash]);
    room.end_of(chats.send(id, "go".into()).unwrap());
    fs::remove_dir(&folder).unwrap();
    room.scratch.link(&room.scratch.home(), &folder);
    let why = format!("leads to {} and", room.scratch.home().display());
    for result in [chats.send(id, "go".into()), chats.retry(id)] {
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Refused);
        assert!(error.message.contains(&why), "{error}");
    }
    assert_eq!(room.saved(id).len(), 2);
    assert_eq!(room.stage.log().prompts.len(), 1);
}

#[test]
fn another_model_or_folder_gets_a_conversation_of_its_own() {
    let room = Room::new("changed");
    let chats = room.chats();
    // The Projects folder is a link here, which may lead to another disk later. A
    // project that is a link itself isn't used.
    let projects = room.scratch.home().join("Documents/Projects");
    let disks = ["disk1", "disk2"].map(|name| room.scratch.root.join(name));
    for disk in &disks {
        room.scratch.dir(&disk.join("app"));
    }
    fs::remove_dir(room.scratch.project()).unwrap();
    fs::remove_dir(&projects).unwrap();
    room.scratch.link(&disks[0], &projects);
    let id = room.session_in(projects.join("app"));
    let ask = |text: &str| {
        room.stage.plays(complete("yes"));
        let answer = chats.send(id, text.into()).unwrap();
        assert_eq!(room.end_of(answer).0, State::Complete);
        room.stage.log().prompts.pop().unwrap()
    };
    assert_eq!(ask("one"), prompt(1, "one"));
    let mut store = Store::open(&room.db()).unwrap();
    store.pin_model(SessionId(id), Some("other-model")).unwrap();
    let (start, model, text) = ask("two");
    assert_eq!((start, model.as_str()), (2, "other-model"));
    assert!(text.contains("\"one\""), "{text}");

    fs::remove_file(&projects).unwrap();
    room.scratch.link(&disks[1], &projects);
    let (start, _, text) = ask("three");
    assert_eq!(start, 3);
    assert!(text.contains("\"two\""), "{text}");
    assert_eq!(room.stage.log().starts[2], disks[1].join("app"));
}

#[test]
fn an_answer_that_ends_early_names_the_model_that_wrote_it() {
    let room = Room::new("earlymodel");
    let chats = room.chats();
    let id = room.session();
    let begins = [Does::Model("m"), Does::Say("half")];
    room.stage
        .plays(begins.clone().into_iter().chain([Does::Wait]));
    let stopped = chats.send(id, "go".into()).unwrap();
    room.hears(stopped, "half");
    let view = chats.open(Some(id)).unwrap();
    assert_eq!(view.messages[1].model.as_deref(), Some("m"));
    chats.stop(id, stopped);
    room.stage.plays(begins.into_iter().chain([Does::Crash]));
    let failed = chats.send(id, "go".into()).unwrap();
    for (answer, state) in [(stopped, State::Stopped), (failed, State::Failed)] {
        let end = room.end_of(answer);
        assert_eq!((end.0, end.1.as_deref()), (state, Some("m")));
    }
    let saved = room.saved(id);
    assert_eq!(saved[1].model.as_deref(), Some("m"));
    assert_eq!(saved[3].model.as_deref(), Some("m"));
}

#[test]
fn a_retry_asks_again_without_the_answer_that_failed() {
    let room = Room::new("retry");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays(complete("first answer"));
    room.end_of(chats.send(id, "first".into()).unwrap());
    room.stage.plays([Does::Say("a bad part"), Does::Crash]);
    let failed = chats.send(id, "second".into()).unwrap();
    assert_eq!(room.end_of(failed).0, State::Failed);

    room.stage.plays(complete("good"));
    let again = chats.retry(id).unwrap();
    assert_eq!(room.end_of(again).0, State::Complete);
    let log = room.stage.log();
    let (start, _, prompt) = log.prompts.last().unwrap();
    assert_eq!(*start, 2, "it must be a conversation of its own");
    assert!(prompt.ends_with("\nsecond"), "{prompt}");
    assert!(prompt.contains("first answer") && !prompt.contains("a bad part"));

    // Nothing is thrown away, and the question is there once.
    let saved = room.saved(id);
    let texts: Vec<_> = saved.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(
        texts,
        ["first", "first answer", "second", "a bad part", "good"]
    );
    let started = room
        .events(|_| true)
        .into_iter()
        .find_map(|e| match e.what {
            What::Started { question, answer } if answer.id == again => Some(question),
            _ => None,
        });
    assert_eq!(started, Some(None));
    assert_eq!(kind(chats.retry(id)), ErrorKind::NothingToRetry);
}

#[test]
fn a_retry_waits_for_the_old_answer_and_gets_none_of_it() {
    let room = Room::new("retryearly");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([
        Does::Say("old"),
        Does::WaitDeaf,
        Does::Say(" late"),
        Does::Done(None),
    ]);
    let old = chats.send(id, "go".into()).unwrap();
    room.hears(old, "old");
    room.engine_did(|log| log.waits == 1);
    assert!(chats.stop(id, old));

    room.stage.plays(complete("new"));
    // Taken at once, though the engine still works on the old answer.
    let new = chats.retry(id).unwrap();
    assert_eq!(room.stage.log().prompts.len(), 1);
    assert_eq!(kind(chats.retry(id)), ErrorKind::Busy);
    // Its text comes now, though it was stopped.
    room.stage.go();
    assert_eq!(room.end_of(new).0, State::Complete);
    let events = room.events(|_| true);
    assert_eq!(said(&events, old), "old");
    assert_eq!(said(&events, new), "new");
    let saved = room.saved(id);
    assert_eq!(saved[1].content, "old");
    assert_eq!(saved[1].state, Progress::Stopped);
    assert_eq!(saved[2].content, "new");
}

#[test]
fn a_retry_that_is_stopped_while_it_waits_never_reaches_the_engine() {
    let room = Room::new("retrystopped");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([Does::Say("old"), Does::WaitDeaf]);
    let old = chats.send(id, "go".into()).unwrap();
    room.engine_did(|log| log.waits == 1);
    assert!(chats.stop(id, old));
    let new = chats.retry(id).unwrap();
    assert!(chats.stop(id, new));
    assert_eq!(room.end_of(new).0, State::Stopped);
    room.stage.go();
    room.engine_did(|log| log.ended == 1);
    assert_eq!(room.stage.log().prompts.len(), 1);
}

#[test]
fn of_two_sends_at_once_one_is_refused() {
    let room = Room::new("twosends");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([Does::Wait, Does::Done(None)]);
    let together = Barrier::new(2);
    let send = |text: &str| {
        together.wait();
        chats.send(id, text.into())
    };
    let results = thread::scope(|scope| {
        let one = scope.spawn(|| send("one"));
        let two = scope.spawn(|| send("two"));
        [one.join().unwrap(), two.join().unwrap()]
    });
    let (sent, refused): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);
    assert_eq!((sent.len(), refused.len()), (1, 1));
    for result in refused {
        assert_eq!(kind(result), ErrorKind::Busy);
    }
    room.stage.go();
    for answer in sent {
        room.end_of(answer.unwrap());
    }
    assert_eq!(room.saved(id).len(), 2);
    assert_eq!(room.stage.log().prompts.len(), 1);
}

#[test]
fn two_sessions_answer_one_after_the_other_and_count_apart() {
    let room = Room::new("twosessions");
    let chats = room.chats();
    let (a, b) = (room.session(), room.session());
    room.stage
        .plays([Does::Say("a"), Does::Wait, Does::Done(None)]);
    let first = chats.send(a, "x".into()).unwrap();
    room.hears(first, "a");
    room.stage.plays(complete("b"));
    let second = chats.send(b, "y".into()).unwrap();
    room.stage.go();
    assert_eq!(room.end_of(first).0, State::Complete);
    assert_eq!(room.end_of(second).0, State::Complete);
    // Each counts its own events.
    let events = room.events(|_| true);
    for id in [a, b] {
        let own = events.iter().filter(|event| event.session == id);
        let numbers: Vec<_> = own.map(|event| event.seq).collect();
        assert_eq!(numbers, [1, 2, 3]);
    }
}

#[test]
fn a_crash_keeps_the_part_says_why_and_the_chat_goes_on() {
    let room = Room::new("crash");
    let chats = room.chats();
    let id = room.session();
    for (step, why) in [
        (Does::Crash, "the engine has crashed"),
        (Does::Panic, "Rook made a mistake"),
    ] {
        room.stage.plays([Does::Say("half"), step]);
        let answer = chats.send(id, "go".into()).unwrap();
        let (state, model, problem) = room.end_of(answer);
        assert_eq!((state, model), (State::Failed, None));
        assert!(problem.contains(why), "{problem}");
        let last = room.saved(id).pop().unwrap();
        assert_eq!(last.content, "half");
        assert_eq!(last.state, Progress::Failed);
        assert_eq!(last.problem, Some(problem));
    }
    room.stage.plays(complete("fine"));
    let answer = chats.send(id, "again".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
}

/// The `slow` and `text` events so far, in order.
fn slow_and_text(room: &Room) -> Vec<&'static str> {
    let events = room.events(|_| true);
    let kind = |event: &ChatEvent| match &event.what {
        What::Slow { .. } => Some("slow"),
        What::Text { .. } => Some("text"),
        _ => None,
    };
    events.iter().filter_map(kind).collect()
}

#[test]
fn a_slow_model_is_said_before_its_answer_and_stays_under_it() {
    let room = Room::new("slow");
    let chats = room.chats();
    let id = room.session();
    room.stage.has_a_slow_model();
    room.stage
        .plays([Does::Wait, Does::Say("there"), Does::Done(Some("m"))]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.events(|events| {
        let slow = |event: &ChatEvent| matches!(event.what, What::Slow { .. });
        events.iter().any(slow)
    });
    // Saved before the first word, so that a crash keeps it.
    let part = room.saved(id).pop().unwrap();
    assert_eq!(part.problem.as_deref(), Some(view::SLOW_WARNING));
    room.stage.go();

    // Complete, not failed, with the warning under it.
    let warning = view::SLOW_WARNING.to_string();
    let end = (State::Complete, Some("m".into()), warning.clone());
    assert_eq!(room.end_of(answer), end);
    assert_eq!(slow_and_text(&room), ["slow", "text"]);
    drop(chats);
    let view = room.chats().open(Some(id)).unwrap();
    assert_eq!(view.messages[1].state, State::Complete);
    assert_eq!(view.messages[1].problem, Some(Private(warning)));
}

#[test]
fn an_answer_to_a_chat_that_was_not_repeated_whole_says_so_and_keeps_it() {
    let room = Room::new("cut");
    let chats = room.chats();
    let id = room.session();
    room.stage
        .plays([Does::SayBytes(20_000), Does::Done(Some("m"))]);
    let first = chats.send(id, "one".into()).unwrap();
    assert_eq!(room.end_of(first).2, "");

    // An engine that wasn't there gets the chat again, within what it takes.
    room.stage.loses_its_sessions();
    room.stage.takes_first_prompts_of(1024);
    room.stage.plays([Does::Wait, Does::Done(Some("m"))]);
    let answer = chats.send(id, "two".into()).unwrap();
    room.engine_did(|log| log.prompts.len() == 2 && log.waits == 1);

    let sent = room.stage.log().prompts[1].2.clone();
    assert!(sent.len() <= 1024, "{}", sent.len());
    assert!(sent.starts_with("This goes on") && sent.ends_with("\ntwo"));
    // Saved before the answer ends, so a reload has it.
    let note = view::CUT_HISTORY.to_string();
    assert_eq!(room.saved(id).pop().unwrap().problem, Some(note.clone()));
    room.stage.go();
    assert_eq!(room.end_of(answer).2, note);
    drop(chats);
    let view = room.chats().open(Some(id)).unwrap();
    assert_eq!(view.messages[3].problem, Some(Private(note)));
}

#[test]
fn a_model_that_turns_slow_in_an_answer_that_fails_has_both_sentences() {
    let room = Room::new("turns-slow");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([
        Does::Say("half"),
        Does::Slow,
        Does::Say(" more"),
        Does::Crash,
    ]);
    let answer = chats.send(id, "go".into()).unwrap();

    let (state, _, problem) = room.end_of(answer);

    assert_eq!(state, State::Failed);
    assert!(problem.contains("the engine has crashed"), "{problem}");
    assert!(problem.ends_with(view::SLOW_WARNING), "{problem}");
    assert_eq!(problem.matches(view::SLOW_WARNING).count(), 1);
    assert_eq!(room.saved(id).pop().unwrap().problem, Some(problem));
    // Said once, before what was written from then on.
    assert_eq!(slow_and_text(&room), ["text", "slow", "text"]);
}

#[test]
fn a_refusal_is_shown_as_it_is() {
    let room = Room::new("refusal");
    let chats = room.chats();
    let id = room.session();
    let why = "there are too many files. Start a project chat";
    room.stage.refuses(why);
    let answer = chats.send(id, "go".into()).unwrap();
    let (state, _, problem) = room.end_of(answer);
    assert_eq!((state, problem.as_str()), (State::Failed, why));
}

/// What a refusal keeps from the model is for the owner to read.
#[test]
fn a_refused_start_tells_the_owner_the_value_kept_from_the_model() {
    let room = Room::new("refusal-value");
    let chats = room.chats();
    let id = room.session();
    let odd = room.home().join("odd");
    let config = "[core]\n\thooksPath = ~sesame/hooks\n";
    room.scratch.repository(&odd, config);
    let desk = room.desk();
    let policy = Policy::new(&desk.var).unwrap();
    room.stage
        .refuses_with(policy.session_folder(&odd).unwrap_err());
    let answer = chats.send(id, "go".into()).unwrap();
    let (_, _, problem) = room.end_of(answer);
    assert!(problem.contains("~sesame/hooks"), "{problem}");
}

#[test]
fn an_engine_that_cant_start_is_named_as_the_cause() {
    let room = Room::new("nostart");
    let chats = room.chats();
    let id = room.session();
    room.stage.breaks("could not start: no such program");
    let answer = chats.send(id, "go".into()).unwrap();
    let (state, _, problem) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(problem.contains("no such program"), "{problem}");
    // The question is safe, and a retry can still answer it.
    room.stage.plays(complete("now"));
    let again = chats.retry(id).unwrap();
    assert_eq!(room.end_of(again).0, State::Complete);
}

#[test]
fn a_running_engine_gets_only_the_new_question() {
    let room = Room::new("goeson");
    let chats = room.chats();
    let id = room.session();
    for text in ["one", "two"] {
        room.stage.plays(complete("yes"));
        room.end_of(chats.send(id, text.into()).unwrap());
    }
    assert_eq!(room.stage.log().prompts[1], prompt(1, "two"));

    // The engine was started again since, so it has forgotten.
    room.stage.loses_its_sessions();
    room.stage.plays(complete("yes"));
    let answer = chats.send(id, "three".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    let (start, _, text) = room.stage.log().prompts.pop().unwrap();
    assert_eq!(start, 2);
    assert!(text.contains("\"two\"") && text.ends_with("\nthree"));
}

#[test]
fn a_restart_shows_the_same_history_and_goes_on_from_it() {
    let room = Room::new("restart");
    let id = room.session();
    let chats = room.chats();
    room.stage.plays(complete("the answer"));
    room.end_of(chats.send(id, "the question".into()).unwrap());
    room.stage.plays([Does::Say("part"), Does::Wait]);
    let stopped = chats.send(id, "more".into()).unwrap();
    room.hears(stopped, "part");
    chats.stop(id, stopped);
    let before = chats.open(Some(id)).unwrap().messages;
    drop(chats);

    let chats = room.chats();
    // The session used last.
    let view = chats.open(None).unwrap();
    assert_eq!((view.session, view.seq), (id, 0));
    assert_eq!(view.messages, before);
    let states: Vec<_> = view.messages.iter().map(|m| m.state).collect();
    assert_eq!(
        states,
        [
            State::Complete,
            State::Complete,
            State::Complete,
            State::Stopped
        ]
    );
    room.stage.plays(complete("yes"));
    room.end_of(chats.send(id, "and now?".into()).unwrap());
    let (_, _, prompt) = room.stage.log().prompts.pop().unwrap();
    assert!(prompt.contains("the question") && prompt.contains("the answer"));
}

#[test]
fn an_answer_cut_off_by_a_crash_of_rook_is_not_taken_for_a_whole_one() {
    let room = Room::new("rookdies");
    let id = room.session();
    let chats = room.chats();
    room.stage.plays([Does::Say("half"), Does::Wait]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.hears(answer, "half");
    // What is on the disk now is all that a killed Rook leaves.
    let left = room.db().with_file_name("left.db");
    room.scratch.file(&left, "");
    fs::copy(room.db(), &left).unwrap();
    let desk = Desk {
        open_store: Box::new(move || Store::open(&left)),
        ..room.desk()
    };
    let later = Chats::new(desk).unwrap();
    let last = later.open(Some(id)).unwrap().messages.pop().unwrap();
    assert_eq!(
        (last.text.0.as_str(), last.state),
        ("half", State::Interrupted)
    );
    let list = later.sessions().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(
        (list[0].title.0.as_str(), list[0].doing),
        ("go", Doing::Nothing)
    );
    room.stage.plays(complete("whole"));
    let again = later.retry(id).unwrap();
    assert_ne!(again, answer);
    assert_eq!(room.end_of(again).0, State::Complete);
}

#[test]
fn a_question_of_the_engine_waits_and_a_stop_is_a_no() {
    let room = Room::new("card");
    room.scratch
        .file(&room.scratch.project().join("note.txt"), "x");
    let chats = room.chats();
    let id = room.session();
    room.stage
        .plays([Does::Read("note.txt".into()), Does::Say("read it")]);
    let answer = chats.send(id, "go".into()).unwrap();
    let asked = |events: &[ChatEvent]| {
        events.iter().find_map(|event| match &event.what {
            What::Ask { card, .. } => Some(card.clone()),
            _ => None,
        })
    };
    let card = asked(&room.events(|events| asked(events).is_some())).unwrap();
    assert_eq!(card.tool.0, "read");
    assert_eq!(card.input.0, json!({ "filePath": "note.txt" }));
    let note = room.scratch.project().join("note.txt");
    let file = CardFile {
        path: note.display().to_string(),
        kind: "file",
    };
    assert!(card.files.0 == [file]);
    // A view that opens later finds it too.
    assert_eq!(chats.open(Some(id)).unwrap().card, Some(card));

    thread::sleep(Duration::from_millis(200));
    assert!(room.stage.log().answers.is_empty(), "nobody has answered");
    assert!(chats.stop(id, answer));
    room.engine_did(|log| log.ended == 1);
    assert!(!room.stage.log().answers.contains(&true));
    assert_eq!(room.end_of(answer).0, State::Stopped);
    assert_eq!(chats.open(Some(id)).unwrap().card, None);
}

#[test]
fn a_call_too_large_to_show_ends_the_answer_without_a_card() {
    let room = Room::new("cardlarge");
    let chats = room.chats();
    let id = room.session();
    room.scratch
        .file(&room.scratch.project().join("note.txt"), "x");
    room.stage.plays([Does::ReadFrom(64 * 1024)]);
    let answer = chats.send(id, "go".into()).unwrap();
    let (state, _, problem) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(problem.contains("too large to show"), "{problem}");
    let asks = |event: &ChatEvent| matches!(event.what, What::Ask { .. });
    assert!(!room.events(|_| true).iter().any(asks));
    room.engine_did(|log| log.ended == 1);
    assert!(!room.stage.log().answers.contains(&true));
}

/// Another chat can take the engine while the card waits for the owner.
#[test]
fn a_card_ends_with_the_engine_behind_it() {
    let room = Room::new("cardlost");
    room.scratch
        .file(&room.scratch.project().join("note.txt"), "x");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([Does::Read("note.txt".into())]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.events(|events| events.iter().any(|e| matches!(e.what, What::Ask { .. })));
    room.stage.loses_its_sessions();
    let (state, _, problem) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(problem.contains("this session has ended"), "{problem}");
    assert_eq!(chats.open(Some(id)).unwrap().card, None);
    assert!(!room.stage.log().answers.contains(&true));
}

#[test]
fn closing_rook_with_a_card_open_is_a_no() {
    let room = Room::new("cardclose");
    room.scratch
        .file(&room.scratch.project().join("note.txt"), "x");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([Does::Read("note.txt".into())]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.events(|events| events.iter().any(|e| matches!(e.what, What::Ask { .. })));
    chats.close();
    assert_eq!(room.end_of(answer).0, State::Stopped);
    room.engine_did(|log| log.ended == 1);
    assert!(!room.stage.log().answers.contains(&true));
    assert_eq!(kind(chats.send(id, "more".into())), ErrorKind::Closing);
}

#[test]
fn a_refused_call_is_shown_and_an_endless_row_of_them_is_ended() {
    let room = Room::new("refused");
    let chats = room.chats();
    let id = room.session();
    room.stage
        .plays([Does::Commands(1), Does::Say("then not"), Does::Done(None)]);
    let answer = chats.send(id, "go".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    let refused = |event: &ChatEvent| matches!(&event.what, What::Refused { call, .. } if call.tool.0 == "bash");
    assert!(room.events(|_| true).iter().any(refused));
    assert_eq!(room.stage.log().answers, [false]);

    room.stage.plays([Does::Commands(MAX_REFUSED + 1)]);
    let answer = chats.send(id, "go".into()).unwrap();
    let (state, _, problem) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(
        problem.contains("after 200 refused tool calls"),
        "{problem}"
    );
    let events = room.events(|_| true);
    let of_this =
        |event: &&ChatEvent| matches!(event.what, What::Refused { answer: by, .. } if by == answer);
    assert_eq!(events.iter().filter(of_this).count(), 200);
}

#[test]
fn a_session_whose_folder_is_missing_sends_nothing() {
    let room = Room::new("folder");
    let chats = room.chats();
    let gone = room.scratch.home().join("Documents/Projects/gone");
    let id = {
        let mut store = Store::open(&room.db()).unwrap();
        store.create_session(&Folder::Project(gone), "").unwrap().0
    };
    let view = chats.open(Some(id)).unwrap();
    assert!(view.folder.missing);
    assert!(view.folder.path.ends_with("/gone"));
    assert_eq!(kind(chats.send(id, "go".into())), ErrorKind::FolderMissing);
    assert_eq!(kind(chats.retry(id)), ErrorKind::FolderMissing);
    assert!(room.saved(id).is_empty());
    assert!(room.stage.log().starts.is_empty());
}

#[test]
fn a_private_folder_is_refused_before_anything_is_saved() {
    let room = Room::new("privatefolder");
    let keys = room.scratch.home().join(".ssh");
    room.scratch.dir(&keys);
    let id = {
        let mut store = Store::open(&room.db()).unwrap();
        store.create_session(&Folder::Project(keys), "").unwrap().0
    };
    let chats = room.chats();
    assert_eq!(kind(chats.send(id, "go".into())), ErrorKind::Refused);
    assert!(room.saved(id).is_empty());
}

#[test]
fn a_view_that_opens_late_misses_nothing_even_if_the_listener_is_stuck() {
    let room = Room::new("late");
    let chats = room.chats();
    let id = room.session();
    let stuck = room.ears.lock().unwrap();
    room.stage.plays([
        Does::Say("a"),
        Does::Say("b"),
        Does::Wait,
        Does::Say("c"),
        Does::Say("d"),
        Does::Wait,
        Does::Done(None),
    ]);
    let answer = chats.send(id, "go".into()).unwrap();
    // The engine isn't held up by the listener.
    room.engine_did(|log| log.waits == 1);
    let view = chats.open(Some(id)).unwrap();
    let so_far = view.messages.last().unwrap();
    assert_eq!(
        (so_far.text.0.as_str(), so_far.state),
        ("ab", State::Running)
    );
    room.stage.go();
    room.engine_did(|log| log.waits == 2);
    // No text is joined to what the view already holds, and the rest is.
    let waiting = chats.inner.lock().events.len();
    assert!(waiting <= 3, "{waiting} events wait");
    drop(stuck);
    room.stage.go();
    room.end_of(answer);

    let mut events = room.events(|_| true);
    assert_eq!(said(&events, answer), "abcd");
    events.retain(|event| event.seq > view.seq);
    assert_eq!(events[0].seq, view.seq + 1);
    assert_eq!(said(&events, answer), "cd");
}

#[test]
fn a_thinking_model_is_said_with_the_time_it_began_and_nothing_is_saved() {
    let room = Room::new("thinks");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([
        Does::Think(true),
        Does::Wait,
        Does::Think(false),
        Does::Say("yes"),
        Does::Done(None),
    ]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.engine_did(|log| log.waits == 1);
    let running = chats.open(Some(id)).unwrap().messages.pop().unwrap();
    let since = running.thinking_since_ms.unwrap();
    assert!(since >= running.created_ms);
    assert_eq!(room.saved(id)[1].content, "");
    room.stage.go();
    room.end_of(answer);

    let thought: Vec<_> = room
        .events(|_| true)
        .iter()
        .filter_map(|event| match event.what {
            What::Thinking { since_ms, .. } => Some(since_ms),
            _ => None,
        })
        .collect();
    assert_eq!(thought, [Some(since), None]);
    let ended = chats.open(Some(id)).unwrap().messages.pop().unwrap();
    assert_eq!(ended.thinking_since_ms, None);
    assert_eq!(room.saved(id)[1].content, "yes");
    assert_eq!(room.saved(id)[1].problem, None);
}

#[test]
fn a_stuck_listener_doesnt_hold_up_a_stop() {
    let room = Room::new("stuckstop");
    let chats = room.chats();
    let id = room.session();
    let stuck = room.ears.lock().unwrap();
    room.stage.plays([Does::Say("a"), Does::Wait]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.engine_did(|log| log.waits == 1);
    assert!(chats.stop(id, answer));
    assert_eq!(room.saved(id)[1].state, Progress::Stopped);
    drop(stuck);
    assert_eq!(room.end_of(answer).0, State::Stopped);
}

#[test]
fn what_is_too_long_or_empty_is_refused_or_cut() {
    let room = Room::new("limits");
    let chats = room.chats();
    let id = room.session();
    assert_eq!(kind(chats.send(id, " \n".into())), ErrorKind::Empty);
    let error = chats.send(id, "x".repeat(MAX_MESSAGE + 1)).unwrap_err();
    assert_eq!(error.kind, ErrorKind::TooLong);
    let says = |what: &str| error.message.contains(what);
    assert!(says(ASKED) && says("2 KiB"), "{error}");
    assert_eq!(kind(chats.send(id + 1, "x".into())), ErrorKind::NoSession);
    assert!(room.saved(id).is_empty());

    room.stage
        .plays([Does::SayBytes(MAX_ANSWER - 1), Does::Say("üü"), Does::Wait]);
    let answer = chats.send(id, "go".into()).unwrap();
    let (state, _, problem) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(problem.contains("longer than"), "{problem}");
    // Not in the middle of a letter.
    assert_eq!(room.saved(id)[1].content.len(), MAX_ANSWER - 1);
}

#[test]
fn an_answer_whose_conversation_was_deleted_is_not_called_complete() {
    let room = Room::new("deleted");
    let chats = room.chats();
    let id = room.session();
    room.stage
        .plays([Does::Say("x"), Does::Wait, Does::Done(None)]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.hears(answer, "x");
    Store::open(&room.db())
        .unwrap()
        .delete_session(SessionId(id))
        .unwrap();
    room.stage.go();
    let (state, _, problem) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(problem.contains("could not be saved"), "{problem}");
}

#[test]
fn a_store_that_cant_be_opened_is_an_error_and_is_tried_again() {
    let room = Room::new("badstore");
    let db = room.db();
    let ready = Arc::new(Mutex::new(false));
    let is_ready = Arc::clone(&ready);
    let desk = Desk {
        open_store: Box::new(move || match *is_ready.lock().unwrap() {
            true => Store::open(&db),
            false => Err(StoreError::Damaged("on purpose".into())),
        }),
        ..room.desk()
    };
    let chats = Chats::new(desk).unwrap();
    assert_eq!(kind(chats.open(None)), ErrorKind::Store);
    *ready.lock().unwrap() = true;
    let view = chats.open(None).unwrap();
    assert_eq!(view.folder.kind, "home");
    assert_eq!(view.folder.path, room.scratch.home().display().to_string());
    // The same one again, not another.
    assert_eq!(chats.open(None).unwrap().session, view.session);
}

/// A card's change that adds the line "secret" to a new file.
fn secret_change() -> CardLines {
    let line = Line {
        kind: LineKind::Added,
        old: None,
        new: Some(1),
        bytes: b"secret".to_vec(),
        no_newline: false,
    };
    CardLines {
        added: 1,
        removed: 0,
        before: None,
        after: Form {
            bom: false,
            ending: Ending::Unix,
            final_newline: Some(true),
        },
        kept: Default::default(),
        starts_programs: false,
        hunks: vec![Hunk {
            old_start: 0,
            old_lines: 0,
            new_start: 1,
            new_lines: 1,
            lines: vec![line],
            cut: false,
        }],
    }
}

/// A Git page's lines are escaped by the server. A card's are not: the window
/// marks what it writes out, so it must get the characters themselves.
#[test]
fn a_change_cards_lines_reach_the_window_as_the_file_has_them() {
    let written = "a\u{202e}b \\u{202e}\u{1b}\t  ";
    let mut change = secret_change();
    change.hunks[0].lines[0].bytes = format!("{written}\r").into_bytes();
    let shown = serde_json::to_value(&change).unwrap();
    assert_eq!(shown["hunks"][0]["lines"][0]["text"], written);
    assert_eq!(shown["hunks"][0]["lines"][0]["windows_ending"], true);
    let on_a_git_page = serde_json::to_value(&change.hunks[0]).unwrap();
    let escaped = "a\\u{202e}b \\u{202e}\\u{1b}\t  ";
    assert_eq!(on_a_git_page["lines"][0]["text"], escaped);
}

/// Each condition of a yes on its own: see also `writes/gate.rs`, which asks
/// `Chats::decide`.
#[test]
fn a_yes_is_for_a_read_or_a_shown_write_that_makes_or_changes_a_file() {
    let shown = |is_new: bool, added: usize, removed: usize| {
        let mut lines = secret_change();
        lines.before = (!is_new).then_some(lines.after);
        (lines.added, lines.removed) = (added, removed);
        CardChange::Lines(lines)
    };
    let unshown = CardChange::Unshown(Unshown {
        why_unshown: "too long".into(),
        is_impossible: false,
    });
    let changed = shown(false, 1, 0);
    let cases = [
        ("a read", Action::Read, None, true),
        ("a write without a change", Action::Write, None, false),
        ("unshown", Action::Write, Some(unshown), false),
        (
            "new and empty",
            Action::Write,
            Some(shown(true, 0, 0)),
            true,
        ),
        ("lines added", Action::Write, Some(changed.clone()), true),
        (
            "lines removed",
            Action::Write,
            Some(shown(false, 0, 1)),
            true,
        ),
        ("the same", Action::Write, Some(shown(false, 0, 0)), false),
        ("a search", Action::Search, None, false),
        (
            "a search with lines",
            Action::Search,
            Some(changed.clone()),
            false,
        ),
        ("a command", Action::Shell, None, false),
        ("a command with lines", Action::Shell, Some(changed), false),
    ];
    for (name, action, change, allowed) in cases {
        assert_eq!(can_allow(action, change.as_ref()), allowed, "{name}");
    }
}

#[test]
fn a_debug_print_holds_no_words_of_the_conversation() {
    let room = Room::new("debug");
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([Does::Say("secret answer"), Does::Crash]);
    let answer = chats.send(id, "secret question".into()).unwrap();
    room.end_of(answer);
    let shown = format!(
        "{:?} {:?}",
        room.events(|_| true),
        chats.open(Some(id)).unwrap()
    );
    assert!(!shown.contains("secret"), "{shown}");

    let secret = || Private("secret".to_string());
    let refused = Refused {
        tool: secret(),
        why: secret(),
    };
    let file = CardFile {
        path: "secret".into(),
        kind: "file",
    };
    let card = Card {
        number: 1,
        tool: secret(),
        action: Action::Read,
        input: Private(json!("secret")),
        files: Private(vec![file]),
        also: Private(vec!["secret".into()]),
        change: Some(Private(CardChange::Lines(secret_change()))),
        can_allow: true,
    };
    let shown = format!("{refused:?} {card:?}");
    assert!(!shown.contains("secret"), "{shown}");
}

/// Every word docs/rook-chat.md has for a state and an error.
#[test]
fn states_and_error_kinds_are_named_as_documented() {
    for (state, name) in [
        (State::Running, "running"),
        (State::Complete, "complete"),
        (State::Stopped, "stopped"),
        (State::Failed, "failed"),
        (State::Interrupted, "interrupted"),
    ] {
        assert_eq!(serde_json::to_value(state).unwrap(), name);
    }
    for (kind, name) in [
        (ErrorKind::Busy, "busy"),
        (ErrorKind::Empty, "empty"),
        (ErrorKind::TooLong, "too_long"),
        (ErrorKind::NoSession, "no_session"),
        (ErrorKind::FolderMissing, "folder_missing"),
        (ErrorKind::Refused, "refused"),
        (ErrorKind::NothingToRetry, "nothing_to_retry"),
        (ErrorKind::OtherChat, "other_chat"),
        (ErrorKind::Store, "store"),
        (ErrorKind::Closing, "closing"),
        (ErrorKind::Internal, "internal"),
    ] {
        assert_eq!(serde_json::to_value(kind).unwrap(), name);
    }
}

/// What docs/rook-chat.md promises the window.
#[test]
fn the_json_is_as_documented() {
    let message = Message {
        id: 7,
        role: "assistant",
        text: Private("hi".into()),
        state: State::Interrupted,
        engine: Some("e".into()),
        model: None,
        problem: None,
        notes: NotesUsed::default(),
        remembered: None,
        cloud: false,
        created_ms: 5,
        thinking_since_ms: None,
    };
    let in_cloud = Message {
        cloud: true,
        ..message.clone()
    };
    assert_eq!(serde_json::to_value(in_cloud).unwrap()["cloud"], true);
    let message_json = json!({
        "id": 7, "role": "assistant", "text": "hi", "state": "interrupted",
        "engine": "e", "model": null, "problem": null, "created_ms": 5,
    });
    let used = NotesUsed {
        used: vec![2, 1],
        left_out: 3,
    };
    let used_json = json!({ "used": [2, 1], "left_out": 3 });
    let with_notes = Message {
        notes: used.clone(),
        ..message.clone()
    };
    assert_eq!(
        serde_json::to_value(with_notes).unwrap()["notes"],
        used_json
    );
    for (remembered, expected) in [
        (Remembered::Saved(4), json!({ "saved": 4 })),
        (
            Remembered::Refused("why".into()),
            json!({ "refused": "why" }),
        ),
    ] {
        let marked = Message {
            remembered: Some(remembered),
            ..message.clone()
        };
        assert_eq!(
            serde_json::to_value(marked).unwrap()["remembered"],
            expected
        );
    }
    let event = What::Notes {
        answer: 7,
        notes: used,
    };
    assert_eq!(
        serde_json::to_value(event).unwrap(),
        json!({ "type": "notes", "answer": 7, "notes": used_json })
    );
    let file = CardFile {
        path: "/a".into(),
        kind: "file",
    };
    let card = Card {
        number: 3,
        tool: Private("read".into()),
        action: Action::Read,
        input: Private(json!({ "path": "a" })),
        files: Private(vec![file]),
        also: Private(vec!["/b/AGENTS.md".into()]),
        change: None,
        can_allow: true,
    };
    let card_json = json!({
        "number": 3, "tool": "read", "action": "read", "input": { "path": "a" },
        "files": [{ "path": "/a", "kind": "file" }],
        "also": ["/b/AGENTS.md"], "change": null, "can_allow": true,
    });
    let changed = ChangedFile {
        id: 4,
        path: "/a".into(),
        added: 2,
        removed: 1,
        state: "not_written",
        note: Some("why".into()),
        no_undo: None,
    };
    let changed_json = json!({
        "id": 4, "path": "/a", "added": 2, "removed": 1,
        "state": "not_written", "note": "why",
    });
    let change_json = json!({
        "added": 1, "removed": 0, "before": null,
        "after": { "bom": false, "ending": "unix", "final_newline": true },
        "kept": { "windows_endings": false, "start_mark": false },
        "starts_programs": false,
        "hunks": [{
            "old_start": 0, "old_lines": 0, "new_start": 1, "new_lines": 1, "cut": false,
            "lines": [{
                "kind": "added", "old": null, "new": 1, "text": "secret",
                "windows_ending": false, "no_newline": false,
            }],
        }],
    });
    let lines = CardChange::Lines(secret_change());
    assert_eq!(serde_json::to_value(lines).unwrap(), change_json);
    for is_impossible in [false, true] {
        let unshown = CardChange::Unshown(Unshown {
            why_unshown: "no".into(),
            is_impossible,
        });
        let mut unshown_json = json!({ "why_unshown": "no" });
        if is_impossible {
            unshown_json["is_impossible"] = json!(true);
        }
        assert_eq!(serde_json::to_value(unshown).unwrap(), unshown_json);
    }
    let call = Refused {
        tool: Private("bash".into()),
        why: Private("no".into()),
    };
    let call_json = json!({ "tool": "bash", "why": "no" });
    let ended = What::Ended {
        answer: 7,
        state: State::Complete,
        engine: Some("e".into()),
        model: Some("m".into()),
        problem: None,
    };
    let started = |question: Option<&Message>| What::Started {
        question: question.cloned().map(Box::new),
        answer: message.clone(),
    };
    for (what, mut expected) in [
        (
            started(None),
            json!({ "type": "started", "question": null, "answer": message_json }),
        ),
        (
            started(Some(&message)),
            json!({ "type": "started", "question": message_json, "answer": message_json }),
        ),
        (
            What::text(MessageId(7), "hi"),
            json!({ "type": "text", "answer": 7, "text": "hi" }),
        ),
        (
            What::Refused {
                answer: 7,
                call: call.clone(),
            },
            json!({ "type": "refused", "answer": 7, "call": call_json }),
        ),
        (
            What::Ask {
                answer: 7,
                card: card.clone(),
            },
            json!({ "type": "ask", "answer": 7, "card": card_json }),
        ),
        (
            What::Unasked {
                answer: 7,
                files: Private(card.clone().into_reads()),
            },
            json!({
                "type": "unasked", "answer": 7,
                "files": [
                    { "path": "/a", "kind": "file", "action": "read" },
                    { "path": "/b/AGENTS.md", "kind": "file", "action": "read" },
                ],
            }),
        ),
        (
            What::Answered {
                answer: 7,
                number: 3,
            },
            json!({ "type": "answered", "answer": 7, "number": 3 }),
        ),
        (
            What::Slow {
                answer: 7,
                warning: "w",
            },
            json!({ "type": "slow", "answer": 7, "warning": "w" }),
        ),
        (
            ended,
            json!({
                "type": "ended", "answer": 7, "state": "complete",
                "engine": "e", "model": "m", "problem": null,
            }),
        ),
        (
            What::Changed {
                answer: 7,
                file: Private(changed.clone()),
            },
            json!({ "type": "changed", "answer": 7, "file": changed_json }),
        ),
        (
            What::Told {
                answer: 7,
                problem: Private("words".into()),
            },
            json!({ "type": "told", "answer": 7, "problem": "words" }),
        ),
    ] {
        expected["session"] = 1.into();
        expected["seq"] = 2.into();
        let event = ChatEvent {
            session: 1,
            seq: 2,
            what,
        };
        assert_eq!(serde_json::to_value(event).unwrap(), expected);
    }
    let read = ReadFile {
        file: CardFile {
            path: "/a".into(),
            kind: "file",
        },
        action: Action::Search,
    };
    let view = ChatView {
        session: 1,
        seq: 2,
        folder: FolderView {
            kind: "home",
            path: "/h".into(),
            missing: false,
            problem: None,
            picked: None,
            worktree: None,
        },
        messages: vec![message],
        card: Some(card),
        refused: vec![call],
        mode: Mode::ReadInFolder,
        can_read_unasked: true,
        unasked: Private([(7, vec![read])].into()),
        changed: Private([(7, vec![changed])].into()),
        pinned_model: Some("p:1".into()),
        chosen_model: Some("c:2".into()),
        memory_on: true,
        memory_off: false,
        cloud: false,
    };
    let expected = json!({
        "session": 1, "seq": 2,
        "folder": { "kind": "home", "path": "/h", "missing": false },
        "messages": [message_json], "card": card_json, "refused": [call_json],
        "mode": "read_in_folder", "can_read_unasked": true,
        "unasked": { "7": [{ "path": "/a", "kind": "file", "action": "search" }] },
        "changed": { "7": [changed_json] },
        "pinned_model": "p:1", "chosen_model": "c:2",
        "memory_on": true, "memory_off": false,
    });
    assert_eq!(serde_json::to_value(view).unwrap(), expected);
    let error = ChatError::new(ErrorKind::FolderMissing, "gone");
    let expected = json!({ "kind": "folder_missing", "message": "gone" });
    assert_eq!(serde_json::to_value(error).unwrap(), expected);
    let mut error = ChatError::new(ErrorKind::OtherChat, "busy there");
    error.chat = Some(3);
    let expected = json!({ "kind": "other_chat", "message": "busy there", "chat": 3 });
    assert_eq!(serde_json::to_value(error).unwrap(), expected);
}

#[test]
fn without_a_model_nothing_is_saved_and_the_reason_is_told() {
    let room = Room::new("no-model");
    let id = room.session();
    let chats = Chats::new(Desk {
        engine: Box::new(|_| Err("no model is installed".into())),
        ..room.desk()
    })
    .unwrap();
    let error = chats.send(id, "go".into()).unwrap_err();
    assert_eq!(error.kind, ErrorKind::NoModel);
    assert_eq!(error.message, "no model is installed");
    assert!(chats.open(Some(id)).unwrap().messages.is_empty());
}
