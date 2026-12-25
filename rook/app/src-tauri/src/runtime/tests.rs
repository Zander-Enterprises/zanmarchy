//! The runtime against stand-ins for Ollama and ComfyUI on loopback.

use std::collections::BTreeMap;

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
    config
}

fn runtime_at(ollama: &str, comfyui: Loopback) -> Runtime {
    Runtime::new(config_at(ollama, comfyui))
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
