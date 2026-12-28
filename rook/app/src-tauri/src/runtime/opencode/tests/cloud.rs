//! The start for the cloud model: the stand-in OpenCode in its sandbox, a real
//! relay, and stand-ins in the gateway's and the keyring's places.

use std::cell::Cell;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::cloud::client::MODEL;
use crate::cloud::relay::{Failure, Relay, Unfit};
use crate::cloud::testing::{KEY, gateway, upstream};

const PROVIDER_NAME: &str = "rook-cloud";
const SOON: Duration = Duration::from_secs(5);

/// What each way of using a server says about `launch`: asking it, checking it
/// again and interrupting it.
fn uses(bench: &Bench, launch: &CloudLaunch) -> [Result<(), RuntimeError>; 3] {
    let runtime = &bench.runtime;
    let active = runtime.cloud_call(launch, "GET", "/api/session/active", None, SOON);
    [
        active.map(|answer| assert_eq!(answer, json!({ "data": [] }))),
        runtime.cloud_opencode_again(launch),
        runtime.interrupt_cloud_opencode(launch, "ses_1"),
    ]
}

fn has_ended(result: &Result<(), RuntimeError>) -> bool {
    matches!(result, Err(RuntimeError::Refused(m)) if m.to_string().contains("has ended"))
}

#[test]
fn a_started_cloud_server_is_asked_checked_and_interrupted() {
    crate::test_wall::require();
    let bench = bench("");
    let cloud = started(&bench).0.unwrap();
    assert_eq!(uses(&bench, &cloud), [Ok(()), Ok(()), Ok(())]);
    // Only the requests Rook ever sends a local server.
    for (method, path) in [("GET", "/api/config"), ("POST", "/api/session/ses_1/shell")] {
        let refused = bench.runtime.cloud_call(&cloud, method, path, None, SOON);
        assert!(
            matches!(refused, Err(RuntimeError::NotAllowed(_))),
            "{path}: {refused:?}"
        );
    }
}

#[test]
fn a_cloud_server_that_has_ended_is_not_used() {
    crate::test_wall::require();
    let bench = bench("");
    let cloud = started(&bench).0.unwrap();
    fs::write(bench.home.join("project/crash"), "").unwrap();
    let began = Instant::now();
    while bench.runtime.cloud_opencode_runs(&cloud).is_ok() {
        assert!(began.elapsed() < SOON);
        std::thread::sleep(Duration::from_millis(5));
    }
    let [asked, checked, interrupted] = uses(&bench, &cloud);
    assert!(asked.is_err() && interrupted.is_err());
    assert!(has_ended(&checked), "{checked:?}");
    assert!(bench.runtime.discard_cloud_opencode(&cloud));
    assert_eq!(bench.launch_folders(), 0);
}

#[test]
fn a_cloud_server_a_later_start_replaced_is_not_used_or_discarded() {
    crate::test_wall::require();
    let bench = bench("");
    let first = started(&bench).0.unwrap();
    let (second, relay) = started(&bench);
    let second = second.unwrap();
    let [asked, checked, interrupted] = uses(&bench, &first);
    assert!(has_ended(&asked), "{asked:?}");
    assert!(has_ended(&checked), "{checked:?}");
    assert!(has_ended(&interrupted), "{interrupted:?}");
    // Its folder went with it, and the later one is left alone.
    assert!(bench.runtime.discard_cloud_opencode(&first));
    assert!(relay.answers());
    assert_eq!(uses(&bench, &second), [Ok(()), Ok(()), Ok(())]);
}

#[test]
fn discarding_a_cloud_server_ends_it_and_its_relay() {
    crate::test_wall::require();
    let bench = bench("");
    let (cloud, relay) = started(&bench);
    let cloud = cloud.unwrap();
    assert!(bench.runtime.discard_cloud_opencode(&cloud));
    assert!(!bench.is_running());
    assert!(!relay.answers());
    assert_eq!(bench.launch_folders(), 0);
}

#[test]
fn only_the_cloud_server_of_the_folder_meant_is_ended() {
    crate::test_wall::require();
    let bench = bench("");
    let runtime = &bench.runtime;
    runtime.discard_cloud_opencode_where(&|_| panic!("there is no server"));
    let (cloud, relay) = started(&bench);
    assert!(cloud.is_ok());
    let project = bench.home.join("project");
    runtime.discard_cloud_opencode_where(&|folder| folder != project);
    assert!(relay.answers());
    runtime.discard_cloud_opencode_where(&|folder| folder == project);
    assert!(!relay.answers());
    assert!(!bench.is_running());
    assert_eq!(bench.launch_folders(), 0);
}

/// A local job can hold the turn for long, and a request that waits in the
/// keyring must not go out meanwhile.
#[test]
fn the_relay_is_closed_before_the_turn_is_waited_for() {
    crate::test_wall::require();
    let bench = bench("");
    let (cloud, relay) = started(&bench);
    assert!(cloud.is_ok());
    let runtime = &bench.runtime;
    let turn = runtime.free_turn().unwrap();
    let waited = runtime.waited.load(Ordering::SeqCst);
    std::thread::scope(|scope| {
        let discard = scope.spawn(|| runtime.discard_cloud_opencode_where(&|_| true));
        let began = Instant::now();
        while runtime.waited.load(Ordering::SeqCst) == waited {
            assert!(began.elapsed() < SOON, "it never waited for the turn");
            std::thread::yield_now();
        }
        let answers = relay.answers();
        let runs = bench.is_running();
        drop(turn);
        discard.join().unwrap();
        assert!(!answers, "the relay was still open");
        assert!(runs, "the server ended without the turn");
    });
    assert!(!bench.is_running());
}

#[test]
fn a_local_start_leaves_nothing_of_the_cloud_server_to_use() {
    crate::test_wall::require();
    let bench = bench("");
    let (cloud, relay) = started(&bench);
    let cloud = cloud.unwrap();
    let local = bench.opencode(CHAT, CONTEXT).ok().unwrap().launch().clone();
    assert!(!relay.answers());
    assert!(uses(&bench, &cloud).iter().all(Result::is_err));
    assert!(bench.runtime.discard_cloud_opencode(&cloud));
    assert_eq!(bench.runtime.opencode_runs(&local), Ok(()));
}

#[test]
fn a_cloud_server_is_not_used_for_a_folder_put_in_its_place() {
    crate::test_wall::require();
    let bench = bench("");
    let (cloud, relay) = started(&bench);
    let cloud = cloud.unwrap();
    let project = bench.home.join("project");
    fs::rename(&project, bench.home.join("moved")).unwrap();
    fs::create_dir(&project).unwrap();
    let refused = bench.runtime.cloud_opencode_again(&cloud);
    assert!(
        matches!(&refused, Err(RuntimeError::Refused(m)) if m.to_string().contains("another folder")),
        "{refused:?}"
    );
    assert!(relay.answers());
}

#[test]
fn a_cloud_server_that_fails_a_later_check_is_stopped() {
    crate::test_wall::require();
    for fault in ["offers more", "outranked"] {
        let bench = bench("");
        let (cloud, relay) = started(&bench);
        let cloud = cloud.unwrap();
        match fault {
            "offers more" => fs::write(bench.home.join("project/changed"), "").unwrap(),
            _ => fs::create_dir_all(bench.data.join("no-system-config")).unwrap(),
        }
        let refused = bench.runtime.cloud_opencode_again(&cloud);
        assert!(
            matches!(refused, Err(RuntimeError::Start(_))),
            "{fault}: {refused:?}"
        );
        assert!(!bench.is_running(), "{fault}");
        assert!(!relay.answers(), "{fault}");
        assert_eq!(bench.launch_folders(), 0, "{fault}");
    }
}

#[test]
fn a_cloud_server_that_only_answers_late_runs_on() {
    crate::test_wall::require();
    let bench = bench_with("", |config| {
        config.opencode_check_limit = Duration::from_secs(1);
    });
    let (cloud, relay) = started(&bench);
    let cloud = cloud.unwrap();
    fs::write(bench.home.join("project/slow"), "").unwrap();
    let late = bench.runtime.cloud_opencode_again(&cloud);
    assert!(matches!(late, Err(RuntimeError::TimedOut(_))), "{late:?}");
    assert!(bench.is_running());
    assert!(relay.answers());
}

#[test]
fn a_cloud_conversation_asked_again_is_not_replaced_by_an_older_request() {
    crate::test_wall::require();
    let bench = bench("");
    let cloud = started(&bench).0.unwrap();
    let older = bench.runtime.next_request();
    bench.runtime.cloud_asked_again(&cloud);
    let start = bench.chat_in("project");
    let runtime = &bench.runtime;
    let answer = runtime.opencode_for(older, CHAT, CONTEXT, &start, &|| false);
    assert!(
        matches!(answer.err(), Some(RuntimeError::Refused(m)) if m.to_string().contains("asked later"))
    );
    // One that has been replaced takes nothing from the server there is now.
    assert!(started(&bench).0.is_ok());
    let older = bench.runtime.next_request();
    bench.runtime.cloud_asked_again(&cloud);
    let answer = runtime.opencode_for(older, CHAT, CONTEXT, &start, &|| false);
    assert!(answer.is_ok());
}

#[test]
fn each_start_keeps_why_its_own_relay_refused() {
    crate::test_wall::require();
    let bench = bench("");
    let (first, relay) = started(&bench);
    let first = first.unwrap();
    assert_eq!(first.take_failure(), None);
    // A request that names no model.
    assert!(relay.answers());
    let why = Some(Failure::Unfit(Unfit::Model));
    assert_eq!(first.take_failure(), why);
    assert_eq!(first.take_failure(), None);
    // A new message starts with none.
    assert!(relay.answers());
    bench.runtime.cloud_asked_again(&first);
    assert_eq!(first.take_failure(), None);
    // It is still there once the server is replaced, and only there.
    assert!(relay.answers());
    let second = started(&bench).0.unwrap();
    assert_eq!(second.take_failure(), None);
    assert_eq!(first.take_failure(), why);
}

/// A bench whose OpenCode is the stand-in below.
fn bench(fault: &str) -> Bench {
    bench_with(fault, |_| {})
}

pub(crate) fn bench_with(fault: &str, change: impl FnOnce(&mut Config)) -> Bench {
    Bench::with(fault, |config| {
        config.opencode.args = [
            "--ignored",
            "--exact",
            "runtime::opencode::tests::cloud::fake_cloud_opencode",
        ]
        .map(OsString::from)
        .into();
        change(config);
    })
}

/// The bodies the stand-in of the one server got at a path that ends in `end`,
/// as `Bench::posted` has them for a local one.
pub(crate) fn posted(bench: &Bench, end: &str) -> Vec<Value> {
    let data = bench.runtime.config.data.as_ref().unwrap();
    let starts = data.join("opencode").read_dir().unwrap();
    let posts = starts.flat_map(|start| {
        let file = start.unwrap().path().join("data/posted.jsonl");
        let lines = fs::read_to_string(file).unwrap_or_default();
        lines
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>()
    });
    posts
        .filter(|post| post["path"].as_str().unwrap().ends_with(end))
        .map(|post| post["body"].clone())
        .collect()
}

/// Sends one chat request to the relay with `token`, and returns the status.
fn asks(base_url: &str, token: &str) -> String {
    let host = base_url.trim_start_matches("http://");
    let host = host.trim_end_matches("/v1");
    let Ok(mut stream) = TcpStream::connect(host) else {
        return "not reached".into();
    };
    let body = json!({ "model": MODEL, "messages": [{ "role": "user", "content": "made up" }] });
    let body = body.to_string();
    write!(
        stream,
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer.split(' ').nth(1).unwrap_or("no answer").to_string()
}

/// Not a test: a stand-in for `opencode serve` with the cloud config; with a
/// local one it is `fake_opencode`. It writes what it saw to `report.json` in
/// its data folder, and ends once the chat's folder has a file `crash`. Does
/// nothing when run by hand.
#[test]
#[ignore]
fn fake_cloud_opencode() {
    let Ok(addr) = std::env::var("ROOK_FAKE_ADDR") else {
        return;
    };
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let config = Path::new(&env["XDG_CONFIG_HOME"]).join("opencode/opencode.json");
    let mut config: Value = serde_json::from_slice(&std::fs::read(config).unwrap()).unwrap();
    if config["providers"][PROVIDER_NAME].is_null() {
        return fake_opencode();
    }
    let fault = env["ROOK_FAKE_FAULT"].clone();
    let settings = &config["providers"][PROVIDER_NAME]["settings"];
    let base_url = settings["baseURL"].as_str().unwrap().to_string();
    let token = settings["apiKey"].as_str().unwrap().to_string();
    let password = env["OPENCODE_PASSWORD"].clone();
    if fault == "tells" {
        give_up(&format!("{password} {token}"), 1);
    }

    let could = (fault == "probe").then(|| {
        let mut could = confined::tries(&env);
        let reaches = |name: &str| TcpStream::connect(&env[name]).is_ok();
        could["reach Ollama"] = reaches("ROOK_FAKE_OLLAMA").into();
        could["reach the gateway"] = reaches("ROOK_FAKE_GATEWAY").into();
        could["ask the relay"] = asks(&base_url, &token).into();
        could
    });
    let report =
        json!({ "args": std::env::args().collect::<Vec<_>>(), "env": env, "could": could });
    let file = Path::new(&env["XDG_DATA_HOME"]).join("report.json");
    std::fs::write(file, report.to_string()).unwrap();

    let crash = Path::new(&env["HOME"]).join("project/crash");
    std::thread::spawn(move || {
        while !crash.exists() {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::process::exit(1);
    });
    if fault == "local provider" {
        let provider = config["providers"][PROVIDER_NAME].clone();
        config["providers"] = json!({ PROVIDER: provider });
    }
    let login = Client::new(free_port(), &password).authorization;
    let mut folder_lists = 0;
    // What a test makes in the chat's folder changes the server from then on.
    let [changed, slow] = ["changed", "slow"].map(|name| {
        let project = Path::new(&env["HOME"]).join("project");
        project.join(name)
    });
    let mut unanswered = Vec::new();
    // Once a session is opened, it is answered as the local stand-in does.
    let (mut sessions, mut opened) = (sessions::Sessions::new(&fault, &config), false);
    let posts = Path::new(&env["XDG_DATA_HOME"]).join("posted.jsonl");
    for stream in TcpListener::bind(addr).unwrap().incoming().flatten() {
        let Some(request) = read_request(&stream) else {
            continue;
        };
        let fault = match changed.exists() {
            true => "extra provider".to_string(),
            false => fault.clone(),
        };
        if slow.exists() {
            unanswered.push(stream);
        } else if request.authorization.as_deref() != Some(login.as_str()) {
            reply(stream, 401, &json!({"error": "unauthorized"}));
        } else if let Some((list, folder)) = request.path.split_once("?location[directory]=") {
            let folder = decoded(folder);
            in_folder(stream, list, &folder, &config, &fault, &mut folder_lists);
        } else if let Some(body) = offer(&request.path, &config, &fault) {
            reply(stream, 200, &body);
        } else if opened || request.path == "/api/session" {
            opened = true;
            let Request {
                method, path, body, ..
            } = &request;
            if method == "POST" {
                let mut file = File::options().create(true).append(true).open(&posts);
                let post = json!({ "path": path, "body": body });
                writeln!(file.as_mut().unwrap(), "{post}").unwrap();
            }
            let (status, answer) = sessions.answer(method, path, body);
            reply(stream, status, &answer);
        } else if request.path == "/api/session/active" {
            reply(stream, 200, &json!({ "data": [] }));
        } else if request.path == "/api/session/ses_1/interrupt" {
            reply(stream, 200, &json!({}));
        } else {
            reply(stream, 404, &json!({"error": "not found"}));
        }
    }
}

/// The one launch folder there is.
fn launch_folder(bench: &Bench) -> PathBuf {
    let folders = names_in(&bench.data.join("opencode"));
    assert_eq!(folders.len(), 1, "{folders:?}");
    bench.data.join("opencode").join(&folders[0])
}

fn report_of(bench: &Bench) -> Value {
    let file = launch_folder(bench).join("data/report.json");
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

fn config_of(bench: &Bench) -> Value {
    let file = launch_folder(bench).join(CONFIG_DIR).join(CONFIG_FILE);
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

/// The relay of one start: where it listens, and its token.
struct Door {
    address: SocketAddr,
    token: String,
}

impl Door {
    /// Whether this relay still answers. That something listens at the address
    /// says nothing: once a relay has closed, a test beside this one can be
    /// given its port. Only this relay reads past the token to the body, and
    /// refuses an empty one with 400; nothing is sent on.
    fn answers(&self) -> bool {
        let Ok(mut stream) = TcpStream::connect(self.address) else {
            return false;
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let (host, token) = (self.address, &self.token);
        let asked = write!(
            stream,
            "POST /v1/chat/completions HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\
             Content-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
        );
        let mut answer = String::new();
        // A port that closes or stays silent leaves the answer empty.
        let _ = stream.read_to_string(&mut answer);
        asked.is_ok() && answer.starts_with("HTTP/1.1 400 ")
    }
}

/// A cloud start in the project folder, and its relay.
fn started(bench: &Bench) -> (Result<CloudLaunch, RuntimeError>, Door) {
    let request = bench.runtime.next_request();
    started_as(bench, request, &|| false)
}

fn started_as(
    bench: &Bench,
    request: u64,
    ended: &dyn Fn() -> bool,
) -> (Result<CloudLaunch, RuntimeError>, Door) {
    let gateway = gateway();
    let relay = Relay::start(upstream(&gateway, true)).unwrap();
    let door = Door {
        address: relay.address().socket(),
        token: relay.token().to_string(),
    };
    let start = bench.chat_in("project");
    let runtime = &bench.runtime;
    let answer = runtime.opencode_cloud_through(Ok(relay), request, &start, ended);
    (answer, door)
}

/// Every file below `folder`, without following a link.
fn files_below(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            files.extend(files_below(&entry.path()));
        } else if entry.file_type().unwrap().is_file() {
            files.push(entry.path());
        }
    }
    files
}

/// The command line and environment of the sandbox and of all inside it.
fn processes_of(bench: &Bench) -> String {
    let sandbox = bench.runtime.children.pid(Name::OpenCode).unwrap();
    let processes = with_descendants(sandbox);
    assert!(processes.len() > 1, "nothing runs inside: {processes:?}");
    let read = |pid: u32, what: &str| fs::read(format!("/proc/{pid}/{what}")).unwrap_or_default();
    processes
        .into_iter()
        .flat_map(|pid| [read(pid, "cmdline"), read(pid, "environ")])
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect()
}

#[test]
fn the_cloud_opencode_reaches_the_relay_and_nothing_else_and_never_sees_the_key() {
    crate::test_wall::require();
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let gateway = gateway();
    let addresses = [
        ("ROOK_FAKE_OTHER", other.local_addr().unwrap().to_string()),
        (
            "ROOK_FAKE_GATEWAY",
            gateway.address.trim_start_matches("http://").to_string(),
        ),
    ];
    let bench = bench_with("probe", |config| {
        let ollama = ("ROOK_FAKE_OLLAMA", config.ollama.to_string());
        let env = addresses.into_iter().chain([ollama]);
        config
            .opencode
            .env
            .extend(env.map(|(name, value)| (name.into(), value.into())));
    });
    for file in [
        "project/note.txt",
        ".ssh/id_ed25519",
        ".local/share/rook/chat.db",
    ] {
        let file = bench.home.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "made up").unwrap();
    }
    fs::set_permissions(&bench.data, Permissions::from_mode(0o700)).unwrap();

    let start = bench.chat_in("project");
    let launch = bench
        .runtime
        .opencode_cloud(upstream(&gateway, true), &start, &|| false);
    let launch = launch.unwrap();
    assert_eq!(bench.runtime.cloud_opencode_runs(&launch), Ok(()));
    assert_eq!(
        launch.model(),
        json!({ "providerID": PROVIDER_NAME, "id": MODEL })
    );
    // Nothing asked Ollama anything: this model is not a local one.
    assert!(bench.ollama.fake.requests.lock().unwrap().is_empty());

    let report = report_of(&bench);
    assert_eq!(
        report["could"],
        json!({
            "read the chat's folder": true,
            "write its own folder": true,
            "write the chat's folder": false,
            "read a key": false,
            "read Rook's chats": false,
            "change its config": false,
            "remove the mark": false,
            "reach another port": false,
            "listen on another port": false,
            "reach Ollama": false,
            "reach the gateway": false,
            "ask the relay": "200",
        })
    );
    // The relay read the key and sent it, so the key was really in play.
    let seen = gateway.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].0.contains(&format!("Authorization: Bearer {KEY}")));

    let config = config_of(&bench);
    let providers = config["providers"].as_object().unwrap();
    assert_eq!(providers.keys().collect::<Vec<_>>(), [PROVIDER_NAME]);
    let provider = &providers[PROVIDER_NAME];
    let models = provider["models"].as_object().unwrap();
    assert_eq!(
        models.keys().collect::<Vec<_>>(),
        ["deepseek/deepseek-v4.1-flash-1214"]
    );
    assert_eq!(config["model"], format!("{PROVIDER_NAME}/{MODEL}"));
    let allowed = json!({"action": "provider.use", "resource": PROVIDER_NAME, "effect": "allow"});
    assert_eq!(config["policies"][1], allowed);
    // This server has no `write`, in a project too.
    let tools: Vec<_> = config["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|plugin| plugin.as_str()?.strip_prefix("opencode.tool."))
        .collect();
    assert_eq!(tools, ["read"]);
    // Nor does it look for providers by itself.
    let removed = json!("-opencode.provider.*");
    assert!(config["plugins"].as_array().unwrap().contains(&removed));
    let asks = |action: &str| {
        let rules = config["permissions"].as_array().unwrap();
        rules.iter().any(|rule| rule["action"] == action)
    };
    assert!(!asks("edit"), "{}", config["permissions"]);
    let base_url = provider["settings"]["baseURL"].as_str().unwrap();
    assert!(base_url.starts_with("http://127.0.0.1:"), "{base_url}");
    let token = provider["settings"]["apiKey"].as_str().unwrap();
    assert_eq!(token.len(), 64);

    // The token is in the config alone, the key nowhere.
    let processes = processes_of(&bench);
    assert!(processes.contains("OPENCODE_PASSWORD"), "nothing was read");
    for secret in [KEY, token] {
        assert!(!processes.contains(secret));
        assert!(!report.to_string().contains(secret));
    }
    let files = files_below(&bench.home);
    assert!(files.iter().any(|file| file.ends_with(CONFIG_FILE)));
    for file in files {
        let text = fs::read(&file).unwrap();
        let text = String::from_utf8_lossy(&text);
        assert!(!text.contains(KEY), "{file:?}");
        assert!(!file.to_string_lossy().contains(KEY), "{file:?}");
    }
}

#[test]
fn a_request_the_caller_refuses_is_not_sent() {
    crate::test_wall::require();
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = other.local_addr().unwrap().to_string();
    let bench = bench_with("probe", |config| {
        for name in ["ROOK_FAKE_OTHER", "ROOK_FAKE_OLLAMA", "ROOK_FAKE_GATEWAY"] {
            config
                .opencode
                .env
                .push((name.into(), address.clone().into()));
        }
    });
    let gateway = gateway();
    let start = bench.chat_in("project");
    let launch = bench
        .runtime
        .opencode_cloud(upstream(&gateway, false), &start, &|| false);
    assert!(launch.is_ok());
    assert_eq!(report_of(&bench)["could"]["ask the relay"], "403");
    assert!(gateway.seen.lock().unwrap().is_empty());
}

#[test]
fn a_new_server_ends_the_cloud_one_and_its_relay_and_the_other_way_round() {
    crate::test_wall::require();
    let bench = bench("");
    let local = bench.opencode(CHAT, CONTEXT).ok().unwrap().launch().clone();

    let (cloud, first) = started(&bench);
    let cloud = cloud.unwrap();
    assert!(first.answers());
    assert!(bench.runtime.opencode_runs(&local).is_err());
    assert!(bench.runtime.opencode_again(&local).is_err());
    assert_eq!(bench.launch_folders(), 1);

    let (second, relay) = started(&bench);
    let second = second.unwrap();
    assert!(!first.answers());
    assert!(bench.runtime.cloud_opencode_runs(&cloud).is_err());
    // The watch over the first leaves the second's relay alone.
    std::thread::sleep(TICK * 3);
    assert!(relay.answers());
    assert_eq!(bench.runtime.cloud_opencode_runs(&second), Ok(()));

    assert!(bench.opencode(CHAT, CONTEXT).is_ok());
    assert!(!relay.answers());
    let gone = bench.runtime.cloud_opencode_runs(&second);
    assert!(
        matches!(&gone, Err(RuntimeError::Refused(m)) if m.to_string().contains("another chat")),
        "{gone:?}"
    );
    assert_eq!(bench.launch_folders(), 1);
}

#[test]
fn the_relay_closes_when_the_cloud_opencode_ends_by_itself() {
    crate::test_wall::require();
    let bench = bench("");
    let (cloud, relay) = started(&bench);
    let cloud = cloud.unwrap();
    std::thread::sleep(TICK * 3);
    assert!(relay.answers());
    fs::write(bench.home.join("project/crash"), "").unwrap();
    let began = Instant::now();
    while relay.answers() {
        assert!(began.elapsed() < Duration::from_secs(5), "the relay stays");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(bench.runtime.cloud_opencode_runs(&cloud).is_err());
    // Its folder goes with the next start.
    fs::remove_file(bench.home.join("project/crash")).unwrap();
    assert!(started(&bench).0.is_ok());
    assert_eq!(bench.launch_folders(), 1);
}

#[test]
fn a_stop_returns_only_once_the_watch_has_closed_the_relay() {
    crate::test_wall::require();
    let bench = bench("");
    let asked = Arc::new(AtomicBool::new(false));
    let mut held = upstream(&gateway(), true);
    let theirs = Arc::clone(&asked);
    // A request that keeps the relay's closing waiting for all of its two
    // seconds.
    held.may_send = Box::new(move || {
        theirs.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_secs(8));
        false
    });
    let start = bench.chat_in("project");
    let launch = bench.runtime.opencode_cloud(held, &start, &|| false);
    assert!(launch.is_ok());
    let config = config_of(&bench);
    let settings = &config["providers"][PROVIDER_NAME]["settings"];
    let [base_url, token] =
        ["baseURL", "apiKey"].map(|name| settings[name].as_str().unwrap().to_string());
    let host = base_url.trim_start_matches("http://");
    let host = host.trim_end_matches("/v1").to_string();
    let theirs = host.clone();
    std::thread::spawn(move || asks(&theirs, &token));
    let waits = |what: &dyn Fn() -> bool| {
        let began = Instant::now();
        while !what() {
            assert!(began.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    waits(&|| asked.load(Ordering::SeqCst));

    let crashed = Instant::now();
    fs::write(bench.home.join("project/crash"), "").unwrap();
    // The port is closed first, so the watch now waits for the request.
    waits(&|| TcpStream::connect(&host).is_err());
    bench.runtime.stop_opencode();
    // Its closing began after the crash and takes two seconds.
    assert!(crashed.elapsed() >= Duration::from_secs(2));
}

#[test]
fn rook_exiting_ends_the_cloud_opencode_and_its_relay() {
    crate::test_wall::require();
    let bench = bench("");
    let (cloud, relay) = started(&bench);
    assert!(cloud.is_ok());
    let pid = bench.runtime.children.pid(Name::OpenCode).unwrap();
    bench.runtime.stop_all();
    assert!(!relay.answers());
    assert!(wait_gone(pid));
    assert_eq!(bench.launch_folders(), 0);
    let (late, relay) = started(&bench);
    assert_eq!(late.err(), Some(RuntimeError::Exiting));
    assert!(!relay.answers());
    assert_eq!(bench.launch_folders(), 0);
}

#[test]
fn rook_exiting_keeps_the_config_of_a_cloud_opencode_still_being_stopped() {
    crate::test_wall::require();
    let bench = bench("");
    let (cloud, relay) = started(&bench);
    assert!(cloud.is_ok());
    let config = launch_folder(&bench).join(CONFIG_DIR).join(CONFIG_FILE);
    let pid = puts_a_stubborn_program_in_its_place(&bench);
    std::thread::scope(|scope| {
        let other = scope.spawn(|| bench.runtime.stop_opencode());
        waits_until_being_stopped(&bench);
        bench.runtime.stop_all();
        assert!(!is_gone(pid), "it ended too soon to prove anything");
        assert!(config.exists(), "OpenCode may run on without its config");
        assert!(!relay.answers());
        other.join().unwrap();
    });
    assert!(wait_gone(pid));
}

#[test]
fn a_relay_that_cant_start_refuses_the_launch() {
    crate::test_wall::require();
    let bench = bench("");
    let local = bench.opencode(CHAT, CONTEXT).ok().unwrap().launch().clone();
    let start = bench.chat_in("project");
    let no_relay = Err(std::io::Error::other("no port left"));
    let request = bench.runtime.next_request();
    let runtime = &bench.runtime;
    let answer = runtime.opencode_cloud_through(no_relay, request, &start, &|| false);
    assert!(
        matches!(&answer, Err(RuntimeError::Start(m)) if m.contains("no port left")),
        "{:?}",
        answer.err()
    );
    // Nothing was made, and the server that ran goes on.
    assert_eq!(bench.launch_folders(), 1);
    assert_eq!(bench.runtime.opencode_runs(&local), Ok(()));
}

#[test]
fn a_cloud_opencode_that_offers_anything_else_is_stopped() {
    crate::test_wall::require();
    for fault in [
        "extra provider",
        "extra model",
        "replaced model",
        "provider address",
        "model address",
        "model id",
        "local provider",
        "version 9.9.9",
        "in folder: extra provider",
        "in folder: model address",
        "in folder: another location",
    ] {
        let bench = bench(fault);
        let (answer, relay) = started(&bench);
        let error = answer.err().expect(fault);
        if fault.starts_with("in folder") {
            assert!(
                matches!(&error, RuntimeError::Refused(m) if m.to_string().contains("\"project\"")),
                "{fault}: {error:?}"
            );
        } else {
            assert!(
                matches!(error, RuntimeError::Start(_)),
                "{fault}: {error:?}"
            );
        }
        assert!(!bench.is_running(), "{fault}");
        assert!(!relay.answers(), "{fault}");
        assert_eq!(bench.launch_folders(), 0, "{fault}");
    }
}

#[test]
fn an_error_of_a_cloud_start_quotes_neither_password_nor_token() {
    crate::test_wall::require();
    let bench = bench("tells");
    let (answer, relay) = started(&bench);
    let error = answer.err().unwrap().to_string();
    assert!(error.contains("<password> <password>"), "{error}");
    assert!(!relay.answers());
}

#[test]
fn a_cloud_start_is_refused_where_a_local_one_is() {
    crate::test_wall::require();
    let outranked = bench_with("", |config| {
        config.opencode_system_config = std::env::temp_dir();
    });
    let theirs = testing::serve(|_, _, _| (200, Value::Null));
    let taken = theirs.addr;
    let foreign = bench_with("", |config| config.opencode.addr = taken);
    for (bench, why) in [(outranked, "outrank"), (foreign, "didn't start")] {
        let (answer, relay) = started(&bench);
        let error = answer.err().expect(why);
        assert!(
            matches!(&error, RuntimeError::Start(m) if m.contains(why)),
            "{error:?}"
        );
        assert!(!relay.answers(), "{why}");
        assert_eq!(bench.launch_folders(), 0, "{why}");
    }
}

#[test]
fn without_a_watch_over_the_relay_the_launch_is_refused() {
    crate::test_wall::require();
    let bench = bench("");
    bench.runtime.no_watch.store(true, Ordering::SeqCst);
    let (answer, relay) = started(&bench);
    let error = answer.err().unwrap();
    assert!(
        matches!(&error, RuntimeError::Start(m) if m.contains("no watch over the relay")),
        "{error:?}"
    );
    assert!(!bench.is_running());
    assert!(!relay.answers());
    assert_eq!(bench.launch_folders(), 0);
}

#[test]
fn a_local_start_takes_no_cloud_model() {
    crate::test_wall::require();
    let bench = bench("");
    bench.error(MODEL);
    assert!(!bench.is_running());
    assert_eq!(bench.launch_folders(), 0);
}

#[test]
fn a_cloud_start_that_is_no_longer_wanted_leaves_nothing() {
    crate::test_wall::require();
    let bench = bench("");
    // While it is being prepared.
    let ended = || bench.launch_folders() > 0;
    let request = bench.runtime.next_request();
    let (answer, relay) = started_as(&bench, request, &ended);
    assert_eq!(answer.err(), Some(RuntimeError::TurnNotWanted));
    assert!(!relay.answers());
    assert_eq!(bench.launch_folders(), 0);

    // While it waits for another start or an answer.
    let turn = bench.runtime.free_turn().unwrap();
    let waited = &bench.runtime.waited;
    let ended = || waited.load(Ordering::SeqCst) > 0;
    let request = bench.runtime.next_request();
    let (answer, relay) = started_as(&bench, request, &ended);
    drop(turn);
    assert_eq!(answer.err(), Some(RuntimeError::TurnNotWanted));
    assert!(!relay.answers());
    assert!(!bench.is_running());
    assert_eq!(bench.launch_folders(), 0);
}

#[test]
fn neither_kind_of_start_replaces_the_server_of_a_later_request() {
    crate::test_wall::require();
    let overtaken = |error: Option<RuntimeError>| matches!(&error, Some(RuntimeError::Refused(m)) if m.to_string().contains("asked later"));
    let bench = bench("");
    // An older cloud start, before it looks through the folder.
    let older = bench.runtime.next_request();
    let local = bench.opencode(CHAT, CONTEXT).ok().unwrap().launch().clone();
    let looked = Cell::new(false);
    let ended = || {
        looked.set(looked.get() || bench.launch_folders() > 1);
        false
    };
    let (answer, relay) = started_as(&bench, older, &ended);
    assert!(overtaken(answer.err()));
    assert!(!looked.get());
    assert!(!relay.answers());
    assert_eq!(bench.runtime.opencode_runs(&local), Ok(()));

    // An older local start after a later cloud one.
    let older = bench.runtime.next_request();
    let cloud = started(&bench).0.unwrap();
    let start = bench.chat_in("project");
    let runtime = &bench.runtime;
    let answer = runtime.opencode_for(older, CHAT, CONTEXT, &start, &|| false);
    assert!(overtaken(answer.err()));
    assert_eq!(bench.runtime.cloud_opencode_runs(&cloud), Ok(()));

    // A later request that comes while the cloud start is prepared.
    let asked = Cell::new(false);
    let ended = || {
        if !asked.get() && bench.launch_folders() > 1 {
            asked.set(true);
            assert!(bench.opencode(CHAT, CONTEXT).is_ok());
        }
        false
    };
    let request = bench.runtime.next_request();
    let (answer, relay) = started_as(&bench, request, &ended);
    assert!(asked.get());
    assert!(overtaken(answer.err()));
    assert!(!relay.answers());
    assert_eq!(bench.launch_folders(), 1);
}
