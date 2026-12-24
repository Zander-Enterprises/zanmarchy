//! What the adapter makes of a call that changes a file. Rook's config offers
//! no such tool yet, so these tests tell the adapter that it knows `write`.
//! The stand-in really writes after a "yes", so one sent by mistake shows up.

use super::super::reply::{Asked, Reply};
use super::*;
use crate::engines::{Answer, Engine, Event, Start};
use crate::policy::{Action, Call, Pass, Session, Verdict};

fn engine(desk: &Desk) -> Adapter {
    let runtime = Arc::clone(&desk.bench.runtime);
    Adapter::new(runtime, CHAT, CONTEXT).with_writes()
}

/// A conversation that was sent `calls`, with an adapter that knows `write`.
fn sent(desk: &Desk, calls: &[Value]) -> Conversation {
    let mut talk = Conversation::start(
        &mut engine(desk),
        Arc::new(desk.scratch.policy()),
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

#[test]
fn a_change_gets_a_card_and_no_yes() {
    let desk = Desk::new("write-card", "");
    let mut talk = sent(&desk, &[write("note.txt", "new text")]);
    while !matches!(talk.step().unwrap(), Step::Ask) {}
    assert_eq!(talk.card().unwrap().call.action, Action::Write);
    let change = talk.change().unwrap();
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
    assert_eq!(talk.change().unwrap().after, b"this\n");
    assert_eq!(talk.card().unwrap().call.content(), Some("this\n"));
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
