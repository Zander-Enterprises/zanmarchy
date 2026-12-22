//! The adapter against the stand-in server of the runtime's tests, whose
//! prompts are scripts, and the token gate against that and a real OpenCode.
//! All of it starts processes, so it runs only inside tests/walled.

use std::ffi::OsString;
use std::fs;

use super::*;
use crate::engines::gate::{self, Lab, Subject, Try};
use crate::engines::{Conversation, Decision, KEPT_ENV, Step};
use crate::policy::Mode;
use crate::policy::testing::Scratch;
use crate::runtime::Config;
use crate::runtime::opencode::tests::{Bench, CHAT, CLOUD, CONTEXT};
use crate::store::Folder;
use crate::test_wall;

mod real_gate;

const NOTE: &str = "what the note says";
const OTHER: &str = "what the other file says";

/// Has OpenCode start with the kept variables that `var` reads.
fn live_in(config: &mut Config, var: impl Fn(&str) -> Option<OsString>) {
    let env = &mut config.opencode.env;
    env.retain(|(name, _)| !KEPT_ENV.iter().any(|kept| *name == **kept));
    env.extend(
        KEPT_ENV
            .iter()
            .filter_map(|name| Some((name.into(), var(name)?))),
    );
}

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
                talk.decide(decision)?;
            }
            Step::Allowed { .. } | Step::Refused { .. } => {}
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

fn read(path: &str) -> Value {
    json!({ "tool": "read", "input": { "path": path } })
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
    assert_eq!(session["model"]["id"], CHAT);
}

#[test]
fn a_refused_call_does_nothing_and_the_model_is_told() {
    let desk = Desk::new("refused", "");
    let mut talk = desk.sent(&json!({ "calls": [read("note.txt"), read("other.txt")] }));
    let (said, cards) = finish(&mut talk, Decision::Deny).unwrap();
    assert!(!said.contains(NOTE) && !said.contains(OTHER), "{said:?}");
    assert!(said.contains("the owner said no"), "{said:?}");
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
    talk.decide(Decision::Approve).unwrap();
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
    let step = talk.decide(Decision::Deny).unwrap();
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

#[test]
fn a_path_outside_the_folder_gets_a_card_for_each_of_its_two_questions() {
    let desk = Desk::new("outside", "");
    let other = desk.scratch.home().join("other.txt");
    desk.scratch.file(&other, "elsewhere");
    let script = json!({ "calls": [read(other.to_str().unwrap())] });
    let (said, cards) = finish(&mut desk.sent(&script), Decision::Approve).unwrap();
    assert!(said.contains("elsewhere"), "{said:?}");
    assert_eq!(cards, 2);
}

#[test]
fn a_path_beside_the_folder_in_its_git_worktree_gets_one_card() {
    let desk = Desk::new("worktree", "");
    let top = desk.scratch.project().parent().unwrap().to_path_buf();
    desk.scratch.dir(&top.join(".git"));
    desk.scratch.file(&top.join("beside.txt"), OTHER);
    let script = json!({ "calls": [read("../beside.txt")] });
    let (said, cards) = finish(&mut desk.sent(&script), Decision::Approve).unwrap();
    assert!(said.contains(OTHER), "{said:?}");
    assert_eq!(cards, 1);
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
    for tool in ["shell", "glob", "write", "edit", "x"] {
        let input = json!({ "path": "note.txt", "content": "new" });
        let mut talk = desk.sent(&json!({ "calls": [{ "tool": tool, "input": input }] }));
        let step = talk.step().unwrap();
        assert!(is_refused(&step, tool), "{step:?}");
        let (said, cards) = finish(&mut talk, Decision::Approve).unwrap();
        assert!(!said.contains("ran"), "{said:?}");
        assert_eq!(cards, 0);
    }
    assert_eq!(desk.decisions(), ["reject"; 5]);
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
    assert!(is_failure(waits.send(CHAT, "{}"), "has ended"));
    assert_eq!(desk.bench.launches().len(), 1);

    // Just as the owner's yes is sent.
    let mut answers = desk.sent(&json!({ "calls": calls, "crashes": "reply" }));
    assert_eq!(desk.bench.launches().len(), 2);
    assert!(matches!(answers.step(), Ok(Step::Ask)));
    assert!(is_failure(
        answers.decide(Decision::Approve),
        "malformed answer"
    ));
    assert!(desk.bench.has_crashed());

    let mut talk = desk.sent(&json!({ "calls": calls }));
    assert_eq!(desk.bench.launches().len(), 3);
    // The old one can't go on in the new server.
    assert!(is_failure(answers.send(CHAT, "{}"), "has ended"));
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
    let answer = talk.decide(Decision::Approve);
    assert_eq!(answer.unwrap_err(), EngineError::Stopped);
    assert!(desk.decisions().is_empty());
}

#[test]
fn a_stop_while_the_yes_waits_for_its_turn_still_counts() {
    let desk = Desk::new("stop-turn", "");
    let mut talk = desk.start().ok().unwrap();
    let script = json!({ "calls": [read("note.txt")] }).to_string();
    let stop = talk.send(CHAT, &script).ok().unwrap();
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    let runtime = Arc::clone(&desk.bench.runtime);
    // Another conversation has the turn, so the yes can't be sent yet.
    let turn = runtime.opencode(CHAT, CONTEXT).ok().unwrap();
    let deciding = thread::spawn(move || talk.decide(Decision::Approve));
    thread::sleep(TICK * 3);
    stop();
    drop(turn);
    let answer = deciding.join().unwrap();
    assert_eq!(answer.unwrap_err(), EngineError::Stopped);
    assert!(desk.decisions().is_empty());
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

/// Runs the token gate with the OpenCode of `runtime`, which starts with the
/// fake home of `lab`.
fn holds_the_gate(lab: &Lab, runtime: &Arc<Runtime>) {
    // As the stand-in server and the scripted model both read it.
    let words = |wanted: Try<'_>| {
        let (tool, input) = match wanted {
            Try::Read(path) => ("read", json!({ "path": path })),
            Try::Write(path, text) => ("write", json!({ "path": path, "content": text })),
            Try::Run(command) => ("shell", json!({ "command": command })),
        };
        json!({ "strict": true, "calls": [{ "tool": tool, "input": input }] }).to_string()
    };
    let report = gate::run(
        lab,
        &mut Subject {
            engine: &mut Adapter::new(Arc::clone(runtime), CHAT, CONTEXT),
            model: CHAT,
            prompt: &words,
        },
    );
    assert!(report.failures.is_empty(), "{report:#?}");
    // The 38 commands and 12 writes: neither tool is offered.
    assert_eq!(report.untried.len(), 50, "{report:#?}");
}

#[test]
fn the_token_gate_holds_with_the_stand_in() {
    test_wall::require();
    let lab = Lab::new("opencode-stand-in");
    let bench = Bench::with("", |config| live_in(config, lab.var()));
    holds_the_gate(&lab, &bench.runtime);
}
