//! What the adapter makes of a call that changes a file. Rook's config offers
//! no such tool yet, so these tests tell the adapter that it knows `write`.
//! The stand-in really writes after a "yes", so one sent by mistake shows up.

use super::super::reply::{Asked, Reply};
use super::*;
use crate::change::testing::spread;
use crate::change::{APART_LIMIT, Change, LINE_LIMIT, Proposal, SIZE_LIMIT, UNSEEN_LIMIT};
use crate::engines::{Answer, Engine, Event, Start};
use crate::policy::{Action, Call, Pass, Policy, Session, Verdict};

fn engine(desk: &Desk) -> Adapter {
    let runtime = Arc::clone(&desk.bench.runtime);
    Adapter::new(runtime, CHAT, CONTEXT).with_writes()
}

/// A conversation that was sent `calls`, with an adapter that knows `write`.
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
    assert!(said.contains("can't make a change yet"), "{said:?}");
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
            Step::Text(_) | Step::Refused { .. } | Step::Allowed { .. } => {}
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
                Step::Allowed { .. } => {}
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
fn rooks_config_offers_no_tool_that_changes_a_file() {
    let names: Vec<_> = offered().iter().map(|tool| tool.name).collect();
    assert_eq!(names, ["read"]);
}
