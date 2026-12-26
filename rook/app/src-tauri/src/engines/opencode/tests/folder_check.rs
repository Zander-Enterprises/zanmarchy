//! What OpenCode offers in a session's own folder is checked before anything is
//! sent there (#188).

use super::*;
use crate::store::SessionId;

/// Another local model of the stand-in Ollama.
const SECOND: &str = "qwen3.5:9b-q4_K_M";

/// Nothing of the chat reached OpenCode, and its server is gone.
fn assert_nothing_sent(desk: &Desk, why: &str) {
    assert!(desk.bench.posted("/api/session").is_empty(), "{why}");
    assert!(desk.bench.posted("/prompt").is_empty(), "{why}");
    assert!(!desk.bench.is_running(), "{why}");
}

/// The refusal a start ends in, as the owner reads it.
fn refusal(desk: &Desk) -> String {
    match desk.start() {
        Err(EngineError::Refused(why)) => why.for_owner(),
        other => panic!("not refused: {:?}", other.err()),
    }
}

#[test]
fn a_folder_that_offers_something_else_is_refused_before_any_prompt() {
    for (name, fault, why) in [
        ("folder-provider", "extra provider", "offers 2 providers"),
        ("folder-model", "extra model", "offers 2 models"),
        ("folder-replaced", "replaced model", "model \"tiny:cloud\""),
        ("folder-nothing", "no provider", "listed nothing for it"),
        ("folder-broken", "broken", "no answer Rook can use"),
        ("folder-unsaid", "no location", "no answer Rook can use"),
        ("folder-other", "another location", "no answer Rook can use"),
    ] {
        let desk = Desk::new(name, &format!("in folder: {fault}"));
        let said = refusal(&desk);
        assert!(said.contains("the folder \"app\""), "{fault}: {said}");
        assert!(said.contains(why), "{fault}: {said}");
        // By its name only, also where OpenCode's answer holds the path.
        let home = desk.scratch.home().display().to_string();
        assert!(!said.contains(&home), "{fault}: {said}");
        assert!(!said.contains("%2F"), "{fault}: {said}");
        assert_nothing_sent(&desk, fault);
    }
}

#[test]
fn a_folder_whose_lists_never_come_is_refused() {
    let mut desk = Desk::new("folder-silent", "");
    desk.bench = Bench::with("in folder: silent", |config| {
        live_in(config, desk.scratch.var(&[]));
        config.opencode_check_limit = Duration::from_secs(1);
    });
    let said = refusal(&desk);
    assert!(said.contains("did not answer in time"), "{said}");
    assert!(said.contains("the folder \"app\""), "{said}");
    assert_nothing_sent(&desk, "silent");
}

// As a new server does, it may list nothing until it has read the folder.
#[test]
fn a_folder_that_lists_nothing_at_first_is_asked_again() {
    let desk = Desk::new("folder-empty", "in folder: empty at first");
    assert!(desk.start().is_ok());
    assert_eq!(desk.bench.looked().len(), 3);
}

#[test]
fn a_folder_is_asked_about_by_its_exact_name() {
    let desk = Desk::new("folder-named", "");
    let folder = desk.scratch.home().join("Documents/a b&c#d+e%f é");
    desk.scratch.dir(&folder);
    let mut engine = Adapter::new(Arc::clone(&desk.bench.runtime), CHAT, CONTEXT);
    let talk = Conversation::start(
        &mut engine,
        Arc::new(desk.scratch.policy()),
        &Folder::Project(folder.clone()),
        Mode::AskAlways,
        desk.scratch.var(&[]),
    );
    assert!(talk.is_ok(), "{:?}", talk.err());
    let asked = |path| json!({ "path": path, "folder": folder.to_str().unwrap() });
    assert_eq!(
        desk.bench.looked(),
        [asked("/api/provider"), asked("/api/model")]
    );
}

/// Sends `script` in the chat and returns the answer once it has ended.
fn asked(chats: &Chats, id: i64) -> Message {
    chats.send(id, json!({ "calls": [] }).to_string()).unwrap();
    ended_answer(chats, id)
}

// A start has one folder and model, and a session stays with its start.
#[test]
fn the_folder_is_asked_about_again_only_for_a_new_server_model_or_folder() {
    let desk = Desk::new("folder-again", "in marked folder: extra provider");
    let (chats, id) = chat_of(&desk, None);
    let looks = || desk.bench.looked().len();
    assert_eq!(asked(&chats, id).state, State::Complete);
    assert_eq!(looks(), 2);
    assert_eq!(asked(&chats, id).state, State::Complete);
    assert_eq!(looks(), 2);

    desk.bench.crash();
    assert_eq!(asked(&chats, id).state, State::Complete);
    assert_eq!(looks(), 4);

    let db = desk.scratch.data().join(store::file::FILE_NAME);
    let saved = Store::open(&db);
    saved
        .unwrap()
        .pin_model(SessionId(id), Some(SECOND))
        .unwrap();
    assert_eq!(asked(&chats, id).state, State::Complete);
    assert_eq!(looks(), 6);

    // Another folder at the same path, which brings a provider of its own.
    let project = desk.scratch.project();
    fs::rename(&project, project.with_file_name("moved")).unwrap();
    desk.scratch.file(&project.join("marked"), "");
    let prompts = desk.bench.posted("/prompt").len();
    let answer = asked(&chats, id);
    assert_eq!(answer.state, State::Failed);
    let problem = answer.problem.unwrap().0;
    assert!(problem.contains("the folder \"app\""), "{problem}");
    assert_eq!(desk.bench.posted("/prompt").len(), prompts);
}
