//! What the runtime's tests share: stand-ins for Ollama, ComfyUI and the
//! child programs on loopback, and helpers for temporary files and PIDs.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::children::Program;
use super::context::Machine;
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
    serve_on(0, handler)
}

/// The same on `port`; 0 takes a free one.
pub fn serve_on<H>(port: u16, handler: H) -> Fake
where
    H: Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync + 'static,
{
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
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
    // Zero stands for a server that hangs up without an answer.
    if status == 0 {
        return;
    }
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

/// The bytes of every model's files in the stand-in Ollama.
const MODEL_BYTES: u64 = 4 << 30;
/// What a loaded one takes beyond them for each token of context: 4 GiB at
/// 131,072.
const TOKEN_BYTES: u64 = 32 << 10;

/// The stand-in Ollama's graphics card and faults, in tokens of context.
pub struct Card {
    /// The most that lands wholly on the card.
    pub fits: u32,
    /// The most tokens all loaded models hold together. For a load over it the
    /// others are unloaded, as the real one does with models no one uses.
    pub shared: u32,
    /// The one model that never lands wholly on the card.
    pub spills: Option<String>,
    /// What a loaded model takes beyond its files and its context.
    pub beside: u64,
    /// A load with more than this fails.
    pub loads: u32,
    /// Every load is answered with this status instead.
    pub load_answers: Option<u16>,
    /// Every `/api/create` is answered with this status, and makes nothing.
    pub create_answers: Option<u16>,
    /// The context `/api/ps` reports instead of what was asked.
    pub reports: Option<u32>,
    /// After this many loads, `fits` becomes the second number.
    pub shrinks: Option<(usize, u32)>,
    /// From the load after this many on, it hangs up on every request.
    pub stops_after: Option<usize>,
    /// Entries made come out as ones served by another machine.
    pub makes_remote: bool,
    /// What `/api/ps` says instead under one of its names. Null leaves the
    /// name out, as an old Ollama does with the context.
    pub ps_says: Option<(&'static str, Value)>,
    /// What `/api/version` says instead of the usual.
    pub version: Option<&'static str>,
    /// A load succeeds, and the model is not loaded afterwards.
    pub forgets: bool,
    /// Called while a load is being answered.
    pub on_load: Option<Box<dyn Fn() + Send>>,
}

impl Default for Card {
    fn default() -> Card {
        Card {
            fits: u32::MAX,
            shared: u32::MAX,
            spills: None,
            beside: 0,
            loads: u32::MAX,
            load_answers: None,
            create_answers: None,
            reports: None,
            shrinks: None,
            stops_after: None,
            makes_remote: false,
            ps_says: None,
            version: None,
            forgets: false,
            on_load: None,
        }
    }
}

/// An Ollama stand-in with a catalog of models and a set of loaded ones.
/// With `stuck`, unloading does nothing.
pub struct FakeOllama {
    pub fake: Fake,
    pub loaded: Arc<Mutex<Vec<String>>>,
    pub card: Arc<Mutex<Card>>,
    pub catalog: Arc<Mutex<BTreeMap<String, Value>>>,
    pub tries: Tries,
}

/// The context of each load, and whether it landed wholly on the card.
pub type Tries = Arc<Mutex<Vec<(u32, bool)>>>;

impl FakeOllama {
    /// Has `model` take at most `tokens`.
    pub fn set_most(&self, model: &str, tokens: u32) {
        let mut catalog = self.catalog.lock().unwrap();
        let entry = catalog.get_mut(model).unwrap();
        entry["show"]["model_info"] = model_info(tokens);
    }
}

pub fn ollama(catalog: BTreeMap<String, Value>, loaded: &[&str], stuck: bool) -> FakeOllama {
    let stand = Stand::new(catalog, loaded, stuck);
    let (loaded, card, catalog, tries) = (
        Arc::clone(&stand.loaded),
        Arc::clone(&stand.card),
        Arc::clone(&stand.catalog),
        Arc::clone(&stand.tries),
    );
    let fake = serve(move |method, path, body| stand.answer(method, path, body));
    FakeOllama {
        fake,
        loaded,
        card,
        catalog,
        tries,
    }
}

/// What `/api/show` says about a model that takes `most` tokens. The second
/// length is of another part, as of a vision model.
pub fn model_info(most: u32) -> Value {
    json!({
        "general.architecture": "qwen35",
        "clip.context_length": 77,
        "qwen35.context_length": most,
    })
}

/// The state behind the stand-in Ollama's API.
pub struct Stand {
    catalog: Arc<Mutex<BTreeMap<String, Value>>>,
    loaded: Arc<Mutex<Vec<String>>>,
    card: Arc<Mutex<Card>>,
    /// For each loaded model, its context and whether it is wholly on the card.
    placed: Mutex<BTreeMap<String, (u32, bool)>>,
    loads: AtomicUsize,
    tries: Tries,
    stopped: AtomicBool,
    stuck: bool,
}

impl Stand {
    pub fn new(catalog: BTreeMap<String, Value>, loaded: &[&str], stuck: bool) -> Stand {
        let loaded = loaded.iter().map(|s| s.to_string()).collect();
        Stand {
            catalog: Arc::new(Mutex::new(catalog)),
            loaded: Arc::new(Mutex::new(loaded)),
            card: Arc::default(),
            placed: Mutex::default(),
            loads: AtomicUsize::new(0),
            tries: Tries::default(),
            stopped: AtomicBool::new(false),
            stuck,
        }
    }

    pub fn answer(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        if self.stopped.load(Ordering::SeqCst) {
            return (0, Value::Null);
        }
        let name = body["model"].as_str().unwrap_or_default();
        match (method, path) {
            ("GET", "/api/version") => {
                let version = self.card.lock().unwrap().version.unwrap_or("0.40.19");
                (200, json!({"version": version}))
            }
            ("GET", "/api/tags") => (200, self.tags()),
            ("GET", "/api/ps") => (200, self.ps()),
            ("POST", "/api/show") => self.show(name),
            ("POST", "/api/create") => self.create(name, body),
            ("POST", "/api/generate") if body["keep_alive"] == json!(0) => self.unload(name),
            ("POST", "/api/generate") if body["prompt"].is_null() => self.load(name),
            _ => (404, json!({"error": "not found"})),
        }
    }

    fn tags(&self) -> Value {
        let catalog = self.catalog.lock().unwrap();
        let models: Vec<Value> = catalog
            .iter()
            .map(|(name, extra)| {
                let digest = format!("sha256:{name}");
                let mut entry =
                    json!({"name": name, "model": name, "size": MODEL_BYTES, "digest": digest});
                if let Some(remote) = extra.get("catalog") {
                    entry
                        .as_object_mut()
                        .unwrap()
                        .extend(remote.as_object().unwrap().clone());
                }
                entry
            })
            .collect();
        json!({ "models": models })
    }

    fn show(&self, name: &str) -> (u16, Value) {
        let catalog = self.catalog.lock().unwrap();
        // As the real one, which tells names apart without their case.
        let found = catalog.iter().find(|(n, _)| n.eq_ignore_ascii_case(name));
        let Some((_, extra)) = found else {
            return (404, json!({"error": "model not found"}));
        };
        if extra["is_damaged"] == json!(true) {
            return (500, json!({"error": "unable to load model"}));
        }
        let mut show = extra
            .get("show")
            .cloned()
            .unwrap_or(json!({"details": {"format": "gguf"}}));
        if let Some(fields) = show.as_object_mut() {
            fields.entry("model_info").or_insert(model_info(16_384));
        }
        (200, show)
    }

    fn ps(&self) -> Value {
        // Copied, so that no other lock is taken while it is held.
        let catalog = self.catalog.lock().unwrap().clone();
        let card = self.card.lock().unwrap();
        let placed = self.placed.lock().unwrap();
        let models: Vec<Value> = self
            .loaded
            .lock()
            .unwrap()
            .iter()
            .map(|name| {
                let (context, whole) = placed.get(name).copied().unwrap_or((4096, true));
                // As `/api/tags` says for this entry's files.
                let files = catalog
                    .get(name)
                    .and_then(|extra| extra["catalog"]["size"].as_u64())
                    .unwrap_or(MODEL_BYTES);
                let size = files + u64::from(context) * TOKEN_BYTES + card.beside;
                let on_card = match whole {
                    true => size,
                    false if card.fits == 0 => 0,
                    false => size / 4 * 3,
                };
                let mut entry = json!({
                    "name": name, "model": name, "size": size, "size_vram": on_card,
                    "context_length": card.reports.unwrap_or(context),
                });
                if let Some((key, said)) = &card.ps_says {
                    entry[*key] = said.clone();
                    if said.is_null() {
                        entry.as_object_mut().unwrap().remove(*key);
                    }
                }
                entry
            })
            .collect();
        json!({ "models": models })
    }

    /// The real one would download a `from` it doesn't have.
    fn create(&self, name: &str, body: &Value) -> (u16, Value) {
        if let Some(status) = self.card.lock().unwrap().create_answers {
            return (status, json!({"error": "could not create"}));
        }
        let mut catalog = self.catalog.lock().unwrap();
        let Some(mut entry) = catalog
            .get(body["from"].as_str().unwrap_or_default())
            .cloned()
        else {
            return (404, json!({"error": "model not found"}));
        };
        if entry.get("show").is_none() {
            entry["show"] = json!({"details": {"format": "gguf"}});
        }
        // A new licence is added to the model's own.
        let own = entry["show"]["license"].as_str().unwrap_or("A licence");
        let license = format!("{own}\n{}", body["license"].as_str().unwrap_or_default());
        entry["show"]["license"] = license.into();
        entry["num_ctx"] = body["parameters"]["num_ctx"].clone();
        if self.card.lock().unwrap().makes_remote {
            entry["catalog"] = json!({"remote_model": "far:120b"});
        }
        catalog.insert(name.to_string(), entry);
        (200, json!({"status": "success"}))
    }

    fn load(&self, name: &str) -> (u16, Value) {
        let catalog = self.catalog.lock().unwrap();
        let Some(entry) = catalog.get(name) else {
            return (404, json!({"error": "model not found"}));
        };
        let context = entry["num_ctx"].as_u64().map_or(4096, |n| n as u32);
        let mut card = self.card.lock().unwrap();
        if let Some(on_load) = &card.on_load {
            on_load();
        }
        let done = self.loads.fetch_add(1, Ordering::SeqCst);
        if card.stops_after.is_some_and(|after| done >= after) {
            self.stopped.store(true, Ordering::SeqCst);
            return (0, Value::Null);
        }
        if let Some((_, fits)) = card.shrinks.filter(|(after, _)| done >= *after) {
            card.fits = fits;
        }
        if let Some(status) = card.load_answers {
            return (status, json!({"error": "server busy"}));
        }
        let fits = context <= card.fits && context <= card.loads;
        self.tries.lock().unwrap().push((context, fits));
        if context > card.loads {
            return (500, json!({"error": "model requires more memory"}));
        }
        if card.forgets {
            return (200, json!({"done": true, "done_reason": "load"}));
        }
        let whole = context <= card.fits && card.spills.as_deref() != Some(name);
        let mut placed = self.placed.lock().unwrap();
        placed.insert(name.to_string(), (context, whole));
        let mut loaded = self.loaded.lock().unwrap();
        let others = loaded.iter().filter(|one| *one != name);
        let held: u32 = others.filter_map(|one| placed.get(one)).map(|p| p.0).sum();
        if held.saturating_add(context) > card.shared {
            loaded.retain(|one| one == name);
        }
        if !loaded.iter().any(|one| one == name) {
            loaded.push(name.to_string());
        }
        (200, json!({"done": true, "done_reason": "load"}))
    }

    fn unload(&self, name: &str) -> (u16, Value) {
        if !self.stuck {
            self.loaded.lock().unwrap().retain(|loaded| loaded != name);
        }
        (200, json!({"done": true, "done_reason": "unload"}))
    }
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

/// A stand-in for /proc/meminfo, with `free` bytes of memory available.
pub fn meminfo(free: u64) -> PathBuf {
    let path = temp_file("meminfo");
    set_free_memory(&path, free);
    path
}

pub fn set_free_memory(meminfo: &Path, free: u64) {
    let text = format!("MemTotal: 1 kB\nMemAvailable:   {} kB\n", free >> 10);
    std::fs::write(meminfo, text).unwrap();
}

/// A stand-in PC: an empty root and no `nvidia-smi`.
pub(crate) fn machine() -> Machine {
    Machine::new(temp_file("root"), Vec::new(), |_| None)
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
    // With this set it is an Ollama with no model, else it only listens.
    let ollama =
        std::env::var_os("ROOK_FAKE_OLLAMA").map(|_| Stand::new(BTreeMap::new(), &[], false));
    let seen = Mutex::default();
    for connection in listener.incoming().flatten() {
        if let Some(stand) = &ollama {
            let handler = |method: &str, path: &str, body: &Value| stand.answer(method, path, body);
            answer(connection, &handler, &seen);
        }
    }
}
