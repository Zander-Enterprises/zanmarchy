//! What the adapter makes of a call that changes a file. The stand-in really
//! writes after a "yes", so one sent by mistake shows up.

use super::super::reply::{Asked, Reply};
use super::*;
use crate::change::testing::spread;
use crate::change::{APART_LIMIT, Change, LINE_LIMIT, Proposal, SIZE_LIMIT, UNSEEN_LIMIT};
use crate::engines::{Answer, Engine, Event, Start};
use crate::policy::{Action, Call, Pass, Policy, Session, Verdict};
use crate::writer::{Point, testing};

fn engine(desk: &Desk) -> Adapter {
    let runtime = Arc::clone(&desk.bench.runtime);
    Adapter::new(runtime, CHAT, CONTEXT)
}

/// A conversation in the project that was sent `calls`.
fn sent(desk: &Desk, calls: &[Value]) -> Conversation {
    sent_under(desk, desk.scratch.policy(), calls)
}

/// The same under another `policy` than the desk's.
fn sent_under(desk: &Desk, policy: Policy, calls: &[Value]) -> Conversation {
    let mut talk = Conversation::start(
        &mut engine(desk),
        Arc::new(policy),
        &Folder::Project(desk.scratch.project()),
        Mode::AskAlways,
        desk.scratch.var(&[]),
    )
    .ok()
    .unwrap();
    let script = json!({ "calls": calls }).to_string();
    talk.send(CHAT, &script).ok().unwrap();
    talk
}

fn write(path: &str, content: &str) -> Value {
    json!({ "tool": "write", "input": { "path": path, "content": content } })
}

fn note(desk: &Desk) -> String {
    fs::read_to_string(desk.scratch.project().join("note.txt")).unwrap()
}

/// The change on the open card, which shows its lines.
fn shown(talk: &Conversation) -> &Proposal {
    match talk.change() {
        Some(Change::Shown(proposal)) => proposal,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_change_gets_a_card_and_no_yes() {
    let desk = Desk::new("write-card", "");
    let mut talk = sent(&desk, &[write("note.txt", "new text")]);
    while !matches!(talk.step().unwrap(), Step::Ask) {}
    assert_eq!(talk.card().unwrap().call.action, Action::Write);
    let change = shown(&talk);
    assert_eq!((change.diff.added, change.diff.removed), (1, 1));
    assert!(desk.decisions().is_empty(), "nobody has answered");

    let step = talk.decide_unless(Decision::Approve, &|| false).unwrap();
    assert!(matches!(step, Step::Refused { .. }), "{step:?}");
    let (said, cards) = finish(&mut talk, Decision::Approve).unwrap();
    assert!(said.contains("only from a card"), "{said:?}");
    assert_eq!(cards, 0);
    assert_eq!(desk.decisions(), ["reject"]);
    assert_eq!(note(&desk), NOTE);
}

#[test]
fn a_change_is_read_from_the_calls_input_never_from_opencodes_patch() {
    let desk = Desk::new("write-patch", "");
    let patch = json!({ "files": [{ "file": "note.txt", "patch": "+not this" }] });
    let mut call = write("note.txt", "this\n");
    call["asks"] = json!([{
        "action": "edit", "resource": "note.txt", "change": { "metadata": patch },
    }]);
    let mut talk = sent(&desk, &[call]);
    while !matches!(talk.step().unwrap(), Step::Ask) {}
    assert_eq!(shown(&talk).after, b"this\n");
    assert_eq!(talk.card().unwrap().call.content(), Some("this\n"));
}

/// The card compares with the home folder of the policy, not with the chat's
/// folder. The wall gives `/dev/shm` a drive of its own, and nothing is made
/// there.
#[test]
fn a_card_says_that_the_file_is_on_another_drive_than_the_home_folder() {
    let desk = Desk::new("write-drive", "");
    // Rook's data stays where the desk made it.
    let data = desk.scratch.home().join(".local/share");
    let elsewhere = [("HOME", "/dev/shm".into()), ("XDG_DATA_HOME", data.into())];
    let policy = Policy::new(desk.scratch.var(&elsewhere)).unwrap();
    let mut talk = sent_under(&desk, policy, &[write("note.txt", "new text")]);
    while !matches!(talk.step().unwrap(), Step::Ask) {}
    match talk.change() {
        Some(Change::Unshown(card)) => {
            let why = &card.why_unshown;
            assert!(why.starts_with("It is on another drive"), "{why}");
        }
        other => panic!("{other:?}"),
    }

    // A yes does what a no does: nothing is written, and the model can't tell
    // which card there was.
    talk.decide_unless(Decision::Approve, &|| false).unwrap();
    assert_eq!(desk.bench.posted("/reply"), [refused_on_the_card()]);
    assert_eq!(note(&desk), NOTE);
}

/// All the model is sent when the owner refuses a card.
fn refused_on_the_card() -> Value {
    json!({ "decision": "reject", "message": "refused on the card" })
}

/// What a chat that asks makes of writing `content` to a note that holds `old`,
/// or that isn't there: how many cards opened, and all the model was sent. Each
/// card is refused, and nothing may be sent before that.
fn heard(name: &str, old: Option<&[u8]>, content: &str) -> (usize, Vec<Value>) {
    let desk = Desk::new(name, "");
    let path = desk.scratch.project().join("note.txt");
    match old {
        Some(old) => fs::write(&path, old).unwrap(),
        None => fs::remove_file(&path).unwrap(),
    }
    let mut talk = sent(&desk, &[write("note.txt", content)]);
    let mut cards = 0;
    loop {
        match talk.step().unwrap() {
            Step::Ask => {
                assert!(desk.decisions().is_empty(), "{name}");
                cards += 1;
                talk.decide_unless(Decision::Deny, &|| false).unwrap();
            }
            Step::Done { .. } => return (cards, desk.bench.posted("/reply")),
            Step::Text(_) | Step::Refused { .. } | Step::Allowed { .. } | Step::Thinking(_) => {}
        }
    }
}

/// Two guesses at a file, each as what the file holds and what the model
/// writes: one passes a limit of what Rook shows, or neither would.
type Guesses<'a> = [(Option<&'a [u8]>, &'a str); 2];

/// Where each read asks, the model must not learn what a file holds without the
/// owner seeing a card: a right and a wrong guess sound the same to it.
#[test]
fn a_right_and_a_wrong_guess_sound_alike_to_the_model() {
    let marks = "\u{200b}".repeat(UNSEEN_LIMIT + 1);
    let fillers = "x\n".repeat(LINE_LIMIT);
    let (kept, lost) = (format!("{fillers}secret\n"), format!("{fillers}guess\n"));
    let marked = format!("{marks}\nsecret\n");
    let misread = format!("{marks}\nguess\n");
    let full = "x".repeat(SIZE_LIMIT);
    let over = "x".repeat(SIZE_LIMIT + 1);
    // Two limits: the right guess passes the one of what can't be seen, the
    // wrong one that of lines.
    let both = |guess: &str| format!("{marks}\n{}{guess}\n", "x\n".repeat(LINE_LIMIT - 2));
    let (right, wrong) = (both("secret"), both("guess"));
    let secret: Option<&[u8]> = Some(b"secret\n");
    // A guess that takes too long to compare, against one with too many lines.
    let (spread_old, spread_new) = spread();
    // Whether the file's line breaks are Windows' decides if this text fits.
    let long = format!("{}\n", "x".repeat(SIZE_LIMIT - 1));
    // And whether it starts with a mark, if this one does.
    let nearly = "x".repeat(SIZE_LIMIT - 2);
    let marked_secret: Option<&[u8]> = Some(b"\xef\xbb\xbfsecret\n");
    // Far too many runs to draw, in a line that only a wrong guess shows.
    let runs = "x\t".repeat(APART_LIMIT + 1);
    let (guessed, missed) = (format!("{runs}\nsecret\n"), format!("{runs}\nguess\n"));
    let cases: [(&str, Guesses); 14] = [
        ("breaks", [(Some(b"a\r\n"), &long), (Some(b"a\n"), &long)]),
        (
            "mark",
            [(Some(b"\xef\xbb\xbfa"), &nearly), (Some(b"a"), &nearly)],
        ),
        // Rook keeps the mark, so a right guess changes nothing.
        (
            "same-but-mark",
            [(marked_secret, "secret\n"), (marked_secret, "guess\n")],
        ),
        (
            "apart",
            [
                (Some(guessed.as_bytes()), &guessed),
                (Some(guessed.as_bytes()), &missed),
            ],
        ),
        ("lines", [(secret, &kept), (secret, &lost)]),
        ("two-limits", [(secret, &right), (secret, &wrong)]),
        (
            "work",
            [
                (Some(spread_old.as_bytes()), &spread_new),
                (secret, &spread_new),
            ],
        ),
        // Whether the file is there at all must not show either.
        ("missing", [(None, &kept), (secret, &kept)]),
        (
            "unseen",
            [
                (Some(marked.as_bytes()), &marked),
                (Some(marked.as_bytes()), &misread),
            ],
        ),
        (
            "size",
            [
                (Some(full.as_bytes()), "new"),
                (Some(over.as_bytes()), "new"),
            ],
        ),
        (
            "utf8",
            [
                (Some("café\n".as_bytes()), "new"),
                (Some(b"caf\xe9\n"), "new"),
            ],
        ),
        ("nul", [(Some(b"a b"), "new"), (Some(b"a\0b"), "new")]),
        ("same", [(secret, "secret\n"), (secret, "guess\n")]),
        ("empty", [(Some(b""), ""), (secret, "")]),
    ];
    let quiet = (1, vec![refused_on_the_card()]);
    let mut told = Vec::new();
    for (case, guesses) in cases {
        for (at, (old, content)) in guesses.into_iter().enumerate() {
            let got = heard(&format!("write-guess-{case}-{at}"), old, content);
            if got != quiet {
                told.push((case, at, got));
            }
        }
    }
    assert!(told.is_empty(), "{told:#?}");
}

/// A settings file holds what its owner wrote there: a refusal over a value
/// Rook can't read tells the model that much, and the owner the value.
#[test]
fn a_value_from_gits_settings_never_reaches_the_model() {
    let cases = [
        ("hooks", "[core]\n\thooksPath = ~sesame/hooks\n"),
        ("include", "[include]\n\tpath = %(prefix)/sesame\n"),
        (
            "credential",
            "[credential]\n\thelper = store --file=sesame\n",
        ),
    ];
    for (name, config) in cases {
        let desk = Desk::new(&format!("write-setting-{name}"), "");
        let mut talk = sent(&desk, &[write("note.txt", "new")]);
        // Set once the chat runs, or it could not have started.
        desk.scratch.repository(&desk.scratch.project(), config);
        let (mut told_owner, mut said) = (String::new(), String::new());
        loop {
            match talk.step().unwrap() {
                Step::Refused { why, .. } => told_owner = why.for_owner(),
                Step::Text(text) => said.push_str(&text),
                Step::Done { .. } => break,
                Step::Ask => panic!("{name}: a card opened"),
                Step::Allowed { .. } | Step::Thinking(_) => {}
            }
        }
        assert!(told_owner.contains("sesame"), "{name}: {told_owner}");
        let sent = desk.bench.posted("/reply");
        let message = sent[0]["message"].as_str().unwrap();
        assert!(message.contains("Git's settings"), "{name}: {message}");
        assert!(
            !format!("{sent:?} {said}").contains("sesame"),
            "{name}: {sent:?} {said}"
        );
    }
}

/// A card without its lines takes no yes, and a yes to it, should one ever get
/// that far, sounds to the model like a no.
#[test]
fn a_yes_to_a_change_without_lines_is_the_same_no() {
    let desk = Desk::new("write-unshown-yes", "");
    fs::write(desk.scratch.project().join("note.txt"), b"caf\xe9\n").unwrap();
    let mut talk = sent(&desk, &[write("note.txt", "new")]);
    let step = talk.step().unwrap();
    assert!(matches!(step, Step::Ask), "{step:?}");
    let step = talk.decide_unless(Decision::Approve, &|| false).unwrap();
    assert!(matches!(step, Step::Refused { .. }), "{step:?}");
    assert_eq!(desk.bench.posted("/reply"), [refused_on_the_card()]);
    let kept = fs::read(desk.scratch.project().join("note.txt")).unwrap();
    assert_eq!(kept, b"caf\xe9\n");
}

#[test]
fn an_odd_request_to_change_a_file_is_refused_with_a_reason() {
    let asking = |action: &str, resource: &str, change: Value| {
        let mut call = write("note.txt", "new");
        call["asks"] = json!([{ "action": action, "resource": resource, "change": change }]);
        call
    };
    let with_input = |input: Value| json!({ "tool": "write", "input": input });
    let two = json!({ "resources": ["note.txt", "other.txt"] });
    let mut edit = write("note.txt", "new");
    edit["tool"] = "edit".into();
    edit["asks"] = json!([{ "action": "edit", "resource": "note.txt" }]);
    let outside = "../outside.txt";
    let another = "another file than the call names";
    let lacks = "lacks the path or the whole new text";
    for (name, call, said) in [
        (
            "no-content",
            with_input(json!({ "path": "note.txt" })),
            lacks,
        ),
        ("no-path", with_input(json!({ "content": "new" })), lacks),
        (
            "not-text",
            with_input(json!({ "path": "note.txt", "content": 5 })),
            lacks,
        ),
        ("two-paths", asking("edit", "note.txt", two), another),
        (
            "other-path",
            asking("edit", "other.txt", json!({})),
            another,
        ),
        ("as-a-read", asking("read", "note.txt", json!({})), another),
        ("edit-tool", edit, "edit"),
        (
            "outside",
            write(outside, "new"),
            "outside this chat's folder",
        ),
        ("rules", write("AGENTS.md", "new"), "AGENTS.md"),
        ("folder", write("sub", "new"), "is a folder, not a file"),
    ] {
        let desk = Desk::new(&format!("write-{name}"), "");
        desk.scratch.dir(&desk.scratch.project().join("sub"));
        let mut talk = sent(&desk, &[call]);
        let (answer, cards) = finish(&mut talk, Decision::Approve).unwrap();
        assert_eq!(cards, 0, "{name}");
        // The stand-in says what came with the no, so there was a message.
        assert!(answer.contains(said), "{name}: {answer:?}");
        assert_eq!(desk.decisions(), ["reject"], "{name}");
        assert_eq!(note(&desk), NOTE, "{name}");
    }
}

/// OpenCode adds the instruction files beside a file to what it reads, not to
/// what it writes.
#[test]
fn instruction_files_are_looked_up_for_a_read_and_not_for_a_change() {
    let desk = Desk::new("write-rules", "");
    let project = desk.scratch.project();
    let rules = project.join("real/AGENTS.md");
    desk.scratch.file(&rules, "rules");
    desk.scratch.file(&project.join("real/note.txt"), "old");
    desk.scratch.file(&project.join("linked/note.txt"), "old");
    desk.scratch.link(&rules, &project.join("linked/AGENTS.md"));

    for path in ["real/note.txt", "linked/note.txt"] {
        let mut talk = sent(&desk, &[write(path, "new")]);
        while !matches!(talk.step().unwrap(), Step::Ask) {}
        assert!(talk.card().unwrap().also().is_empty(), "{path}");
    }

    // The same two files make a difference to a read.
    let read = |path: &str| json!({ "tool": "read", "input": { "path": path } });
    let mut talk = sent(&desk, &[read("real/note.txt")]);
    while !matches!(talk.step().unwrap(), Step::Ask) {}
    assert_eq!(talk.card().unwrap().also(), [rules]);
    let mut talk = sent(&desk, &[read("linked/note.txt")]);
    let (said, cards) = finish(&mut talk, Decision::Deny).unwrap();
    assert_eq!(cards, 0, "{said:?}");
}

/// A pass for a read of `note.txt`.
fn a_pass(desk: &Desk) -> Pass {
    let policy = desk.scratch.policy();
    let session = Session {
        folder: desk.scratch.project(),
        mode: Mode::AskAlways,
        engine: crate::memory::EngineKind::Local,
    };
    let input = json!({ "path": "note.txt" });
    let call = Call::read(&TOOLS, "read", input).unwrap();
    match policy.judge(&session, call) {
        Verdict::Ask(approval) => policy.approve(*approval).unwrap(),
        Verdict::Refuse(why) => panic!("{why}"),
    }
}

/// Even a pass, which the policy gives for reads only, is no yes to a change.
#[test]
fn a_pass_sent_to_a_request_to_change_becomes_a_no() {
    let desk = Desk::new("write-pass", "");
    let start = Start::new(
        desk.scratch.project(),
        Arc::new(desk.scratch.policy()),
        &desk.scratch.var(&[]),
    );
    let mut session = engine(&desk).start(&start, &|| false).ok().unwrap();
    let script = json!({ "calls": [write("note.txt", "new")] }).to_string();
    session.send(CHAT, &script, &|| false).ok().unwrap();
    let id = loop {
        if let Event::Tool { id, .. } = session.next_event().unwrap() {
            break id;
        }
    };
    session.answer(&id, Answer::Allow(a_pass(&desk))).unwrap();
    assert_eq!(desk.decisions(), ["reject"]);
    assert_eq!(note(&desk), NOTE);
}

#[test]
fn only_a_read_can_get_a_yes_and_every_no_has_a_reason() {
    assert!(matches!(Asked::of(Action::Read), Asked::Read(_)));
    for action in [Action::Write, Action::Search, Action::Shell] {
        assert!(matches!(Asked::of(action), Asked::Other), "{action:?}");
    }
    assert_eq!(Reply::no("").body()["message"], "Rook refused it");
    assert_eq!(Reply::no("why").body()["message"], "why");
    assert_eq!(Reply::no("why").body()["decision"], "reject");
}

#[test]
fn the_adapter_knows_read_and_write_and_no_other_tool() {
    let desk = Desk::new("known-tools", "");
    let names: Vec<_> = engine(&desk).tools().iter().map(|tool| tool.name).collect();
    assert_eq!(names, ["read", "write"]);
}

/// Whether the model of a chat in `folder` is offered `write`: a `strict` script
/// makes only the calls its server's config offers, as the real one does, so
/// Rook is asked about no other.
fn is_offered_write(name: &str, folder: impl Fn(&Scratch) -> Folder) -> bool {
    let desk = Desk::new(name, "");
    let folder = folder(&desk.scratch);
    let policy = Arc::new(desk.scratch.policy());
    let var = desk.scratch.var(&[]);
    let mut engine = engine(&desk);
    let mut talk = Conversation::start(&mut engine, policy, &folder, Mode::AskAlways, var)
        .ok()
        .unwrap();
    let script = json!({ "strict": true, "calls": [write("made.txt", "new")] });
    talk.send(CHAT, &script.to_string()).ok().unwrap();
    finish(&mut talk, Decision::Deny).unwrap();
    assert!(!folder.path().join("made.txt").exists(), "{name}");
    !desk.decisions().is_empty()
}

#[test]
fn write_is_offered_in_a_project_chat_and_not_in_a_home_chat() {
    assert!(is_offered_write("offered-project", |s| Folder::Project(
        s.project()
    )));
    assert!(!is_offered_write("offered-home", |s| Folder::Home(
        s.home()
    )));
}

// Should the engine ask all the same, as this stand-in does, Rook refuses.
#[test]
fn a_write_from_a_home_chat_is_refused_without_a_card() {
    let desk = Desk::new("write-home", "");
    let home = desk.scratch.home();
    desk.scratch.file(&home.join("note.txt"), NOTE);
    let mut talk = Conversation::start(
        &mut engine(&desk),
        Arc::new(desk.scratch.policy()),
        &Folder::Home(home.clone()),
        Mode::AskAlways,
        desk.scratch.var(&[]),
    )
    .ok()
    .unwrap();
    let script = json!({ "calls": [write("note.txt", "new")] }).to_string();
    talk.send(CHAT, &script).ok().unwrap();
    let (said, cards) = finish(&mut talk, Decision::Approve).unwrap();
    assert_eq!(cards, 0, "{said:?}");
    assert_eq!(desk.decisions(), ["reject"]);
    assert_eq!(fs::read_to_string(home.join("note.txt")).unwrap(), NOTE);
}

/// What a chat makes of writing `path`, after `later` has changed the project.
/// Its server is already running then. Whether a card opened.
fn gets_a_card(name: &str, path: &str, later: impl FnOnce(&Desk)) -> bool {
    let desk = Desk::new(name, "");
    let (s, project) = (&desk.scratch, desk.scratch.project());
    // Something private, so that the sandbox rebuilds `sealed` and all above.
    s.file(&project.join("sealed/.netrc"), "made up");
    s.file(&project.join("sealed/file.txt"), "old");
    s.file(&project.join("sealed/whole/file.txt"), "old");
    s.file(&project.join("open/file.txt"), "old");
    s.link(&project.join("note.txt"), &project.join("open/link"));
    let mut talk = sent(&desk, &[write(path, "new")]);
    later(&desk);
    loop {
        match talk.step().unwrap() {
            Step::Ask => return true,
            Step::Refused { why, .. } => {
                assert_eq!(why.to_string(), UNSEEN, "{path}");
                assert_eq!(desk.decisions(), ["reject"], "{path}");
                return false;
            }
            Step::Text(_) | Step::Allowed { .. } | Step::Thinking(_) => {}
            Step::Done { .. } => panic!("{path}: neither"),
        }
    }
}

// A server doesn't see what is put at the top of a rebuilt folder, so its next
// write of the whole file could undo Rook's.
#[test]
fn a_change_the_server_would_not_see_is_refused() {
    for (name, path, card) in [
        // Folders shown as they are.
        ("open-old", "open/file.txt", true),
        ("open-new", "open/new.txt", true),
        ("open-deep", "open/a/b.txt", true),
        ("whole", "sealed/whole/file.txt", true),
        // A file mounted on its own, and what a rebuilt folder would not get.
        ("top-old", "note.txt", false),
        ("top-new", "new.txt", false),
        ("top-folder", "a/b.txt", false),
        ("through-a-link", "open/link", false),
        ("sealed-old", "sealed/file.txt", false),
        ("sealed-new", "sealed/new.txt", false),
    ] {
        let got = gets_a_card(&format!("unseen-{name}"), path, |_| {});
        assert_eq!(got, card, "{name}");
    }
    // The owner makes a folder in a rebuilt one, which the server doesn't get.
    let made = gets_a_card("unseen-made", "later/file.txt", |desk| {
        let file = desk.scratch.project().join("later/file.txt");
        desk.scratch.file(&file, "old");
    });
    assert!(!made);
}

/// A chat on the adapter, with a model that always fits.
fn writing_chat(desk: &Desk) -> (Arc<Chats>, i64) {
    writing_chat_telling(desk, |_| {})
}

/// The same, with `tell` getting its events.
fn writing_chat_telling(
    desk: &Desk,
    tell: impl Fn(&ChatEvent) + Send + Sync + 'static,
) -> (Arc<Chats>, i64) {
    let runtime = Arc::clone(&desk.bench.runtime);
    let engine = move |_: Option<&str>| {
        let engine = Adapter::new(Arc::clone(&runtime), CHAT, CONTEXT);
        Ok(chosen::Chosen {
            engine: Box::new(engine),
            kind: crate::memory::EngineKind::Local,
            model: CHAT.into(),
            max_message: CONTEXT as usize,
            measured: false,
        })
    };
    let (chats, id) = chat_with(&desk.scratch, None, engine, tell);
    (Arc::new(chats), id)
}

/// A writing chat, and why each call it shows as refused was.
fn writing_chat_heard(desk: &Desk) -> (Arc<Chats>, i64, mpsc::Receiver<String>) {
    let (told, heard) = mpsc::channel();
    let (chats, id) = writing_chat_telling(desk, move |event| {
        if let What::Refused { call, .. } = &event.what {
            told.send(call.why.0.clone()).unwrap();
        }
    });
    (chats, id, heard)
}

/// Sends `calls`, all of one message, and says yes to the first card. Returns
/// the answer's number.
fn approved(chats: &Chats, id: i64, calls: &[Value]) -> i64 {
    let script = json!({ "calls": calls, "parallel": true }).to_string();
    let answer = chats.send(id, script).unwrap();
    let card = shown_card(chats, id);
    assert!(chats.decide(id, answer, card.number, Decision::Approve));
    answer
}

/// How each file under `answer` ended.
fn changed(chats: &Chats, id: i64, answer: i64) -> Vec<&'static str> {
    let view = chats.open(Some(id)).unwrap();
    let files = view.changed.0.get(&answer).into_iter().flatten();
    files.map(|file| file.state).collect()
}

/// All that OpenCode is sent after Rook has written `name`.
fn wrote(name: &str) -> Value {
    let message = format!(
        "Rook has written {name:?} for you, so that write is done: don't make it again. Any \
         other call refused with this same message was not run, and must be asked again."
    );
    json!({ "decision": "reject", "message": message })
}

fn other(desk: &Desk) -> String {
    fs::read_to_string(desk.scratch.project().join("other.txt")).unwrap()
}

// The stand-in writes on a "yes" only, so one reply of "reject" also shows that
// Rook's write is the only one.
#[test]
fn a_write_rook_made_is_answered_with_one_no_that_names_the_file() {
    for named_in_full in [false, true] {
        let desk = Desk::new("wrote", "");
        let file = desk.scratch.project().join("note.txt");
        let path = match named_in_full {
            true => file.to_str().unwrap(),
            false => "./note.txt",
        };
        let (chats, id) = writing_chat(&desk);
        let answer = approved(&chats, id, &[write(path, "new text")]);
        let done = ended_answer(&chats, id);
        assert_eq!(done.state, State::Complete, "{done:?}");
        assert_eq!(desk.bench.posted("/reply"), [wrote("note.txt")]);
        assert_eq!(note(&desk), "new text");
        assert_eq!(changed(&chats, id, answer), ["written"]);
    }
}

#[test]
fn a_call_beside_a_write_is_said_not_to_have_run() {
    let desk = Desk::new("wrote-beside", "");
    let (chats, id, heard) = writing_chat_heard(&desk);
    let calls = [
        write("note.txt", "new text"),
        write("other.txt", "not this"),
    ];
    approved(&chats, id, &calls);
    let done = ended_answer(&chats, id);
    assert_eq!(done.state, State::Complete, "{done:?}");
    // One reply, and no card for the second.
    assert_eq!(desk.bench.posted("/reply"), [wrote("note.txt")]);
    assert_eq!(note(&desk), "new text");
    assert_eq!(other(&desk), OTHER);
    assert_eq!(heard.try_iter().collect::<Vec<_>>(), [BESIDE_WRITTEN]);
}

// OpenCode can refuse one that asks just then, before the adapter has seen it.
// The owner sees no step, so the message has to hold for it.
#[test]
fn a_call_that_hadnt_asked_yet_gets_the_message_too() {
    let desk = Desk::new("wrote-unseen", "");
    let (chats, id, heard) = writing_chat_heard(&desk);
    let mut late = write("other.txt", "not this");
    late["late"] = true.into();
    approved(&chats, id, &[write("note.txt", "new text"), late]);
    let done = ended_answer(&chats, id);
    assert_eq!(done.state, State::Complete, "{done:?}");
    let sent = wrote("note.txt");
    let message = sent["message"].as_str().unwrap();
    // The stand-in says it back once for each call it refused with it.
    assert_eq!(done.text.0.matches(message).count(), 2, "{done:?}");
    assert_eq!(other(&desk), OTHER);
    assert_eq!(heard.try_iter().next(), None);
}

#[test]
fn a_stop_right_after_the_write_sends_no_reply_and_keeps_the_record() {
    let desk = Desk::new("wrote-stop", "");
    let (chats, id) = writing_chat(&desk);
    let script = json!({ "calls": [write("note.txt", "new text")] }).to_string();
    let answer = chats.send(id, script).unwrap();
    let card = shown_card(&chats, id);
    let stops = Arc::clone(&chats);
    testing::at(&desk.scratch.project(), Point::Added, move || {
        assert!(stops.stop(id, answer));
    });
    assert!(chats.decide(id, answer, card.number, Decision::Approve));
    let began = Instant::now();
    while changed(&chats, id, answer) != ["written"] {
        assert!(began.elapsed() < Duration::from_secs(20), "not recorded");
        thread::sleep(TICK);
    }
    assert_eq!(ended_answer(&chats, id).state, State::Stopped);
    assert_eq!(note(&desk), "new text");
    // The next answer runs once the stopped one is done with.
    chats.send(id, json!({ "calls": [] }).to_string()).unwrap();
    assert_eq!(ended_answer(&chats, id).state, State::Complete);
    assert!(desk.decisions().is_empty());
}

#[test]
fn a_reply_that_fails_after_the_write_leaves_it_recorded_and_shown() {
    let desk = Desk::new("wrote-deaf", "");
    let (chats, id) = writing_chat(&desk);
    let script = json!({ "calls": [write("note.txt", "new text")], "crashes": "reply" });
    let answer = chats.send(id, script.to_string()).unwrap();
    let card = shown_card(&chats, id);
    assert!(chats.decide(id, answer, card.number, Decision::Approve));
    assert_eq!(ended_answer(&chats, id).state, State::Failed);
    assert_eq!(note(&desk), "new text");
    assert_eq!(changed(&chats, id, answer), ["written"]);
}
