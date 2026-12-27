//! A chat's mode: which reads get no card, and what the owner sees of them.
//! Nothing here starts a process.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use super::super::folders::FolderPick;
use super::super::mode::MAX_UNASKED;
use super::cards::{cards, refusals};
use super::*;

/// A chat in a project with `note.txt` and `.env`. `chats` comes first, so that
/// it is closed before the room is removed.
struct Chat {
    chats: Chats,
    room: Room,
    id: i64,
}

impl Chat {
    fn new(name: &str) -> Chat {
        let room = Room::new(name);
        for file in ["note.txt", ".env"] {
            room.scratch.file(&room.scratch.project().join(file), "x");
        }
        let chats = room.chats();
        let id = room.session();
        Chat { chats, room, id }
    }

    /// The same, set to read without asking.
    fn reading(name: &str) -> Chat {
        let chat = Chat::new(name);
        chat.set(Mode::ReadInFolder);
        chat
    }

    fn set(&self, mode: Mode) {
        self.chats.set_mode(self.id, mode).unwrap();
    }

    fn view(&self) -> ChatView {
        self.chats.open(Some(self.id)).unwrap()
    }

    fn ask(&self, steps: impl IntoIterator<Item = Does>) -> i64 {
        self.room.stage.plays(steps);
        self.chats.send(self.id, "go".into()).unwrap()
    }

    /// Waits for card number `count` of this room.
    fn card(&self, count: usize) -> Card {
        let enough = |events: &[ChatEvent]| cards(events).len() == count;
        cards(&self.room.events(enough)).remove(count - 1)
    }

    fn deny(&self, answer: i64, card: &Card) {
        let chats = &self.chats;
        assert!(chats.decide(self.id, answer, card.number, Decision::Deny));
        self.room.end_of(answer);
    }

    /// Waits until the conversation is kept, a moment after the end is told.
    fn kept(&self) {
        let began = Instant::now();
        while self.chats.inner.lock().kept.is_none() {
            assert!(began.elapsed() < Duration::from_secs(10), "it isn't kept");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn note(&self) -> ReadFile {
        file(self.room.scratch.project().join("note.txt"))
    }

    /// What the window was told was read without a card.
    fn told_unasked(&self) -> Vec<ReadFile> {
        let files = |event: &ChatEvent| match &event.what {
            What::Unasked { files, .. } => files.0.clone(),
            _ => Vec::new(),
        };
        self.room.events(|_| true).iter().flat_map(files).collect()
    }
}

fn file(path: PathBuf) -> ReadFile {
    ReadFile {
        file: CardFile {
            path: path.display().to_string(),
            kind: "file",
        },
        action: Action::Read,
    }
}

fn read_note() -> Does {
    Does::Read("note.txt".into())
}

fn one_read() -> [Does; 2] {
    [read_note(), Does::Done(None)]
}

fn app() -> FolderPick {
    FolderPick::Project { name: "app".into() }
}

// The owner decided it (#59).
#[test]
fn a_new_chat_starts_in_always_ask() {
    assert_eq!(NEW_CHAT_MODE, Mode::AskAlways);
    let room = Room::new("modes-new");
    room.scratch
        .file(&room.scratch.project().join("note.txt"), "x");
    let chats = room.chats();
    let mode = |chats: &Chats, id| chats.open(Some(id)).unwrap().mode;
    let id = chats.create(&app(), &[]).unwrap();
    assert_eq!(mode(&chats, id), Mode::AskAlways);
    // One that is taken again is new too.
    chats.set_mode(id, Mode::ReadInFolder).unwrap();
    assert_eq!(chats.create(&app(), &[]).unwrap(), id);
    assert_eq!(mode(&chats, id), Mode::AskAlways);

    // And every chat once Rook has started again, as no mode is saved.
    chats.set_mode(id, Mode::ReadInFolder).unwrap();
    drop(chats);
    let chats = room.chats();
    assert_eq!(mode(&chats, id), Mode::AskAlways);
    room.stage.plays(one_read());
    chats.send(id, "go".into()).unwrap();
    room.events(|events| !cards(events).is_empty());
    assert!(room.stage.log().answers.is_empty());
}

#[test]
fn in_that_mode_a_read_gets_no_card_and_is_listed() {
    let chat = Chat::reading("modes-listed");
    let answer = chat.ask(one_read());
    assert_eq!(chat.room.end_of(answer).0, State::Complete);
    assert!(cards(&chat.room.events(|_| true)).is_empty());
    assert_eq!(chat.room.stage.log().answers, [true]);
    assert!(chat.told_unasked() == [chat.note()]);

    // It is still there after another chat was open.
    chat.chats.open(Some(chat.room.session())).unwrap();
    let view = chat.view();
    assert_eq!(view.mode, Mode::ReadInFolder);
    assert!(view.can_read_unasked);
    assert!(view.unasked.0 == BTreeMap::from([(answer, vec![chat.note()])]));
}

#[test]
fn what_the_engine_reads_with_it_is_listed_too_or_gets_a_card() {
    let chat = Chat::reading("modes-brings");
    let agents = chat.room.scratch.project().join("AGENTS.md");
    chat.room.stage.brings([agents.clone()]);
    let answer = chat.ask(one_read());
    assert_eq!(chat.room.end_of(answer).0, State::Complete);
    assert!(chat.told_unasked() == [chat.note(), file(agents)]);
    chat.kept();

    let outside = chat.room.scratch.project().with_file_name("AGENTS.md");
    chat.room.stage.brings([outside.clone()]);
    let answer = chat.ask(one_read());
    let card = chat.card(1);
    assert_eq!(card.also.0, [outside.display().to_string()]);
    chat.deny(answer, &card);
}

#[test]
fn what_needs_a_card_or_is_refused_does_so_in_that_mode_too() {
    let chat = Chat::reading("modes-rules");
    for (count, step) in [Does::Read(".env".into()), Does::Write(2)]
        .into_iter()
        .enumerate()
    {
        let answer = chat.ask([step, Does::Done(None)]);
        let card = chat.card(count + 1);
        assert!(chat.room.stage.log().answers.len() == count, "{count}");
        chat.deny(answer, &card);
        chat.kept();
    }
    let answer = chat.ask([Does::Read("../beside".into()), Does::Done(None)]);
    assert_eq!(chat.room.end_of(answer).0, State::Complete);
    assert_eq!(chat.room.stage.log().answers, [false, false, false]);
    assert!(chat.told_unasked().is_empty());
    assert!(chat.view().unasked.0.is_empty());
}

// So that the list can tell a search from a listing of a folder.
#[test]
fn what_is_listed_keeps_what_the_tool_did() {
    let folder = CardFile {
        path: "/p".into(),
        kind: "folder",
    };
    let card = Card {
        number: 0,
        tool: Private("grep".into()),
        action: Action::Search,
        input: Private(json!({})),
        files: Private(vec![folder.clone()]),
        also: Private(vec!["/p/AGENTS.md".into()]),
        change: None,
        can_allow: false,
    };
    let searched = ReadFile {
        file: folder,
        action: Action::Search,
    };
    assert!(card.into_reads() == [searched, file("/p/AGENTS.md".into())]);
}

#[test]
fn a_mode_changes_only_between_answers_and_holds_in_a_kept_conversation() {
    let chat = Chat::new("modes-change");
    let answer = chat.ask(one_read());
    let card = chat.card(1);
    let change = chat.chats.set_mode(chat.id, Mode::ReadInFolder);
    assert_eq!(kind(change), ErrorKind::Busy);
    assert_eq!(chat.view().mode, Mode::AskAlways);
    assert_eq!(chat.view().card, Some(card.clone()));
    assert!(chat.room.stage.log().answers.is_empty());
    chat.deny(answer, &card);
    chat.kept();

    chat.set(Mode::ReadInFolder);
    let answer = chat.ask(one_read());
    assert_eq!(chat.room.end_of(answer).0, State::Complete);
    assert_eq!(cards(&chat.room.events(|_| true)).len(), 1);
    chat.kept();

    chat.set(Mode::AskAlways);
    let answer = chat.ask(one_read());
    chat.deny(answer, &chat.card(2));
    // All of it went on in one conversation.
    assert_eq!(chat.room.stage.log().starts.len(), 1);
}

#[test]
fn an_answer_that_begins_while_the_folder_is_looked_at_keeps_the_mode() {
    let room = Room::new("modes-overtaken");
    room.scratch
        .file(&room.scratch.project().join("note.txt"), "x");
    // The next variable read says so and waits: that is the look at the folder.
    let armed = Arc::new(AtomicBool::new(false));
    let (looking, looked) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let mut desk = room.desk();
    let (var, hold, wait) = (desk.var, Arc::clone(&armed), Mutex::new(wait));
    desk.var = Box::new(move |name| {
        if hold.swap(false, Ordering::SeqCst) {
            looking.send(()).unwrap();
            let waiting = wait.lock().unwrap();
            waiting.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        var(name)
    });
    let chats = Chats::new(desk).unwrap();
    let id = room.session();
    armed.store(true, Ordering::SeqCst);
    thread::scope(|scope| {
        let change = scope.spawn(|| chats.set_mode(id, Mode::ReadInFolder));
        looked.recv_timeout(Duration::from_secs(10)).unwrap();
        room.stage.plays(one_read());
        chats.send(id, "go".into()).unwrap();
        go.send(()).unwrap();
        assert_eq!(kind(change.join().unwrap()), ErrorKind::Busy);
    });
    assert_eq!(chats.open(Some(id)).unwrap().mode, Mode::AskAlways);
    // The answer goes on as it began: its read has a card.
    room.events(|events| !cards(events).is_empty());
    assert!(room.stage.log().answers.is_empty());
}

#[test]
fn a_relink_while_the_mode_looks_at_the_folder_refuses_the_mode() {
    let room = Room::new("modes-relinklook");
    let old = room.home().join("Documents/Projects/old");
    room.scratch.dir(&old);
    room.scratch
        .file(&room.scratch.project().join("note.txt"), "x");
    // The next variable read says so and waits: that is the look at the folder.
    let armed = Arc::new(AtomicBool::new(false));
    let (looking, looked) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let mut desk = room.desk();
    let (var, hold, wait) = (desk.var, Arc::clone(&armed), Mutex::new(wait));
    desk.var = Box::new(move |name| {
        if hold.swap(false, Ordering::SeqCst) {
            looking.send(()).unwrap();
            let waiting = wait.lock().unwrap();
            waiting.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        var(name)
    });
    let chats = Chats::new(desk).unwrap();
    let id = room.session_in(old.clone());
    armed.store(true, Ordering::SeqCst);
    thread::scope(|scope| {
        let change = scope.spawn(|| chats.set_mode(id, Mode::ReadInFolder));
        looked.recv_timeout(Duration::from_secs(10)).unwrap();
        // The old folder must be gone to relink, and comes back before the second look.
        fs::remove_dir(&old).unwrap();
        let from = old.display().to_string();
        chats.relink(id, &from, &app()).unwrap();
        fs::create_dir(&old).unwrap();
        go.send(()).unwrap();
        assert_eq!(kind(change.join().unwrap()), ErrorKind::Refused);
    });
    assert_eq!(chats.open(Some(id)).unwrap().mode, Mode::AskAlways);
    // The chat in the new folder still asks for each read.
    room.stage.plays(one_read());
    chats.send(id, "go".into()).unwrap();
    room.events(|events| !cards(events).is_empty());
    assert!(room.stage.log().answers.is_empty());
}

#[test]
fn a_home_chat_always_asks() {
    let chat = Chat::new("modes-home");
    chat.room
        .scratch
        .file(&chat.room.home().join("note.txt"), "x");
    let id = chat.chats.create(&FolderPick::Home, &[]).unwrap();
    let change = chat.chats.set_mode(id, Mode::ReadInFolder);
    assert_eq!(kind(change), ErrorKind::Refused);
    chat.chats.set_mode(id, Mode::AskAlways).unwrap();
    let view = chat.chats.open(Some(id)).unwrap();
    assert_eq!(view.mode, Mode::AskAlways);
    assert!(!view.can_read_unasked);
    chat.room.stage.plays(one_read());
    chat.chats.send(id, "go".into()).unwrap();
    chat.card(1);
    assert!(chat.room.stage.log().answers.is_empty());
}

#[test]
fn a_mode_needs_a_chat_and_a_folder_that_can_be_used() {
    let chat = Chat::new("modes-refused");
    let gone = chat.room.home().join("Documents/Projects/gone");
    let id = chat.room.session_in(gone);
    let change = chat.chats.set_mode(id, Mode::ReadInFolder);
    assert_eq!(kind(change), ErrorKind::FolderMissing);
    assert!(!chat.chats.open(Some(id)).unwrap().can_read_unasked);
    let change = chat.chats.set_mode(id + 100, Mode::AskAlways);
    assert_eq!(kind(change), ErrorKind::NoSession);
}

#[test]
fn a_relink_goes_back_to_asking() {
    let chat = Chat::new("modes-relink");
    let old = chat.room.home().join("Documents/Projects/old");
    chat.room.scratch.dir(&old);
    let id = chat.room.session_in(old.clone());
    chat.chats.set_mode(id, Mode::ReadInFolder).unwrap();
    fs::remove_dir(&old).unwrap();
    let from = old.display().to_string();
    chat.chats.relink(id, &from, &app()).unwrap();
    let view = chat.chats.open(Some(id)).unwrap();
    assert_eq!(view.mode, Mode::AskAlways);
}

#[test]
fn a_stop_while_the_modes_yes_waits_reaches_no_engine() {
    let chat = Chat::reading("modes-stop");
    chat.room.stage.gets_ready_slowly();
    let answer = chat.ask(one_read());
    chat.room.engine_did(|log| log.waits == 1);
    assert!(chat.chats.stop(chat.id, answer));
    chat.room.stage.go();
    chat.room.engine_did(|log| log.ended == 1);
    assert!(chat.room.stage.log().answers.is_empty());
    assert_eq!(chat.room.end_of(answer).0, State::Stopped);
    // It is listed before the yes, so at worst once too often.
    assert!(chat.view().unasked.0[&answer] == [chat.note()]);
}

#[test]
fn an_answer_that_reads_too_much_without_asking_is_ended() {
    let chat = Chat::reading("modes-much");
    let reads = std::iter::repeat_with(read_note).take(MAX_UNASKED + 1);
    let answer = chat.ask(reads.chain([Does::Done(None)]));
    let (state, _, problem) = chat.room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(problem.contains("more than 200 files"), "{problem}");
    // The one too many got no yes.
    assert_eq!(chat.room.stage.log().answers, vec![true; MAX_UNASKED]);
    assert_eq!(chat.view().unasked.0[&answer].len(), MAX_UNASKED);
}

/// Marks the chat in the store, as the picker will.
fn goes_to_the_cloud(chat: &Chat) {
    let mut store = Store::open(&chat.room.db()).unwrap();
    store.set_session_cloud(SessionId(chat.id), true).unwrap();
}

#[test]
fn a_cloud_chat_is_not_offered_the_mode_and_shows_that_it_asks() {
    let chat = Chat::reading("modes-cloud");
    assert!(chat.view().can_read_unasked);
    goes_to_the_cloud(&chat);
    // Also a chat that was set to it before.
    let view = chat.view();
    assert_eq!((view.mode, view.can_read_unasked), (Mode::AskAlways, false));
    let refused = chat.chats.set_mode(chat.id, Mode::ReadInFolder);
    assert_eq!(kind(refused), ErrorKind::Refused);
    chat.set(Mode::AskAlways);
}

#[test]
fn a_cloud_engine_reads_nothing_unasked_and_no_secret_at_all() {
    let chat = Chat::reading("modes-cloud-engine");
    chat.room.stage.runs_in_the_cloud();
    let answer = chat.ask(one_read());
    let card = chat.card(1);
    chat.deny(answer, &card);
    assert!(chat.told_unasked().is_empty());

    // Named by the call, and read along with it.
    let secret = chat.room.scratch.project().join(".env");
    for (name, brought) in [(".env", vec![]), ("note.txt", vec![secret])] {
        chat.room.stage.brings(brought);
        let answer = chat.ask([Does::Read(name.into()), Does::Done(None)]);
        chat.room.end_of(answer);
        let refused = refusals(&chat.room.events(|_| true));
        let last = refused.last().unwrap();
        assert!(last.contains("may hold a password"), "{name}: {last}");
    }
    assert_eq!(cards(&chat.room.events(|_| true)).len(), 1);
}
