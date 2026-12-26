//! The owner's answer to a card, against the stand-in engine. Nothing here
//! starts a process.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::chat::view::CardLines;
use crate::policy::{Action, testing};

/// The cards shown so far, the oldest first.
pub(super) fn cards(events: &[ChatEvent]) -> Vec<Card> {
    let card = |event: &ChatEvent| match &event.what {
        What::Ask { card, .. } => Some(card.clone()),
        _ => None,
    };
    events.iter().filter_map(card).collect()
}

/// The reasons of the calls refused so far.
pub(super) fn refusals(events: &[ChatEvent]) -> Vec<String> {
    let why = |event: &ChatEvent| match &event.what {
        What::Refused { call, .. } => Some(call.why.0.clone()),
        _ => None,
    };
    events.iter().filter_map(why).collect()
}

/// What a change card that shows its lines holds.
fn lines_of(card: &Card) -> &CardLines {
    match &card.change.as_ref().unwrap().0 {
        CardChange::Lines(lines) => lines,
        CardChange::Unshown(_) => panic!("the card shows no lines"),
    }
}

fn read_note() -> Does {
    Does::Read("note.txt".into())
}

/// A chat that waits at its first card. `chats` comes first, so that it is
/// closed before the room is removed.
struct Waiting {
    chats: Chats,
    room: Room,
    id: i64,
    answer: i64,
    card: Card,
}

impl Waiting {
    /// A project with `note.txt`, and an engine that plays `steps`.
    fn at_a_card(name: &str, steps: impl IntoIterator<Item = Does>) -> Waiting {
        Waiting::at_a_card_on(name, "x", steps)
    }

    /// The same with `note` as what `note.txt` holds.
    fn at_a_card_on(name: &str, note: &str, steps: impl IntoIterator<Item = Does>) -> Waiting {
        let room = Room::new(name);
        room.scratch
            .file(&room.scratch.project().join("note.txt"), note);
        let chats = room.chats();
        let id = room.session();
        room.stage.plays(steps);
        let answer = chats.send(id, "go".into()).unwrap();
        let card = cards(&room.events(|events| !cards(events).is_empty())).remove(0);
        Waiting {
            chats,
            room,
            id,
            answer,
            card,
        }
    }

    fn on_a_read(name: &str) -> Waiting {
        Waiting::at_a_card(name, [read_note(), Does::Done(None)])
    }

    fn note(&self) -> PathBuf {
        self.room.scratch.project().join("note.txt")
    }

    /// Answers the first card.
    fn decide(&self, decision: Decision) -> bool {
        let number = self.card.number;
        self.chats.decide(self.id, self.answer, number, decision)
    }

    fn open_card(&self) -> Option<Card> {
        self.chats.open(Some(self.id)).unwrap().card
    }

    /// Waits for the end of the answer. Returns what the engine was told and
    /// why calls were refused.
    fn completes(&self) -> (Vec<bool>, Vec<String>) {
        assert_eq!(self.room.end_of(self.answer).0, State::Complete);
        let refused = refusals(&self.room.events(|_| true));
        (self.room.stage.log().answers, refused)
    }
}

#[test]
fn a_yes_reaches_the_engine_once_and_only_for_the_card_that_was_shown() {
    let at = Waiting::on_a_read("yes");
    let other = at.room.session();
    let note = CardFile {
        path: at.note().display().to_string(),
        kind: "file",
    };
    assert_eq!(at.card.action, Action::Read);
    assert!(at.card.files.0 == [note]);

    let (id, answer, number) = (at.id, at.answer, at.card.number);
    for (session, of, card) in [
        (other, answer, number),
        (id, answer + 1, number),
        (id, answer, number + 1),
    ] {
        assert!(!at.chats.decide(session, of, card, Decision::Approve));
    }
    thread::sleep(Duration::from_millis(200));
    assert!(
        at.room.stage.log().answers.is_empty(),
        "nobody has answered"
    );

    assert!(at.decide(Decision::Approve));
    assert_eq!(at.open_card(), None);
    assert!(!at.decide(Decision::Approve), "a card takes one answer");
    assert!(!at.decide(Decision::Deny));
    assert_eq!(at.completes(), (vec![true], vec![]));
    let answered = What::Answered { answer, number };
    assert!(at.room.events(|_| true).iter().any(|e| e.what == answered));
}

#[test]
fn the_number_of_an_answered_card_does_not_answer_the_next_one() {
    let steps = [read_note(), read_note(), Does::Done(None)];
    let at = Waiting::at_a_card("next", steps);
    assert!(at.decide(Decision::Approve));
    let next = cards(&at.room.events(|events| cards(events).len() == 2)).remove(1);
    assert_ne!(next.number, at.card.number);
    assert!(!at.decide(Decision::Approve), "that was another card");
    thread::sleep(Duration::from_millis(200));
    assert_eq!(at.room.stage.log().answers, [true]);

    let number = next.number;
    assert!(at.chats.decide(at.id, at.answer, number, Decision::Deny));
    let no = vec!["refused on the card".to_string()];
    assert_eq!(at.completes(), (vec![true, false], no));
}

#[test]
fn a_yes_for_a_file_that_changed_place_is_refused() {
    let at = Waiting::on_a_read("swap");
    let other = at.room.scratch.project().join("other.txt");
    at.room.scratch.file(&other, "y");
    fs::rename(&other, at.note()).unwrap();
    assert!(at.decide(Decision::Approve), "the card takes the answer");
    let (answers, refused) = at.completes();
    assert_eq!(answers, [false]);
    assert!(refused[0].contains("changed place"), "{refused:?}");
}

#[test]
fn a_yes_for_a_path_that_became_a_link_to_a_secret_is_refused() {
    let at = Waiting::on_a_read("swaplink");
    let key = at.room.scratch.home().join(".ssh/id_ed25519");
    at.room.scratch.file(&key, "k");
    fs::remove_file(at.note()).unwrap();
    at.room.scratch.link(&key, &at.note());
    assert!(at.decide(Decision::Approve));
    let (answers, refused) = at.completes();
    assert_eq!(answers, [false]);
    assert!(!refused[0].contains("owner"), "{refused:?}");
}

#[test]
fn a_denied_path_gets_no_card() {
    let room = Room::new("denied");
    let key = room.scratch.home().join(".ssh/id_ed25519");
    room.scratch.file(&key, "k");
    let chats = room.chats();
    let id = room.session();
    let read = Does::Read(key.display().to_string());
    room.stage.plays([read, Does::Done(None)]);
    let answer = chats.send(id, "go".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert!(cards(&room.events(|_| true)).is_empty());
    assert!(!chats.decide(id, answer, 1, Decision::Approve));
    assert_eq!(room.stage.log().answers, [false]);
}

#[test]
fn the_owner_reads_what_is_wrong_with_a_login_folder() {
    let room = Room::new("login-closed");
    let uwsm = room.home().join(".config/uwsm");
    room.scratch.dir(&uwsm);
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([Does::Write(5), Does::Done(None)]);
    let closed = |mode| fs::set_permissions(&uwsm, fs::Permissions::from_mode(mode)).unwrap();
    closed(0o000);
    let answer = chats.send(id, "go".into()).unwrap();
    let state = room.end_of(answer).0;
    closed(0o755);
    assert_eq!(state, State::Complete);
    // The model's sentence, and after it what it isn't told.
    let refused = refusals(&room.events(|_| true));
    let said = "until the owner has mended that. What is wrong: ";
    assert!(refused[0].contains(said), "{refused:?}");
    assert!(refused[0].contains("denied"), "{refused:?}");
}

#[test]
fn a_change_that_could_be_allowed_can_be_refused() {
    let at = Waiting::at_a_card("change", [Does::Write(5), Does::Done(None)]);
    assert_eq!(at.card.action, Action::Write);
    assert!(at.card.can_allow);
    assert!(at.decide(Decision::Deny));
    assert_eq!(at.completes().0, [false]);
    assert_eq!(fs::read_to_string(at.note()).unwrap(), "x");
}

#[test]
fn a_change_card_holds_rooks_own_diff_and_not_the_input() {
    let at = Waiting::at_a_card("diff", [Does::Write(5), Does::Done(None)]);
    let change = lines_of(&at.card);
    assert_eq!((change.added, change.removed), (1, 1));
    let text = |line: &crate::git::patch::Line| line.bytes.clone();
    let lines: Vec<_> = change.hunks[0].lines.iter().map(text).collect();
    assert_eq!(lines, [b"x".to_vec(), b"xxxxx".to_vec()]);
    assert!(change.before.is_some() && !change.starts_programs);
    assert_eq!(at.card.input.0, serde_json::Value::Null);
    // A view that opens later finds it too.
    assert_eq!(at.open_card().as_ref(), Some(&at.card));
}

/// A change can be far larger than any other call's input may be on a card.
#[test]
fn a_large_change_gets_a_card() {
    let steps = [Does::Write(128 * 1024), Does::Done(None)];
    let at = Waiting::at_a_card("large-change", steps);
    assert_eq!(lines_of(&at.card).added, 1);
}

/// A change whose lines can't be shown waits for the owner like any other, but
/// its card holds only why, and takes no yes.
#[test]
fn a_change_card_without_lines_can_only_be_refused() {
    let note = "x".repeat((1 << 20) + 1);
    // The new text is far more than the input on a card may be.
    let steps = [Does::Write(128 * 1024), Does::Done(None)];
    let at = Waiting::at_a_card_on("unshown", &note, steps);
    assert_eq!(at.card.action, Action::Write);
    assert_eq!(at.card.input.0, serde_json::Value::Null);
    let why = match &at.card.change.as_ref().unwrap().0 {
        CardChange::Unshown(unshown) => &unshown.why_unshown,
        CardChange::Lines(_) => panic!("the card shows lines"),
    };
    assert!(why.ends_with("is over 1 MiB, more than Rook can show a change of."));
    assert!(at.room.stage.log().answers.is_empty(), "the model waits");

    assert!(!at.decide(Decision::Approve));
    assert!(at.open_card().is_some(), "the card stays");
    assert!(at.decide(Decision::Deny));
    let (answers, refused) = at.completes();
    assert_eq!(answers, [false]);
    assert_eq!(refused, ["refused on the card"]);
    assert_eq!(fs::read_to_string(at.note()).unwrap(), note);
}

/// Where each read asks, the owner sees that the file was looked at.
#[test]
fn a_change_of_nothing_gets_a_card_where_reads_ask_and_a_sentence_where_they_dont() {
    // The engine asks to write "x", which the note holds already.
    let at = Waiting::at_a_card("same", [Does::Write(1), Does::Done(None)]);
    let change = lines_of(&at.card);
    assert_eq!((change.added, change.removed), (0, 0));
    assert!(change.before.is_some() && change.hunks.is_empty());
    assert!(!at.decide(Decision::Approve));
    assert!(at.decide(Decision::Deny));
    let (answers, refused) = at.completes();
    assert_eq!(answers, [false]);
    assert!(!refused[0].contains("already holds"), "{refused:?}");

    let room = Room::new("same-unasked");
    let note = room.scratch.project().join("note.txt");
    room.scratch.file(&note, "x");
    let chats = room.chats();
    let id = room.session();
    chats.set_mode(id, Mode::ReadInFolder).unwrap();
    room.stage.plays([Does::Write(1), Does::Done(None)]);
    let answer = chats.send(id, "go".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert!(cards(&room.events(|_| true)).is_empty());
    let refused = refusals(&room.events(|_| true));
    let said = "already holds exactly this text";
    assert!(refused[0].contains(said), "{refused:?}");
}

#[test]
fn a_change_that_rook_wont_show_gets_no_card_and_the_answer_goes_on() {
    let room = Room::new("too-large");
    let note = room.scratch.project().join("note.txt");
    room.scratch.file(&note, "x");
    let chats = room.chats();
    let id = room.session();
    let steps = [Does::Write((1 << 20) + 1), Does::Done(None)];
    room.stage.plays(steps);
    let answer = chats.send(id, "go".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert!(cards(&room.events(|_| true)).is_empty());
    let refused = refusals(&room.events(|_| true));
    assert!(refused[0].contains("over 1 MiB"), "{refused:?}");
    assert_eq!(room.stage.log().answers, [false]);
    assert_eq!(fs::read_to_string(&note).unwrap(), "x");
}

/// One way an open card can go away without an answer from its buttons.
type Leave = fn(&Waiting);

#[test]
fn a_change_card_that_goes_away_is_a_no() {
    let ways: [(&str, Leave); 3] = [
        ("stop", |at| assert!(at.chats.stop(at.id, at.answer))),
        ("reload-change", |at| at.chats.page_lost()),
        ("close", |at| at.chats.close()),
    ];
    for (name, leave) in ways {
        let at = Waiting::at_a_card(name, [Does::Write(5), Does::Done(None)]);
        leave(&at);
        at.room.engine_did(|log| log.ended == 1);
        assert!(!at.decide(Decision::Deny), "{name}");
        assert!(at.room.stage.log().answers.is_empty(), "{name}");
        assert_eq!(fs::read_to_string(at.note()).unwrap(), "x", "{name}");
    }
}

#[test]
fn a_reloaded_page_is_a_no_for_the_open_card_and_ends_no_other_answer() {
    let at = Waiting::on_a_read("reload");
    at.chats.page_lost();
    let (state, _, problem) = at.room.end_of(at.answer);
    assert_eq!(state, State::Stopped);
    assert!(problem.contains("reloaded"), "{problem}");
    assert!(!at.decide(Decision::Approve));
    assert_eq!(at.open_card(), None);
    at.room.engine_did(|log| log.ended == 1);
    assert!(at.room.stage.log().answers.is_empty());

    // An answer that waits for no one goes on.
    let steps = [Does::Say("still here"), Does::Wait, Does::Done(None)];
    at.room.stage.plays(steps);
    let running = at.chats.send(at.room.session(), "go".into()).unwrap();
    at.room.hears(running, "still here");
    at.chats.page_lost();
    at.room.stage.go();
    assert_eq!(at.room.end_of(running).0, State::Complete);
}

/// One way an answer can end.
type End = fn(&Waiting);

/// The engine may wait long for its turn after the owner's yes.
#[test]
fn an_answer_that_ends_while_the_engine_gets_ready_gets_no_yes() {
    let ends: [(&str, End); 2] = [
        ("yesstop", |at| assert!(at.chats.stop(at.id, at.answer))),
        ("yesclose", |at| at.chats.close()),
    ];
    for (name, end) in ends {
        let at = Waiting::on_a_read(name);
        at.room.stage.gets_ready_slowly();
        assert!(at.decide(Decision::Approve));
        at.room.engine_did(|log| log.waits == 1);
        end(&at);
        at.room.stage.go();
        at.room.engine_did(|log| log.ended == 1);
        assert!(at.room.stage.log().answers.is_empty(), "{name}");
        assert_eq!(at.room.end_of(at.answer).0, State::Stopped);
    }
}

#[test]
fn what_the_engine_finds_wrong_with_a_yes_refuses_the_call() {
    let at = Waiting::on_a_read("enginesays");
    at.room
        .stage
        .refuses_the_yes("it brings another file along");
    assert!(at.decide(Decision::Approve));
    let why = vec!["it brings another file along".to_string()];
    assert_eq!(at.completes(), (vec![false], why));
}

/// The last judgment comes after the engine is ready, however long that takes.
#[test]
fn a_file_swapped_while_the_engine_gets_ready_is_refused() {
    let at = Waiting::on_a_read("swapready");
    let key = at.room.scratch.home().join(".ssh/id_ed25519");
    at.room.scratch.file(&key, "k");
    at.room.stage.gets_ready_slowly();
    assert!(at.decide(Decision::Approve));
    at.room.engine_did(|log| log.waits == 1);
    fs::remove_file(at.note()).unwrap();
    at.room.scratch.link(&key, &at.note());
    at.room.stage.go();
    let (answers, refused) = at.completes();
    assert_eq!(answers, [false]);
    assert_eq!(refused.len(), 1, "{refused:?}");
}

#[test]
fn a_card_names_what_the_engine_reads_with_the_call() {
    let room = Room::new("brings");
    let project = room.scratch.project();
    room.scratch.file(&project.join("note.txt"), "x");
    let brought = project.join("AGENTS.md");
    room.stage.brings([brought.clone()]);
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([read_note(), Does::Done(None)]);
    let answer = chats.send(id, "go".into()).unwrap();
    let card = cards(&room.events(|events| !cards(events).is_empty())).remove(0);
    assert_eq!(card.also.0, [brought.display().to_string()]);

    // The same list at the yes: it goes through.
    assert!(chats.decide(id, answer, card.number, Decision::Approve));
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(room.stage.log().answers, [true]);
}

#[test]
fn a_yes_is_refused_if_what_comes_with_the_call_has_changed() {
    let at = Waiting::on_a_read("broughtlate");
    at.room
        .stage
        .brings([at.room.scratch.project().join("AGENTS.md")]);
    assert!(at.decide(Decision::Approve));
    let (answers, refused) = at.completes();
    assert_eq!(answers, [false]);
    assert!(refused[0].contains("also read changed"), "{refused:?}");
}

/// A folder is walked at its last judgment, which takes long in a large one.
#[test]
fn a_yes_is_refused_if_what_comes_with_the_call_changes_while_it_is_judged() {
    let read = Does::Read(".".into());
    let at = Waiting::at_a_card("broughtwalk", [read, Does::Done(None)]);
    let project = at.room.scratch.project();
    let (stage, brought) = (at.room.stage.clone(), project.join("AGENTS.md"));
    testing::while_searching(&project, move || stage.brings([brought]));
    assert!(at.decide(Decision::Approve));
    let (answers, refused) = at.completes();
    assert_eq!(answers, [false]);
    assert!(refused[0].contains("also read changed"), "{refused:?}");
}

#[test]
fn a_yes_is_refused_if_what_comes_with_the_call_changes_while_the_engine_gets_ready() {
    let at = Waiting::on_a_read("broughtready");
    at.room.stage.gets_ready_slowly();
    assert!(at.decide(Decision::Approve));
    at.room.engine_did(|log| log.waits == 1);
    let project = at.room.scratch.project();
    at.room.stage.brings([project.join("AGENTS.md")]);
    at.room.stage.go();
    let (answers, refused) = at.completes();
    assert_eq!(answers, [false]);
    assert!(refused[0].contains("also read changed"), "{refused:?}");
}

#[test]
fn what_the_engine_may_not_bring_refuses_the_call_without_a_card() {
    let room = Room::new("broughtbad");
    let project = room.scratch.project();
    room.scratch.file(&project.join("note.txt"), "x");
    room.stage.refuses_what_it_brings("it brings a link");
    room.stage.plays([read_note(), Does::Done(None)]);
    let chats = room.chats();
    let answer = chats.send(room.session(), "go".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert!(cards(&room.events(|_| true)).is_empty());
    assert_eq!(refusals(&room.events(|_| true)), ["it brings a link"]);
    assert_eq!(room.stage.log().answers, [false]);
}

/// The card could not show it as it is, so nobody could judge it.
#[test]
fn a_brought_file_whose_name_is_no_text_gets_no_card() {
    let room = Room::new("broughtodd");
    let project = room.scratch.project();
    room.scratch.file(&project.join("note.txt"), "x");
    room.stage
        .brings([project.join(OsStr::from_bytes(b"odd\xff"))]);
    room.stage.plays([read_note(), Does::Done(None)]);
    let chats = room.chats();
    let answer = chats.send(room.session(), "go".into()).unwrap();
    let (state, _, problem) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(problem.contains("isn't text"), "{problem}");
    assert!(cards(&room.events(|_| true)).is_empty());
    assert!(room.stage.log().answers.is_empty());
}

#[test]
fn a_read_outside_the_chats_folder_gets_no_card_and_is_shown_as_refused() {
    for (name, path) in [
        ("outsystem", "/etc/hosts"),
        ("outbeside", "../beside.txt"),
        ("outgone", "../gone.txt"),
        ("outabove", ".."),
        ("outlink", "to-beside"),
        // The session's folder is a worktree: its repository lies beside it.
        ("outconfig", "../main/.git/config"),
        ("outhead", "../main/.git/HEAD"),
        ("outmain", "../main/src/lib.rs"),
    ] {
        let room = worktree(name);
        let read = Does::Read(path.into());
        room.stage.plays([read, Does::Done(None)]);
        let chats = room.chats();
        let answer = chats.send(room.session(), "go".into()).unwrap();
        assert_eq!(room.end_of(answer).0, State::Complete, "{path}");
        let events = room.events(|_| true);
        assert!(cards(&events).is_empty(), "{path}");
        let why = refusals(&events);
        assert!(why[0].contains("outside this chat's folder"), "{why:?}");
        assert_eq!(room.stage.log().answers, [false], "{path}");
    }
}

/// A room whose project is a worktree of the repository `main` beside it, laid
/// out as Git does it, with a link that leads beside the project.
fn worktree(name: &str) -> Room {
    let room = Room::new(name);
    let (s, project) = (&room.scratch, room.scratch.project());
    let main = project.with_file_name("main");
    let own = main.join(".git/worktrees/app");
    s.repository(&main, "[core]\n");
    s.file(&main.join("src/lib.rs"), "x");
    s.file(&own.join("HEAD"), "ref: refs/heads/side\n");
    s.file(&own.join("commondir"), "../..\n");
    let dot_git = project.join(".git");
    s.file(&own.join("gitdir"), &format!("{}\n", dot_git.display()));
    s.file(&dot_git, &format!("gitdir: {}\n", own.display()));
    s.file(&project.join("note.txt"), "x");
    let beside = project.with_file_name("beside.txt");
    s.file(&beside, "x");
    s.link(&beside, &project.join("to-beside"));
    room
}

#[test]
fn a_card_says_what_each_path_is() {
    for (name, path, kind) in [
        ("kindfile", "note.txt", "file"),
        ("kindfolder", ".", "folder"),
        ("kindnone", "gone.txt", "missing"),
    ] {
        let read = Does::Read(path.into());
        let at = Waiting::at_a_card(name, [read, Does::Done(None)]);
        assert_eq!(at.card.files.0[0].kind, kind, "{path}");
    }
}

#[test]
fn a_file_whose_real_name_is_no_text_gets_no_card() {
    let room = Room::new("nontext");
    let project = room.scratch.project();
    let odd = project.join(OsStr::from_bytes(b"odd\xff"));
    room.scratch.file(&odd, "x");
    room.scratch.link(&odd, &project.join("note.txt"));
    let chats = room.chats();
    let id = room.session();
    room.stage.plays([read_note()]);
    let answer = chats.send(id, "go".into()).unwrap();
    let (state, _, problem) = room.end_of(answer);
    assert_eq!(state, State::Failed);
    assert!(problem.contains("real name isn't text"), "{problem}");
    assert!(cards(&room.events(|_| true)).is_empty());
    assert!(!room.stage.log().answers.contains(&true));
}
