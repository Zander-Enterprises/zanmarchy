//! The runtime against stand-ins for Ollama and ComfyUI on loopback.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Barrier};

use serde_json::{Value, json};

use super::testing::{self, Fake, FakeOllama, fake_program, free_port, wait_gone};
use super::*;

const CHAT: &str = "qwen3.5:4b-q4_K_M";
const OTHER: &str = "qwen3.5:9b-q4_K_M";

fn catalog() -> BTreeMap<String, Value> {
    let ordinary = json!({"show": {"details": {"family": "qwen35", "format": "gguf"}}});
    BTreeMap::from([
        (CHAT.to_string(), ordinary.clone()),
        (OTHER.to_string(), ordinary),
        (
            "tiny:latest".to_string(),
            json!({"show": {"details": {"format": "gguf"}, "remote_host": "https://ollama.com:443"}}),
        ),
        (
            "listed:latest".to_string(),
            json!({"catalog": {"remote_model": "listed:120b"}, "show": {"details": {"format": "gguf"}}}),
        ),
        (
            "tiny:cloud".to_string(),
            json!({"show": {"details": {"format": "gguf"}}}),
        ),
        (
            "hollow:latest".to_string(),
            json!({"show": {"details": {}}}),
        ),
        ("empty:latest".to_string(), json!({"show": {}})),
        ("blank:latest".to_string(), json!({"show": null})),
    ])
}

/// A loopback port nothing listens on: port 1 is reserved and unused, and
/// unlike a freed ephemeral port no other test's stand-in can take it.
fn closed_port() -> Loopback {
    Loopback::port(1)
}

fn endpoint_at(addr: Loopback) -> Endpoint {
    Endpoint::parse(&addr.to_string(), ollama::DEFAULT_PORT)
}

/// A config whose Ollama is `ollama`, whose ComfyUI answers at `comfyui`,
/// with no other Ollama on this machine, no OpenCode and no omarchy.
fn config_at(ollama: &str, comfyui: Loopback) -> Config {
    let mut config = Config::from_env();
    config.ollama = Endpoint::parse(ollama, ollama::DEFAULT_PORT);
    config.local_ollama = endpoint_at(closed_port());
    config.comfyui.addr = comfyui;
    config.opencode.addr = closed_port();
    config.omarchy = vec!["/nonexistent/omarchy".into()];
    config.data = None;
    config.machine = testing::machine();
    config
}

fn runtime_at(ollama: &str, comfyui: Loopback) -> Runtime {
    Runtime::new(config_at(ollama, comfyui))
}

/// A runtime whose Ollama answers at `addr` and which starts `program` there.
fn runtime_with_ollama(addr: Loopback, program: Program) -> Runtime {
    let mut config = config_at(&format!("http://{addr}"), closed_port());
    config.ollama_program = program;
    Runtime::new(config)
}

/// `program` as the arguments of a script that runs `"$@"`.
fn behind(program: &Program) -> Vec<OsString> {
    let mut words = vec![program.command.clone()];
    words.extend(program.args.clone());
    words
}

/// A stand-in Ollama program that starts its server on `addr` after `delay`.
fn delayed_program(addr: Loopback, delay: Duration) -> Program {
    let server = fake_program(addr, None, false);
    let wait = format!("sleep {}; exec \"$@\"", delay.as_secs_f64());
    let mut args = vec!["-c".into(), wait.into(), "sh".into()];
    args.extend(behind(&server));
    Program {
        command: "/bin/sh".into(),
        args,
        ..server
    }
}

/// The model chosen when these are installed.
fn choice(models: &[(&str, Value)]) -> Result<String, RuntimeError> {
    let catalog = models
        .iter()
        .map(|(name, entry)| (name.to_string(), entry.clone()))
        .collect();
    let stand = testing::ollama(catalog, &[], false);
    let runtime = runtime_at(&format!("http://{}", stand.fake.addr), closed_port());
    runtime.choose_model(&["best", "second"])
}

/// An installed model that Ollama says can do these things.
fn able(can: &[&str]) -> Value {
    json!({"show": {"details": {"format": "gguf"}, "capabilities": can}})
}

#[test]
fn the_first_installed_family_in_the_owners_order_is_chosen() {
    let chat = || able(&["completion", "tools"]);
    let all = [
        ("a:1", chat()),
        ("second:7b", chat()),
        ("Best:9b", chat()),
        ("best:4b", chat()),
    ];
    assert_eq!(choice(&all), Ok("best:4b".into()));
    assert_eq!(choice(&all[..2]), Ok("second:7b".into()));
    // No name that only begins like a family, and else the first by name.
    let others = [("best-of-all:1", chat()), ("b:1", chat())];
    assert_eq!(choice(&others), Ok("b:1".into()));
    // An older Ollama doesn't say what a model can do.
    assert_eq!(choice(&[("old:1", json!({}))]), Ok("old:1".into()));
}

#[test]
fn a_model_that_cannot_serve_a_chat_is_never_chosen() {
    let cloud =
        json!({"show": {"details": {"format": "gguf"}, "remote_host": "https://ollama.com:443"}});
    let own = context::entry_name("best:4b");
    let unfit = [
        ("best:cloud", able(&["completion", "tools"])),
        ("best:far", cloud),
        ("best:embed", able(&["embedding"])),
        ("best:plain", able(&["completion"])),
        (own.as_str(), able(&["completion", "tools"])),
    ];
    let mut with_one = unfit.to_vec();
    with_one.push(("z:1", able(&["completion", "tools"])));
    assert_eq!(choice(&with_one), Ok("z:1".into()));
    for none in [&unfit[..], &[]] {
        let why = choice(none).unwrap_err().to_string();
        assert!(why.contains("ollama pull"), "{why}");
    }
}

#[test]
fn a_damaged_model_does_not_keep_the_others_from_being_chosen() {
    let damaged = || json!({"is_damaged": true});
    let good = able(&["completion", "tools"]);
    let choices = [("best:1", damaged()), ("z:1", good)];
    assert_eq!(choice(&choices), Ok("z:1".into()));
    // With no other, its own error is told, not that nothing is installed.
    let why = choice(&choices[..1]).unwrap_err().to_string();
    assert!(!why.contains("ollama pull"), "{why}");
}

// An OLLAMA_HOST of the template must not open Ollama to the network.
#[test]
fn the_ollama_rook_starts_listens_on_loopback_only() {
    let mut config = config_at("http://127.0.0.1:11999", closed_port());
    config.ollama_program.env = vec![("OLLAMA_HOST".into(), "0.0.0.0".into())];
    let program = config.ollama_child().unwrap();
    let host = ("OLLAMA_HOST".into(), "127.0.0.1:11999".into());
    assert_eq!(program.env, [host]);
    assert_eq!(program.addr, Loopback::port(11999));
}

#[test]
fn no_model_is_chosen_on_another_machine() {
    let runtime = runtime_at("http://192.0.2.7:11434", closed_port());
    let error = runtime.choose_model(&["best"]).unwrap_err();
    assert!(matches!(error, RuntimeError::NotLocal(_)), "{error}");
}

#[test]
fn the_models_that_can_chat_now_are_listed_from_ollama() {
    let mut catalog = catalog();
    catalog.insert("best:embed".to_string(), able(&["embedding"]));
    catalog.insert(context::entry_name(CHAT), able(&["completion", "tools"]));
    let ollama = testing::ollama(catalog, &[], false);
    let runtime = runtime_at(&format!("http://{}", ollama.fake.addr), closed_port());

    let models = runtime.models(&["qwen3.5"]).unwrap();
    let names: Vec<_> = models.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, [CHAT, OTHER]);
    for entry in &models {
        assert_eq!(entry.engine, "opencode");
        assert_eq!(entry.place, Place::ThisPc);
    }
    // The wire form the window reads.
    assert_eq!(
        serde_json::to_value(&models[0]).unwrap(),
        json!({ "name": CHAT, "engine": "opencode", "place": "this_pc" })
    );
    // The order is the one a chat with no choice takes.
    assert_eq!(runtime.choose_model(&["qwen3.5"]).unwrap(), models[0].name);
    // Cloud models, Rook's own entries and models that can't chat are absent.
    for name in names {
        assert!(!name.contains("cloud"), "{name}");
        assert!(!name.starts_with("rook-"), "{name}");
    }
}

#[test]
fn no_chat_model_means_no_entry() {
    let mut catalog = BTreeMap::new();
    catalog.insert(
        "tiny:cloud".to_string(),
        json!({"show": {"details": {"format": "gguf"}}}),
    );
    catalog.insert("only:embed".to_string(), able(&["embedding"]));
    let ollama = testing::ollama(catalog, &[], false);
    let runtime = runtime_at(&format!("http://{}", ollama.fake.addr), closed_port());
    assert!(runtime.models(&["best"]).unwrap().is_empty());
}

#[test]
fn the_model_list_names_a_runtime_that_cannot_be_asked() {
    let runtime = runtime_at(&format!("http://{}", closed_port()), closed_port());
    let error = runtime.models(&["best"]).unwrap_err();
    assert!(matches!(error, RuntimeError::NotRunning(_)), "{error}");

    let runtime = runtime_at("http://192.0.2.7:11434", closed_port());
    let error = runtime.models(&["best"]).unwrap_err();
    assert!(matches!(error, RuntimeError::NotLocal(_)), "{error}");
}

#[test]
fn a_model_that_is_gone_is_not_a_chat_model() {
    let (runtime, _ollama, _comfyui) = with_fakes(&[OTHER], false);
    assert_eq!(runtime.can_use_chat_model(CHAT), Ok(true));
    assert_eq!(runtime.can_use_chat_model("gone:latest"), Ok(false));
    assert_eq!(runtime.can_use_chat_model("tiny:cloud"), Ok(false));
}

#[test]
fn a_chosen_model_is_loaded_in_place_of_the_other() {
    let (runtime, ollama, _comfyui) = with_fakes(&[OTHER], false);
    runtime.load_chat_model(CHAT, 16_384).unwrap();
    assert_eq!(*ollama.loaded.lock().unwrap(), [context::entry_name(CHAT)]);
    // The turn is free again for the chat.
    assert!(runtime.free_turn().is_some());
}

#[test]
fn a_cloud_model_is_never_loaded_for_a_choice() {
    let (runtime, ollama, _comfyui) = with_fakes(&[OTHER], false);
    let error = runtime.load_chat_model("tiny:cloud", 16_384).unwrap_err();
    assert!(matches!(error, RuntimeError::NotLocal(_)), "{error}");
    assert_eq!(*ollama.loaded.lock().unwrap(), [OTHER]);
}

#[test]
fn ollama_starts_when_nothing_answers() {
    crate::test_wall::require();
    let addr = free_port();
    let program = fake_program(addr, None, false);
    let runtime = runtime_with_ollama(addr, program);
    assert!(!children::answers(addr));
    assert_eq!(runtime.start_ollama(), Ok(Started::Now));
    assert!(children::answers(addr), "Ollama did not answer on {addr}");
    assert!(runtime.children.is_running(Name::Ollama));
    let pid = runtime
        .children
        .pid(Name::Ollama)
        .expect("Rook runs Ollama");
    runtime.stop_all();
    assert!(wait_gone(pid), "the Ollama Rook started still runs");
    assert!(!children::answers(addr));
}

#[test]
fn an_ollama_running_already_is_left_alone_and_not_stopped() {
    crate::test_wall::require();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = Loopback::new(listener.local_addr().unwrap()).unwrap();
    let program = fake_program(addr, None, false);
    let runtime = runtime_with_ollama(addr, program);
    assert_eq!(runtime.start_ollama(), Ok(Started::NotRooks));
    assert!(!runtime.children.is_running(Name::Ollama));
    drop(runtime);
    assert!(
        children::answers(addr),
        "Rook stopped an Ollama it did not start"
    );
    drop(listener);
}

#[test]
fn the_ollama_rook_started_is_stopped() {
    crate::test_wall::require();
    let addr = free_port();
    let program = fake_program(addr, None, false);
    let runtime = runtime_with_ollama(addr, program);
    assert_eq!(runtime.start_ollama(), Ok(Started::Now));
    let pid = runtime
        .children
        .pid(Name::Ollama)
        .expect("Rook runs Ollama");
    runtime.stop_all();
    assert!(wait_gone(pid), "the Ollama Rook started still runs");
    assert!(!children::answers(addr));
}

#[test]
fn a_non_loopback_ollama_starts_nothing() {
    let addr = free_port();
    let mut config = config_at("http://192.0.2.7:11434", closed_port());
    config.ollama_program = fake_program(addr, None, false);
    let runtime = Runtime::new(config);
    assert_eq!(runtime.start_ollama(), Ok(Started::NotRooks));
    assert!(!runtime.children.is_running(Name::Ollama));
    assert!(!children::answers(addr));
}

#[test]
fn a_missing_ollama_program_says_it_is_not_installed() {
    crate::test_wall::require();
    let addr = free_port();
    let mut config = config_at(&format!("http://{addr}"), closed_port());
    config.ollama_program = Program {
        command: "/nonexistent/ollama".into(),
        args: vec!["serve".into()],
        dir: None,
        env: Vec::new(),
        clear_env: false,
        addr,
        ready_within: Duration::from_secs(1),
    };
    let runtime = Runtime::new(config);
    let error = runtime.start_ollama().unwrap_err();
    assert!(
        matches!(&error, RuntimeError::Start(why)
            if why.contains("/nonexistent/ollama") && why.contains("is not installed")),
        "{error:?}"
    );
    assert!(!runtime.children.is_running(Name::Ollama));
}

#[test]
fn a_chat_waits_for_an_ollama_that_is_still_starting() {
    crate::test_wall::require();
    let addr = free_port();
    let runtime = Arc::new(runtime_with_ollama(
        addr,
        delayed_program(addr, Duration::from_millis(300)),
    ));
    runtime.start_ollama_in_background();
    let asked = Instant::now();
    assert_eq!(runtime.wait_for_ollama(&|| false), Ok(()));
    assert!(
        asked.elapsed() >= Duration::from_millis(200),
        "the chat did not wait for the start"
    );
    assert!(children::answers(addr));
    assert!(runtime.children.is_running(Name::Ollama));
    runtime.stop_all();
}

#[test]
fn stopping_rook_while_ollama_starts_leaves_no_process() {
    crate::test_wall::require();
    let addr = free_port();
    let runtime = Arc::new(runtime_with_ollama(
        addr,
        delayed_program(addr, Duration::from_millis(300)),
    ));
    runtime.start_ollama_in_background();
    std::thread::sleep(Duration::from_millis(50));
    runtime.stop_all();
    assert_eq!(
        runtime.wait_for_ollama(&|| false),
        Err(RuntimeError::Exiting)
    );
    assert!(!runtime.children.is_running(Name::Ollama));
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        !children::answers(addr),
        "a child started after Rook began to exit"
    );
    assert!(!runtime.children.is_running(Name::Ollama));
}

#[test]
fn a_start_that_failed_works_after_the_program_appears() {
    crate::test_wall::require();
    let addr = free_port();
    let server = fake_program(addr, None, false);
    let script = testing::temp_file("ollama-appears");
    let program = Program {
        command: script.clone().into(),
        args: behind(&server),
        env: server.env.clone(),
        ..server
    };
    let runtime = runtime_with_ollama(addr, program);
    assert!(matches!(
        runtime.start_ollama(),
        Err(RuntimeError::Start(_))
    ));
    assert!(!children::answers(addr));
    std::fs::write(&script, "#!/bin/sh\nexec \"$@\"\n").unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    assert_eq!(runtime.wait_for_ollama(&|| false), Ok(()));
    assert!(children::answers(addr));
    assert!(runtime.children.is_running(Name::Ollama));
    runtime.stop_all();
    let _ = std::fs::remove_file(&script);
}

#[test]
fn an_ollama_that_ended_is_started_again_by_the_next_chat() {
    crate::test_wall::require();
    let addr = free_port();
    let program = fake_program(addr, None, false);
    let runtime = runtime_with_ollama(addr, program);
    assert_eq!(runtime.start_ollama(), Ok(Started::Now));
    let first = runtime
        .children
        .pid(Name::Ollama)
        .expect("Rook runs Ollama");
    let killed = crate::group_signal::signal(first as libc::pid_t, libc::SIGKILL);
    assert_eq!(killed, Ok(()));
    assert!(wait_gone(first));
    // The kernel can free its port a moment later.
    let since = Instant::now();
    while children::answers(addr) {
        assert!(
            since.elapsed() < Duration::from_secs(5),
            "{addr} still answers"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(runtime.wait_for_ollama(&|| false), Ok(()));
    assert!(children::answers(addr));
    let second = runtime
        .children
        .pid(Name::Ollama)
        .expect("Rook started Ollama again");
    assert_ne!(first, second);
    runtime.stop_all();
}

#[test]
fn an_ollama_the_owner_starts_after_a_failure_is_used_and_not_stopped() {
    crate::test_wall::require();
    let addr = free_port();
    let mut config = config_at(&format!("http://{addr}"), closed_port());
    config.ollama_program = Program {
        command: "/nonexistent/ollama".into(),
        args: vec!["serve".into()],
        dir: None,
        env: Vec::new(),
        clear_env: false,
        addr,
        ready_within: Duration::from_secs(1),
    };
    let runtime = Runtime::new(config);
    assert!(matches!(
        runtime.start_ollama(),
        Err(RuntimeError::Start(_))
    ));
    let listener = std::net::TcpListener::bind(addr.addr()).unwrap();
    assert_eq!(runtime.wait_for_ollama(&|| false), Ok(()));
    assert!(!runtime.children.is_running(Name::Ollama));
    runtime.stop_all();
    assert!(
        children::answers(addr),
        "Rook stopped the Ollama the owner started"
    );
    drop(listener);
}

#[test]
fn two_chats_at_once_start_a_failed_ollama_only_once() {
    crate::test_wall::require();
    let addr = free_port();
    let server = fake_program(addr, None, false);
    let script = testing::temp_file("ollama-once");
    let starts = testing::temp_file("ollama-once-starts");
    let program = Program {
        command: script.clone().into(),
        args: behind(&server),
        env: server.env.clone(),
        ..server
    };
    let runtime = Arc::new(runtime_with_ollama(addr, program));
    assert!(matches!(
        runtime.start_ollama(),
        Err(RuntimeError::Start(_))
    ));
    let body = format!(
        "#!/bin/sh\necho started >> '{}'\nexec \"$@\"\n",
        starts.display()
    );
    std::fs::write(&script, body).unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let runtime = Arc::clone(&runtime);
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                runtime.wait_for_ollama(&|| false)
            })
        })
        .collect();
    for thread in threads {
        assert_eq!(thread.join().unwrap(), Ok(()));
    }
    assert!(children::answers(addr));
    let count = std::fs::read_to_string(&starts).unwrap().lines().count();
    assert_eq!(count, 1, "Ollama was started more than once");
    runtime.stop_all();
    let _ = std::fs::remove_file(&script);
    let _ = std::fs::remove_file(&starts);
}

fn with_fakes(loaded: &[&str], stuck: bool) -> (Runtime, FakeOllama, Fake) {
    let ollama = testing::ollama(catalog(), loaded, stuck);
    let comfyui = testing::comfyui();
    let runtime = runtime_at(&format!("http://{}", ollama.fake.addr), comfyui.addr);
    (runtime, ollama, comfyui)
}

/// Where the first request matching `wanted` is, after `from`.
fn position(requests: &[String], from: usize, wanted: impl Fn(&str) -> bool) -> usize {
    from + requests[from..]
        .iter()
        .position(|r| wanted(r))
        .unwrap_or_else(|| panic!("not found after {from}: {requests:?}"))
}

#[test]
fn a_normal_loopback_model_is_accepted_and_becomes_the_only_one() {
    let (runtime, ollama, comfyui) = with_fakes(&[OTHER], false);
    let answer = runtime.use_chat_model(CHAT);
    assert!(matches!(answer, Ok(ChatModel::Ready(_))), "{answer:?}");
    assert!(
        ollama.loaded.lock().unwrap().is_empty(),
        "{OTHER} stayed loaded"
    );
    assert!(
        comfyui
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.starts_with("POST /free")),
        "ComfyUI's models were not freed"
    );
    // Checked first, then the other model unloaded, then confirmed gone.
    let requests = ollama.fake.requests.lock().unwrap().clone();
    let show = position(&requests, 0, |r| {
        r.starts_with("POST /api/show") && r.contains(CHAT)
    });
    let unload = position(&requests, show, |r| {
        r.starts_with("POST /api/generate") && r.contains("\"keep_alive\":0") && r.contains(OTHER)
    });
    position(&requests, unload, |r| r == "GET /api/ps");
    assert!(
        !requests
            .iter()
            .any(|r| r.contains("/api/generate") && r.contains(CHAT)),
        "the chosen model was unloaded"
    );
}

/// Ollama takes names that differ only in case for one model.
#[test]
fn a_model_named_in_another_case_is_not_unloaded() {
    let (runtime, ollama, _comfyui) = with_fakes(&["Tiny:Latest", OTHER], false);
    assert_eq!(runtime.ollama.unload_others(Some("tiny")), Ok(()));
    assert_eq!(*ollama.loaded.lock().unwrap(), ["Tiny:Latest"]);
}

#[test]
fn cloud_models_and_models_without_details_are_refused_on_loopback() {
    for model in [
        "tiny:latest",
        "tiny",
        "listed:latest",
        "tiny:cloud",
        "tiny:cloud ",
        "missing:latest",
        "hollow:latest",
        "empty:latest",
        "blank:latest",
    ] {
        let (runtime, ollama, _comfyui) = with_fakes(&[OTHER], false);
        let answer = runtime.use_chat_model(model);
        assert!(
            matches!(answer, Err(RuntimeError::NotLocal(_))),
            "{model}: {answer:?}"
        );
        // A refused model changes nothing.
        assert_eq!(
            *ollama.loaded.lock().unwrap(),
            vec![OTHER.to_string()],
            "{model}"
        );
    }
}

#[test]
fn a_non_loopback_endpoint_is_reported_as_leaving_the_machine() {
    // status() runs omarchy.
    crate::test_wall::require();
    let runtime = runtime_at("http://192.0.2.7:11434", closed_port());
    let answer = runtime.use_chat_model(CHAT);
    assert!(
        matches!(&answer, Ok(ChatModel::LeavesMachine { endpoint }) if endpoint == "http://192.0.2.7:11434"),
        "{answer:?}"
    );
    let status = runtime.status();
    assert_eq!(
        status.ollama,
        Service::LeavesMachine {
            endpoint: "http://192.0.2.7:11434".into()
        }
    );
    assert!(matches!(status.loaded, Loaded::Unknown { .. }));
    // Nothing answers on this machine's own Ollama address.
    assert_eq!(runtime.before_image_job().map(drop), Ok(()));
}

#[test]
fn a_model_missing_from_the_catalog_is_refused_even_with_details() {
    let ollama = testing::serve(|_, path, _| match path {
        "/api/show" => (200, json!({"details": {"format": "gguf"}})),
        "/api/tags" => (200, json!({"models": [{"name": OTHER}]})),
        _ => (404, json!({"error": "not found"})),
    });
    let runtime = runtime_at(&format!("http://{}", ollama.addr), closed_port());
    let answer = runtime.use_chat_model(CHAT);
    assert!(
        matches!(&answer, Err(RuntimeError::NotLocal(m)) if m.contains("catalog")),
        "{answer:?}"
    );
}

#[test]
fn an_ollama_that_cannot_be_asked_is_named_as_the_cause() {
    let runtime = runtime_at(&format!("http://{}", closed_port()), closed_port());
    let answer = runtime.use_chat_model(CHAT);
    assert!(
        matches!(answer, Err(RuntimeError::NotRunning(_))),
        "{answer:?}"
    );

    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", silent.local_addr().unwrap());
    let mut runtime = runtime_at(&endpoint, closed_port());
    runtime.ollama =
        Ollama::new(runtime.config.ollama.clone()).with_limit(Duration::from_millis(200));
    let answer = runtime.use_chat_model(CHAT);
    assert!(
        matches!(answer, Err(RuntimeError::TimedOut(_))),
        "{answer:?}"
    );
}

#[test]
fn an_empty_or_quoted_address_is_the_local_ollama() {
    for text in ["", "\"\"", "\"127.0.0.1\""] {
        let ollama = testing::ollama(catalog(), &[CHAT], false);
        let mut config = config_at("", closed_port());
        config.ollama = Endpoint::parse(text, ollama.fake.addr.addr().port());
        let runtime = Runtime::new(config);
        assert_eq!(runtime.before_image_job().map(drop), Ok(()), "{text}");
        assert!(ollama.loaded.lock().unwrap().is_empty(), "{text}");
    }
}

#[test]
fn an_image_job_unloads_a_local_ollama_beside_a_remote_one() {
    let ollama = testing::ollama(catalog(), &[CHAT], false);
    let mut config = config_at("http://192.0.2.7:11434", closed_port());
    config.local_ollama = endpoint_at(ollama.fake.addr);
    let runtime = Runtime::new(config);
    assert_eq!(runtime.before_image_job().map(drop), Ok(()));
    assert!(ollama.loaded.lock().unwrap().is_empty());
}

#[test]
fn an_image_job_is_refused_when_ollama_may_be_this_machine() {
    for text in ["0.0.0.0", "http://0.0.0.0:11434", "127.0.0.1:notaport"] {
        let runtime = runtime_at(text, closed_port());
        let answer = runtime.before_image_job();
        assert!(
            matches!(answer, Err(RuntimeError::NotLocal(_))),
            "{text}: {answer:?}"
        );
    }
}

#[test]
fn a_chat_model_is_refused_while_comfyui_has_a_job() {
    let job = json!([0, "id", {}, {}, []]);
    for queue in [
        json!({"queue_running": [job], "queue_pending": []}),
        json!({"queue_running": [], "queue_pending": [job]}),
    ] {
        let ollama = testing::ollama(catalog(), &[OTHER], false);
        let comfyui = testing::comfyui_with(queue, false);
        let runtime = runtime_at(&format!("http://{}", ollama.fake.addr), comfyui.addr);
        let answer = runtime.use_chat_model(CHAT);
        assert!(matches!(answer, Err(RuntimeError::Busy(_))), "{answer:?}");
        assert_eq!(*comfyui.requests.lock().unwrap(), ["GET /queue"]);
        assert_eq!(*ollama.loaded.lock().unwrap(), [OTHER]);
    }
}

#[test]
fn a_chat_model_is_refused_when_comfyui_cannot_free_its_models() {
    let ollama = testing::ollama(catalog(), &[OTHER], false);
    let comfyui = testing::serve(|_, path, _| match path {
        "/queue" => (200, json!({"queue_running": [], "queue_pending": []})),
        _ => (500, json!({"error": "broken"})),
    });
    let runtime = runtime_at(&format!("http://{}", ollama.fake.addr), comfyui.addr);
    let answer = runtime.use_chat_model(CHAT);
    assert!(
        matches!(&answer, Err(RuntimeError::Protocol(m)) if m.contains("/free answered 500")),
        "{answer:?}"
    );
    assert_eq!(*ollama.loaded.lock().unwrap(), [OTHER]);
}

#[test]
fn an_image_job_waits_until_the_chat_model_gives_up_its_turn() {
    let (runtime, ollama, _comfyui) = with_fakes(&[CHAT], false);
    let chat = runtime.use_chat_model(CHAT).unwrap();
    std::thread::scope(|scope| {
        let (done, finished) = std::sync::mpsc::channel();
        let runtime = &runtime;
        scope.spawn(move || done.send(runtime.before_image_job().map(drop)));
        let early = finished.recv_timeout(Duration::from_millis(300));
        let still_loaded = ollama.loaded.lock().unwrap().clone();
        // Dropped before the asserts, or a failure would wait for ever.
        drop(chat);
        assert!(early.is_err(), "the image job didn't wait");
        assert_eq!(still_loaded, [CHAT]);
        assert_eq!(finished.recv_timeout(Duration::from_secs(10)), Ok(Ok(())));
    });
    assert!(ollama.loaded.lock().unwrap().is_empty());
}

#[test]
fn a_model_that_leaves_the_machine_waits_for_no_turn() {
    let runtime = runtime_at("http://192.0.2.7:11434", closed_port());
    let image_job = runtime.before_image_job().unwrap();
    std::thread::scope(|scope| {
        let (done, finished) = std::sync::mpsc::channel();
        let runtime = &runtime;
        scope.spawn(move || {
            let answer = runtime.use_chat_model(CHAT);
            done.send(matches!(answer, Ok(ChatModel::LeavesMachine { .. })))
        });
        let early = finished.recv_timeout(Duration::from_secs(5));
        // Dropped before the assert, or a failure would wait for ever.
        drop(image_job);
        assert_eq!(early, Ok(true), "it waited for the image job");
    });
}

#[test]
fn the_chat_model_is_unloaded_before_a_comfyui_job() {
    let (runtime, ollama, _comfyui) = with_fakes(&[CHAT], false);
    assert_eq!(runtime.before_image_job().map(drop), Ok(()));
    assert!(ollama.loaded.lock().unwrap().is_empty());
    let requests = ollama.fake.requests.lock().unwrap().clone();
    let unload = position(&requests, 0, |r| {
        r.starts_with("POST /api/generate") && r.contains("\"keep_alive\":0") && r.contains(CHAT)
    });
    position(&requests, unload, |r| r == "GET /api/ps");
}

#[test]
fn an_image_job_is_refused_while_the_chat_model_stays_loaded() {
    let (mut runtime, _ollama, _comfyui) = with_fakes(&[CHAT], true);
    runtime.ollama =
        Ollama::new(runtime.config.ollama.clone()).with_limit(Duration::from_millis(300));
    assert_eq!(
        runtime.before_image_job().map(drop),
        Err(RuntimeError::StillLoaded(vec![CHAT.to_string()]))
    );
}

#[test]
fn an_image_job_needs_nothing_unloaded_when_ollama_is_off() {
    let runtime = runtime_at(&format!("http://{}", closed_port()), closed_port());
    assert_eq!(runtime.before_image_job().map(drop), Ok(()));
}

#[test]
fn status_names_each_runtime_and_the_loaded_model() {
    // status() runs omarchy.
    crate::test_wall::require();
    let (runtime, _ollama, _comfyui) = with_fakes(&["tiny:latest"], false);
    let status = runtime.status();
    assert_eq!(
        status.ollama,
        Service::Running {
            version: "0.40.19".into(),
            started_by_rook: false
        }
    );
    let Loaded::Known { models } = &status.loaded else {
        panic!("{:?}", status.loaded);
    };
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].name, "tiny:latest");
    assert!(matches!(models[0].locality, Locality::Refused { .. }));
    assert_eq!(
        status.comfyui,
        Service::Running {
            version: "0.3.75".into(),
            started_by_rook: false
        }
    );
    assert_eq!(status.opencode, Service::NotRunning);
    assert!(matches!(
        status.omarchy_models,
        OmarchyModels::Unavailable { .. }
    ));

    let off = runtime_at(&format!("http://{}", closed_port()), closed_port());
    let status = off.status();
    assert_eq!(status.ollama, Service::NotRunning);
    assert_eq!(status.loaded, Loaded::Known { models: Vec::new() });
    assert_eq!(status.comfyui, Service::NotRunning);
}

#[test]
fn a_failed_question_about_loaded_models_is_reported_as_unknown() {
    // status() runs omarchy.
    crate::test_wall::require();
    let ollama = testing::serve(|_, path, _| match path {
        "/api/version" => (200, json!({"version": "0.40.19"})),
        _ => (500, json!({"error": "broken"})),
    });
    let runtime = runtime_at(&format!("http://{}", ollama.addr), closed_port());
    let status = runtime.status();
    assert!(matches!(status.ollama, Service::Running { .. }));
    assert!(
        matches!(&status.loaded, Loaded::Unknown { reason } if reason.contains("500")),
        "{:?}",
        status.loaded
    );
}

#[test]
fn a_loaded_model_that_cannot_be_checked_is_shown_as_refused() {
    // status() runs omarchy.
    crate::test_wall::require();
    let ollama = testing::serve(|_, path, _| match path {
        "/api/version" => (200, json!({"version": "0.40.19"})),
        "/api/ps" => (200, json!({"models": [{"name": CHAT}]})),
        _ => (500, json!({"error": "broken"})),
    });
    let runtime = runtime_at(&format!("http://{}", ollama.addr), closed_port());
    let Loaded::Known { models } = runtime.status().loaded else {
        panic!("the loaded models are known");
    };
    assert!(
        matches!(&models[0].locality, Locality::Refused { reason } if reason.contains("500")),
        "{models:?}"
    );
}

#[test]
fn rook_exiting_stops_its_children() {
    crate::test_wall::require();
    let mut config = config_at(&format!("http://{}", closed_port()), closed_port());
    config.comfyui = fake_program(free_port(), None, false);
    let app = tauri::test::mock_builder()
        .plugin(plugin(config))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let pid = Arc::new(Mutex::new(None));
    let gone_at_exit = Arc::new(Mutex::new(None));
    let (started, gone) = (Arc::clone(&pid), Arc::clone(&gone_at_exit));
    app.run_return(move |handle, event| match event {
        RunEvent::Ready => {
            let runtime = handle.state::<Arc<Runtime>>();
            assert_eq!(runtime.start_comfyui(), Ok(Started::Now));
            *started.lock().unwrap() = runtime.children.pid(Name::ComfyUi);
            // The last window closing ends the app.
            window.destroy().unwrap();
        }
        RunEvent::Exit => {
            // The runtime is still in Tauri's state here: only the exit hook
            // can have stopped the child.
            let child = started.lock().unwrap().expect("the child started");
            *gone.lock().unwrap() = Some(wait_gone(child));
        }
        _ => {}
    });
    assert_eq!(*gone_at_exit.lock().unwrap(), Some(true));
}

#[test]
fn a_model_is_refused_when_the_catalog_cannot_be_read() {
    for catalog in [
        (500, json!({"error": "broken"})),
        (200, json!({})),
        (
            200,
            json!({"models": [{"remote_host": "https://ollama.com"}]}),
        ),
    ] {
        let answer = catalog.clone();
        let ollama = testing::serve(move |_, path, _| match path {
            "/api/show" => (200, json!({"details": {"format": "gguf"}})),
            "/api/tags" => answer.clone(),
            _ => (404, json!({"error": "not found"})),
        });
        let runtime = runtime_at(&format!("http://{}", ollama.addr), closed_port());
        let answer = runtime.use_chat_model(CHAT);
        assert!(
            matches!(answer, Err(RuntimeError::Protocol(_))),
            "{catalog:?}: {answer:?}"
        );
    }
}

#[test]
fn a_loaded_model_without_a_name_is_an_error() {
    let ollama = testing::serve(|_, path, _| match path {
        "/api/ps" => (200, json!({"models": [{"size": 1}]})),
        _ => (404, json!({"error": "not found"})),
    });
    let runtime = runtime_at(&format!("http://{}", ollama.addr), closed_port());
    assert!(matches!(
        runtime.before_image_job(),
        Err(RuntimeError::Protocol(_))
    ));
}

#[test]
fn a_panic_with_the_turn_held_blocks_no_later_job() {
    let (runtime, ollama, _comfyui) = with_fakes(&[CHAT], false);
    std::thread::scope(|scope| {
        let holder = scope.spawn(|| {
            let _turn = runtime.turn();
            panic!("on purpose: with the turn held");
        });
        assert!(holder.join().is_err());
    });
    assert_eq!(runtime.before_image_job().map(drop), Ok(()));
    assert!(ollama.loaded.lock().unwrap().is_empty());
    let answer = runtime.use_chat_model(CHAT);
    assert!(matches!(answer, Ok(ChatModel::Ready(_))), "{answer:?}");
}
