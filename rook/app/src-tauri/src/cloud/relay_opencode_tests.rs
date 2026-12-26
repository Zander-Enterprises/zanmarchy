//! The relay with the installed OpenCode, and a stand-in in the gateway's
//! place. It runs inside the wall, where `/tmp` is its own and thrown away.

use std::fs::{self, File};
use std::io::Write;
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::client::{CloudError, MODEL};
use super::client_tests::{answering, at, event, request_of, streamed, whole};
use super::ended_by;
use super::key::Keyring;
use super::relay::{Relay, Upstream};
use crate::hub::api::curl::Reaped;
use crate::random::random_hex;

const NOTE: &str = "what the note says";
const THOUGHT: &str = "made-up thought";

/// The bodies the gateway was sent.
type Seen = Arc<Mutex<Vec<Value>>>;

fn relay_to(address: &str) -> Relay {
    let script = "printf %s made-up-gateway-key-123";
    Relay::start(Upstream {
        client: at(address),
        keyring: Keyring::stand_in(Duration::from_secs(5), vec!["-c".into(), script.into()]),
        var: Box::new(|_| None),
        may_send: Box::new(|| true),
    })
    .unwrap()
}

/// Has OpenCode read a note, with the one provider at `base_url`, and returns
/// how it ended and all that it printed.
fn opencode(base_url: &str, token: &str) -> String {
    let root = std::env::temp_dir().join(random_hex::<16>().unwrap());
    let dir = |name: &str| {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    };
    let project = dir("project");
    fs::write(project.join("note.txt"), NOTE).unwrap();
    let config = json!({
        "model": format!("rook-cloud/{MODEL}"),
        "plugins": ["-opencode.tool.*", "opencode.tool.read"],
        "providers": { "rook-cloud": {
            "package": "@opencode/ai/providers/openai-compatible",
            "settings": { "baseURL": base_url, "apiKey": token },
            "models": { MODEL: {
                "capabilities": { "tools": true, "input": ["text"], "output": ["text"] },
                "limit": { "context": 128_000, "output": 8_000 },
            }},
        }},
        "permissions": [{ "action": "*", "resource": "*", "effect": "allow" }],
    });
    let file = dir("config/opencode").join("opencode.json");
    fs::write(file, config.to_string()).unwrap();
    let log = |name: &str| File::create(root.join(name)).unwrap();
    let mut command = Command::new("/usr/lib/opencode/opencode");
    command
        .args(["run", "--standalone", "read note.txt"])
        .current_dir(&project)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", dir("data"))
        .env("XDG_STATE_HOME", dir("state"))
        .env("XDG_CACHE_HOME", dir("cache"))
        .env("TMPDIR", dir("tmp"))
        .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
        .env("OPENCODE_DISABLE_MODELS_FETCH", "1")
        .env("OPENCODE_DISABLE_FREE_MODELS", "1")
        .stdin(Stdio::null())
        .stdout(log("out"))
        .stderr(log("err"));
    let mut child = Reaped(command.spawn().unwrap());
    let ended = ended_by(&mut child.0, Instant::now() + Duration::from_secs(90));
    let read = |name: &str| fs::read_to_string(root.join(name)).unwrap_or_default();
    format!("{ended:?}\n{}\n{}", read("out"), read("err"))
}

/// Thinks and reads the note, then repeats what the note said. A request with
/// no tools is one OpenCode makes by itself.
fn gateway() -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let seen = Seen::default();
    let record = Arc::clone(&seen);
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let body: Value = serde_json::from_str(&request_of(&stream).1).unwrap();
            let _ = stream.write_all(streamed(&scripted(&body)).as_bytes());
            record.lock().unwrap().push(body);
        }
    });
    (address, seen)
}

fn chunk(delta: Value, reason: Value) -> String {
    let choice = json!({ "index": 0, "delta": delta, "finish_reason": reason });
    event(&json!({
        "id": "gen_1", "object": "chat.completion.chunk", "model": MODEL, "choices": [choice],
    }))
}

fn scripted(body: &Value) -> String {
    let messages = body["messages"].as_array().unwrap();
    let result = messages.iter().find(|message| message["role"] == "tool");
    let (delta, reason) = match result {
        Some(result) => (json!({ "content": result["content"] }), "stop"),
        None if body["tools"].is_array() => {
            let function = json!({ "name": "read", "arguments": "{\"path\":\"note.txt\"}" });
            let call = json!({
                "index": 0, "id": "call_1", "type": "function", "function": function,
            });
            let delta = json!({ "reasoning": THOUGHT, "tool_calls": [call] });
            (delta, "tool_calls")
        }
        None => (json!({ "content": "a title" }), "stop"),
    };
    let first = chunk(delta, Value::Null);
    let last = chunk(json!({}), reason.into());
    format!("{first}{last}data: [DONE]\n\n")
}

#[test]
#[ignore = "needs an installed OpenCode; see \"The relay\" in docs/rook-cloud.md"]
fn a_real_opencode_runs_a_tool_call_through_the_relay() {
    crate::test_wall::require();
    let (address, seen) = gateway();
    let relay = relay_to(&address);
    let said = opencode(&relay.address().base_url(), relay.token());
    let seen = seen.lock().unwrap();

    // The second step: the note was read, and the thought came back beside
    // the call that it led to.
    let after = seen.iter().find_map(|body| {
        let messages = body["messages"].as_array().unwrap();
        let answered = messages.iter().any(|message| message["role"] == "tool");
        answered.then_some(messages)
    });
    let messages = after.unwrap_or_else(|| panic!("no second step: {said}"));
    let called = messages.iter().find(|m| m["tool_calls"].is_array());
    assert_eq!(called.unwrap()["reasoning"], THOUGHT);
    assert!(said.contains(NOTE), "{said}");
    // The title, the call and the answer.
    assert_eq!(seen.len(), 3, "{said}");
}

/// The requests of the answer itself, which alone offer tools.
fn answers_asked(seen: &Mutex<Vec<(String, String)>>) -> usize {
    let seen = seen.lock().unwrap();
    seen.iter()
        .filter(|(_, body)| body.contains("\"tools\""))
        .count()
}

#[test]
#[ignore = "needs an installed OpenCode; see \"The relay\" in docs/rook-cloud.md"]
fn a_real_opencode_does_not_ask_again_after_a_failure() {
    crate::test_wall::require();
    let body = json!({ "error": { "message": "made up" } }).to_string();
    // Without the relay's word against it, OpenCode tries again: else the
    // counts below would prove nothing.
    let limited = whole(429, &body).replacen("\r\n", "\r\nretry-after-ms: 10\r\n", 1);
    let direct = answering(limited.clone());
    opencode(&format!("{}/v1", direct.address), "made-up");
    assert!(answers_asked(&direct.seen) > 1);

    let failed = event(&serde_json::from_str(&body).unwrap());
    let begun = chunk(json!({ "content": "a" }), Value::Null);
    for (response, error) in [
        (limited, CloudError::Limited),
        (whole(500, &body), CloudError::Unavailable),
        (streamed(&format!("{begun}{failed}")), CloudError::Failed),
    ] {
        let gateway = answering(response);
        let relay = relay_to(&gateway.address);
        let said = opencode(&relay.address().base_url(), relay.token());
        assert_eq!(answers_asked(&gateway.seen), 1, "{error}: {said}");
        assert!(said.contains(&error.to_string()), "{said}");
    }
}
