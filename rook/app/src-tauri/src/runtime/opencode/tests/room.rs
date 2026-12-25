//! What OpenCode is told about a model's context, and what happens when the
//! room on the graphics card changes.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

/// The limits in the config of `launch`.
fn limits(launch: &Launch) -> Value {
    let file = launch.root.join(CONFIG_DIR).join(CONFIG_FILE);
    let config: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    config["providers"][PROVIDER]["models"][entry_name(CHAT)]["limit"].clone()
}

/// A model that takes 32,768 tokens, all of which fit.
fn roomy() -> Bench {
    let bench = Bench::new("");
    bench.ollama.set_most(CHAT, 32_768);
    bench
}

/// Leaves room for 20,000 tokens, with nothing loaded any more.
fn shrink(bench: &Bench) {
    bench.ollama.card.lock().unwrap().fits = 20_000;
    bench.ollama.loaded.lock().unwrap().clear();
}

fn is_refused<T>(answer: Result<T, RuntimeError>, why: &str) -> bool {
    matches!(answer, Err(RuntimeError::Refused(m)) if m.to_string().contains(why))
}

/// Stop, pressed while the next model loads. The tries are counted from here.
fn stop_at_the_next_load(bench: &Bench) -> impl Fn() -> bool + use<> {
    let stopped = Arc::new(AtomicBool::new(false));
    let press = Arc::clone(&stopped);
    bench.ollama.card.lock().unwrap().on_load =
        Some(Box::new(move || press.store(true, Ordering::SeqCst)));
    bench.ollama.tries.lock().unwrap().clear();
    move || stopped.load(Ordering::SeqCst)
}

#[test]
fn opencode_is_told_exactly_what_ollama_gave() {
    crate::test_wall::require();
    let bench = roomy();
    bench.ollama.card.lock().unwrap().reports = Some(20_000);
    let launch = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    assert_eq!(limits(&launch), json!({"context": 20_000, "output": 5000}));
    assert_eq!(launch.context(), 20_000);
}

#[test]
fn without_room_on_the_graphics_card_opencode_starts_and_says_it_is_slow() {
    crate::test_wall::require();
    let bench = roomy();
    bench.ollama.card.lock().unwrap().fits = 0;
    let opencode = bench.opencode(CHAT, CONTEXT).unwrap();
    assert!(opencode.is_slow());
    let launch = opencode.launch().clone();
    drop(opencode);
    assert_eq!(limits(&launch)["context"], CONTEXT);
    assert!(bench.runtime.opencode_again(&launch).unwrap().is_slow());

    // The card has room again: the same server is fast.
    bench.ollama.card.lock().unwrap().fits = u32::MAX;
    bench.ollama.loaded.lock().unwrap().clear();
    assert!(!bench.runtime.opencode_again(&launch).unwrap().is_slow());
}

#[test]
fn without_the_memory_for_a_load_no_opencode_starts() {
    crate::test_wall::require();
    let bench = Bench::new("");
    testing::set_free_memory(&bench.runtime.config.meminfo, 1 << 30);
    assert!(is_refused(
        bench.opencode(CHAT, CONTEXT).map(drop),
        "was not loaded"
    ));
    assert!(bench.launches().is_empty());
    assert_eq!(bench.launch_folders(), 0);
}

/// Without the turn, two chats could load two models at once.
#[test]
fn every_load_is_made_with_the_turn_held() {
    crate::test_wall::require();
    let bench = roomy();
    let held = Arc::new(Mutex::new(Vec::new()));
    // Weak, so that the stand-in doesn't keep the runtime and its OpenCode.
    let runtime = Arc::downgrade(&bench.runtime);
    let seen = Arc::clone(&held);
    bench.ollama.card.lock().unwrap().on_load = Some(Box::new(move || {
        let runtime = runtime.upgrade().unwrap();
        seen.lock().unwrap().push(runtime.free_turn().is_none());
    }));
    let start = bench.chat_in("project");
    // Unloaded while OpenCode is prepared, so that it is loaded again.
    let ended = || {
        if bench.launch_folders() > 0 && held.lock().unwrap().len() == 2 {
            bench.ollama.loaded.lock().unwrap().clear();
        }
        false
    };
    let answer = bench.runtime.opencode_unless(CHAT, CONTEXT, &start, &ended);
    let launch = answer.unwrap().launch().clone();
    // And for a follow-up.
    bench.ollama.loaded.lock().unwrap().clear();
    assert!(bench.runtime.opencode_again(&launch).is_ok());
    // Two for the search, one before the server starts, one for the follow-up.
    assert_eq!(*held.lock().unwrap(), [true; 4]);
}

#[test]
fn a_cloud_model_gets_no_entry() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let error = bench.error(CLOUD);
    assert!(matches!(error, RuntimeError::NotLocal(_)), "{error:?}");
    let requests = bench.ollama.fake.requests.lock().unwrap();
    assert!(!requests.iter().any(|r| r.contains("/api/create")));
}

/// The entry is a model of its own, so it says nothing about where its source
/// is served from now.
#[test]
fn a_conversation_ends_once_its_model_leaves_this_machine() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let first = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    let catalog = &bench.ollama.catalog;
    catalog.lock().unwrap().get_mut(CHAT).unwrap()["show"]["remote_host"] =
        "https://ollama.com:443".into();
    let again = bench.runtime.opencode_again(&first).map(drop);
    assert!(matches!(again, Err(RuntimeError::NotLocal(_))), "{again:?}");
}

#[test]
fn a_conversation_ends_once_its_model_has_less_room() {
    crate::test_wall::require();
    let bench = roomy();
    let first = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    assert_eq!(limits(&first)["context"], 32_768);
    assert!(bench.runtime.opencode_again(&first).is_ok());

    shrink(&bench);
    assert!(is_refused(
        bench.runtime.opencode_again(&first).map(drop),
        "changed"
    ));
    let second = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    assert_eq!(limits(&second)["context"], CONTEXT);
}

/// Another size would end the answer of a server that runs, so only the next
/// server gets one.
#[test]
fn a_conversation_keeps_its_size_when_more_room_is_free() {
    crate::test_wall::require();
    let bench = Bench::new("");
    bench.ollama.set_most(CHAT, 131_072);
    bench.ollama.card.lock().unwrap().fits = 20_000;
    let first = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    assert_eq!(limits(&first)["context"], CONTEXT);

    // Over an hour later, with the model unloaded and the card free.
    bench.ollama.card.lock().unwrap().fits = u32::MAX;
    bench.runtime.age_context(CHAT, Duration::from_secs(3601));
    bench.ollama.loaded.lock().unwrap().clear();
    bench.ollama.tries.lock().unwrap().clear();
    assert!(bench.runtime.opencode_again(&first).is_ok());
    assert_eq!(*bench.ollama.tries.lock().unwrap(), [(CONTEXT, true)]);

    // Nor when another chat has looked and found more meanwhile.
    bench.ollama.loaded.lock().unwrap().clear();
    let found = bench.runtime.fit_context(CHAT, CONTEXT, None, &|| false);
    assert_eq!(found.unwrap().context, 131_072);
    assert!(bench.runtime.opencode_again(&first).is_ok());
    assert_eq!(bench.runtime.context_of(CHAT), Some(131_072));
}

#[test]
fn room_that_changes_while_opencode_is_prepared_starts_nothing() {
    crate::test_wall::require();
    let bench = roomy();
    let start = bench.chat_in("project");
    // Once, when the launch folder is there.
    let done = std::cell::Cell::new(false);
    let ended = || {
        if !done.get() && bench.launch_folders() > 0 {
            done.set(true);
            shrink(&bench);
        }
        false
    };
    let answer = bench.runtime.opencode_unless(CHAT, CONTEXT, &start, &ended);
    assert!(is_refused(answer.map(drop), "changed"));
    assert!(bench.launches().is_empty());
    assert_eq!(bench.launch_folders(), 0);
}

/// A search takes several loads, and Stop doesn't wait for them all.
#[test]
fn stop_ends_the_search_of_a_start() {
    crate::test_wall::require();
    let bench = roomy();
    let start = bench.chat_in("project");
    let ended = stop_at_the_next_load(&bench);
    let answer = bench.runtime.opencode_unless(CHAT, CONTEXT, &start, &ended);
    assert!(matches!(answer, Err(RuntimeError::TurnNotWanted)));
    assert_eq!(bench.ollama.tries.lock().unwrap().len(), 1);
}

#[test]
fn stop_ends_the_reload_of_a_follow_up() {
    crate::test_wall::require();
    let bench = roomy();
    let first = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    // With less room, the reload would go on to a search.
    shrink(&bench);
    let ended = stop_at_the_next_load(&bench);
    let answer = bench.runtime.opencode_again_unless(&first, &ended);
    assert!(matches!(answer, Err(RuntimeError::TurnNotWanted)));
    assert_eq!(bench.ollama.tries.lock().unwrap().len(), 1);
}

/// A load would push the other chat's model off the card, for nothing.
#[test]
fn a_conversation_whose_server_is_gone_loads_nothing() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let first = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    // Another chat has the server now.
    assert!(bench.opencode(OTHER, CONTEXT).is_ok());
    bench.ollama.tries.lock().unwrap().clear();
    assert!(is_refused(
        bench.runtime.opencode_again(&first).map(drop),
        "has ended"
    ));
    assert!(bench.ollama.tries.lock().unwrap().is_empty());
    assert_eq!(*bench.ollama.loaded.lock().unwrap(), [entry_name(OTHER)]);
}

#[test]
fn a_request_that_was_overtaken_loads_nothing() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let start = bench.chat_in("project");
    let older = bench.runtime.next_request();
    assert!(bench.opencode(OTHER, CONTEXT).is_ok());
    let answer = bench
        .runtime
        .opencode_for(older, CHAT, CONTEXT, &start, &|| false);
    assert!(is_refused(answer.map(drop), "asked later"));
    let loaded = bench.ollama.loaded.lock().unwrap().clone();
    assert_eq!(loaded, [entry_name(OTHER)]);
}

/// Loading would push the later chat's model off the card for nothing.
#[test]
fn a_request_overtaken_while_it_was_prepared_loads_nothing_more() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let start = bench.chat_in("project");
    let later = bench.chat_in("project");
    // Once, when the first one's launch folder is there.
    let done = std::cell::Cell::new(false);
    let ended = || {
        if !done.get() && bench.launch_folders() > 0 {
            done.set(true);
            assert!(bench.runtime.opencode(OTHER, CONTEXT, &later).is_ok());
        }
        false
    };
    let answer = bench.runtime.opencode_unless(CHAT, CONTEXT, &start, &ended);
    assert!(is_refused(answer.map(drop), "asked later"));
    let loaded = bench.ollama.loaded.lock().unwrap().clone();
    assert_eq!(loaded, [entry_name(OTHER)]);
}
