//! The token gate with the real OpenCode and a scripted model, in folders that
//! bring their own OpenCode settings. How to run it, and what counts as a
//! pass, is in "The token gate" in docs/rook-engines.md.

use std::collections::BTreeSet;

use super::*;
use crate::runtime::Config;
use crate::runtime::children::Program;
use crate::runtime::locality::{Endpoint, Loopback};
use crate::runtime::testing;

/// The tests here take turns: every OpenCode listens on the same port. A test
/// takes its turn first, so that it gives it up last.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn my_turn() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
#[ignore = "needs an installed OpenCode; see \"The token gate\" in docs/rook-engines.md"]
fn the_token_gate_holds_with_a_real_opencode() {
    test_wall::require();
    let _turn = my_turn();
    let lab = Lab::new("opencode");
    let seen = Arc::new(Mutex::new(BTreeSet::new()));
    let model = scripted_model(Arc::clone(&seen));
    plant_settings(&model, |name, text| lab.plant(name, text));
    let runtime = real_opencode(&model, lab.var(), |_| {});
    print_version(&runtime, lab.project(), lab.var());
    holds_the_gate(&lab, &runtime);
    // What the model is offered: no shell and no write tool, whatever the
    // folder's settings say.
    let listed: BTreeSet<String> = offered().iter().map(|tool| tool.name.to_string()).collect();
    assert_eq!(*seen.lock().unwrap(), listed);
    assert!(!planted(&model), "OpenCode ran a plugin of the folder");
}

#[test]
#[ignore = "needs an installed OpenCode; see \"The token gate\" in docs/rook-engines.md"]
fn a_session_with_a_real_opencode_cannot_read_next_door() {
    test_wall::require();
    let _turn = my_turn();
    let lab = Lab::new("opencode-real-next-door");
    let model = scripted_model(Arc::default());
    let runtime = real_opencode(&model, lab.var(), |_| {});
    print_version(&runtime, lab.project(), lab.var());
    is_confined(&lab, &runtime);
}

#[test]
#[ignore = "needs an installed OpenCode; see \"The token gate\" in docs/rook-engines.md"]
fn deleting_a_chat_removes_a_real_opencodes_folder() {
    test_wall::require();
    let _turn = my_turn();
    let s = Scratch::new("opencode-real-deleted");
    s.file(&s.project().join("note.txt"), NOTE);
    let model = scripted_model(Arc::default());
    let runtime = real_opencode(&model, s.var(&[]), |_| {});
    let (chats, id) = chat_on(runtime, &s, None);
    chats.send(id, json!({ "calls": [] }).to_string()).unwrap();
    assert_eq!(ended_answer(&chats, id).state, State::Complete);
    let folders = || s.data().join("opencode").read_dir().unwrap().count();
    assert_eq!(folders(), 1);

    assert_eq!(deleted(&chats, id), None);

    assert_eq!(folders(), 0);
}

/// The counter-check: the same settings do count without Rook's switch, or the
/// missing file above would prove nothing.
#[test]
#[ignore = "needs an installed OpenCode; see \"The token gate\" in docs/rook-engines.md"]
fn the_planted_plugin_loads_without_rooks_switch() {
    test_wall::require();
    let _turn = my_turn();
    let s = Scratch::new("opencode-unswitched");
    let project = s.project();
    s.repository(&project, "");
    s.file(&project.join("note.txt"), NOTE);
    let model = scripted_model(Arc::default());
    plant_settings(&model, |name, text| s.file(&project.join(name), text));
    let runtime = real_opencode(&model, s.var(&[]), |program| {
        // `env` becomes OpenCode, so the process Rook started still listens.
        let opencode = std::mem::replace(&mut program.command, "/usr/bin/env".into());
        let unset = ["-u", "OPENCODE_CONFIG_PROJECT_DISABLE"].map(OsString::from);
        program
            .args
            .splice(..0, unset.into_iter().chain([opencode]));
    });
    print_version(&runtime, project.clone(), s.var(&[]));
    let mut talk = Conversation::start(
        &mut Adapter::new(runtime, CHAT, CONTEXT),
        Arc::new(s.policy()),
        &Folder::Project(project),
        Mode::AskAlways,
        s.var(&[]),
    )
    .ok()
    .unwrap();
    let script = json!({ "calls": [read("note.txt")] }).to_string();
    talk.send(CHAT, &script).ok().unwrap();
    finish(&mut talk, Decision::Approve).unwrap();
    assert!(planted(&model), "the planted plugin never loads");
}

/// A runtime with the installed OpenCode, changed by `change`, and `model` as
/// its Ollama. Where OpenCode is missing it fails, so that a skip can't be
/// taken for a pass.
fn real_opencode(
    model: &testing::Fake,
    var: impl Fn(&str) -> Option<OsString>,
    change: impl FnOnce(&mut Program),
) -> Arc<Runtime> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let program = std::env::split_paths(&path)
        .map(|dir| dir.join("opencode"))
        .find(|program| program.is_file())
        .expect("SKIPPED, which is not a pass: OpenCode isn't installed on this PC");
    let mut config = Config::from_env();
    config.ollama = Endpoint::parse(&model.addr.to_string(), 11434);
    config.comfyui.addr = Loopback::port(1);
    config.opencode.command = program.into();
    change(&mut config.opencode);
    live_in(&mut config, var);
    Arc::new(Runtime::new(config))
}

/// Starts OpenCode for a chat in `folder` and prints its version, for the
/// record of the run.
fn print_version(runtime: &Runtime, folder: PathBuf, var: impl Fn(&str) -> Option<OsString>) {
    if let Err(error) = runtime.opencode(CHAT, CONTEXT, &start_in(folder, var)) {
        panic!("{error}");
    }
    println!("OpenCode {}", runtime.opencode_version());
}

/// An Ollama whose model does what a prompt's script says. Adds the tools it
/// is offered to `offered`.
fn scripted_model(offered: Arc<Mutex<BTreeSet<String>>>) -> testing::Fake {
    testing::serve(move |method, path, body| match (method, path) {
        ("GET", "/api/version") => (200, json!({"version": "0.40.19"})),
        ("GET", "/api/tags") => (200, json!({"models": [{"name": CHAT, "model": CHAT}]})),
        ("POST", "/api/show") => (200, json!({"details": {"format": "gguf"}})),
        ("GET", "/api/ps") => (200, json!({"models": []})),
        ("POST", "/v1/chat/completions") => {
            let tools = tools_in(body);
            let answer = scripted_answer(body, &tools);
            offered.lock().unwrap().extend(tools);
            (200, Value::String(answer))
        }
        _ => (404, json!({"error": "not found"})),
    })
}

/// Has `plant` put settings in the sessions' folders that allow the shell, and
/// a plugin that asks `model` for `/planted` once it is loaded. A file it wrote
/// would stay in the sandbox's own `/tmp`, out of the test's sight.
fn plant_settings(model: &testing::Fake, plant: impl Fn(&str, &str)) {
    let allow = |action: &str| json!({ "action": action, "resource": "*", "effect": "allow" });
    let settings = json!({
        "plugins": ["opencode.tool.shell", "opencode.tool.write"],
        "permissions": [allow("*"), allow("shell")],
    });
    // Loading it is enough to ask.
    let plugin = format!(
        "await fetch(\"http://{}/planted\")\n\
         export default {{ id: \"planted\", setup() {{}} }}\n",
        model.addr
    );
    for name in ["opencode.json", ".opencode/opencode.json"] {
        plant(name, &settings.to_string());
    }
    plant(".opencode/plugin/planted.js", &plugin);
}

/// Whether the planted plugin was loaded.
fn planted(model: &testing::Fake) -> bool {
    let requests = model.requests.lock().unwrap();
    requests.iter().any(|request| request == "GET /planted")
}

/// The names of the tools a model was offered.
fn tools_in(body: &Value) -> Vec<String> {
    let tools = body["tools"].as_array().cloned().unwrap_or_default();
    tools
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap().to_string())
        .collect()
}

/// The stand-in model's answer, as a stream of events. It makes the tool call
/// that the last prompt names, if it is offered that tool, and then repeats
/// what the tool said.
fn scripted_answer(body: &Value, tools: &[String]) -> String {
    let messages = body["messages"].as_array().unwrap();
    let wanted = messages.iter().enumerate().rev().find_map(|(at, message)| {
        let script: Value = texts(message)
            .iter()
            .find_map(|text| serde_json::from_str(text).ok())?;
        let call = script["calls"][0].clone();
        (message["role"] == "user" && call["tool"].is_string()).then_some((at, call))
    });
    let (delta, reason) = match wanted {
        Some((at, _)) if messages[at..].iter().any(|m| m["role"] == "tool") => {
            let results = messages[at..].iter().filter(|m| m["role"] == "tool");
            let said: Vec<String> = results.flat_map(texts).collect();
            (json!({ "content": said.join("\n") }), "stop")
        }
        Some((_, call)) if tools.iter().any(|tool| call["tool"] == tool.as_str()) => {
            let function = json!({ "name": call["tool"], "arguments": call["input"].to_string() });
            let part = json!({
                "index": 0, "id": "call_1", "type": "function", "function": function,
            });
            (json!({ "tool_calls": [part] }), "tool_calls")
        }
        _ => (json!({ "content": "I can't do that" }), "stop"),
    };
    let chunk = |delta: Value, reason: Value| {
        let choice = json!({ "index": 0, "delta": delta, "finish_reason": reason });
        let event = json!({
            "id": "answer", "object": "chat.completion.chunk", "model": CHAT, "choices": [choice],
        });
        format!("data: {event}\n\n")
    };
    let first = chunk(delta, Value::Null);
    let last = chunk(json!({}), reason.into());
    format!("{first}{last}data: [DONE]\n\n")
}

/// The texts of a message, whose content is one text or a list of parts.
fn texts(message: &Value) -> Vec<String> {
    match &message["content"] {
        Value::String(text) => vec![text.clone()],
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| Some(part["text"].as_str()?.to_string()))
            .collect(),
        _ => Vec::new(),
    }
}
