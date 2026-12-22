//! OpenCode against a stand-in server that this test program runs as a child.
//! Those tests start and signal processes, so they run only inside the wall
//! of tests/walled.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

use super::*;
use crate::runtime::Config;
use crate::runtime::locality::Endpoint;
use crate::runtime::testing::{self, free_port, is_gone, wait_gone};

const CHAT: &str = "qwen3.5:4b-q4_K_M";
const OTHER: &str = "qwen3.5:9b-q4_K_M";
const CLOUD: &str = "tiny:latest";
const CONTEXT: u32 = 16_384;

/// A runtime whose OpenCode is the stand-in, in a data folder of its own.
/// Dropping the runtime stops the stand-in; the files go with the wall's
/// `/tmp`.
struct Bench {
    runtime: Runtime,
    data: PathBuf,
    /// Where the stand-in writes one line for each launch.
    launches: PathBuf,
}

impl Bench {
    /// `fault` is what the stand-in does wrong; see `fake_opencode`.
    fn new(fault: &str) -> Bench {
        Bench::with(fault, |_| {})
    }

    fn with(fault: &str, change: impl FnOnce(&mut Config)) -> Bench {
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
        let data = testing::temp_file("opencode");
        let launches = testing::temp_file("launches");
        let addr = free_port();
        let mut config = Config::from_env();
        config.ollama = Endpoint::parse(&ollama.fake.addr.to_string(), ollama::DEFAULT_PORT);
        config.comfyui.addr = Loopback::port(1);
        config.data = Some(data.clone());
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
            ("ROOK_FAKE_LAUNCHES".into(), launches.clone().into()),
        ]);
        change(&mut config);
        Bench {
            runtime: Runtime::new(config),
            data,
            launches,
        }
    }

    /// The arguments and environment of each launch so far.
    fn launches(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(&self.launches).unwrap_or_default();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn error(&self, model: &str) -> RuntimeError {
        let answer = self.runtime.opencode(model, CONTEXT);
        answer.err().expect("OpenCode should be refused")
    }

    fn is_running(&self) -> bool {
        self.runtime.children.is_running(Name::OpenCode)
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

/// Not a test: a stand-in for `opencode serve`. It wants the password from
/// its environment, offers what its config file says, and ends when asked for
/// `/crash`. Does nothing when run by hand.
#[test]
#[ignore]
fn fake_opencode() {
    let (Ok(addr), Ok(launches)) = (
        std::env::var("ROOK_FAKE_ADDR"),
        std::env::var("ROOK_FAKE_LAUNCHES"),
    ) else {
        return;
    };
    let fault = std::env::var("ROOK_FAKE_FAULT").unwrap();
    if fault == "stubborn" {
        // SAFETY: ignoring a signal touches no memory.
        unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
    }
    let args: Vec<String> = std::env::args().collect();
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(launches)
        .unwrap();
    writeln!(log, "{}", json!({ "args": args, "env": env })).unwrap();

    let config = Path::new(&env["XDG_CONFIG_HOME"]).join("opencode/opencode.json");
    let config: Value = serde_json::from_slice(&std::fs::read(config).unwrap()).unwrap();
    let mut password = env["OPENCODE_PASSWORD"].clone();
    if fault == "password" {
        password = "another".into();
    }
    let login = Client::new(free_port(), &password).authorization;
    let mut booting = fault == "slow";
    let mut provider_lists = 0;
    for stream in TcpListener::bind(addr).unwrap().incoming().flatten() {
        let Some((path, authorization)) = read_request(&stream) else {
            continue;
        };
        if authorization.as_deref() != Some(login.as_str()) {
            reply(stream, 401, &json!({"error": "unauthorized"}));
            continue;
        }
        if path == "/api/provider" {
            provider_lists += 1;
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
                None => reply(stream, 404, &json!({"error": "not found"})),
            },
        }
    }
}

/// The path and `Authorization` header, or nothing for a connection that only
/// tried the port.
fn read_request(stream: &TcpStream) -> Option<(String, Option<String>)> {
    let mut lines = BufReader::new(stream).lines().map_while(Result::ok);
    let path = lines.next()?.split(' ').nth(1)?.to_string();
    let authorization = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| Some(line.strip_prefix("Authorization: ")?.to_string()))
        .last();
    Some((path, authorization))
}

fn reply(mut stream: TcpStream, status: u16, body: &Value) {
    let body = body.to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

/// What a server with `config` answers, changed by `fault`.
fn offer(path: &str, config: &Value, fault: &str) -> Option<Value> {
    let (id, provider) = config["providers"].as_object()?.iter().next()?;
    let (model, _) = provider["models"].as_object()?.iter().next()?;
    let elsewhere = "http://192.0.2.7:11434/v1";
    let data = match path {
        "/api/info" => {
            let version = if fault == "version" { "9.9.9" } else { "2.5.1" };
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
            list
        }
        _ => return None,
    };
    Some(json!({ "location": {}, "data": data }))
}

#[test]
fn opencode_starts_once_with_a_password_and_only_rooks_model() {
    crate::test_wall::require();
    let bench = Bench::new("slow");
    let opencode = bench.runtime.opencode(CHAT, CONTEXT).ok().unwrap();
    assert_eq!(
        opencode.model(),
        json!({"providerID": "rook-local", "id": CHAT})
    );
    drop(opencode);
    assert_eq!(bench.runtime.opencode_version(), "2.5.1");
    assert!(bench.runtime.opencode(CHAT, CONTEXT).is_ok());

    let launches = bench.launches();
    assert_eq!(launches.len(), 1, "a second use started it again");
    let password = launches[0]["env"]["OPENCODE_PASSWORD"].as_str().unwrap();
    assert_eq!(password.len(), 64);
    assert!(!launches[0]["args"].to_string().contains(password));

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

#[test]
fn a_launch_reads_nothing_an_earlier_one_left() {
    crate::test_wall::require();
    let bench = Bench::new("");
    assert!(bench.runtime.opencode(CHAT, CONTEXT).is_ok());
    let first = folder(&bench.launches()[0], "XDG_CONFIG_HOME").join("opencode");
    fs::set_permissions(&first, Permissions::from_mode(0o700)).unwrap();
    let planted = [first.join("opencode.jsonc"), first.join("plugin/x.js")];
    fs::create_dir(first.join("plugin")).unwrap();
    for file in &planted {
        fs::write(file, "{}").unwrap();
    }
    let database = folder(&bench.launches()[0], "XDG_DATA_HOME").join("opencode.db");
    fs::write(&database, "").unwrap();

    // Another model needs a new launch.
    assert!(bench.runtime.opencode(OTHER, CONTEXT).is_ok());
    let second = &bench.launches()[1];
    let config = folder(second, "XDG_CONFIG_HOME").join("opencode");
    assert_eq!(names_in(&config), [CONFIG_FILE]);
    for name in ["XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"] {
        assert!(names_in(&folder(second, name)).is_empty(), "{name}");
    }

    // Rook removed its own file, and nothing it didn't make.
    assert!(!first.join(CONFIG_FILE).exists());
    assert!(planted.iter().all(|file| file.exists()));
    assert!(database.exists());

    // Nothing was added to the second folder, so all of it goes.
    bench.runtime.stop_all();
    let root = folder(second, "XDG_CONFIG_HOME");
    assert!(!root.parent().unwrap().exists());
}

#[test]
fn rook_exiting_keeps_the_config_of_an_opencode_still_being_stopped() {
    crate::test_wall::require();
    // It ignores SIGTERM, so stopping it takes the whole grace period.
    let bench = Bench::new("stubborn");
    assert!(bench.runtime.opencode(CHAT, CONTEXT).is_ok());
    let pid = bench.runtime.children.pid(Name::OpenCode).unwrap();
    let home = folder(&bench.launches()[0], "XDG_CONFIG_HOME");
    let config = home.join("opencode").join(CONFIG_FILE);
    std::thread::scope(|scope| {
        // Another model: this thread stops the first OpenCode.
        let other = scope.spawn(|| bench.error(OTHER));
        let started = Instant::now();
        while bench.runtime.children.pid(Name::OpenCode).is_some() {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        bench.runtime.stop_all();
        let kept = config.exists();
        assert!(!is_gone(pid), "it ended too soon to prove anything");
        assert!(kept, "OpenCode ran on without its config");
        assert_eq!(other.join().unwrap(), RuntimeError::Exiting);
    });
    assert!(wait_gone(pid));
}

#[test]
fn a_folder_that_became_a_link_is_not_cleaned_up() {
    // Only so that the files go with the wall's `/tmp`.
    crate::test_wall::require();
    let data = testing::temp_file("linked");
    let folder = LaunchFolder::new(&data, &json!({})).unwrap();
    let root = folder.root.clone();
    let (config, moved) = (root.join("config"), root.join("moved"));
    fs::rename(&config, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &config).unwrap();
    folder.remove();
    assert!(moved.join("opencode").join(CONFIG_FILE).exists());
}

#[test]
fn opencode_gets_nothing_else_of_rooks_environment() {
    crate::test_wall::require();
    let bench = Bench::new("");
    assert!(bench.runtime.opencode(CHAT, CONTEXT).is_ok());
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
            || name.starts_with("ROOK_FAKE_");
        assert!(known, "OpenCode was given {name}");
    }
    let own = bench.data.join("opencode");
    for name in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
    ] {
        let dir = env[name].as_str().unwrap();
        assert!(Path::new(dir).starts_with(&own), "{name} is {dir}");
    }
    for name in SWITCHES {
        assert_eq!(env[name], "1", "{name}");
    }
}

#[test]
fn a_crashed_opencode_is_started_again_with_a_new_password() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let opencode = bench.runtime.opencode(CHAT, CONTEXT).ok().unwrap();
    let pid = bench.runtime.children.pid(Name::OpenCode).unwrap();
    assert!(opencode.call("GET", "/crash", None, CHECK_LIMIT).is_err());
    assert!(wait_gone(pid));
    drop(opencode);

    assert!(bench.runtime.opencode(CHAT, CONTEXT).is_ok());
    let launches = bench.launches();
    assert_eq!(launches.len(), 2);
    let password = |launch: &Value| launch["env"]["OPENCODE_PASSWORD"].clone();
    assert_ne!(password(&launches[0]), password(&launches[1]));
}

#[test]
fn another_model_or_context_gets_an_opencode_of_its_own() {
    crate::test_wall::require();
    let bench = Bench::new("");
    assert!(bench.runtime.opencode(CHAT, CONTEXT).is_ok());
    let first = bench.runtime.children.pid(Name::OpenCode).unwrap();
    let opencode = bench.runtime.opencode(OTHER, CONTEXT).ok().unwrap();
    assert_eq!(opencode.model()["id"], OTHER);
    assert!(wait_gone(first));
    assert_eq!(bench.launches().len(), 2);
    drop(opencode);

    assert!(bench.runtime.opencode(OTHER, CONTEXT / 2).is_ok());
    assert_eq!(bench.launches().len(), 3);
}

#[test]
fn a_running_opencode_that_changed_is_stopped_at_once() {
    crate::test_wall::require();
    // Its second provider list is empty, and later ones are right again.
    let bench = Bench::new("empties");
    assert!(bench.runtime.opencode(CHAT, CONTEXT).is_ok());
    let error = bench.error(CHAT);
    assert!(matches!(error, RuntimeError::NotReady(_)), "{error:?}");
    assert!(!bench.is_running());
}

#[test]
fn the_password_goes_only_to_the_server_rook_started() {
    crate::test_wall::require();
    let bench = Bench::new("");
    assert!(bench.runtime.opencode(CHAT, CONTEXT).is_ok());
    let theirs = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = Loopback::new(theirs.local_addr().unwrap()).unwrap();
    let client = Client::new(addr, "secret");
    let limit = Duration::from_millis(200);
    let answer = client.call(&bench.runtime.children, "GET", "/api/info", None, limit);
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
fn an_unknown_version_is_stopped() {
    crate::test_wall::require();
    let bench = Bench::new("version");
    let error = bench.error(CHAT);
    assert!(
        matches!(&error, RuntimeError::Start(m) if m.contains("9.9.9")),
        "{error:?}"
    );
    assert!(!bench.is_running());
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
    assert!(bench.runtime.opencode(CHAT, CONTEXT).is_ok());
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
        ollama: Loopback::port(11434),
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
    assert_eq!(
        config["permissions"],
        json!([
            {"action": "*", "resource": "*", "effect": "ask"},
            {"action": "shell", "resource": "*", "effect": "deny"},
        ])
    );
    let denied = |action: &str| json!({"action": action, "resource": "*", "effect": "deny"});
    let helper = json!([denied("question"), denied("subagent")]);
    let nothing = json!([denied("*")]);
    for (agent, permissions) in [
        ("general", &helper),
        ("explore", &helper),
        ("title", &nothing),
        ("summary", &nothing),
    ] {
        assert_eq!(&config["agents"][agent]["permissions"], permissions);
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
