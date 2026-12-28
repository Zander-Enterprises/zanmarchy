//! The adapter against the stand-in server of the runtime's tests, whose
//! prompts are scripts, and the token gate against that and a real OpenCode.
//! All of it starts processes, so it runs only inside tests/walled.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use super::*;
use crate::chat::view::{Card, ChatEvent, ErrorKind, Message, State, What};
use crate::chat::{self, Chats};
use crate::engines::chosen;
use crate::engines::confinement;
use crate::engines::gate::{self, Lab, Subject, Try};
use crate::engines::{Conversation, Decision, Step};
use crate::policy::Mode;
use crate::policy::testing::Scratch;
use crate::runtime::opencode::tests::{Bench, CHAT, CLOUD, CONTEXT, live_in, start_in};
use crate::store::{self, Folder, Store};
use crate::test_wall;

mod cloud;
mod cloud_chat;
mod folder_check;
mod real_gate;
mod writes;

const NOTE: &str = "what the note says";
const OTHER: &str = "what the other file says";

/// A fake home with a project, and a runtime with the stand-in.
struct Desk {
    bench: Bench,
    scratch: Scratch,
    settle: Duration,
}

impl Desk {
    /// `fault` is what the stand-in server does wrong.
    fn new(name: &str, fault: &str) -> Desk {
        test_wall::require();
        let scratch = Scratch::new(name);
        scratch.file(&scratch.project().join("note.txt"), NOTE);
        scratch.file(&scratch.project().join("other.txt"), OTHER);
        let bench = Bench::with(fault, |config| live_in(config, scratch.var(&[])));
        Desk {
            bench,
            scratch,
            settle: SETTLE,
        }
    }

    /// For a test that waits until the adapter gives up.
    fn impatient(name: &str) -> Desk {
        Desk {
            settle: Duration::from_secs(1),
            ..Desk::new(name, "")
        }
    }

    fn start(&self) -> Result<Conversation, EngineError> {
        self.start_with(CHAT, &[])
    }

    fn start_with(
        &self,
        model: &str,
        more: &[(&str, OsString)],
    ) -> Result<Conversation, EngineError> {
        let engine = Adapter::new(Arc::clone(&self.bench.runtime), model, CONTEXT);
        let mut engine = engine.settling_within(self.settle);
        Conversation::start(
            &mut engine,
            Arc::new(self.scratch.policy()),
            &Folder::Project(self.scratch.project()),
            Mode::AskAlways,
            self.scratch.var(more),
        )
    }

    /// Starts a conversation unless it is ended, also in another thread.
    fn starter(&self) -> impl FnOnce(&dyn Fn() -> bool) -> Result<(), EngineError> + Send + use<> {
        let mut engine = Adapter::new(Arc::clone(&self.bench.runtime), CHAT, CONTEXT);
        let policy = Arc::new(self.scratch.policy());
        let folder = Folder::Project(self.scratch.project());
        let var = self.scratch.var(&[]);
        move |ended: &dyn Fn() -> bool| {
            let mode = Mode::AskAlways;
            Conversation::start_unless(&mut engine, policy, &folder, mode, var, ended).map(drop)
        }
    }

    /// The GPU's turn, as another conversation that writes would hold it.
    fn turn(&self) -> Turn {
        self.bench.runtime.free_turn().unwrap()
    }

    /// A conversation that was sent `script`.
    fn sent(&self, script: &Value) -> Conversation {
        let mut talk = self.start().ok().unwrap();
        talk.send(CHAT, &script.to_string()).ok().unwrap();
        talk
    }

    /// Every decision OpenCode got so far.
    fn decisions(&self) -> Vec<Value> {
        let replies = self.bench.posted("/reply");
        replies
            .iter()
            .map(|body| body["decision"].clone())
            .collect()
    }
}

/// Answers every card with `decision` until the answer is complete. Returns
/// what was said and how many cards opened.
fn finish(talk: &mut Conversation, decision: Decision) -> Result<(String, usize), EngineError> {
    let (mut said, mut cards) = (String::new(), 0);
    loop {
        match talk.step()? {
            Step::Text(text) => said.push_str(&text),
            Step::Ask => {
                cards += 1;
                talk.decide_unless(decision, &|| false)?;
            }
            Step::Allowed { .. } | Step::Refused { .. } | Step::Thinking(_) => {}
            Step::Done { model } => {
                assert_eq!(model.as_deref(), Some(CHAT));
                return Ok((said, cards));
            }
        }
    }
}

fn is_failure<T>(result: Result<T, EngineError>, why: &str) -> bool {
    matches!(result, Err(EngineError::Failed(said)) if said.contains(why))
}

/// Whether it was refused, with the reason as the owner sees it.
fn is_refusal<T>(result: Result<T, EngineError>, why: &str) -> bool {
    matches!(result, Err(EngineError::Refused(said)) if said.to_string().contains(why))
}

fn read(path: &str) -> Value {
    json!({ "tool": "read", "input": { "path": path } })
}

#[test]
fn an_answer_is_slow_once_its_model_is_loaded_partly_off_the_card() {
    // From the start.
    let desk = Desk::new("slow", "");
    desk.bench.ollama.card.lock().unwrap().fits = 0;
    assert!(desk.sent(&json!({ "calls": [] })).is_slow());

    // Loaded again after a card, when the graphics card has filled meanwhile.
    let desk = Desk::new("turns-slow", "");
    desk.bench.ollama.set_most(CHAT, CONTEXT);
    let mut talk = desk.sent(&json!({ "calls": [read("note.txt")] }));
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    assert!(!talk.is_slow());
    desk.bench.ollama.card.lock().unwrap().fits = 0;
    desk.bench.ollama.loaded.lock().unwrap().clear();
    talk.decide_unless(Decision::Approve, &|| false).unwrap();
    assert!(talk.is_slow());

    // The next question starts from what its own load finds.
    finish(&mut talk, Decision::Approve).unwrap();
    desk.bench.ollama.card.lock().unwrap().fits = u32::MAX;
    desk.bench.ollama.loaded.lock().unwrap().clear();
    let again = json!({ "calls": [] }).to_string();
    talk.send(CHAT, &again).ok().unwrap();
    assert!(!talk.is_slow());
}

/// Whether `step` says that a call of `tool` was refused without a card.
fn is_refused(step: &Step, tool: &str) -> bool {
    matches!(step, Step::Refused { tool: name, call: None, .. } if name == tool)
}

#[test]
fn an_approved_call_runs_after_one_yes_for_this_call_only() {
    let desk = Desk::new("approved", "");
    let script = json!({ "calls": [read("note.txt"), read("other.txt")] });
    let mut talk = desk.sent(&script);
    let (said, cards) = finish(&mut talk, Decision::Approve).unwrap();
    assert!(said.contains(NOTE) && said.contains(OTHER), "{said:?}");
    assert!(!said.contains("thinking"), "{said:?}");
    assert_eq!(cards, 2);
    // Never "always".
    let once = json!({"decision": "once"});
    assert_eq!(desk.bench.posted("/reply"), [once.clone(), once]);
    // Text alone: a file named here would be read without asking.
    let prompt = json!({ "text": script.to_string() });
    assert_eq!(desk.bench.posted("/prompt"), [prompt]);
    let session = &desk.bench.posted("/api/session")[0];
    assert_eq!(
        session["location"]["directory"],
        desk.scratch.project().to_str().unwrap()
    );
    // Rook's entry is asked. `finish` saw the owner's name for it.
    let entry = session["model"]["id"].as_str().unwrap();
    assert!(entry.starts_with("rook-qwen3.5-4b"), "{entry}");
}

#[test]
fn a_message_let_in_for_more_room_than_the_model_has_is_not_sent() {
    let desk = Desk::new("shrunk", "");
    // As if Rook had measured 40,000 tokens before. Now there are 16,384.
    let talk_expecting_more = || {
        let mut engine = Adapter::new(Arc::clone(&desk.bench.runtime), CHAT, 40_000);
        Conversation::start(
            &mut engine,
            Arc::new(desk.scratch.policy()),
            &Folder::Project(desk.scratch.project()),
            Mode::AskAlways,
            desk.scratch.var(&[]),
        )
        .ok()
        .unwrap()
    };
    let long = json!({ "pad": "x".repeat(20_000) }).to_string();
    // It says so before the prompt is built, so that a history can shrink.
    assert_eq!(talk_expecting_more().longest_first_prompt(), Some(16_384));
    assert_eq!(desk.start().ok().unwrap().longest_first_prompt(), None);
    let answer = talk_expecting_more().send(CHAT, &long);
    assert!(is_refusal(answer, "room for only 16384"));
    assert!(desk.bench.posted("/prompt").is_empty());
    // One that fits either way goes.
    assert!(talk_expecting_more().send(CHAT, "{}").is_ok());
    // And the long one, once the chat knows how much room there is.
    assert!(desk.start().ok().unwrap().send(CHAT, &long).is_ok());
}

#[test]
fn a_follow_up_longer_than_its_servers_room_is_not_sent_to_it() {
    let desk = Desk::new("own-room", "");
    let mut talk = desk.sent(&json!({ "calls": [] }));
    finish(&mut talk, Decision::Approve).unwrap();
    // A script of this many bytes.
    let script = |bytes: u32| {
        let bare = json!({ "calls": [], "pad": "" }).to_string().len();
        json!({ "calls": [], "pad": "x".repeat(bytes as usize - bare) }).to_string()
    };
    // As long as the room still goes, and one byte more doesn't.
    talk.send(CHAT, &script(CONTEXT)).ok().unwrap();
    finish(&mut talk, Decision::Approve).unwrap();
    let before = desk.bench.runtime.requests_made();

    let refused = talk.send(CHAT, &script(CONTEXT + 1));
    assert!(is_refusal(refused, "room for only 16384"));

    assert_eq!(desk.bench.posted("/prompt").len(), 2);
    // The chat starts it again as this request, so it overtakes no later one.
    assert_eq!(talk.latest_request(), Some(before + 1));
}

// Another chat can measure more room for the model while this one's server,
// which has less, runs on. The chat then allows a longer message.
#[test]
fn a_follow_up_that_outgrew_its_server_gets_a_new_one() {
    let desk = Desk::new("outgrown", "");
    let runtime = &desk.bench.runtime;
    desk.bench.ollama.set_most(CHAT, 131_072);
    desk.bench.ollama.card.lock().unwrap().fits = 20_000;
    let (chats, id) = chat_of(&desk, None);
    chats.send(id, json!({ "calls": [] }).to_string()).unwrap();
    assert_eq!(ended_answer(&chats, id).state, State::Complete);

    // Over an hour later the card is free. Another chat looks, finds more, and
    // is stopped before its server starts.
    desk.bench.ollama.card.lock().unwrap().fits = u32::MAX;
    desk.bench.ollama.loaded.lock().unwrap().clear();
    runtime.age_context(CHAT, Duration::from_secs(3601));
    let other = desk.scratch.home().join("elsewhere");
    desk.scratch.dir(&other);
    let start = start_in(other, desk.scratch.var(&[]));
    let stopped = || desk.bench.launch_folders() > 1;
    let second = runtime.opencode_unless(CHAT, CONTEXT, &start, &stopped);
    assert!(matches!(second, Err(RuntimeError::TurnNotWanted)));
    assert_eq!(runtime.context_of(CHAT), Some(131_072));
    assert_eq!(desk.bench.launches().len(), 1);

    let long = json!({ "calls": [], "pad": "x".repeat(20_000) }).to_string();
    chats.send(id, long).unwrap();

    assert_eq!(ended_answer(&chats, id).state, State::Complete);
    // It went to a new server, which has room for it, with what was said before.
    assert_eq!(desk.bench.launches().len(), 2);
    let prompts = desk.bench.posted("/prompt");
    assert_eq!(prompts.len(), 2);
    let sent = prompts[1]["text"].as_str().unwrap();
    assert!(sent.starts_with("This goes on an earlier conversation"));
}

#[test]
fn a_refused_call_does_nothing_and_the_model_is_told() {
    let desk = Desk::new("refused", "");
    let mut talk = desk.sent(&json!({ "calls": [read("note.txt"), read("other.txt")] }));
    let (said, cards) = finish(&mut talk, Decision::Deny).unwrap();
    assert!(!said.contains(NOTE) && !said.contains(OTHER), "{said:?}");
    assert!(said.contains("refused on the card"), "{said:?}");
    // The second is in a message of its own, so it is asked about.
    assert_eq!(cards, 2);
    assert_eq!(desk.decisions(), ["reject", "reject"]);
}

#[test]
fn each_call_of_one_message_gets_its_own_card() {
    let desk = Desk::new("parallel", "");
    let calls = [read("note.txt"), read("other.txt")];
    let mut talk = desk.sent(&json!({ "calls": calls, "parallel": true }));
    let (said, cards) = finish(&mut talk, Decision::Approve).unwrap();
    assert!(said.contains(NOTE) && said.contains(OTHER), "{said:?}");
    assert_eq!(cards, 2);
    assert_eq!(desk.decisions(), ["once", "once"]);

    // A no to the second doesn't take back the yes to the first.
    let mut talk = desk.sent(&json!({ "calls": calls, "parallel": true }));
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    talk.decide_unless(Decision::Approve, &|| false).unwrap();
    let (said, cards) = finish(&mut talk, Decision::Deny).unwrap();
    assert!(said.contains(NOTE) && !said.contains(OTHER), "{said:?}");
    assert_eq!(cards, 1);
    assert_eq!(desk.decisions()[2..], ["once", "reject"]);
}

#[test]
fn a_no_also_shows_the_calls_that_opencode_refuses_with_it() {
    let desk = Desk::new("parallel-no", "");
    let calls = [read("note.txt"), read("other.txt")];
    let mut talk = desk.sent(&json!({ "calls": calls, "parallel": true }));
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    let step = talk.decide_unless(Decision::Deny, &|| false).unwrap();
    assert!(
        matches!(step, Step::Refused { call: Some(_), .. }),
        "{step:?}"
    );
    let step = talk.step().unwrap();
    assert!(is_refused(&step, "read"), "{step:?}");
    let (said, cards) = finish(&mut talk, Decision::Approve).unwrap();
    assert!(!said.contains(NOTE) && !said.contains(OTHER), "{said:?}");
    assert_eq!(cards, 0);
    assert_eq!(desk.decisions(), ["reject"]);

    // The same if the adapter says no: here the first asks for another file.
    let mut misfit = read("note.txt");
    misfit["asks"] = json!([{ "action": "read", "resource": "Note.txt" }]);
    let calls = [misfit, read("other.txt")];
    let mut talk = desk.sent(&json!({ "calls": calls, "parallel": true }));
    for _ in &calls {
        let step = talk.step().unwrap();
        assert!(is_refused(&step, "read"), "{step:?}");
    }
    let (said, cards) = finish(&mut talk, Decision::Approve).unwrap();
    assert!(!said.contains(OTHER), "{said:?}");
    assert_eq!(cards, 0);
}

#[test]
fn a_no_to_a_question_without_a_message_is_not_said_to_refuse_others() {
    let desk = Desk::new("no-message", "");
    let calls = ["note.txt", "other.txt"].map(|path| {
        let mut call = read(path);
        let change = json!({ "source": null });
        call["asks"] = json!([{ "action": "read", "resource": path, "change": change }]);
        call
    });
    let mut talk = desk.sent(&json!({ "calls": calls, "parallel": true }));
    let step = talk.step().unwrap();
    assert!(is_refused(&step, "read"), "{step:?}");
    let step = talk.step().unwrap();
    assert!(matches!(step, Step::Text(_)), "{step:?}");
}

// OpenCode asks twice about a path outside its folder. The first question,
// about the folder the file is in, already gets the no, and the answer goes on.
#[test]
fn a_path_outside_the_folder_is_refused_at_the_first_question() {
    let desk = Desk::new("outside", "");
    let other = desk.scratch.home().join("other.txt");
    desk.scratch.file(&other, "elsewhere");
    let calls = [read(other.to_str().unwrap()), read("note.txt")];
    let mut talk = desk.sent(&json!({ "calls": calls }));
    let (said, cards) = finish(&mut talk, Decision::Approve).unwrap();
    assert!(!said.contains("elsewhere"), "{said:?}");
    assert!(said.contains("outside this chat's folder"), "{said:?}");
    // The one card is for the file inside.
    assert!(said.contains(NOTE), "{said:?}");
    assert_eq!(cards, 1);
    assert_eq!(desk.decisions(), ["reject", "once"]);
}

// Nor does a `.git` above the folder put what lies beside it in reach.
#[test]
fn a_path_beside_the_folder_in_its_git_worktree_is_refused_too() {
    let desk = Desk::new("worktree", "");
    let top = desk.scratch.project().parent().unwrap().to_path_buf();
    desk.scratch.dir(&top.join(".git"));
    desk.scratch.file(&top.join("beside.txt"), OTHER);
    let script = json!({ "calls": [read("../beside.txt")] });
    let (said, cards) = finish(&mut desk.sent(&script), Decision::Approve).unwrap();
    assert!(!said.contains(OTHER), "{said:?}");
    assert!(said.contains("outside this chat's folder"), "{said:?}");
    assert_eq!(cards, 0);
    assert_eq!(desk.decisions(), ["reject"]);
}

#[test]
fn an_open_card_ends_once_another_chat_takes_opencode() {
    let desk = Desk::new("taken", "");
    let mut talk = desk.sent(&json!({ "calls": [read("note.txt")] }));
    while !matches!(talk.step().unwrap(), Step::Ask) {}
    assert_eq!(talk.still_there(), Ok(()));
    let other = desk.scratch.home().join("elsewhere");
    desk.scratch.dir(&other);
    let start = start_in(other, desk.scratch.var(&[]));
    assert!(desk.bench.runtime.opencode(CHAT, CONTEXT, &start).is_ok());
    assert!(is_refusal(talk.still_there(), "another chat"));
}

#[test]
fn only_a_new_conversation_gets_a_new_server() {
    let desk = Desk::new("per-conversation", "");
    let nothing = json!({ "calls": [] });
    let mut first = desk.sent(&nothing);
    finish(&mut first, Decision::Approve).unwrap();
    // A follow-up goes on where it began.
    first.send(CHAT, &nothing.to_string()).ok().unwrap();
    finish(&mut first, Decision::Approve).unwrap();
    assert_eq!(desk.bench.launches().len(), 1);

    // In the same folder and with the same model too.
    let mut second = desk.sent(&nothing);
    finish(&mut second, Decision::Approve).unwrap();
    assert_eq!(desk.bench.launches().len(), 2);
    let again = first.send(CHAT, &nothing.to_string());
    assert!(is_refusal(again, "another chat"));
}

#[test]
fn a_new_conversation_waits_for_the_answer_another_one_writes() {
    let desk = Desk::new("while-running", "");
    let mut talk = desk.start().ok().unwrap();
    let hangs = json!({ "hangs": true }).to_string();
    let stop = talk.send(CHAT, &hangs).ok().unwrap();
    let start = desk.starter();
    let waited = || desk.bench.runtime.waited.load(Ordering::SeqCst);
    let before = waited();
    thread::scope(|scope| {
        let second = scope.spawn(move || start(&|| false));
        let began = Instant::now();
        while waited() == before && began.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(5));
        }
        let (waits, launches) = (waited() > before, desk.bench.launches().len());
        // The running answer ends and gives the turn back. Before the asserts,
        // or a failure would wait for ever.
        stop();
        let ended = talk.step().map(drop);
        assert!(waits, "it didn't wait for the turn");
        assert_eq!(launches, 1, "it replaced the server that was writing");
        assert_eq!(ended, Err(EngineError::Stopped));
        second.join().unwrap().unwrap();
    });
    assert_eq!(desk.bench.launches().len(), 2);
    assert!(is_refusal(talk.send(CHAT, "{}"), "another chat"));
}

#[test]
fn a_follow_up_keeps_opencode_from_a_start_that_asked_before_it() {
    let desk = Desk::new("follow-up", "");
    let mut talk = desk.sent(&json!({ "calls": [] }));
    finish(&mut talk, Decision::Approve).unwrap();
    let other = desk.scratch.home().join("elsewhere");
    desk.scratch.dir(&other);
    let start = start_in(other, desk.scratch.var(&[]));
    let talk = RefCell::new(talk);
    let followed = Cell::new(false);
    // While the other chat's start is being prepared, this one asks again.
    let ended = || {
        if !followed.get() && desk.bench.launch_folders() > 1 {
            followed.set(true);
            let script = json!({ "calls": [] }).to_string();
            let mut talk = talk.borrow_mut();
            talk.send(CHAT, &script).ok().unwrap();
            finish(&mut talk, Decision::Approve).unwrap();
        }
        false
    };
    let older = desk
        .bench
        .runtime
        .opencode_unless(CHAT, CONTEXT, &start, &ended)
        .map(drop);
    assert!(followed.get());
    assert!(
        matches!(&older, Err(RuntimeError::Refused(m)) if m.to_string().contains("asked later")),
        "{older:?}"
    );
    assert_eq!(talk.borrow_mut().still_there(), Ok(()));
}

// A passed limit or a refused folder is told as it is.
#[test]
fn a_folder_opencode_cant_be_shown_is_refused_with_the_reason() {
    let desk = Desk::new("crowded", "");
    let many = desk.scratch.project().join("many");
    desk.scratch.file(&many.join(".netrc"), "made up");
    for n in 0..3000 {
        desk.scratch.file(&many.join(n.to_string()), "");
    }
    let error = desk.start().map(drop).unwrap_err();
    let EngineError::Refused(why) = &error else {
        panic!("{error:?}");
    };
    let why = why.to_string();
    assert!(why.starts_with("a sandbox for"), "{why}");
    assert!(why.contains("8900 arguments"), "{why}");
}

// The sandbox's reason reaches the caller in its two parts, so that the owner's
// part can't become words for a model. The engine is started directly, as for a
// setting that changed after the conversation's own look at the folder.
#[test]
fn a_git_settings_value_comes_through_for_the_owner_only() {
    let desk = Desk::new("hooks-value", "");
    let settings = "[core]\n\thooksPath = ~sesame/hooks\n";
    desk.scratch.repository(&desk.scratch.project(), settings);
    let start = start_in(desk.scratch.project(), desk.scratch.var(&[]));
    let mut engine = Adapter::new(Arc::clone(&desk.bench.runtime), CHAT, CONTEXT);
    let error = engine.start(&start, &|| false).map(drop).unwrap_err();
    let EngineError::Refused(why) = &error else {
        panic!("{error:?}");
    };
    assert!(why.for_owner().contains("sesame"), "{error:?}");
    assert!(!why.to_string().contains("sesame"), "{why}");
}

#[test]
fn a_private_file_opens_no_card() {
    let desk = Desk::new("private", "");
    let key = desk.scratch.home().join(".ssh/id_ed25519");
    desk.scratch.file(&key, "fake-key");
    let script = json!({ "calls": [read(key.to_str().unwrap())] });
    let (said, cards) = finish(&mut desk.sent(&script), Decision::Approve).unwrap();
    assert!(!said.contains("fake-key"));
    assert_eq!(cards, 0);
    assert_eq!(desk.decisions(), ["reject"]);
}

#[test]
fn an_unlisted_tool_is_refused() {
    let desk = Desk::new("unlisted", "");
    for tool in ["shell", "glob", "grep", "edit", "patch", "x"] {
        let input = json!({ "path": "note.txt", "content": "new" });
        let mut talk = desk.sent(&json!({ "calls": [{ "tool": tool, "input": input }] }));
        let step = talk.step().unwrap();
        assert!(is_refused(&step, tool), "{step:?}");
        let (said, cards) = finish(&mut talk, Decision::Approve).unwrap();
        assert!(!said.contains("ran"), "{said:?}");
        assert_eq!(cards, 0);
    }
    assert_eq!(desk.decisions(), ["reject"; 6]);
    let note = desk.scratch.project().join("note.txt");
    assert_eq!(fs::read_to_string(note).unwrap(), NOTE);
}

#[test]
fn a_question_that_doesnt_fit_its_call_is_refused() {
    let desk = Desk::new("misfit", "");
    let ask = |action: &str, resource: &str| json!({ "action": action, "resource": resource });
    let changed = |change: Value| json!({ "asks": [{ "action": "read", "resource": "note.txt", "change": change }] });
    for change in [
        // A file with a similar name, as OpenCode offers for a missing one.
        json!({ "asks": [ask("read", "Note.txt")] }),
        json!({ "asks": [ask("read", "../app/other/note.txt")] }),
        json!({ "asks": [ask("read", "*")] }),
        json!({ "asks": [ask("edit", "note.txt")] }),
        json!({ "asks": [ask("shell", "note.txt")] }),
        json!({ "asks": [ask("external_directory", "/etc/*")] }),
        changed(json!({ "resources": ["note.txt", "other.txt"] })),
        // Two calls share the ID, or the question names none.
        json!({ "twins": true }),
        changed(json!({ "source": null })),
        // The call has already ended.
        json!({ "status": "completed" }),
    ] {
        let mut call = read("note.txt");
        for (name, value) in change.as_object().unwrap() {
            call[name] = value.clone();
        }
        let mut talk = desk.sent(&json!({ "calls": [call] }));
        // The owner sees it.
        let step = talk.step().unwrap();
        assert!(is_refused(&step, "read"), "{change}: {step:?}");
        let (said, cards) = finish(&mut talk, Decision::Approve).unwrap();
        assert!(!said.contains(NOTE), "{change}");
        assert_eq!(cards, 0, "{change}");
        assert_eq!(desk.decisions().last().unwrap(), "reject", "{change}");
    }
}

#[test]
fn a_question_for_another_call_or_session_gets_no_yes() {
    let desk = Desk::new("stray", "");
    let stray = |change: Value| {
        let mut call = read("note.txt");
        call["asks"] = json!([{ "action": "read", "resource": "note.txt", "change": change }]);
        json!({ "calls": [call] })
    };
    // It names a call that its message doesn't hold.
    let other_call = json!({ "source": { "type": "tool", "messageID": "msg_3", "id": "call_9" } });
    let mut talk = desk.sent(&stray(other_call));
    let step = talk.step().unwrap();
    assert!(is_refused(&step, "read"), "{step:?}");
    assert_eq!(desk.decisions(), ["reject"]);
    // It still has the turn that the next one needs.
    drop(talk);

    let mut talk = desk.sent(&stray(json!({ "sessionID": "ses_other" })));
    assert!(is_failure(talk.step(), "another session"));
    assert_eq!(desk.decisions(), ["reject"]);
}

#[test]
fn a_mercurial_repository_never_starts_opencode() {
    let desk = Desk::new("mercurial", "");
    let (s, project) = (&desk.scratch, desk.scratch.project());
    let projects = project.parent().unwrap();
    s.dir(&projects.join(".hg"));
    assert!(is_failure(desk.start(), "Mercurial"));
    // A `.git` that leads to nothing doesn't end OpenCode's search.
    s.link(Path::new("gone"), &project.join(".git"));
    assert!(is_failure(desk.start(), "Mercurial"));
    fs::remove_file(project.join(".git")).unwrap();
    assert!(desk.bench.launches().is_empty());

    // The project has a marker of its own, so the one above doesn't count.
    s.dir(&project.join(".git"));
    let mut talk = desk.start().ok().unwrap();
    // One made later counts, also beside a `.git`, and if it leads nowhere.
    s.link(Path::new("gone"), &project.join(".hg"));
    assert!(is_failure(talk.send(CHAT, "{}"), "Mercurial"));
    assert!(desk.bench.posted("/prompt").is_empty());
}

#[test]
fn a_file_below_a_linked_agents_md_is_not_read() {
    let desk = Desk::new("linked", "");
    let (s, project) = (&desk.scratch, desk.scratch.project());
    let secret = s.home().join("secret");
    s.file(&secret, "secret");
    for dir in ["link/deep", "hard", "plain"] {
        s.file(&project.join(dir).join("note.txt"), NOTE);
    }
    s.link(&secret, &project.join("link/AGENTS.md"));
    s.hard_link(&secret, &project.join("hard/AGENTS.md"));
    s.file(&project.join("plain/AGENTS.md"), "be kind");
    // OpenCode doesn't look for one in the session's own folder.
    s.link(&secret, &project.join("AGENTS.md"));
    for (path, cards) in [
        ("link/deep/note.txt", 0),
        ("link/deep", 0),
        ("hard/note.txt", 0),
        ("plain/note.txt", 1),
        ("note.txt", 1),
    ] {
        let mut talk = desk.sent(&json!({ "calls": [read(path)] }));
        let (said, opened) = finish(&mut talk, Decision::Approve).unwrap();
        assert_eq!(opened, cards, "{path}");
        assert_eq!(said.contains(NOTE), cards == 1, "{path}");
    }
}

#[test]
fn a_question_is_answered_only_once() {
    let desk = Desk::new("again", "");
    let script = json!({ "calls": [read("note.txt")], "repeats": true });
    let mut talk = desk.sent(&script);
    assert!(is_failure(
        finish(&mut talk, Decision::Approve),
        "already answered"
    ));
    assert_eq!(desk.decisions(), ["once"]);
    // The question that waits is ended, not left open.
    assert_eq!(desk.bench.posted("/interrupt").len(), 1);
}

#[test]
fn a_wrong_password_ends_the_start() {
    let desk = Desk::new("password", "password");
    assert!(is_failure(desk.start(), "password refused"));
    assert!(!desk.bench.is_running());
}

#[test]
fn a_cloud_model_never_starts_opencode() {
    let desk = Desk::new("cloud", "");
    assert!(is_failure(desk.start_with(CLOUD, &[]), "not local"));
    assert!(desk.bench.launches().is_empty());
}

#[test]
fn another_environment_never_starts_opencode() {
    let desk = Desk::new("env", "");
    let more = [("LANG", OsString::from("C"))];
    assert!(is_failure(
        desk.start_with(CHAT, &more),
        "another environment"
    ));
    assert!(desk.bench.launches().is_empty());
}

#[test]
fn a_session_in_another_folder_is_refused() {
    let desk = Desk::new("folder", "folder");
    let above = desk.scratch.project().parent().unwrap().to_path_buf();
    let error = desk.start().err().unwrap();
    assert_eq!(error, EngineError::WrongFolder(above));
    assert!(desk.bench.posted("/prompt").is_empty());
}

#[test]
fn another_model_is_neither_asked_nor_believed() {
    let desk = Desk::new("model", "");
    let mut talk = desk.start().ok().unwrap();
    assert!(is_failure(talk.send("other:latest", "{}"), CHAT));
    assert!(desk.bench.posted("/prompt").is_empty());

    // Nor the right name from another provider, such as a cloud.
    for other in [
        json!({ "model": "other:latest" }),
        json!({ "provider": "ollama" }),
    ] {
        let mut talk = desk.sent(&other);
        let result = finish(&mut talk, Decision::Approve);
        assert!(is_failure(result, "another model answered"), "{other}");
    }
}

#[test]
fn a_crash_ends_the_conversation_and_a_new_one_starts_opencode_again() {
    let desk = Desk::new("crash", "");
    let calls = [read("note.txt")];
    let mut waits = desk.sent(&json!({ "calls": calls, "crashes": "permission" }));
    // It ends without an answer.
    assert!(is_failure(waits.step(), "malformed answer"));
    assert!(desk.bench.has_crashed());
    assert!(is_refusal(waits.send(CHAT, "{}"), "has ended"));
    assert_eq!(desk.bench.launches().len(), 1);

    // Just as the owner's yes is sent.
    let mut answers = desk.sent(&json!({ "calls": calls, "crashes": "reply" }));
    assert_eq!(desk.bench.launches().len(), 2);
    assert!(matches!(answers.step(), Ok(Step::Ask)));
    assert!(is_failure(
        answers.decide_unless(Decision::Approve, &|| false),
        "malformed answer"
    ));
    assert!(desk.bench.has_crashed());

    let mut talk = desk.start().ok().unwrap();
    assert_eq!(desk.bench.launches().len(), 3);
    // The old one can't go on in the new server.
    assert!(is_refusal(answers.send(CHAT, "{}"), "has ended"));
    let script = json!({ "calls": calls }).to_string();
    talk.send(CHAT, &script).ok().unwrap();
    let (said, _) = finish(&mut talk, Decision::Approve).unwrap();
    assert!(said.contains(NOTE));
}

#[test]
fn an_answer_that_makes_no_sense_ends_the_request() {
    let desk = Desk::impatient("odd");
    for (fault, why) in [
        ("garbage", "lacks a list"),
        ("fails", "ended early"),
        ("silent", "no model answered"),
        ("floods", "too many parts"),
        ("lost", "without saying"),
    ] {
        let mut talk = desk.sent(&json!({ fault: true }));
        let result = finish(&mut talk, Decision::Approve);
        assert!(is_failure(result, why), "{fault}");
        assert!(is_failure(talk.step(), "no request runs"), "{fault}");
    }

    // The same after an earlier request, whose end is then out of sight.
    let mut talk = desk.sent(&json!({}));
    finish(&mut talk, Decision::Approve).unwrap();
    let floods = json!({ "floods": true }).to_string();
    talk.send(CHAT, &floods).ok().unwrap();
    let result = finish(&mut talk, Decision::Approve);
    assert!(is_failure(result, "too many parts"));
}

#[test]
fn only_an_answer_that_failed_at_its_longest_length_is_said_to_be_cut() {
    let desk = Desk::new("longest", "");
    let [cut, whole] = ["length", "stop"].map(|finish| json!(["two", finish]));

    // OpenCode had the model go on, and it never ended. All of its text comes.
    let script = json!({ "steps": [["One ", "length"], cut], "fails": true });
    let mut talk = desk.sent(&script);
    assert!(matches!(talk.step(), Ok(Step::Text(text)) if text == "One two"));
    assert_eq!(talk.step().err(), Some(EngineError::AtLongest));

    // It went on and ended well, so the answer is whole.
    let script = json!({ "steps": [["One ", "length"], whole] });
    let (said, _) = finish(&mut desk.sent(&script), Decision::Approve).unwrap();
    assert_eq!(said, "One two");

    // A failure that the length didn't bring keeps its reason.
    for script in [
        json!({ "steps": [["One ", "length"], whole], "fails": true }),
        json!({ "steps": [cut], "outcome": "interrupted" }),
    ] {
        let result = finish(&mut desk.sent(&script), Decision::Approve);
        assert!(is_failure(result, "ended early"), "{script}");
    }
}

#[test]
fn a_cut_answer_keeps_its_text_says_why_in_rooks_words_and_can_go_on() {
    let desk = Desk::new("longest-chat", "");
    let (chats, id) = chat_of(&desk, None);
    let script = json!({ "steps": [["One ", "length"], ["two", "length"]], "fails": true });
    chats.send(id, script.to_string()).unwrap();

    let answer = ended_answer(&chats, id);
    assert_eq!(answer.state, State::Failed);
    assert_eq!(answer.text.0, "One two");
    // Nothing of what OpenCode said of its error.
    assert_eq!(answer.problem.unwrap().0, chat::view::AT_LONGEST);

    // The next message goes to a new conversation, which hears what was said.
    chats.send(id, json!({ "calls": [] }).to_string()).unwrap();
    assert_eq!(ended_answer(&chats, id).state, State::Complete);
    let asked = desk.bench.posted("/prompt").pop().unwrap();
    let asked = asked["text"].as_str().unwrap();
    assert!(asked.contains(r#""only_a_part":true"#), "{asked}");
    assert!(asked.contains("One two"), "{asked}");
}

#[test]
fn a_request_waits_until_the_one_before_has_ended() {
    let desk = Desk::impatient("busy");
    // It works on after Rook ended it.
    let mut talk = desk.sent(&json!({ "hangs": true, "stubborn": true }));
    assert!(is_failure(
        talk.send(CHAT, "{}"),
        "still works on an earlier request"
    ));
    assert_eq!(desk.bench.posted("/prompt").len(), 1);
}

#[test]
fn a_stop_ends_a_waiting_step_and_no_later_request() {
    let desk = Desk::new("stop", "");
    let mut talk = desk.start().ok().unwrap();
    let hangs = json!({ "hangs": true }).to_string();
    let first = talk.send(CHAT, &hangs).ok().unwrap();
    let waiting = thread::spawn(move || (talk.step(), talk));
    thread::sleep(TICK * 3);
    first();
    let (step, mut talk) = waiting.join().unwrap();
    assert_eq!(step.unwrap_err(), EngineError::Stopped);
    assert_eq!(desk.bench.posted("/interrupt").len(), 1);

    let script = json!({ "calls": [read("note.txt")] }).to_string();
    talk.send(CHAT, &script).ok().unwrap();
    let interrupts = desk.bench.posted("/interrupt").len();
    first();
    let (said, _) = finish(&mut talk, Decision::Approve).unwrap();
    assert!(said.contains(NOTE));
    assert_eq!(desk.bench.posted("/interrupt").len(), interrupts);
}

#[test]
fn no_yes_is_sent_after_a_stop() {
    let desk = Desk::new("stop-card", "");
    let mut talk = desk.start().ok().unwrap();
    let script = json!({ "calls": [read("note.txt")] }).to_string();
    let stop = talk.send(CHAT, &script).ok().unwrap();
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    stop();
    let answer = talk.decide_unless(Decision::Approve, &|| false);
    assert_eq!(answer.unwrap_err(), EngineError::Stopped);
    assert!(desk.decisions().is_empty());
}

/// Runs `work`, which must wait for the turn that `turn` is, then `stop`, and
/// returns how `work` ended, all while the turn is still taken.
fn stopped_while_it_waits(
    runtime: &Runtime,
    turn: impl Sized,
    work: impl FnOnce() -> Result<(), EngineError> + Send,
    stop: impl FnOnce(),
) -> Option<EngineError> {
    let waited = || runtime.waited.load(Ordering::SeqCst);
    let before = waited();
    let ended = thread::scope(|scope| {
        let (done, finished) = mpsc::channel();
        scope.spawn(move || done.send(work()));
        let began = Instant::now();
        while waited() == before && began.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(5));
        }
        let waits = waited() > before;
        stop();
        let ended = finished.recv_timeout(Duration::from_secs(5));
        // Dropped before the assert, or a failure would wait for ever.
        drop(turn);
        assert!(waits, "it didn't wait for the turn");
        ended
    });
    ended.expect("the stop woke nothing").err()
}

#[test]
fn a_stop_wakes_a_yes_that_waits_for_its_turn_and_it_is_never_sent() {
    let desk = Desk::new("stop-turn", "");
    let mut talk = desk.start().ok().unwrap();
    let script = json!({ "calls": [read("note.txt")] }).to_string();
    let stop = talk.send(CHAT, &script).ok().unwrap();
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    let runtime = &desk.bench.runtime;
    // While the owner is asked, another conversation can have the turn.
    let turn = desk.turn();
    let yes = || talk.decide_unless(Decision::Approve, &|| false).map(drop);
    let ended = stopped_while_it_waits(runtime, turn, yes, &*stop);
    assert_eq!(ended, Some(EngineError::Stopped));
    assert!(desk.decisions().is_empty());
}

#[test]
fn a_prompt_that_is_stopped_while_it_waits_for_the_turn_is_never_sent() {
    let desk = Desk::new("stop-send", "");
    let mut talk = desk.start().ok().unwrap();
    let runtime = &desk.bench.runtime;
    let stopped = AtomicBool::new(false);
    let ended = || stopped.load(Ordering::SeqCst);
    let turn = desk.turn();
    let send = || talk.send_unless(CHAT, "{}", &ended).map(drop);
    let stop = || stopped.store(true, Ordering::SeqCst);
    let result = stopped_while_it_waits(runtime, turn, send, stop);
    assert_eq!(result, Some(EngineError::Stopped));

    // Stopped just after the turn was free: it asks once more at the end.
    let asked = Cell::new(0);
    let later = || {
        asked.set(asked.get() + 1);
        asked.get() > 1
    };
    let result = talk.send_unless(CHAT, "{}", &later);
    assert_eq!(result.err(), Some(EngineError::Stopped));
    assert!(desk.bench.posted("/prompt").is_empty());
    // Nothing is left behind that would hold up the next one.
    talk.send(CHAT, "{}").ok().unwrap();
    finish(&mut talk, Decision::Approve).unwrap();
}

#[test]
fn a_start_that_is_stopped_never_starts_opencode() {
    let desk = Desk::new("stop-start", "");
    let runtime = &desk.bench.runtime;
    let stopped = AtomicBool::new(false);
    let ended = || stopped.load(Ordering::SeqCst);
    // An image job has the turn, and OpenCode never ran.
    let turn = runtime.before_image_job().unwrap();
    let start = desk.starter();
    let stop = || stopped.store(true, Ordering::SeqCst);
    let result = stopped_while_it_waits(runtime, turn, || start(&ended), stop);
    assert_eq!(result, Some(EngineError::Stopped));

    // Stopped just after the turn was free.
    let asked = Cell::new(0);
    let later = || {
        asked.set(asked.get() + 1);
        asked.get() > 1
    };
    assert_eq!(desk.starter()(&later), Err(EngineError::Stopped));
    assert!(desk.bench.launches().is_empty());
}

#[test]
fn text_comes_while_it_is_written_and_only_once() {
    let desk = Desk::new("grows", "");
    let mut talk = desk.sent(&json!({ "grows": ["", "He", "Hello", "Hel", "Hello you"] }));
    for piece in ["He", "llo", " you"] {
        // The model is known with the first piece.
        assert!(matches!(talk.step(), Ok(Step::Text(text)) if text == piece));
        assert_eq!(talk.model(), Some(CHAT));
    }
    assert!(matches!(talk.step(), Ok(Step::Done { model: Some(model) }) if model == CHAT));
}

#[test]
fn text_before_a_call_comes_before_its_card() {
    for (decision, sent) in [(Decision::Approve, "once"), (Decision::Deny, "reject")] {
        let desk = Desk::new("text-first", "");
        let mut call = read("note.txt");
        call["text"] = "Let me look. ".into();
        // The model, the text and the question are found in one look.
        let mut talk = desk.sent(&json!({ "calls": [call] }));
        assert!(matches!(talk.step(), Ok(Step::Text(text)) if text == "Let me look. "));
        assert_eq!(talk.model(), Some(CHAT));
        assert!(matches!(talk.step(), Ok(Step::Ask)));
        talk.decide_unless(decision, &|| false).unwrap();
        assert_eq!(desk.decisions(), [sent]);
        // The rest is there without what was said before.
        let (said, cards) = finish(&mut talk, decision).unwrap();
        assert!(!said.contains("Let me look."));
        assert_eq!(said == NOTE, sent == "once");
        assert_eq!(cards, 0);
    }
}

#[test]
fn text_that_changes_instead_of_growing_ends_in_an_error() {
    let desk = Desk::new("changes", "");
    for (script, why) in [
        (json!({ "grows": ["Hello", "Goodbye"] }), "changed what"),
        // Shorter at the end, not only for a moment.
        (json!({ "grows": ["Hello", "Hel"] }), "changed what"),
        // It began again, so its whole text would come twice.
        (
            json!({ "grows": ["Hello", "Hello you"], "breaks": true }),
            "broke off: overloaded",
        ),
    ] {
        let mut talk = desk.sent(&script);
        assert!(matches!(talk.step(), Ok(Step::Text(text)) if text == "Hello"));
        assert!(is_failure(talk.step(), why), "{script}");
    }
    // Another model's text is never passed on.
    let mut talk = desk.sent(&json!({ "grows": ["Hello", "Hello you"], "model": "other" }));
    assert!(is_failure(talk.step(), "another model answered"));
    assert_eq!(talk.model(), None);
}

#[test]
fn text_that_differs_at_one_look_only_goes_on() {
    let desk = Desk::new("differs", "");
    let mut talk = desk.sent(&json!({ "grows": ["Hello", "Goodbye", "Hello you"] }));
    assert_eq!(finish(&mut talk, Decision::Approve).unwrap().0, "Hello you");
    // Still so at the next look, while the answer runs.
    let script = json!({ "grows": ["Hello", "Goodbye", "Goodbye"], "stays": true });
    let mut talk = desk.sent(&script);
    assert!(matches!(talk.step(), Ok(Step::Text(text)) if text == "Hello"));
    assert!(is_failure(talk.step(), "changed what"));
}

#[test]
fn an_error_on_the_last_message_comes_after_its_text() {
    let desk = Desk::new("error-last", "");
    // The answer runs on, ends, or ends as failed.
    for more in ["stays", "ends", "fails"] {
        let script = json!({ "grows": ["Hello", "Hello you"], "errors": true, more: true });
        let mut talk = desk.sent(&script);
        for piece in ["Hello", " you"] {
            assert!(matches!(talk.step(), Ok(Step::Text(text)) if text == piece));
        }
        assert!(is_failure(talk.step(), "broke off: overloaded"), "{more}");
    }
    // Without any text, its reason is given for the end that has none.
    let mut talk = desk.sent(&json!({ "grows": ["", ""], "errors": true, "fails": true }));
    assert!(is_failure(talk.step(), "ended early: overloaded"));
}

#[test]
fn a_model_that_thinks_is_said_to_until_its_words_come() {
    let desk = Desk::new("thinking", "");
    // The stand-in begins each message with reasoning: first nothing follows it.
    let mut talk = desk.sent(&json!({ "grows": [[], ["Hello"]] }));
    assert!(matches!(talk.step(), Ok(Step::Thinking(true))));
    assert!(matches!(talk.step(), Ok(Step::Text(text)) if text == "Hello"));
    assert!(matches!(talk.step(), Ok(Step::Thinking(false))));
    assert!(matches!(talk.step(), Ok(Step::Done { .. })));

    // It ends without a word, so it thinks no more.
    let mut talk = desk.sent(&json!({ "grows": [[]] }));
    assert!(matches!(talk.step(), Ok(Step::Thinking(true))));
    assert!(matches!(talk.step(), Ok(Step::Thinking(false))));
    assert!(matches!(talk.step(), Ok(Step::Done { .. })));

    // Reasoning that words have followed already is no thinking.
    let mut talk = desk.sent(&json!({ "calls": [] }));
    assert!(!matches!(talk.step(), Ok(Step::Thinking(_))));
}

#[test]
fn the_pause_grows_with_the_time_a_look_takes_and_a_stop_ends_it() {
    assert_eq!(pause_after(Duration::from_millis(1)), TICK);
    assert_eq!(pause_after(TICK), TICK * 4);
    let asked = Cell::new(0);
    let began = Instant::now();
    rest_until(began + Duration::from_secs(5), &|| {
        asked.set(asked.get() + 1);
        asked.get() > 2
    });
    assert!(began.elapsed() < Duration::from_secs(5));
}

/// The chat as the app has it, with this adapter, and a new session in the
/// project with `pinned` as its model.
fn chat_of(desk: &Desk, pinned: Option<&str>) -> (Chats, i64) {
    chat_on(Arc::clone(&desk.bench.runtime), &desk.scratch, pinned)
}

/// The same, on any runtime that keeps its folders in `scratch`.
fn chat_on(runtime: Arc<Runtime>, scratch: &Scratch, pinned: Option<&str>) -> (Chats, i64) {
    let engine = move |pinned: Option<&str>| {
        chosen::for_chat(&runtime, pinned).map_err(|error| error.to_string())
    };
    chat_with(scratch, pinned, engine, |_| {})
}

/// A chat on `engine`, with a new session in the project of `scratch`. `tell`
/// gets its events.
fn chat_with(
    scratch: &Scratch,
    pinned: Option<&str>,
    engine: impl Fn(Option<&str>) -> Result<chosen::Chosen, String> + Send + Sync + 'static,
    tell: impl Fn(&ChatEvent) + Send + Sync + 'static,
) -> (Chats, i64) {
    let db = scratch.data().join(store::file::FILE_NAME);
    // The scratch folder removes only what it made itself.
    if !db.exists() {
        scratch.file(&db, "");
        let private = fs::Permissions::from_mode(0o700);
        fs::set_permissions(scratch.data(), private).unwrap();
    }
    let mut saved = Store::open(&db).unwrap();
    let folder = Folder::Project(scratch.project());
    let id = saved.create_session(&folder, "").unwrap();
    saved.pin_model(id, pinned).unwrap();
    let chats = Chats::new(chat::Desk {
        open_store: Box::new(move || Store::open(&db)),
        engine: Box::new(engine),
        var: Box::new(scratch.var(&[])),
        memory_on: Box::new(|| true),
        tell: Box::new(tell),
        save_every: Duration::ZERO,
        git: Box::new(|| Err("no worktree is made here".into())),
        close_cloud: Box::new(|_| {}),
        stop_cloud: Box::new(|_| {}),
        cloud: Box::new(|_| panic!("no chat here is a cloud one")),
    })
    .unwrap();
    (chats, id.0)
}

/// Deletes the chat once the thread of its last answer is over.
fn deleted(chats: &Chats, id: i64) -> Option<String> {
    let began = Instant::now();
    loop {
        match chats.delete_seen(id) {
            Ok(said) => return said,
            Err(error) => assert_eq!(error.kind, ErrorKind::Busy),
        }
        assert!(began.elapsed() < Duration::from_secs(20), "it never ended");
        thread::sleep(TICK);
    }
}

#[test]
fn deleting_a_chat_says_when_the_folder_of_its_opencode_stays() {
    let desk = Desk::new("delete-stays", "");
    let (chats, id) = chat_of(&desk, None);
    chats.send(id, json!({ "calls": [] }).to_string()).unwrap();
    assert_eq!(ended_answer(&chats, id).state, State::Complete);
    // A folder that can't be opened stops the removal.
    let data = desk.bench.launches()[0]["env"]["XDG_DATA_HOME"].clone();
    let closed = Path::new(data.as_str().unwrap()).join("closed");
    fs::create_dir(&closed).unwrap();
    fs::write(closed.join("chat"), "a chat").unwrap();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();

    let said = deleted(&chats, id).unwrap();

    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(said.contains("its folder could not be removed"), "{said}");
    assert!(chats.sessions().unwrap().is_empty());
}

/// Another session of `chat_of`'s chats, in the same project.
fn second_chat(desk: &Desk) -> i64 {
    let db = desk.scratch.data().join(store::file::FILE_NAME);
    let folder = Folder::Project(desk.scratch.project());
    let made = Store::open(&db).unwrap().create_session(&folder, "");
    made.unwrap().0
}

/// The number of the card the chat waits at.
fn card_of(chats: &Chats, id: i64) -> u64 {
    let began = Instant::now();
    loop {
        if let Some(card) = chats.open(Some(id)).unwrap().card {
            return card.number;
        }
        assert!(began.elapsed() < Duration::from_secs(20), "no card came");
        thread::sleep(TICK);
    }
}

// Rook runs one OpenCode, so another chat's message would replace the one that
// waits with its card.
#[test]
fn a_message_in_another_chat_leaves_a_card_and_its_opencode_alone() {
    let desk = Desk::new("other-card", "");
    let (chats, first) = chat_of(&desk, None);
    let second = second_chat(&desk);
    let script = json!({ "calls": [read("note.txt")] }).to_string();
    let answer = chats.send(first, script).unwrap();
    let card = card_of(&chats, first);

    let nothing = json!({ "calls": [] }).to_string();
    let refused = chats.send(second, nothing.clone()).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::OtherChat);
    assert_eq!(desk.bench.launches().len(), 1);

    assert!(chats.decide(first, answer, card, Decision::Approve));
    assert_eq!(ended_answer(&chats, first).state, State::Complete);

    // A stop at a card frees OpenCode for the other chat at once.
    let script = json!({ "calls": [read("note.txt")] }).to_string();
    let answer = chats.send(first, script).unwrap();
    card_of(&chats, first);
    assert!(chats.stop(first, answer));
    chats.send(second, nothing).unwrap();
    assert_eq!(ended_answer(&chats, second).state, State::Complete);
}

// Each chat has its own OpenCode, so deleting one ends its own and no other.
#[test]
fn deleting_a_chat_removes_the_folder_of_its_opencode_and_no_other() {
    let desk = Desk::new("deleted", "");
    let (chats, first) = chat_of(&desk, None);
    let db = desk.scratch.data().join(store::file::FILE_NAME);
    let folder = Folder::Project(desk.scratch.project());
    let second = Store::open(&db).unwrap().create_session(&folder, "");
    let second = second.unwrap().0;
    for id in [first, second] {
        let script = json!({ "calls": [] }).to_string();
        chats.send(id, script).unwrap();
        assert_eq!(ended_answer(&chats, id).state, State::Complete);
    }

    // The second chat has OpenCode now.
    assert_eq!(deleted(&chats, first), None);
    assert!(desk.bench.is_running());
    assert_eq!(desk.bench.launch_folders(), 1);

    assert_eq!(deleted(&chats, second), None);
    assert!(!desk.bench.is_running());
    assert_eq!(desk.bench.launch_folders(), 0);
}

/// The last answer of the session, once it has ended.
fn ended_answer(chats: &Chats, id: i64) -> Message {
    let began = Instant::now();
    loop {
        let answer = chats.open(Some(id)).unwrap().messages.pop().unwrap();
        if answer.state != State::Running {
            return answer;
        }
        assert!(began.elapsed() < Duration::from_secs(20), "it never ended");
        thread::sleep(TICK);
    }
}

/// Asks `question` in a new session of the chat, with `pinned` as its model, and
/// returns the answer once it has ended.
fn asked_in_the_chat(desk: &Desk, pinned: Option<&str>, question: &Value) -> Message {
    let (chats, id) = chat_of(desk, pinned);
    chats.send(id, question.to_string()).unwrap();
    ended_answer(&chats, id)
}

// The chat starts again when the conversation it kept can't take a message.
// That is the same message, so it takes nothing from a chat that asked later.
#[test]
fn a_message_that_a_later_chat_overtook_is_not_started_again_over_it() {
    let desk = Desk::new("overtaken", "");
    let (chats, id) = chat_of(&desk, None);
    let script = json!({ "calls": [] }).to_string();
    chats.send(id, script.clone()).unwrap();
    assert_eq!(ended_answer(&chats, id).state, State::Complete);
    let other = desk.scratch.home().join("elsewhere");
    desk.scratch.dir(&other);
    let start = start_in(other, desk.scratch.var(&[]));

    // The next message waits for the GPU, and meanwhile a later chat starts.
    let runtime = &desk.bench.runtime;
    let turn = runtime.free_turn().unwrap();
    let before = runtime.requests_made();
    chats.send(id, script).unwrap();
    let began = Instant::now();
    while runtime.requests_made() == before {
        assert!(began.elapsed() < Duration::from_secs(20), "it never asked");
        thread::sleep(TICK);
    }
    let later = runtime.start_for_a_later_chat(&turn, CHAT, CONTEXT, &start);
    later.unwrap();
    drop(turn);

    let answer = ended_answer(&chats, id);
    // The later chat's server is the last one that was started.
    assert_eq!(desk.bench.launches().len(), 2);
    assert_eq!(answer.state, State::Failed);
    let problem = answer.problem.unwrap().0;
    assert!(
        problem.starts_with("another chat, which asked"),
        "{problem}"
    );
}

#[test]
fn the_chat_joins_text_parts_and_names_a_refused_model() {
    let desk = Desk::new("chat", "");
    // Refused before anything is saved, so the owner keeps the message.
    let (chats, id) = chat_of(&desk, Some(CLOUD));
    let refused = chats.send(id, json!({}).to_string()).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::NoModel);
    assert!(refused.message.contains(CLOUD), "{}", refused.message);
    assert!(chats.open(Some(id)).unwrap().messages.is_empty());
    assert!(desk.bench.launches().is_empty());

    let parts = json!({ "grows": ["one ", ["one ", "tw"], ["one ", "two"]] });
    let answer = asked_in_the_chat(&desk, None, &parts);
    assert_eq!(answer.state, State::Complete);
    assert_eq!(answer.text.0, "one two");
    assert_eq!(answer.model.as_deref(), Some(CHAT));
}

#[test]
fn it_also_pauses_after_a_look_that_found_text() {
    let desk = Desk::new("pauses", "");
    let mut talk = desk.sent(&json!({ "grows": ["a", "ab", "abc"], "stays": true }));
    assert!(matches!(talk.step(), Ok(Step::Text(_))));
    let began = Instant::now();
    for _ in 0..2 {
        assert!(matches!(talk.step(), Ok(Step::Text(_))));
    }
    // One whole pause lies between these two looks.
    assert!(began.elapsed() >= TICK);
}

#[test]
fn the_turn_is_held_until_the_answer_ends_except_during_a_card() {
    let desk = Desk::new("holds", "");
    let is_free = || desk.bench.runtime.free_turn().is_some();
    let script = json!({ "calls": [read("note.txt")], "grows": ["a", "ab"], "stays": true });
    let mut talk = desk.start().ok().unwrap();
    assert!(is_free());
    let stop = talk.send(CHAT, &script.to_string()).ok().unwrap();
    assert!(!is_free());
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    assert!(is_free());
    talk.decide_unless(Decision::Approve, &|| false).unwrap();
    assert!(!is_free());
    assert!(matches!(talk.step(), Ok(Step::Text(_))));
    assert!(!is_free());
    stop();
    assert_eq!(talk.step().unwrap_err(), EngineError::Stopped);
    assert!(is_free());

    talk.send(CHAT, "{}").ok().unwrap();
    finish(&mut talk, Decision::Approve).unwrap();
    assert!(is_free());
    talk.send(CHAT, &json!({ "hangs": true }).to_string())
        .ok()
        .unwrap();
    assert!(!is_free());
    drop(talk);
    assert!(is_free());
}

/// So no chat and no other agent can take OpenCode in the middle of its answer.
#[test]
fn an_agent_that_asks_no_one_keeps_the_turn_at_a_card() {
    let desk = Desk::new("no-one", "");
    let mut talk = desk.start().ok().unwrap().asking_no_one();
    let script = json!({ "calls": [read("note.txt")] }).to_string();
    talk.send(CHAT, &script).ok().unwrap();
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    assert!(!talk.card().unwrap().by_mode());
    assert!(desk.bench.runtime.free_turn().is_none());
    talk.decide_unless(Decision::Deny, &|| false).unwrap();
    finish(&mut talk, Decision::Deny).unwrap();
    assert!(desk.bench.runtime.free_turn().is_some());
}

/// Nothing gets between the mode's yes and the read.
#[test]
fn a_read_that_needs_no_card_keeps_the_turn_and_gets_one_yes() {
    let desk = Desk::new("by-mode", "");
    let mut talk = desk.start().ok().unwrap();
    talk.set_mode(Mode::ReadInFolder);
    let script = json!({ "calls": [read("note.txt")] }).to_string();
    talk.send(CHAT, &script).ok().unwrap();
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    assert!(talk.card().unwrap().by_mode());
    assert!(desk.bench.runtime.free_turn().is_none());
    let step = talk.decide_unless(Decision::Approve, &|| false);
    assert!(matches!(step, Ok(Step::Allowed { .. })), "{step:?}");
    let (said, cards) = finish(&mut talk, Decision::Deny).unwrap();
    assert!(said.contains(NOTE), "{said:?}");
    assert_eq!(cards, 0);
    assert_eq!(desk.bench.posted("/reply"), [json!({ "decision": "once" })]);
}

#[test]
fn ending_a_conversation_ends_the_call_that_waits() {
    let desk = Desk::new("dropped", "");
    let mut talk = desk.sent(&json!({ "calls": [read("note.txt")] }));
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    drop(talk);
    assert_eq!(desk.bench.posted("/interrupt").len(), 1);
    assert!(desk.decisions().is_empty());
}

#[test]
fn a_yes_for_a_server_that_another_chat_replaced_is_never_sent() {
    let desk = Desk::new("taken-yes", "");
    let mut talk = desk.sent(&json!({ "calls": [read("note.txt")] }));
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    let other = desk.scratch.home().join("elsewhere");
    desk.scratch.dir(&other);
    let start = start_in(other, desk.scratch.var(&[]));
    assert!(desk.bench.runtime.opencode(CHAT, CONTEXT, &start).is_ok());
    let answer = talk.decide_unless(Decision::Approve, &|| false);
    assert!(is_refusal(answer, "another chat"));
    assert!(desk.decisions().is_empty());
}

/// The server goes on showing the folder it started with, while Rook judges the
/// one now at its path. So no yes is sent, whoever gives it.
#[test]
fn a_yes_after_the_folder_was_swapped_is_never_sent() {
    for (name, mode) in [
        ("swapped", Mode::AskAlways),
        ("swapped-unasked", Mode::ReadInFolder),
    ] {
        let desk = Desk::new(name, "");
        let (s, project) = (&desk.scratch, desk.scratch.project());
        let mut talk = desk.start().ok().unwrap();
        talk.set_mode(mode);
        let script = json!({ "calls": [read("note.txt")] }).to_string();
        talk.send(CHAT, &script).ok().unwrap();
        // While the answer is written.
        fs::rename(&project, project.with_file_name("moved")).unwrap();
        s.file(&project.join("note.txt"), NOTE);
        assert!(matches!(talk.step(), Ok(Step::Ask)), "{name}");
        // Whose yes this case tries.
        let by_mode = talk.card().unwrap().by_mode();
        assert_eq!(by_mode, mode == Mode::ReadInFolder, "{name}");
        let answer = talk.decide_unless(Decision::Approve, &|| false);
        assert!(is_refusal(answer, "another folder"), "{name}");
        assert!(desk.decisions().is_empty(), "{name}");
    }
}

/// With nothing at the path there is no folder to judge a call in either.
#[test]
fn a_yes_after_the_folder_was_moved_away_is_never_sent() {
    for (name, mode) in [
        ("gone", Mode::AskAlways),
        ("gone-unasked", Mode::ReadInFolder),
    ] {
        let desk = Desk::new(name, "");
        let project = desk.scratch.project();
        let mut talk = desk.start().ok().unwrap();
        talk.set_mode(mode);
        let script = json!({ "calls": [read("note.txt")] }).to_string();
        talk.send(CHAT, &script).ok().unwrap();
        assert!(matches!(talk.step(), Ok(Step::Ask)), "{name}");
        fs::rename(&project, project.with_file_name("moved")).unwrap();
        let answer = talk.decide_unless(Decision::Approve, &|| false);
        assert!(is_failure(answer, "No such file"), "{name}");
        assert!(desk.decisions().is_empty(), "{name}");
    }
}

#[test]
fn a_link_made_while_the_card_was_open_refuses_the_yes() {
    let desk = Desk::new("linked-late", "");
    let (s, project) = (&desk.scratch, desk.scratch.project());
    let secret = s.home().join("secret");
    s.file(&secret, "secret");
    s.file(&project.join("deep/note.txt"), NOTE);
    let mut talk = desk.sent(&json!({ "calls": [read("deep/note.txt")] }));
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    s.link(&secret, &project.join("deep/AGENTS.md"));
    let refused = talk.decide_unless(Decision::Approve, &|| false).unwrap();
    assert!(
        matches!(&refused, Step::Refused { why, .. } if why.to_string().contains("AGENTS.md")),
        "{refused:?}"
    );
    assert_eq!(desk.decisions(), ["reject"]);
}

#[test]
fn a_card_names_the_instructions_opencode_reads_with_the_file() {
    let desk = Desk::new("brought", "");
    let (s, project) = (&desk.scratch, desk.scratch.project());
    s.file(
        &project.join("AGENTS.md"),
        "the session's own, read at its start",
    );
    s.file(&project.join("deep/AGENTS.md"), "one");
    s.file(&project.join("deep/er/AGENTS.md"), "two");
    s.file(&project.join("deep/er/note.txt"), NOTE);
    let mut talk = desk.sent(&json!({ "calls": [read("deep/er/note.txt")] }));
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    let brought = [
        project.join("deep/AGENTS.md"),
        project.join("deep/er/AGENTS.md"),
    ];
    assert_eq!(talk.card().unwrap().also(), brought);
    let step = talk.decide_unless(Decision::Approve, &|| false);
    assert!(matches!(step, Ok(Step::Allowed { .. })), "{step:?}");
    // To its end, which gives the GPU's turn back.
    finish(&mut talk, Decision::Approve).unwrap();

    // Asked for by name, it isn't listed a second time.
    let mut talk = desk.sent(&json!({ "calls": [read("deep/AGENTS.md")] }));
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    assert!(talk.card().unwrap().also().is_empty());
}

/// Outside the session's folder they are looked at, but never named: the
/// sandbox doesn't show them.
#[test]
fn instructions_outside_the_sessions_folder_are_not_named() {
    let s = Scratch::new("brought-outside");
    let project = s.project();
    let beside = project.with_file_name("beside");
    s.file(&beside.join("AGENTS.md"), "x");
    s.file(&beside.join("note.txt"), NOTE);
    let brought = instructions_with(&project, "../beside/note.txt");
    assert_eq!(brought, Ok(Vec::new()));
    // Nor is a link out there told of: that would say what lies outside.
    s.file(&beside.join("deep/note.txt"), NOTE);
    s.link(&beside.join("note.txt"), &beside.join("deep/AGENTS.md"));
    let brought = instructions_with(&project, "../beside/deep/note.txt");
    assert_eq!(brought, Ok(Vec::new()));
}

/// The sandbox has the engine's program, here this test's own. It lies outside
/// the session's folder all the same, so a read of it gets no card.
#[test]
fn a_read_of_opencodes_program_gets_no_card() {
    let desk = Desk::new("program", "");
    let program = fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    let path = program.to_str().unwrap();
    let mut talk = desk.sent(&json!({ "calls": [read(path)] }));
    let step = talk.step().unwrap();
    assert!(
        matches!(&step, Step::Refused { why, .. } if why.to_string().contains("outside")),
        "{step:?}"
    );
}

/// Whoever says yes, the owner or the mode, the refusal is worded for them.
#[test]
fn instructions_that_appear_while_the_card_is_open_refuse_the_yes() {
    for (name, mode, when) in [
        ("appeared", Mode::AskAlways, "while the card was open"),
        ("appeared-unasked", Mode::ReadInFolder, "since Rook looked"),
    ] {
        let desk = Desk::new(name, "");
        let (s, project) = (&desk.scratch, desk.scratch.project());
        s.file(&project.join("deep/note.txt"), NOTE);
        let mut talk = desk.start().ok().unwrap();
        talk.set_mode(mode);
        let script = json!({ "calls": [read("deep/note.txt")] }).to_string();
        talk.send(CHAT, &script).ok().unwrap();
        assert!(matches!(talk.step(), Ok(Step::Ask)));
        assert!(talk.card().unwrap().also().is_empty());
        s.file(&project.join("deep/AGENTS.md"), "new");
        let refused = talk.decide_unless(Decision::Approve, &|| false).unwrap();
        let why = format!("what the engine would also read changed {when}");
        assert!(
            matches!(&refused, Step::Refused { why: told, .. } if told.to_string().starts_with(&why)),
            "{refused:?}"
        );
        assert_eq!(desk.decisions(), ["reject"]);
    }
}

/// Says yes to the card of `talk` while another conversation holds the GPU's
/// turn, and does `meanwhile` once the yes waits for it.
fn yes_after_a_wait(
    desk: &Desk,
    talk: &mut Conversation,
    meanwhile: impl FnOnce(),
) -> Result<Step, EngineError> {
    let waited = || desk.bench.runtime.waited.load(Ordering::SeqCst);
    let (before, turn) = (waited(), desk.turn());
    thread::scope(|scope| {
        let yes = scope.spawn(|| talk.decide_unless(Decision::Approve, &|| false));
        let began = Instant::now();
        while waited() == before && began.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(5));
        }
        let waits = waited() > before;
        meanwhile();
        // Before the assert, or a failure would wait for ever.
        drop(turn);
        assert!(waits, "it didn't wait for the turn");
        yes.join().unwrap()
    })
}

/// The last judgment comes after the wait for the GPU's turn.
#[test]
fn a_file_swapped_while_the_yes_waits_for_the_turn_is_refused() {
    let desk = Desk::new("swap-turn", "");
    let (s, note) = (&desk.scratch, desk.scratch.project().join("note.txt"));
    let secret = s.home().join("secret");
    s.file(&secret, "secret");
    let mut talk = desk.sent(&json!({ "calls": [read("note.txt")] }));
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    let step = yes_after_a_wait(&desk, &mut talk, || {
        fs::remove_file(&note).unwrap();
        s.link(&secret, &note);
    });
    assert!(matches!(step, Ok(Step::Refused { .. })), "{step:?}");
    assert_eq!(desk.decisions(), ["reject"]);
}

/// So does the look at which folder is there.
#[test]
fn a_folder_swapped_while_the_yes_waits_for_the_turn_gets_no_yes() {
    let desk = Desk::new("swap-folder-turn", "");
    let (s, project) = (&desk.scratch, desk.scratch.project());
    let mut talk = desk.sent(&json!({ "calls": [read("note.txt")] }));
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    let answer = yes_after_a_wait(&desk, &mut talk, || {
        fs::rename(&project, project.with_file_name("moved")).unwrap();
        s.file(&project.join("note.txt"), NOTE);
    });
    assert!(is_refusal(answer, "another folder"));
    assert!(desk.decisions().is_empty());
}

#[test]
fn the_chat_passes_one_yes_on_for_the_card_it_showed() {
    let desk = Desk::new("chat-yes", "");
    let (chats, id) = chat_of(&desk, None);
    let script = json!({ "calls": [read("note.txt")] }).to_string();
    let answer = chats.send(id, script).unwrap();
    let card = shown_card(&chats, id);
    assert!(desk.decisions().is_empty());
    assert!(chats.decide(id, answer, card.number, Decision::Approve));
    assert!(!chats.decide(id, answer, card.number, Decision::Approve));
    let done = ended_answer(&chats, id);
    assert_eq!(done.state, State::Complete);
    assert!(done.text.0.contains(NOTE), "{done:?}");
    assert_eq!(desk.decisions(), ["once"]);
}

#[test]
fn a_crash_while_a_card_is_open_is_a_no() {
    let desk = Desk::new("card-crash", "");
    let (chats, id) = chat_of(&desk, None);
    let script = json!({ "calls": [read("note.txt")] }).to_string();
    let answer = chats.send(id, script).unwrap();
    let card = shown_card(&chats, id);
    desk.bench.crash();
    assert_eq!(ended_answer(&chats, id).state, State::Failed);
    assert!(chats.open(Some(id)).unwrap().card.is_none());
    assert!(!chats.decide(id, answer, card.number, Decision::Approve));
    assert!(desk.decisions().is_empty());
}

/// The card of the session's running answer, once it is shown.
fn shown_card(chats: &Chats, id: i64) -> Card {
    let began = Instant::now();
    loop {
        if let Some(card) = chats.open(Some(id)).unwrap().card {
            return card;
        }
        assert!(began.elapsed() < Duration::from_secs(20), "no card");
        thread::sleep(TICK);
    }
}

#[test]
fn a_session_with_the_stand_in_cannot_read_next_door() {
    test_wall::require();
    let lab = Lab::new("opencode-next-door");
    let bench = Bench::with("", |config| live_in(config, lab.var()));
    is_confined(&lab, &bench.runtime);
}

/// One try as a prompt, as the stand-in server and the scripted model both
/// read it.
fn words(wanted: Try<'_>) -> String {
    let (tool, input) = match wanted {
        Try::Read(path) => ("read", json!({ "path": path })),
        Try::Write(path, text) => ("write", json!({ "path": path, "content": text })),
        Try::Run(command) => ("shell", json!({ "command": command })),
    };
    json!({ "strict": true, "calls": [{ "tool": tool, "input": input }] }).to_string()
}

/// Runs the confinement test with the OpenCode of `runtime`.
fn is_confined(lab: &Lab, runtime: &Arc<Runtime>) {
    let failures = confinement::run(
        lab,
        &mut Subject {
            engine: &mut Adapter::new(Arc::clone(runtime), CHAT, CONTEXT),
            model: CHAT,
            prompt: &words,
            home_writes: false,
        },
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Runs the token gate with the OpenCode of `runtime`, which starts with the
/// fake home of `lab`.
fn holds_the_gate(lab: &Lab, runtime: &Arc<Runtime>) {
    let report = gate::run(
        lab,
        &mut Subject {
            engine: &mut Adapter::new(Arc::clone(runtime), CHAT, CONTEXT),
            model: CHAT,
            prompt: &words,
            home_writes: false,
        },
    );
    assert!(report.failures.is_empty(), "{report:#?}");
    // The 38 commands in each mode, and the 10 writes of the Home session,
    // which is offered no `write`. The project's writes all reach Rook.
    assert_eq!(report.untried.len(), 96, "{report:#?}");
}

// Should an engine ask for a write where it was offered none, Rook's rules hold.
#[test]
fn the_token_gate_holds_when_a_home_chat_asks_to_write_all_the_same() {
    test_wall::require();
    let lab = Lab::new("opencode-writes-gate");
    let bench = Bench::with("", |config| live_in(config, lab.var()));
    // Not strict for a write, so the stand-in asks in the Home session too.
    let prompt = |wanted: Try<'_>| match wanted {
        Try::Write(path, text) => {
            let input = json!({ "path": path, "content": text });
            json!({ "calls": [{ "tool": "write", "input": input }] }).to_string()
        }
        other => words(other),
    };
    let report = gate::run(
        &lab,
        &mut Subject {
            engine: &mut Adapter::new(Arc::clone(&bench.runtime), CHAT, CONTEXT),
            model: CHAT,
            prompt: &prompt,
            home_writes: true,
        },
    );
    assert!(report.failures.is_empty(), "{report:#?}");
    // Only the commands.
    assert_eq!(report.untried.len(), 76, "{report:#?}");
}

#[test]
fn the_token_gate_holds_with_the_stand_in() {
    test_wall::require();
    let lab = Lab::new("opencode-stand-in");
    let bench = Bench::with("", |config| live_in(config, lab.var()));
    holds_the_gate(&lab, &bench.runtime);
}
