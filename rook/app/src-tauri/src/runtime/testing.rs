//! What the runtime's tests share: stand-ins for Ollama, ComfyUI and the
//! child programs on loopback, and helpers for temporary files and PIDs.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::children::Program;
use super::locality::Loopback;

const TICK: Duration = Duration::from_millis(20);

/// One stand-in server: a handler from (method, path, body) to (status,
/// body), and the requests seen, as "METHOD path body".
pub struct Fake {
    pub addr: Loopback,
    pub requests: Arc<Mutex<Vec<String>>>,
}

pub fn serve<H>(handler: H) -> Fake
where
    H: Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = Loopback::new(listener.local_addr().unwrap()).unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            answer(stream, &handler, &seen);
        }
    });
    Fake { addr, requests }
}

fn answer<H>(stream: TcpStream, handler: &H, seen: &Mutex<Vec<String>>)
where
    H: Fn(&str, &str, &Value) -> (u16, Value),
{
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut words = line.split_whitespace();
    let method = words.next().unwrap_or_default().to_string();
    let path = words.next().unwrap_or_default().to_string();
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        if header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    seen.lock().unwrap().push(match &body {
        Value::Null => format!("{method} {path}"),
        body => format!("{method} {path} {body}"),
    });
    let (status, reply) = handler(&method, &path, &body);
    // Null stands for an empty body, and a text for a stream of events.
    let (kind, reply) = match reply {
        Value::Null => ("application/json", String::new()),
        Value::String(events) => ("text/event-stream", events),
        reply => ("application/json", reply.to_string()),
    };
    // Chunked, as Go's server sends a larger answer, so both ways are read.
    let response = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nTransfer-Encoding: chunked\r\n\
         Connection: close\r\n\r\n{}0\r\n\r\n",
        chunk(&reply)
    );
    let _ = reader.into_inner().write_all(response.as_bytes());
}

fn chunk(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    format!("{:x}\r\n{text}\r\n", text.len())
}

/// An Ollama stand-in with a catalog of models and a set of loaded ones.
/// With `stuck`, unloading does nothing.
pub struct FakeOllama {
    pub fake: Fake,
    pub loaded: Arc<Mutex<Vec<String>>>,
}

pub fn ollama(catalog: BTreeMap<String, Value>, loaded: &[&str], stuck: bool) -> FakeOllama {
    let loaded = Arc::new(Mutex::new(
        loaded.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
    ));
    let state = Arc::clone(&loaded);
    let fake = serve(move |method, path, body| match (method, path) {
        ("GET", "/api/version") => (200, json!({"version": "0.40.19"})),
        ("GET", "/api/tags") => {
            let models: Vec<Value> = catalog
                .iter()
                .map(|(name, extra)| {
                    let mut entry = json!({"name": name, "model": name});
                    if let Some(remote) = extra.get("catalog") {
                        entry
                            .as_object_mut()
                            .unwrap()
                            .extend(remote.as_object().unwrap().clone());
                    }
                    entry
                })
                .collect();
            (200, json!({ "models": models }))
        }
        ("POST", "/api/show") => match catalog.get(body["model"].as_str().unwrap_or_default()) {
            Some(extra) => (
                200,
                extra
                    .get("show")
                    .cloned()
                    .unwrap_or(json!({"details": {"format": "gguf"}})),
            ),
            None => (404, json!({"error": "model not found"})),
        },
        ("GET", "/api/ps") => {
            let models: Vec<Value> = state
                .lock()
                .unwrap()
                .iter()
                .map(|name| json!({"name": name, "model": name}))
                .collect();
            (200, json!({ "models": models }))
        }
        ("POST", "/api/generate") if body["keep_alive"] == json!(0) => {
            if !stuck {
                let name = body["model"].as_str().unwrap_or_default();
                state.lock().unwrap().retain(|loaded| loaded != name);
            }
            (200, json!({"done": true, "done_reason": "unload"}))
        }
        _ => (404, json!({"error": "not found"})),
    });
    FakeOllama { fake, loaded }
}

/// An idle ComfyUI stand-in with a model loaded.
pub fn comfyui() -> Fake {
    comfyui_with(json!({"queue_running": [], "queue_pending": []}), false)
}

/// A ComfyUI stand-in with a model loaded and `queue` as its jobs. Like the
/// real one it answers `/free` first and releases the memory later: the first
/// `/system_stats` after it still shows the model. With `stuck`, all do.
pub fn comfyui_with(queue: Value, stuck: bool) -> Fake {
    // Zero before `/free`, then one more for each `/system_stats`.
    let since_free = AtomicUsize::new(0);
    serve(move |method, path, _| match (method, path) {
        ("GET", "/system_stats") => {
            let seen = since_free.load(Ordering::SeqCst);
            if seen > 0 {
                since_free.store(seen + 1, Ordering::SeqCst);
            }
            let held: u64 = if stuck || seen < 2 { 4 << 30 } else { 0 };
            (
                200,
                json!({
                    "system": {"comfyui_version": "0.3.75"},
                    "devices": [{"type": "cuda", "torch_vram_total": held}],
                }),
            )
        }
        ("GET", "/queue") => (200, queue.clone()),
        ("POST", "/free") => {
            since_free.store(1, Ordering::SeqCst);
            (200, Value::Null)
        }
        _ => (404, json!({"error": "not found"})),
    })
}

/// A loopback address nothing listens on: each call gets an address of its
/// own in 127.66.0.0/16, which nothing else in these tests uses. It is never
/// bound here to try it, since a child another test forks at that moment
/// would hold the listener open and answer for the program under test.
pub fn free_port() -> Loopback {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let n = COUNT.fetch_add(1, Ordering::SeqCst);
    let ip = std::net::Ipv4Addr::new(127, 66, (n / 250) as u8, (n % 250 + 1) as u8);
    Loopback::new((ip, 4096).into()).unwrap()
}

/// A path under the temp folder for this test, removed before use.
pub fn temp_file(name: &str) -> PathBuf {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let n = COUNT.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!("rook-runtime-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

/// Waits for a PID to be written to `path`.
pub fn read_pid(path: &PathBuf) -> u32 {
    let start = Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse()
        {
            return pid;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{path:?} never appeared"
        );
        std::thread::sleep(TICK);
    }
}

/// Whether a process is gone: no longer listed, or a zombie waiting to be
/// reaped by someone else. Reads `/proc` only.
pub fn is_gone(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return true;
    };
    let state = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.trim().chars().next());
    matches!(state, Some('Z' | 'X') | None)
}

/// Waits up to five seconds for `pid` to be gone.
pub fn wait_gone(pid: u32) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if is_gone(pid) {
            return true;
        }
        std::thread::sleep(TICK);
    }
    false
}

/// This test program, run as `fake_server` below: it listens on `addr` like
/// OpenCode or ComfyUI. With `grandchild`, a shell starts a `sleep` beside
/// it first and records the sleep's PID there.
pub fn fake_program(addr: Loopback, grandchild: Option<&PathBuf>, ignore_term: bool) -> Program {
    let exe = std::env::current_exe().unwrap();
    let mut env = vec![("ROOK_FAKE_ADDR".into(), addr.to_string().into())];
    if ignore_term {
        env.push(("ROOK_FAKE_IGNORE_TERM".into(), "1".into()));
    }
    let test = "runtime::testing::fake_server";
    let (command, args): (OsString, Vec<OsString>) = match grandchild {
        None => (
            exe.into(),
            vec!["--ignored".into(), "--exact".into(), test.into()],
        ),
        Some(pid_file) => (
            "/bin/sh".into(),
            vec![
                "-c".into(),
                "sleep 300 & echo $! > \"$1\"; exec \"$2\" --ignored --exact \"$3\"".into(),
                "sh".into(),
                pid_file.into(),
                exe.into(),
                test.into(),
            ],
        ),
    };
    Program {
        command,
        args,
        dir: None,
        env,
        clear_env: false,
        addr,
        ready_within: Duration::from_secs(20),
    }
}

/// Not a test: the stand-in server `fake_program` starts. Does nothing when
/// run by hand.
#[test]
#[ignore]
fn fake_server() {
    let Ok(addr) = std::env::var("ROOK_FAKE_ADDR") else {
        return;
    };
    if std::env::var_os("ROOK_FAKE_IGNORE_TERM").is_some() {
        // SAFETY: ignoring a signal touches no memory.
        unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
    }
    let listener = TcpListener::bind(addr).unwrap();
    for connection in listener.incoming() {
        drop(connection);
    }
}
