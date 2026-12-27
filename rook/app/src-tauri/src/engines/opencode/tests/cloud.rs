//! The adapter for the cloud model against the stand-in server, with a real
//! relay and stand-ins in the gateway's and the keyring's places.

use std::net::TcpStream;
use std::sync::Arc;

use super::*;
use crate::cloud::client::MODEL;
use crate::cloud::testing::{Stand, gateway, open, silent_gateway, upstream};
use crate::engines::Engine;
use crate::engines::opencode::cloud::Adapter as CloudAdapter;
use crate::memory::EngineKind;
use crate::runtime::Config;
use crate::runtime::opencode::tests::cloud::{bench_with, posted};

/// A fake home with a project, and a runtime with the cloud stand-in.
struct Cloud {
    bench: Bench,
    scratch: Scratch,
}

impl Cloud {
    fn new(name: &str) -> Cloud {
        Cloud::changed(name, |_| {})
    }

    fn changed(name: &str, change: impl FnOnce(&mut Config)) -> Cloud {
        test_wall::require();
        let scratch = Scratch::new(name);
        scratch.file(&scratch.project().join("note.txt"), NOTE);
        let bench = bench_with("", |config| {
            live_in(config, scratch.var(&[]));
            change(config);
        });
        Cloud { bench, scratch }
    }

    fn engine(&self) -> CloudAdapter {
        let stand = Arc::new(gateway());
        let upstream = Box::new(move || upstream(&stand, true));
        CloudAdapter::new(Arc::clone(&self.bench.runtime), upstream)
    }

    fn start_by(
        &self,
        engine: &mut CloudAdapter,
        mode: Mode,
        more: &[(&str, OsString)],
        ended: &dyn Fn() -> bool,
    ) -> Result<Conversation, EngineError> {
        Conversation::start_unless(
            engine,
            Arc::new(self.scratch.policy()),
            &Folder::Project(self.scratch.project()),
            mode,
            self.scratch.var(more),
            ended,
        )
    }

    fn start(&self) -> Result<Conversation, EngineError> {
        self.start_by(&mut self.engine(), Mode::AskAlways, &[], &|| false)
    }

    /// A conversation that was sent `script`.
    fn sent(&self, script: &Value) -> Conversation {
        let mut talk = self.start().ok().unwrap();
        talk.send(MODEL, &script.to_string()).ok().unwrap();
        talk
    }

    /// Every decision OpenCode got so far.
    fn decisions(&self) -> Vec<Value> {
        let replies = posted(&self.bench, "/reply");
        replies
            .iter()
            .map(|body| body["decision"].clone())
            .collect()
    }
}

/// Approves every card until the answer is complete. Returns what was said, the
/// cards and the refused calls.
fn answered(talk: &mut Conversation) -> (String, usize, Vec<String>) {
    let (mut said, mut cards, mut refused) = (String::new(), 0, Vec::new());
    loop {
        match talk.step().unwrap() {
            Step::Text(text) => said.push_str(&text),
            Step::Ask => {
                cards += 1;
                talk.decide_unless(Decision::Approve, &|| false).unwrap();
            }
            Step::Refused { tool, .. } => refused.push(tool),
            Step::Allowed { .. } | Step::Thinking(_) => {}
            Step::Done { model } => {
                assert_eq!(model.as_deref(), Some(MODEL));
                return (said, cards, refused);
            }
        }
    }
}

/// The turn is held all along, as by a local model that writes, and the
/// stand-in Ollama hears nothing.
#[test]
fn it_reads_after_a_card_with_no_turn_of_the_card_and_no_ollama() {
    let cloud = Cloud::new("cloud-reads");
    let mut engine = cloud.engine();
    assert_eq!(engine.name(), "opencode");
    let offered: Vec<_> = engine.tools().iter().map(|tool| tool.name).collect();
    assert_eq!(offered, ["read"]);
    let mut talk = cloud
        .start_by(&mut engine, Mode::AskAlways, &[], &|| false)
        .unwrap();
    let turn = cloud.bench.runtime.free_turn().unwrap();
    assert_eq!(talk.longest_first_prompt(), None);

    let script = json!({ "calls": [read("note.txt")] });
    talk.send(MODEL, &script.to_string()).ok().unwrap();
    let (said, cards, refused) = answered(&mut talk);
    assert!(said.contains(NOTE), "{said:?}");
    assert_eq!((cards, refused.len()), (1, 0));
    assert!(!talk.is_slow());
    assert_eq!(cloud.decisions(), ["once"]);
    let session = &posted(&cloud.bench, "/api/session")[0];
    let asked = json!({ "providerID": "rook-cloud", "id": MODEL });
    assert_eq!(session["model"], asked);

    // A follow-up goes to the same server.
    talk.send(MODEL, &script.to_string()).ok().unwrap();
    assert!(talk.latest_request().is_some());
    assert!(answered(&mut talk).0.contains(NOTE));
    assert_eq!(posted(&cloud.bench, "/prompt").len(), 2);
    assert!(cloud.bench.ollama.fake.requests.lock().unwrap().is_empty());
    drop(turn);
}

#[test]
fn a_write_or_a_command_is_refused_without_a_card() {
    let cloud = Cloud::new("cloud-write");
    let write = json!({ "tool": "write", "input": { "path": "note.txt", "content": "new" } });
    let shell = json!({ "tool": "shell", "input": { "command": "ls" },
        "asks": [{ "action": "shell", "resource": "ls" }] });
    let mut talk = cloud.sent(&json!({ "calls": [write, shell] }));
    let (_, cards, refused) = answered(&mut talk);
    assert_eq!(cards, 0);
    assert_eq!(refused, ["write", "shell"]);
    assert_eq!(cloud.decisions(), ["reject", "reject"]);
    let note = cloud.scratch.project().join("note.txt");
    assert_eq!(fs::read_to_string(note).unwrap(), NOTE);
}

#[test]
fn a_follow_up_longer_than_the_models_room_is_not_sent() {
    let cloud = Cloud::new("cloud-long");
    let mut talk = cloud.sent(&json!({ "calls": [] }));
    answered(&mut talk);
    let long = "x".repeat(128_001);
    assert!(is_refusal(talk.send(MODEL, &long), "room for only 128000"));
    assert_eq!(posted(&cloud.bench, "/prompt").len(), 1);
}

#[test]
fn a_stop_reaches_the_cloud_server_and_ends_only_that_request() {
    let cloud = Cloud::new("cloud-stop");
    let mut talk = cloud.start().ok().unwrap();
    let hangs = json!({ "calls": [], "hangs": true }).to_string();
    let stopper = talk.send(MODEL, &hangs).ok().unwrap();
    stopper();
    assert_eq!(posted(&cloud.bench, "/interrupt").len(), 1);
    assert!(matches!(talk.step(), Err(EngineError::Stopped)));
    let next = json!({ "calls": [] }).to_string();
    talk.send(MODEL, &next).ok().unwrap();
    answered(&mut talk);
}

/// Sends the cloud server's relay a request, as its OpenCode does, and waits
/// until the gateway has it.
fn held_request(cloud: &Cloud, gateway: &Stand) -> TcpStream {
    let (relay, token) = cloud.bench.runtime.cloud_relay_seen().unwrap();
    let before = gateway.seen.lock().unwrap().len();
    let stream = open(relay, &token);
    let began = Instant::now();
    while gateway.seen.lock().unwrap().len() == before {
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "nothing was sent"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    stream
}

/// The stand-in OpenCode takes the interrupt and keeps its connection, so only
/// Rook ends the paid request.
#[test]
fn a_stop_ends_the_request_to_the_gateway_by_itself() {
    let cloud = Cloud::new("cloud-stop-paid");
    let (stand, left) = silent_gateway();
    let stand = Arc::new(stand);
    let gateway = Arc::clone(&stand);
    let upstream = Box::new(move || upstream(&gateway, true));
    let mut engine = CloudAdapter::new(Arc::clone(&cloud.bench.runtime), upstream);
    let hangs = json!({ "calls": [], "hangs": true }).to_string();

    let mut talk = cloud.start_by(&mut engine, Mode::AskAlways, &[], &|| false);
    let talk = talk.as_mut().ok().unwrap();
    let stopper = talk.send(MODEL, &hangs).ok().unwrap();
    let _held = held_request(&cloud, &stand);
    assert!(left.try_recv().is_err());
    stopper();
    left.recv_timeout(Duration::from_secs(10)).unwrap();

    // A later server's requests are not an older conversation's to end.
    let mut older = cloud.start_by(&mut engine, Mode::AskAlways, &[], &|| false);
    let older = older.as_mut().ok().unwrap();
    let stopper = older.send(MODEL, &hangs).ok().unwrap();
    let _later = cloud.start_by(&mut engine, Mode::AskAlways, &[], &|| false);
    let _held = held_request(&cloud, &stand);
    stopper();
    assert!(left.recv_timeout(Duration::from_secs(1)).is_err());
}

#[test]
fn a_server_that_ends_ends_the_conversation() {
    let cloud = Cloud::new("cloud-ends");
    let mut talk = cloud.sent(&json!({ "calls": [], "crashes": "permission" }));
    assert!(matches!(talk.step(), Err(EngineError::Failed(_))));
    assert!(cloud.bench.has_crashed());
    assert!(talk.still_there().is_err());
    let next = json!({ "calls": [] }).to_string();
    assert!(talk.send(MODEL, &next).is_err());
}

/// The server is looked at again before it gets a follow-up.
#[test]
fn a_server_that_no_longer_passes_its_check_gets_no_follow_up() {
    let outranks = Scratch::new("cloud-outranks");
    let config = outranks.home().join("system");
    let set = config.clone();
    let cloud = Cloud::changed("cloud-checked", |runtime| {
        runtime.opencode_system_config = set;
    });
    let next = json!({ "calls": [] }).to_string();
    let mut talk = cloud.sent(&json!({ "calls": [] }));
    answered(&mut talk);
    outranks.dir(&config);
    assert!(talk.send(MODEL, &next).is_err());
    assert!(!cloud.bench.is_running());
}

#[test]
fn an_open_card_ends_once_another_chat_takes_opencode() {
    let cloud = Cloud::new("cloud-taken");
    let mut talk = cloud.sent(&json!({ "calls": [read("note.txt")] }));
    assert!(matches!(talk.step(), Ok(Step::Ask)));
    talk.still_there().unwrap();
    let _other = cloud.start().ok().unwrap();
    assert!(is_refusal_or_failure(talk.still_there(), "has ended"));
    let approved = talk.decide_unless(Decision::Approve, &|| false);
    assert!(approved.is_err());
    assert!(cloud.decisions().is_empty());
}

#[test]
fn what_may_hold_a_password_never_goes_and_no_read_goes_unasked() {
    let cloud = Cloud::new("cloud-strict");
    cloud
        .scratch
        .file(&cloud.scratch.project().join(".env"), "KEY=x");
    let mut engine = cloud.engine();
    assert_eq!(engine.kind(), EngineKind::Cloud);
    let mut talk = cloud.start_by(&mut engine, Mode::ReadInFolder, &[], &|| false);
    let talk = talk.as_mut().ok().unwrap();
    let script = json!({ "calls": [read(".env"), read("note.txt")] });
    talk.send(MODEL, &script.to_string()).ok().unwrap();
    let mut refused = Vec::new();
    loop {
        match talk.step().unwrap() {
            Step::Refused { why, .. } => refused.push(why.to_string()),
            Step::Ask => break,
            Step::Done { .. } => panic!("no card"),
            _ => {}
        }
    }
    assert!(!talk.card().unwrap().by_mode());
    assert_eq!(refused.len(), 1);
    assert!(refused[0].contains("may hold a password"), "{refused:?}");
}

fn is_refusal_or_failure<T>(result: Result<T, EngineError>, why: &str) -> bool {
    result.is_err_and(|error| error.to_string().contains(why))
}

#[test]
fn a_deleted_chat_takes_its_server_and_relay_with_it() {
    let cloud = Cloud::new("cloud-discard");
    let talk = cloud.start().ok().unwrap();
    assert!(cloud.bench.is_running());
    talk.discarder()().unwrap();
    assert!(!cloud.bench.is_running());
    assert_eq!(cloud.bench.launch_folders(), 0);
}

/// The mode's yes comes with the turn held, so with no check of the server.
#[test]
fn no_yes_goes_once_another_folder_stands_at_the_path() {
    let cloud = Cloud::new("cloud-folder");
    for mode in [Mode::ReadInFolder, Mode::AskAlways] {
        let mut engine = cloud.engine();
        let mut talk = cloud.start_by(&mut engine, mode, &[], &|| false).unwrap();
        let script = json!({ "calls": [read("note.txt")] });
        talk.send(MODEL, &script.to_string()).ok().unwrap();
        assert!(matches!(talk.step(), Ok(Step::Ask)));
        let project = cloud.scratch.project();
        let aside = project.with_extension("moved");
        fs::rename(&project, &aside).unwrap();
        fs::create_dir(&project).unwrap();
        fs::write(project.join("note.txt"), NOTE).unwrap();

        let approved = talk.decide_unless(Decision::Approve, &|| false);
        assert!(is_refusal(approved, "another folder"), "{mode:?}");
        fs::remove_file(project.join("note.txt")).unwrap();
        fs::remove_dir(&project).unwrap();
        fs::rename(&aside, &project).unwrap();
    }
    assert!(cloud.decisions().is_empty());
}

#[test]
fn a_start_that_is_not_wanted_never_starts_or_opens_a_session() {
    let cloud = Cloud::new("cloud-unwanted");
    let started = cloud.start_by(&mut cloud.engine(), Mode::AskAlways, &[], &|| true);
    assert!(matches!(started, Err(EngineError::Stopped)));
    assert_eq!(cloud.bench.launch_folders(), 0);
    // Stopped while the server was checked: it gets no session.
    let running = || cloud.bench.is_running();
    let started = cloud.start_by(&mut cloud.engine(), Mode::AskAlways, &[], &running);
    assert!(matches!(started, Err(EngineError::Stopped)));
    assert!(posted(&cloud.bench, "/api/session").is_empty());
}

#[test]
fn an_older_message_that_is_started_again_replaces_no_later_server() {
    let cloud = Cloud::new("cloud-older");
    let older = cloud.bench.runtime.next_request();
    let _later = cloud.start().ok().unwrap();
    let mut engine = cloud.engine();
    engine.keep_request(older);
    let started = cloud.start_by(&mut engine, Mode::AskAlways, &[], &|| false);
    assert!(is_refusal(started, "asked later"));
    // The number is for that one start only.
    let started = cloud.start_by(&mut engine, Mode::AskAlways, &[], &|| false);
    assert!(started.is_ok());
}

#[test]
fn no_opencode_another_environment_and_mercurial_start_nothing() {
    let cloud = Cloud::changed("cloud-missing", |config| {
        config.opencode.command = "/nonexistent/opencode".into();
    });
    assert!(matches!(cloud.start(), Err(EngineError::Failed(_))));

    let cloud = Cloud::new("cloud-env");
    let more = [("TZ", OsString::from("made-up"))];
    let started = cloud.start_by(&mut cloud.engine(), Mode::AskAlways, &more, &|| false);
    assert!(is_refusal_or_failure(started, "another environment"));
    cloud.scratch.dir(&cloud.scratch.project().join(".hg"));
    assert!(cloud.start().is_err());
    assert_eq!(cloud.bench.launch_folders(), 0);
}
