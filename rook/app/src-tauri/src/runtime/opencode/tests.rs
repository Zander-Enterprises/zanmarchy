//! OpenCode against a stand-in server that this test program runs as a child.
//! Those tests start and signal processes, so they run only inside the wall
//! of tests/walled.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

use super::*;
use crate::policy::Policy;
use crate::runtime::Config;
use crate::runtime::context::entry_name;
use crate::runtime::locality::Endpoint;
use crate::runtime::proc::with_descendants;
use crate::runtime::testing::{self, FakeOllama, free_port, is_gone, wait_gone};

pub(crate) mod cloud;
mod confined;
mod folders;
mod room;
mod sessions;

pub(crate) const CHAT: &str = "qwen3.5:4b-q4_K_M";
const OTHER: &str = "qwen3.5:9b-q4_K_M";
pub(crate) const CLOUD: &str = "tiny:latest";
pub(crate) const CONTEXT: u32 = 16_384;
/// Has OpenCode start with the kept variables that `var` reads, and keep its
/// launch folders in the data folder they name, as Rook does.
pub(crate) fn live_in(config: &mut Config, var: impl Fn(&str) -> Option<OsString>) {
    config.data = Some(file::data_home(&var).unwrap().join(file::DIR_NAME));
    let env = &mut config.opencode.env;
    env.retain(|(name, _)| !KEPT_ENV.iter().any(|kept| *name == **kept));
    env.extend(
        KEPT_ENV
            .iter()
            .filter_map(|name| Some((name.into(), var(name)?))),
    );
}

/// The start the engine layer would make for a chat in `folder`, where `var`
/// reads Rook's environment.
pub(crate) fn start_in(folder: PathBuf, var: impl Fn(&str) -> Option<OsString>) -> Start {
    let policy = Arc::new(Policy::new(&var).unwrap());
    Start::new(folder, policy, &var)
}

/// A Rook whose home is `home`.
fn fake_home(home: &Path) -> impl Fn(&str) -> Option<OsString> + use<> {
    let home = OsString::from(home);
    move |name| match name {
        "HOME" => Some(home.clone()),
        "PATH" => Some("/usr/bin:/bin".into()),
        _ => None,
    }
}

/// A runtime whose OpenCode is the stand-in, with a fake home of its own for a
/// chat's folder and Rook's data folder. Dropping the runtime stops the
/// stand-in; the files go with the wall's `/tmp`.
pub(crate) struct Bench {
    pub(crate) runtime: Arc<Runtime>,
    home: PathBuf,
    data: PathBuf,
    /// The stand-in Ollama. The stand-in OpenCode reports to it too: in its
    /// sandbox it can write no file that a test reads.
    pub(crate) ollama: FakeOllama,
}

impl Bench {
    /// `fault` is what the stand-in does wrong; see `fake_opencode`.
    fn new(fault: &str) -> Bench {
        Bench::with(fault, |_| {})
    }

    pub(crate) fn with(fault: &str, change: impl FnOnce(&mut Config)) -> Bench {
        let local = json!({"show": {"details": {"format": "gguf"}}});
        let cloud = json!({
            "show": {"details": {"format": "gguf"}, "remote_host": "https://ollama.com:443"},
        });
        let catalog = BTreeMap::from([
            (CHAT.to_string(), local.clone()),
            (OTHER.to_string(), local),
            (CLOUD.to_string(), cloud),
        ]);
        let ollama = testing::ollama(catalog, &[], false);
        let home = testing::temp_file("opencode");
        fs::create_dir_all(home.join("project")).unwrap();
        let home = home.canonicalize().unwrap();
        let data = home.join(".local/share/rook");
        let addr = free_port();
        let mut config = Config::from_env();
        config.ollama = Endpoint::parse(&ollama.fake.addr.to_string(), ollama::DEFAULT_PORT);
        config.comfyui.addr = Loopback::port(1);
        config.meminfo = testing::meminfo(64 << 30);
        config.machine = testing::machine();
        live_in(&mut config, fake_home(&home));
        config.opencode_system_config = data.join("no-system-config");
        config.opencode.command = std::env::current_exe().unwrap().into();
        config.opencode.args = [
            "--ignored",
            "--exact",
            "runtime::opencode::tests::fake_opencode",
        ]
        .map(OsString::from)
        .into();
        config.opencode.addr = addr;
        config.opencode.ready_within = Duration::from_secs(5);
        config.opencode.env.extend([
            ("ROOK_FAKE_ADDR".into(), OsString::from(addr.to_string())),
            ("ROOK_FAKE_FAULT".into(), OsString::from(fault)),
        ]);
        change(&mut config);
        Bench {
            runtime: Arc::new(Runtime::new(config)),
            home,
            data,
            ollama,
        }
    }

    /// A chat's start in `folder` of the fake home.
    fn chat_in(&self, folder: &str) -> Start {
        start_in(self.home.join(folder), fake_home(&self.home))
    }

    /// OpenCode for a chat in the bench's project folder.
    fn opencode(&self, model: &str, least: u32) -> Result<OpenCode<'_>, RuntimeError> {
        let start = self.chat_in("project");
        self.runtime.opencode(model, least, &start)
    }

    /// What the stand-in OpenCode reported under `what` so far.
    fn reports(&self, what: &str) -> Vec<Value> {
        let start = format!("POST /rook-fake/{what} ");
        let requests = self.ollama.fake.requests.lock().unwrap();
        let bodies = requests.iter().filter_map(|r| r.strip_prefix(&start));
        bodies
            .map(|body| serde_json::from_str(body).unwrap())
            .collect()
    }

    /// How many launch folders there are now.
    pub(crate) fn launch_folders(&self) -> usize {
        // Where the runtime has them, which `live_in` may have moved.
        let data = self.runtime.config.data.as_ref().unwrap();
        let folders = data.join("opencode").read_dir();
        folders.map_or(0, |found| found.count())
    }

    /// The arguments and environment of each launch so far.
    pub(crate) fn launches(&self) -> Vec<Value> {
        self.reports("launch")
    }

    /// The lists asked for a folder so far, each with its `path` and `folder`.
    pub(crate) fn looked(&self) -> Vec<Value> {
        self.reports("looked")
    }

    /// The bodies POSTed so far to a path that ends in `end`.
    pub(crate) fn posted(&self, end: &str) -> Vec<Value> {
        let posts = self.reports("posted").into_iter();
        posts
            .filter(|post| post["path"].as_str().unwrap().ends_with(end))
            .map(|post| post["body"].clone())
            .collect()
    }

    fn error(&self, model: &str) -> RuntimeError {
        let answer = self.opencode(model, CONTEXT);
        answer.err().expect("OpenCode should be refused")
    }

    pub(crate) fn is_running(&self) -> bool {
        self.runtime.children.is_running(Name::OpenCode)
    }

    /// Has the stand-in end now, as in a crash, while Rook sends it nothing.
    pub(crate) fn crash(&self) {
        let launched = lock(&self.runtime.opencode);
        let launch = launched.as_ref().unwrap().launch.clone();
        drop(launched);
        let sent = self
            .runtime
            .send_to_server(&launch, "GET", "/crash", None, CHECK_LIMIT);
        assert!(sent.is_err());
        assert!(self.has_crashed());
    }

    /// Waits until the stand-in has ended by itself. Its connections close
    /// just before that. It asks as Rook does: `/proc` can call a program gone
    /// while some of its threads still end.
    pub(crate) fn has_crashed(&self) -> bool {
        let began = Instant::now();
        while self.is_running() {
            if began.elapsed() > Duration::from_secs(5) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }
}

/// The folder a launch got in the variable `name`.
fn folder(launch: &Value, name: &str) -> PathBuf {
    launch["env"][name].as_str().unwrap().into()
}

fn names_in(dir: &Path) -> Vec<OsString> {
    let entries = fs::read_dir(dir).unwrap();
    entries.map(|entry| entry.unwrap().file_name()).collect()
}

/// Sends `body` to the stand-in Ollama, the one thing outside its sandbox that
/// the stand-in OpenCode may reach. Returns once it is recorded.
fn report(ollama: &str, what: &str, body: &Value) {
    let body = body.to_string();
    let length = body.len();
    let mut stream = TcpStream::connect(ollama).unwrap();
    write!(
        stream,
        "POST /rook-fake/{what} HTTP/1.1\r\nContent-Length: {length}\r\n\r\n{body}"
    )
    .unwrap();
    stream.read_to_end(&mut Vec::new()).unwrap();
}

/// What the stand-in prints before it gives up, past the test harness, which
/// would keep what `eprintln!` writes.
fn give_up(words: &str, status: i32) -> ! {
    let _ = writeln!(std::io::stderr(), "{words}");
    std::process::exit(status)
}

/// Not a test: a stand-in for `opencode serve`. It wants the password from
/// its environment, offers what its config file says, and ends when asked for
/// `/crash`. Does nothing when run by hand.
#[test]
#[ignore]
fn fake_opencode() {
    let Ok(addr) = std::env::var("ROOK_FAKE_ADDR") else {
        return;
    };
    let fault = std::env::var("ROOK_FAKE_FAULT").unwrap();
    if fault == "stubborn" {
        // SAFETY: ignoring a signal touches no memory.
        unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
    }
    let args: Vec<String> = std::env::args().collect();
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let config = Path::new(&env["XDG_CONFIG_HOME"]).join("opencode/opencode.json");
    let config: Value = serde_json::from_slice(&std::fs::read(config).unwrap()).unwrap();
    let base_url = config["providers"][PROVIDER]["settings"]["baseURL"].as_str();
    let ollama = base_url.unwrap().trim_start_matches("http://");
    let ollama = ollama.trim_end_matches("/v1");
    let could = (fault == "probe").then(|| confined::tries(&env));
    let launch = json!({ "args": args, "env": env, "could": could });
    report(ollama, "launch", &launch);

    let mut password = env["OPENCODE_PASSWORD"].clone();
    let shows_other = Path::new(&env["HOME"]).join("other/here").exists();
    match fault.as_str() {
        "dies in other" if shows_other => give_up("can't start here", 1),
        "tells" => give_up(&password, 1),
        // As the sandbox's own first program ends when it finds a gap.
        "refuses" => give_up("rook-sandbox: refused: x is there", 97),
        "hangs" => loop {
            std::thread::park();
        },
        _ => {}
    }
    if fault == "password" {
        password = "another".into();
    }
    let login = Client::new(free_port(), &password).authorization;
    let mut booting = fault == "slow";
    let mut provider_lists = 0;
    let mut folder_lists = 0;
    let mut sessions = sessions::Sessions::new(&fault, &config);
    for stream in TcpListener::bind(addr).unwrap().incoming().flatten() {
        let Some(request) = read_request(&stream) else {
            continue;
        };
        let Request { method, path, .. } = &request;
        if request.authorization.as_deref() != Some(login.as_str()) {
            report(ollama, "unauthorized", &json!(path));
            reply(stream, 401, &json!({"error": "unauthorized"}));
            continue;
        }
        if method == "POST" {
            let post = json!({ "path": path, "body": request.body });
            report(ollama, "posted", &post);
        }
        if path == "/api/provider" {
            provider_lists += 1;
            if fault == "late" && provider_lists == 2 {
                // Late until the test says so. A minute at most, so that a
                // Rook that waits on fails the test and doesn't hang it.
                let answer = Path::new(&env["HOME"]).join("project/answer");
                let began = Instant::now();
                while !answer.exists() && began.elapsed() < Duration::from_secs(60) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        // A list asked for a folder has that folder's own settings.
        if let Some((list, folder)) = path.split_once("?location[directory]=") {
            let folder = decoded(folder);
            report(ollama, "looked", &json!({ "path": list, "folder": folder }));
            in_folder(stream, list, &folder, &config, &fault, &mut folder_lists);
            continue;
        }
        // What is wrong only in one of the provider lists it sends.
        let fault = match (fault.as_str(), provider_lists) {
            ("slow", 1) | ("empties", 2) => "no provider",
            ("extra at first", 1) => "extra provider",
            (fault, _) => fault,
        };
        match path.as_str() {
            "/crash" => std::process::exit(1),
            _ if booting => {
                booting = false;
                reply(stream, 503, &json!({"code": "service_starting"}));
            }
            path => match offer(path, &config, fault) {
                Some(body) => reply(stream, 200, &body),
                None => {
                    let (status, body) = sessions.answer(method, path, &request.body);
                    reply(stream, status, &body);
                }
            },
        }
    }
}

struct Request {
    method: String,
    path: String,
    authorization: Option<String>,
    body: Value,
}

/// One request, or nothing for a connection that only tried the port.
fn read_request(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream);
    let mut lines = reader.by_ref().lines().map_while(Result::ok);
    let first = lines.next()?;
    let mut words = first.split(' ').map(str::to_string);
    let (method, path) = (words.next()?, words.next()?);
    let (mut authorization, mut length) = (None, 0);
    for line in lines.take_while(|line| !line.is_empty()) {
        if let Some(login) = line.strip_prefix("Authorization: ") {
            authorization = Some(login.to_string());
        }
        if let Some(bytes) = line.strip_prefix("Content-Length: ") {
            length = bytes.parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(Request {
        method,
        path,
        authorization,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    })
}

fn reply(mut stream: TcpStream, status: u16, body: &Value) {
    let body = body.to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

/// Answers a list asked for `folder`. A fault "in folder: ..." is wrong only
/// there, and "in marked folder: ..." only where the folder holds `marked`.
fn in_folder(
    stream: TcpStream,
    list: &str,
    folder: &str,
    config: &Value,
    fault: &str,
    lists: &mut usize,
) {
    *lists += 1;
    let marked = fault.strip_prefix("in marked folder: ");
    let marked = marked.filter(|_| Path::new(folder).join("marked").exists());
    let fault = marked.or(fault.strip_prefix("in folder: ")).unwrap_or("");
    let fault = match (fault, *lists) {
        ("empty at first", 1) => "no provider",
        (fault, _) => fault,
    };
    match fault {
        "silent" => std::thread::sleep(Duration::from_secs(600)),
        "broken" => reply(stream, 500, &json!({ "error": folder })),
        _ => {
            let mut body = offer(list, config, fault).unwrap();
            body["location"] = match fault {
                "no location" => json!({}),
                "another location" => json!({ "directory": "/elsewhere" }),
                _ => json!({ "directory": folder }),
            };
            reply(stream, 200, &body);
        }
    }
}

/// A query value with its `%XX` turned back into bytes.
fn decoded(value: &str) -> String {
    let mut parts = value.split('%');
    let mut out = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        out.push(u8::from_str_radix(&part[..2], 16).unwrap());
        out.extend_from_slice(&part.as_bytes()[2..]);
    }
    String::from_utf8(out).unwrap()
}

/// What a server with `config` answers, changed by `fault`.
fn offer(path: &str, config: &Value, fault: &str) -> Option<Value> {
    let (id, provider) = config["providers"].as_object()?.iter().next()?;
    let (model, _) = provider["models"].as_object()?.iter().next()?;
    let elsewhere = "http://192.0.2.7:11434/v1";
    let data = match path {
        "/api/info" => {
            let version = fault.strip_prefix("version ").unwrap_or("2.6.6");
            return Some(json!({ "version": version }));
        }
        "/api/provider" => {
            let mut entry = json!({
                "id": id, "package": provider["package"], "settings": provider["settings"],
            });
            if fault == "provider address" {
                entry["settings"]["baseURL"] = elsewhere.into();
            }
            let mut list = vec![entry];
            if fault == "extra provider" {
                list.push(json!({"id": "opencode"}));
            }
            if fault == "no provider" {
                list.clear();
            }
            list
        }
        "/api/model" => {
            let mut entry = json!({ "id": model, "modelID": model, "providerID": id });
            match fault {
                "model address" => entry["settings"] = json!({ "baseURL": elsewhere }),
                "model id" => entry["modelID"] = "tiny:cloud".into(),
                _ => {}
            }
            let mut list = vec![entry];
            if fault == "extra model" {
                list.push(json!({"id": "tiny:cloud", "providerID": id}));
            }
            if fault == "replaced model" {
                list = vec![json!({"id": "tiny:cloud", "providerID": id})];
            }
            list
        }
        _ => return None,
    };
    Some(json!({ "location": {}, "data": data }))
}

#[test]
fn opencode_starts_with_a_password_and_only_rooks_model() {
    crate::test_wall::require();
    let bench = Bench::new("slow");
    let opencode = bench.opencode(CHAT, CONTEXT).ok().unwrap();
    assert_eq!(
        opencode.model(),
        json!({"providerID": "rook-local", "id": entry_name(CHAT)})
    );
    drop(opencode);
    assert_eq!(bench.runtime.opencode_version(), "2.6.6");

    let launches = bench.launches();
    assert_eq!(launches.len(), 1);
    let password = launches[0]["env"]["OPENCODE_PASSWORD"].as_str().unwrap();
    assert_eq!(password.len(), 64);
    assert!(!launches[0]["args"].to_string().contains(password));
    // Every user on a PC can read a command line, the sandbox's too.
    let sandbox = bench.runtime.children.pid(Name::OpenCode).unwrap();
    let processes = with_descendants(sandbox);
    assert!(processes.len() > 1, "nothing runs inside: {processes:?}");
    for pid in processes {
        let line = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let line = String::from_utf8_lossy(&line);
        assert!(!line.contains(password), "process {pid} shows the password");
    }

    let home = folder(&launches[0], "XDG_CONFIG_HOME");
    let config = home.join("opencode");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&bench.data.join("opencode")), 0o700);
    assert_eq!(mode(home.parent().unwrap()), 0o700);
    // Read-only: a change would count while OpenCode runs.
    assert_eq!(mode(&config), 0o500);
    assert_eq!(mode(&config.join(CONFIG_FILE)), 0o400);
    let text = fs::read_to_string(config.join(CONFIG_FILE)).unwrap();
    assert!(!text.contains(password));
}

/// The sandbox looks at the folder again, so its reason has to reach the owner
/// with what is kept from the model.
#[test]
fn a_sandbox_refused_over_a_git_setting_names_the_value() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let git = bench.home.join("project/.git");
    fs::create_dir_all(git.join("objects")).unwrap();
    fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(git.join("config"), "[core]\n\thooksPath = ~sesame/hooks\n").unwrap();
    let error = bench.error(CHAT);
    assert!(
        matches!(&error, RuntimeError::Refused(why) if why.for_owner().contains("~sesame/hooks")),
        "{error:?}"
    );
    // What a model could be told of it lacks the value.
    assert!(!error.to_string().contains("sesame"), "{error}");
}

#[test]
fn a_launch_reads_nothing_an_earlier_one_left() {
    crate::test_wall::require();
    let bench = Bench::new("");
    assert!(bench.opencode(CHAT, CONTEXT).is_ok());
    let first = folder(&bench.launches()[0], "XDG_CONFIG_HOME").join("opencode");
    fs::set_permissions(&first, Permissions::from_mode(0o700)).unwrap();
    let planted = [first.join("opencode.jsonc"), first.join("plugin/x.js")];
    fs::create_dir(first.join("plugin")).unwrap();
    for file in &planted {
        fs::write(file, "{}").unwrap();
    }
    let database = folder(&bench.launches()[0], "XDG_DATA_HOME").join("opencode.db");
    fs::write(&database, "").unwrap();

    // The next conversation's launch.
    assert!(bench.opencode(CHAT, CONTEXT).is_ok());
    let second = &bench.launches()[1];
    let config = folder(second, "XDG_CONFIG_HOME").join("opencode");
    assert_eq!(names_in(&config), [CONFIG_FILE]);
    for name in [
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
        "TMPDIR",
    ] {
        assert!(names_in(&folder(second, name)).is_empty(), "{name}");
    }

    // The first OpenCode has ended, so its folder is gone, contents included.
    assert!(!first.parent().unwrap().parent().unwrap().exists());

    bench.runtime.stop_all();
    let root = folder(second, "XDG_CONFIG_HOME");
    assert!(!root.parent().unwrap().exists());
}

/// Puts a program that ignores SIGTERM in the place of the running server, so
/// that stopping it takes the whole grace time. A sandbox ends at once.
fn puts_a_stubborn_program_in_its_place(bench: &Bench) -> u32 {
    let children = &bench.runtime.children;
    assert!(children.stop(Name::OpenCode));
    let stubborn = testing::fake_program(free_port(), None, true);
    assert_eq!(children.start(Name::OpenCode, &stubborn), Ok(Started::Now));
    children.pid(Name::OpenCode).unwrap()
}

/// Waits until another thread has taken the server to stop it.
fn waits_until_being_stopped(bench: &Bench) {
    let began = Instant::now();
    while bench.runtime.children.pid(Name::OpenCode).is_some() {
        assert!(began.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_discard_says_when_opencode_has_not_ended() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let launch = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    let pid = puts_a_stubborn_program_in_its_place(&bench);
    std::thread::scope(|scope| {
        let other = scope.spawn(|| bench.runtime.stop_opencode());
        waits_until_being_stopped(&bench);
        assert!(!bench.runtime.discard_opencode(&launch));
        other.join().unwrap();
    });
    assert!(wait_gone(pid));
}

#[test]
fn rook_exiting_keeps_the_config_of_an_opencode_still_being_stopped() {
    crate::test_wall::require();
    let bench = Bench::new("");
    assert!(bench.opencode(CHAT, CONTEXT).is_ok());
    let home = folder(&bench.launches()[0], "XDG_CONFIG_HOME");
    let config = home.join("opencode").join(CONFIG_FILE);
    let pid = puts_a_stubborn_program_in_its_place(&bench);
    std::thread::scope(|scope| {
        let other = scope.spawn(|| bench.runtime.stop_opencode());
        waits_until_being_stopped(&bench);
        bench.runtime.stop_all();
        let kept = config.exists();
        assert!(!is_gone(pid), "it ended too soon to prove anything");
        assert!(kept, "OpenCode may run on without its config");
        let lock = config.ancestors().nth(3).unwrap().join("rook-launch");
        assert!(File::open(&lock).unwrap().try_lock().is_err());
        other.join().unwrap();
        // The stop that finished last must not remove or unlock it either.
        assert!(config.exists());
        assert!(File::open(&lock).unwrap().try_lock().is_err());
    });
    assert!(wait_gone(pid));
}

#[test]
fn opencode_gets_nothing_else_of_rooks_environment() {
    crate::test_wall::require();
    let bench = Bench::new("");
    assert!(bench.opencode(CHAT, CONTEXT).is_ok());
    let launch = &bench.launches()[0];
    let env = launch["env"].as_object().unwrap();
    // Cargo gives this test program CARGO_MANIFEST_DIR, which stands for any
    // variable of Rook's own.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    for name in env.keys() {
        let known = KEPT_ENV.contains(&name.as_str())
            || SWITCHES.contains(&name.as_str())
            || name == "OPENCODE_PASSWORD"
            || name.starts_with("XDG_")
            || name.starts_with("ROOK_FAKE_")
            // The sandbox's shell sets these.
            || ["PWD", "SHLVL", "_"].contains(&name.as_str());
        assert!(known, "OpenCode was given {name}");
    }
    let own = bench.data.join("opencode");
    for name in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
        "TMPDIR",
    ] {
        let dir = env[name].as_str().unwrap();
        assert!(Path::new(dir).starts_with(&own), "{name} is {dir}");
    }
    for name in SWITCHES {
        assert_eq!(env[name], "1", "{name}");
    }
}

#[test]
fn git_starts_no_program_of_a_hostile_folder_under_these_switches() {
    crate::test_wall::require();
    let folder = testing::temp_file("hostile");
    let marker = testing::temp_file("lazy-fetch");
    fs::create_dir(&folder).unwrap();
    let git = |switches: &[&str], words: &[&str]| {
        let env = switches.iter().map(|name| (name, "1"));
        std::process::Command::new("git")
            .args(words)
            .current_dir(&folder)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &folder)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(env)
            .output()
            .unwrap()
    };
    assert!(git(&[], &["init", "--quiet"]).status.success());
    // A partial clone: the commit of its branch is missing, and its remote is
    // a program.
    let config = format!(
        "[core]\n\trepositoryFormatVersion = 1\n[extensions]\n\tpartialClone = origin\n\
         [protocol \"ext\"]\n\tallow = always\n\
         [remote \"origin\"]\n\tpromisor = true\n\turl = ext::touch {}\n",
        marker.display()
    );
    fs::write(folder.join(".git/config"), config).unwrap();
    fs::write(folder.join(".git/HEAD"), format!("{}\n", "1".repeat(40))).unwrap();

    // As OpenCode runs it when a session begins.
    let look = ["rev-list", "--max-parents=0", "HEAD"];
    git(&SWITCHES, &look);
    assert!(!marker.exists(), "git started the folder's program");
    // The folder is really hostile.
    git(&[], &look);
    assert!(
        marker.exists(),
        "this git fetches nothing, so nothing is shown"
    );
}

#[test]
fn a_crashed_opencode_is_started_again_with_a_new_password() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let opencode = bench.opencode(CHAT, CONTEXT).ok().unwrap();
    let pid = bench.runtime.children.pid(Name::OpenCode).unwrap();
    let launch = opencode.launch().clone();
    let crash = bench
        .runtime
        .send_to_server(&launch, "GET", "/crash", None, CHECK_LIMIT);
    assert!(crash.is_err());
    assert!(wait_gone(pid));
    drop(opencode);

    // A conversation that began in it can't go on, and starts nothing.
    let gone = |launch: &Launch| {
        let again = bench.runtime.opencode_again(launch).err();
        matches!(again, Some(RuntimeError::Refused(m)) if m.to_string().contains("Send your message again"))
    };
    assert!(gone(&launch));
    assert!(bench.runtime.opencode_runs(&launch).is_err());
    assert_eq!(bench.launches().len(), 1);

    let opencode = bench.opencode(CHAT, CONTEXT).ok().unwrap();
    let second = opencode.launch().clone();
    drop(opencode);
    let launches = bench.launches();
    assert_eq!(launches.len(), 2);
    let password = |launch: &Value| launch["env"]["OPENCODE_PASSWORD"].clone();
    assert_ne!(password(&launches[0]), password(&launches[1]));
    // Nor in the new one, which knows none of its sessions.
    assert!(gone(&launch));
    assert!(bench.is_running());
    assert!(!gone(&second));
}

#[test]
fn a_conversation_goes_on_only_in_an_opencode_that_still_passes() {
    crate::test_wall::require();
    // Its second provider list is empty.
    let bench = Bench::new("empties");
    let opencode = bench.opencode(CHAT, CONTEXT).ok().unwrap();
    let launch = opencode.launch().clone();
    drop(opencode);
    let error = bench.runtime.opencode_again(&launch).err().unwrap();
    assert!(matches!(error, RuntimeError::NotReady(_)), "{error:?}");
    assert!(!bench.is_running());
}

#[test]
fn an_opencode_that_only_answers_late_runs_on() {
    crate::test_wall::require();
    // Its second provider list comes only once the test has seen Rook give up,
    // after as long as Rook really waits.
    let bench = Bench::new("late");
    let opencode = bench.opencode(CHAT, CONTEXT).ok().unwrap();
    let launch = opencode.launch().clone();
    drop(opencode);
    let error = bench.runtime.opencode_again(&launch).err().unwrap();
    assert!(matches!(error, RuntimeError::TimedOut(_)), "{error:?}");
    assert!(bench.is_running());
    fs::write(bench.home.join("project/answer"), "").unwrap();
    assert!(bench.runtime.opencode_again(&launch).is_ok());
}

#[test]
fn a_system_wide_config_ends_a_running_conversation() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let opencode = bench.opencode(CHAT, CONTEXT).ok().unwrap();
    let launch = opencode.launch().clone();
    drop(opencode);
    fs::write(bench.data.join("no-system-config"), "").unwrap();
    let error = bench.runtime.opencode_again(&launch).err().unwrap();
    assert!(
        matches!(&error, RuntimeError::Start(m) if m.contains("outrank")),
        "{error:?}"
    );
    assert!(!bench.is_running());
}

#[test]
fn rook_sends_opencode_nothing_but_the_requests_on_its_list() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let opencode = bench.opencode(CHAT, CONTEXT).ok().unwrap();
    for (method, path) in [
        // These run commands without the shell tool.
        ("POST", "/api/shell"),
        ("POST", "/api/pty"),
        ("POST", "/api/vcs/init"),
        ("POST", "/api/session/ses_1/shell"),
        ("POST", "/api/session/ses_1/command"),
        ("PUT", "/api/experimental/mcp/x"),
        // These loosen what OpenCode may do.
        ("PATCH", "/api/experimental/config"),
        ("POST", "/api/session/ses_1/permission"),
        ("GET", "/api/permission/saved"),
        // Another method, more, less, or an ID that spells another path.
        ("DELETE", "/api/session/ses_1"),
        ("GET", "/api/session/ses_1/prompt"),
        ("POST", "/api/session/ses_1/prompt/"),
        ("POST", "/api/session/ses_1/prompt?x=1"),
        ("GET", "/api/session/ses_"),
        ("GET", "/api/session/ses_../active"),
        ("GET", "/api/session/ses_1%2Fshell"),
        ("GET", "/api/session/ses_1?x"),
        ("GET", "/api/session/ses_1 HTTP/1.1\r\nX: y"),
        ("GET", "/api/session/ses_1/message"),
        ("GET", "/crash"),
        ("GET", ""),
    ] {
        let answer = opencode.call(method, path, None, CHECK_LIMIT);
        assert!(
            matches!(answer, Err(RuntimeError::NotAllowed(_))),
            "{method} {path}: {answer:?}"
        );
    }
    let launch = opencode.launch().clone();
    let other = bench.runtime.interrupt_opencode(&launch, "x/../..");
    assert!(matches!(other, Err(RuntimeError::NotAllowed(_))));
    assert!(bench.posted("").is_empty());
    assert!(
        opencode
            .call("GET", "/api/session/active", None, CHECK_LIMIT)
            .is_ok()
    );
}

#[test]
fn an_approval_can_be_answered_and_its_session_read() {
    for (method, path) in [
        ("POST", "/api/session"),
        ("GET", "/api/session/ses_0aZ"),
        ("POST", "/api/session/ses_0aZ/permission/per_0aZ/reply"),
        ("GET", "/api/session/ses_0aZ/message?order=desc&limit=200"),
    ] {
        assert!(is_route(method, path), "{method} {path}");
    }
}

#[test]
fn the_password_goes_only_to_the_server_rook_started() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let mut launch = bench.opencode(CHAT, CONTEXT).ok().unwrap().launch().clone();
    let theirs = TcpListener::bind("127.0.0.1:0").unwrap();
    // The current start, as if another program had its server's port.
    launch.client.addr = Loopback::new(theirs.local_addr().unwrap()).unwrap();
    let limit = Duration::from_millis(200);
    let answer = bench
        .runtime
        .send_to_server(&launch, "GET", "/api/info", None, limit);
    assert!(
        matches!(&answer, Err(RuntimeError::Start(m)) if m.contains("didn't start")),
        "{answer:?}"
    );
    let mut sent = Vec::new();
    let (mut stream, _) = theirs.accept().unwrap();
    stream.read_to_end(&mut sent).unwrap();
    assert!(sent.is_empty(), "{}", String::from_utf8_lossy(&sent));
}

#[test]
fn a_refused_password_stops_opencode() {
    crate::test_wall::require();
    let bench = Bench::new("password");
    let error = bench.error(CHAT);
    assert!(matches!(error, RuntimeError::WrongPassword(_)), "{error:?}");
    assert!(!bench.is_running());
}

#[test]
fn a_version_without_a_recorded_gate_pass_is_stopped() {
    crate::test_wall::require();
    // 2.5.1 was accepted before the real gate ran, and never passed it.
    for version in ["2.5.1", "9.9.9"] {
        let bench = Bench::new(&format!("version {version}"));
        let error = bench.error(CHAT);
        assert!(
            matches!(&error, RuntimeError::Start(m)
                if m.contains(version) && m.contains("Rook needs version 2.6.6")),
            "{error:?}"
        );
        assert!(!bench.is_running());
        assert!(bench.posted("/api/session").is_empty());
    }
}

#[test]
fn an_opencode_that_offers_anything_else_is_stopped() {
    crate::test_wall::require();
    for fault in [
        "extra provider",
        // Right from the second list on, which must not count.
        "extra at first",
        "extra model",
        "provider address",
        "model address",
        "model id",
    ] {
        let bench = Bench::new(fault);
        let error = bench.error(CHAT);
        assert!(
            matches!(error, RuntimeError::NotLocal(_)),
            "{fault}: {error:?}"
        );
        assert!(!bench.is_running(), "{fault}");
    }
}

#[test]
fn a_model_that_is_not_local_never_starts_opencode() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let error = bench.error(CLOUD);
    assert!(matches!(error, RuntimeError::NotLocal(_)), "{error:?}");
    assert!(bench.launches().is_empty());

    let remote = Bench::with("", |config| {
        config.ollama = Endpoint::parse("http://192.0.2.7:11434", ollama::DEFAULT_PORT);
    });
    let error = remote.error(CHAT);
    assert!(matches!(error, RuntimeError::NotLocal(_)), "{error:?}");
    assert!(remote.launches().is_empty());
}

#[test]
fn a_system_wide_config_keeps_opencode_from_starting() {
    crate::test_wall::require();
    let bench = Bench::with("", |config| {
        config.opencode_system_config = std::env::temp_dir();
    });
    let error = bench.error(CHAT);
    assert!(
        matches!(&error, RuntimeError::Start(m) if m.contains("outrank")),
        "{error:?}"
    );
    assert!(bench.launches().is_empty());
}

#[test]
fn a_data_folder_in_a_mercurial_repository_keeps_opencode_from_starting() {
    crate::test_wall::require();
    let above = testing::temp_file("mercurial");
    fs::create_dir_all(above.join(".hg")).unwrap();
    let bench = Bench::with("", |config| config.data = Some(above.join("data")));
    let error = bench.error(CHAT);
    assert!(
        matches!(&error, RuntimeError::NotAllowed(m) if m.contains("Mercurial")),
        "{error:?}"
    );
    assert!(bench.launches().is_empty());
}

#[test]
fn a_server_rook_did_not_start_is_not_used() {
    crate::test_wall::require();
    let theirs = testing::serve(|_, _, _| (200, Value::Null));
    let addr = theirs.addr;
    let bench = Bench::with("", |config| config.opencode.addr = addr);
    let error = bench.error(CHAT);
    assert!(
        matches!(&error, RuntimeError::Start(m) if m.contains("didn't start")),
        "{error:?}"
    );
}

#[test]
fn no_opencode_is_left_when_rook_exits() {
    crate::test_wall::require();
    let bench = Bench::new("");
    assert!(bench.opencode(CHAT, CONTEXT).is_ok());
    let pid = bench.runtime.children.pid(Name::OpenCode).unwrap();
    bench.runtime.stop_all();
    assert!(wait_gone(pid));
    assert_eq!(bench.error(CHAT), RuntimeError::Exiting);
}

#[test]
fn the_config_allows_one_provider_and_no_tool_without_asking() {
    let setup = Setup {
        model: CHAT.into(),
        context: CONTEXT,
        source: CHAT.into(),
        least: CONTEXT,
        ollama: Loopback::port(11434),
        folder: "/home/project".into(),
        folder_id: (1, 2),
        writes: true,
    };
    let config = setup.config();
    let providers = config["providers"].as_object().unwrap();
    assert_eq!(providers.keys().collect::<Vec<_>>(), [PROVIDER]);
    let provider = &providers[PROVIDER];
    assert_eq!(provider["settings"]["baseURL"], "http://127.0.0.1:11434/v1");
    let models = provider["models"].as_object().unwrap();
    assert_eq!(models.keys().collect::<Vec<_>>(), [CHAT]);
    assert_eq!(models[CHAT]["limit"]["context"], CONTEXT);

    // The last match wins within one file, so the order counts.
    let rules = config["policies"].as_array().unwrap();
    let of = |action: &str| -> Vec<(&Value, &Value)> {
        rules
            .iter()
            .filter(|rule| rule["action"] == action)
            .map(|rule| (&rule["resource"], &rule["effect"]))
            .collect()
    };
    let (all, deny) = (json!("*"), json!("deny"));
    assert_eq!(
        of("provider.use"),
        [(&all, &deny), (&json!(PROVIDER), &json!("allow"))]
    );
    assert_eq!(of("websearch.use"), [(&all, &deny)]);
    assert_eq!(of("skill.use"), [(&all, &deny)]);
    assert_eq!(of("experimental.server.pair"), [(&all, &deny)]);
    assert_eq!(of("experimental.permission.save"), [(&all, &deny)]);
    assert_eq!(of("tool.use"), [(&json!("shell:*"), &deny)]);
    let nothing = json!({"action": "*", "resource": "*", "effect": "deny"});
    let ask = |action: &str| json!({"action": action, "resource": "*", "effect": "ask"});
    // `write` asks as "edit". Where the chat holds Home, neither is there.
    assert_eq!(
        config["permissions"],
        json!([nothing, ask("read"), ask("external_directory"), ask("edit")])
    );
    let mut read_only = setup.clone();
    read_only.writes = false;
    let read_only = read_only.config();
    assert_eq!(
        read_only["permissions"],
        json!([nothing, ask("read"), ask("external_directory")])
    );
    for agent in ["title", "summary"] {
        let permissions = &config["agents"][agent]["permissions"];
        assert_eq!(*permissions, json!([nothing]), "{agent}");
    }
    let plugins = |tools: &[&str]| {
        let mut all = vec!["-opencode.tool.*"];
        all.extend(tools);
        all.extend([
            "-opencode.tools",
            "-opencode.tools.*",
            "-opencode.config.instruction",
            "-opencode.provider.*",
        ]);
        json!(all)
    };
    assert_eq!(
        config["plugins"],
        plugins(&["opencode.tool.read", "opencode.tool.write"])
    );
    assert_eq!(read_only["plugins"], plugins(&["opencode.tool.read"]));
    for program in ["snapshots", "formatter", "lsp"] {
        assert_eq!(config[program], false, "{program}");
    }

    assert_eq!(config["share"], "disabled");
    assert_eq!(config["update"], "disable");
    assert_eq!(config["automations"], false);
}

#[test]
fn opencode_listens_on_loopback_only() {
    let program = program(|_| None);
    assert_eq!(
        program.args,
        ["serve", "--hostname", "127.0.0.1", "--port", "4096"]
    );
    assert_eq!(program.addr, Loopback::port(PORT));
    assert!(program.clear_env);
}

#[test]
fn base64_matches_the_standard() {
    // The test vectors of RFC 4648.
    for (plain, encoded) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foobar", "Zm9vYmFy"),
    ] {
        assert_eq!(base64(plain.as_bytes()), encoded);
    }
    assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
}
