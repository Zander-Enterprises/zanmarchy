//! OpenCode's server, the agent between Rook and Ollama, set up so that a
//! prompt can only reach the one model Rook just found to be local. See
//! "OpenCode" in docs/rook-runtime.md.

use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::children::{Children, Name, Program, Started, lock};
use super::locality::Loopback;
use super::{ChatModel, Runtime, RuntimeError, Turn, http, ollama};
use crate::engines::KEPT_ENV;
use crate::random::random_hex;
use crate::store::file;

/// OpenCode's fixed port on loopback.
pub const PORT: u16 = 4096;

/// Where OpenCode reads a config that outranks every other one.
pub const SYSTEM_CONFIG: &str = "/etc/opencode";

/// The versions whose source was read for the options, the API and the policy
/// order used here. Another may treat the config differently, so it is refused.
const KNOWN_VERSIONS: [&str; 2] = ["2.5.1", "2.6.6"];

/// Rook's own provider name. OpenCode's built-in `ollama` provider would also
/// offer Ollama's cloud models.
const PROVIDER: &str = "rook-local";
const PACKAGE: &str = "@opencode/ai/providers/openai-compatible";

/// Turns off what OpenCode would otherwise read or fetch by itself.
const SWITCHES: [&str; 4] = [
    "OPENCODE_CONFIG_PROJECT_DISABLE",
    "OPENCODE_DISABLE_MODELS_FETCH",
    "OPENCODE_DISABLE_FREE_MODELS",
    "OPENCODE_DISABLE_CLAUDE_CODE",
];

/// OpenCode's config inside a launch's folder.
const CONFIG_DIR: &str = "config/opencode";
const CONFIG_FILE: &str = "opencode.json";

const CHECK_LIMIT: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(100);

/// `opencode serve` on loopback, with the kept part of the environment `var`
/// reads. The rest could hold another provider's key, a proxy or an OpenCode
/// setting.
pub(super) fn program(var: impl Fn(&str) -> Option<OsString>) -> Program {
    let port = PORT.to_string();
    Program {
        command: "opencode".into(),
        args: ["serve", "--hostname", "127.0.0.1", "--port", &port]
            .map(OsString::from)
            .into(),
        dir: None,
        env: KEPT_ENV
            .iter()
            .filter_map(|name| Some((name.into(), var(name)?)))
            .collect(),
        clear_env: true,
        addr: Loopback::port(PORT),
        ready_within: Duration::from_secs(30),
    }
}

/// A checked OpenCode server and the turn it was checked for. Every prompt
/// must name `model()`: without one, OpenCode picks a model itself.
pub struct OpenCode<'a> {
    children: &'a Children,
    client: Client,
    model: String,
    _turn: Turn<'a>,
}

impl OpenCode<'_> {
    /// The model as OpenCode's API names it.
    pub fn model(&self) -> Value {
        json!({ "providerID": PROVIDER, "id": self.model })
    }

    /// Sends one request with the server's password, and only to the server
    /// Rook started.
    pub fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError> {
        self.client.call(self.children, method, path, body, limit)
    }
}

/// The server Rook started last.
pub(super) struct Launched {
    setup: Setup,
    client: Client,
    /// `None` until the server passed its first check.
    version: Option<String>,
    folder: LaunchFolder,
}

/// Holds the password, so it has no `Debug`.
#[derive(Clone)]
struct Client {
    addr: Loopback,
    authorization: String,
}

impl Client {
    fn new(addr: Loopback, password: &str) -> Client {
        let login = base64(format!("opencode:{password}").as_bytes());
        Client {
            addr,
            authorization: format!("Basic {login}"),
        }
    }

    fn call(
        &self,
        children: &Children,
        method: &str,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError> {
        let check_server = || {
            if children.listens(Name::OpenCode, self.addr) {
                return Ok(());
            }
            Err(foreign_server(self.addr))
        };
        let login = http::Login {
            header: &self.authorization,
            check_server: &check_server,
        };
        http::json_as(self.addr, Some(login), method, path, body, limit)
    }

    /// Checks that the server is a known version and offers `setup`'s model
    /// and nothing else. Returns the version.
    fn check(&self, children: &Children, setup: &Setup) -> Result<String, RuntimeError> {
        let get = |path| self.call(children, "GET", path, None, CHECK_LIMIT);
        let info = get("/api/info")?;
        let version = info["version"].as_str().unwrap_or_default();
        if !KNOWN_VERSIONS.contains(&version) {
            return Err(RuntimeError::Start(format!(
                "OpenCode {version:?} is not a version Rook knows ({})",
                KNOWN_VERSIONS.join(", ")
            )));
        }
        setup.check_provider(&get("/api/provider")?)?;
        setup.check_model(&get("/api/model")?)?;
        Ok(version.to_string())
    }
}

/// What one OpenCode server is started for.
#[derive(Clone, PartialEq, Eq)]
struct Setup {
    model: String,
    context: u32,
    ollama: Loopback,
}

impl Setup {
    fn base_url(&self) -> String {
        format!("http://{}/v1", self.ollama)
    }

    /// Rook's whole OpenCode config. It is the global config file because the
    /// earliest file's policies win: no later one can allow another provider.
    fn config(&self) -> Value {
        let deny = |action: &str| json!({ "action": action, "resource": "*", "effect": "deny" });
        // The rule to ask comes after these agents' own rules and would loosen
        // them, so what OpenCode denies them is denied again.
        let helper = json!({ "permissions": [deny("question"), deny("subagent")] });
        json!({
            "update": "disable",
            "share": "disabled",
            "automations": false,
            "model": format!("{PROVIDER}/{}", self.model),
            "providers": { PROVIDER: {
                "name": "Ollama on this PC",
                "package": PACKAGE,
                "settings": { "baseURL": self.base_url() },
                "models": { self.model.as_str(): {
                    "capabilities": { "tools": true, "input": ["text"], "output": ["text"] },
                    // Room for the answer, inside the context.
                    "limit": { "context": self.context, "output": self.context / 4 },
                }},
            }},
            "policies": [
                deny("provider.use"),
                { "action": "provider.use", "resource": PROVIDER, "effect": "allow" },
                deny("websearch.use"),
                // Drops the skills it finds in the owner's `~/.agents`.
                deny("skill.use"),
                deny("experimental.server.pair"),
                // An approval counts once: none is saved, and a saved one is
                // ignored.
                deny("experimental.permission.save"),
                // A command could read the server's password (#34). A session's
                // own permissions can't lift a policy.
                { "action": "tool.use", "resource": "shell:*", "effect": "deny" },
            ],
            // The last match wins.
            "permissions": [
                { "action": "*", "resource": "*", "effect": "ask" },
                deny("shell"),
            ],
            "agents": {
                "general": helper,
                "explore": helper,
                "title": { "permissions": [deny("*")] },
                "summary": { "permissions": [deny("*")] },
            },
        })
    }

    fn check_provider(&self, answer: &Value) -> Result<(), RuntimeError> {
        let provider = the_only(answer, "provider")?;
        let expected = provider["id"] == PROVIDER
            && provider["package"] == PACKAGE
            && provider["settings"]["baseURL"] == self.base_url();
        if !expected {
            return Err(not_rooks("provider", provider));
        }
        Ok(())
    }

    /// A model may carry its own ID, package and address, which win over its
    /// provider's.
    fn check_model(&self, answer: &Value) -> Result<(), RuntimeError> {
        let model = the_only(answer, "model")?;
        let unset_or = |value: &Value, expected: &str| value.is_null() || value == expected;
        let expected = model["id"] == self.model.as_str()
            && model["providerID"] == PROVIDER
            && unset_or(&model["modelID"], &self.model)
            && unset_or(&model["package"], PACKAGE)
            && unset_or(&model["settings"]["baseURL"], &self.base_url());
        if !expected {
            return Err(not_rooks("model", model));
        }
        Ok(())
    }
}

/// The one entry of a list OpenCode answers as `{"data": [...]}`.
fn the_only<'a>(answer: &'a Value, what: &str) -> Result<&'a Value, RuntimeError> {
    match answer["data"].as_array().map(Vec::as_slice) {
        Some([one]) => Ok(one),
        Some([]) => Err(RuntimeError::NotReady(format!(
            "OpenCode lists no {what} yet"
        ))),
        Some(list) => Err(RuntimeError::NotLocal(format!(
            "OpenCode offers {} {what}s, not only Rook's",
            list.len()
        ))),
        None => Err(RuntimeError::Protocol(format!(
            "OpenCode listed no {what}s"
        ))),
    }
}

/// Names only the ID: the rest of the entry could hold a key.
fn not_rooks(what: &str, entry: &Value) -> RuntimeError {
    RuntimeError::NotLocal(format!(
        "OpenCode's {what} {} is not set up as Rook set it",
        entry["id"]
    ))
}

fn foreign_server(addr: Loopback) -> RuntimeError {
    RuntimeError::Start(format!(
        "a program that Rook didn't start answers on {addr}; close it first"
    ))
}

impl Runtime {
    /// OpenCode ready to use `model`, a local Ollama model with `context`
    /// tokens, and only that. Starts it when it isn't running or was started
    /// for another model, and checks it each time. If a check fails, OpenCode
    /// is stopped and nothing is sent to it.
    pub fn opencode(&self, model: &str, context: u32) -> Result<OpenCode<'_>, RuntimeError> {
        let elsewhere = |endpoint: &str| {
            RuntimeError::NotLocal(format!(
                "OpenCode may use only a model on this machine, not one at {endpoint}"
            ))
        };
        let model = ollama::full_name(model);
        let turn = match self.use_chat_model(&model)? {
            ChatModel::Ready(turn) => turn,
            ChatModel::LeavesMachine { endpoint } => return Err(elsewhere(&endpoint)),
        };
        let endpoint = self.ollama.endpoint();
        let setup = Setup {
            model,
            context,
            ollama: endpoint
                .loopback()
                .ok_or_else(|| elsewhere(&endpoint.to_string()))?,
        };
        match self.checked_opencode(&setup) {
            Ok(client) => Ok(OpenCode {
                children: &self.children,
                client,
                model: setup.model,
                _turn: turn,
            }),
            Err(error) => {
                self.stop_opencode();
                Err(error)
            }
        }
    }

    /// The version of the OpenCode Rook runs, or nothing.
    pub(super) fn opencode_version(&self) -> String {
        if !self.children.is_running(Name::OpenCode) {
            return String::new();
        }
        let launched = lock(&self.opencode);
        launched
            .as_ref()
            .and_then(|l| l.version.clone())
            .unwrap_or_default()
    }

    /// Called only with the turn held, so one caller at a time starts, checks
    /// or stops OpenCode.
    fn checked_opencode(&self, setup: &Setup) -> Result<Client, RuntimeError> {
        refuse_system_config(&self.config.opencode_system_config)?;
        if let Some(client) = self.running_opencode(setup) {
            // It passed before, so nothing here can still be settling.
            client.check(&self.children, setup)?;
            return Ok(client);
        }
        let client = self.launch_opencode(setup)?;
        let version = self.wait_until_checked(&client, setup)?;
        if let Some(launched) = lock(&self.opencode).as_mut() {
            launched.version = Some(version);
        }
        Ok(client)
    }

    fn running_opencode(&self, setup: &Setup) -> Option<Client> {
        if !self.children.is_running(Name::OpenCode) {
            return None;
        }
        let launched = lock(&self.opencode);
        let checked = launched
            .as_ref()
            .filter(|l| l.setup == *setup && l.version.is_some())?;
        Some(checked.client.clone())
    }

    fn launch_opencode(&self, setup: &Setup) -> Result<Client, RuntimeError> {
        self.stop_opencode();
        let data = self.config.data.as_deref().ok_or_else(|| {
            RuntimeError::Start("neither XDG_DATA_HOME nor HOME names a folder".into())
        })?;
        // 256 bits, new for each launch.
        let password = random_hex::<32>()
            .map_err(|e| RuntimeError::Start(format!("no password for OpenCode: {e}")))?;
        let folder = LaunchFolder::new(data, &setup.config())?;
        let mut program = self.config.opencode.clone();
        prepare(&mut program, &folder, &password);
        let client = Client::new(program.addr, &password);
        *lock(&self.opencode) = Some(Launched {
            setup: setup.clone(),
            client: client.clone(),
            version: None,
            folder,
        });
        match self.children.start(Name::OpenCode, &program)? {
            Started::Now | Started::Already => Ok(client),
            Started::NotRooks => Err(foreign_server(program.addr)),
        }
    }

    fn stop_opencode(&self) {
        let ended = self.children.stop(Name::OpenCode);
        self.forget_opencode(ended);
    }

    /// Forgets the server Rook stopped, and removes its folder if it `ended`.
    /// If not, for example because another thread is still stopping it, the
    /// folder stays: OpenCode must not run on without its config.
    pub(super) fn forget_opencode(&self, ended: bool) {
        let launched = lock(&self.opencode).take();
        if let Some(launched) = launched.filter(|_| ended) {
            launched.folder.remove();
        }
    }

    /// Repeats the check of a new server while it only lacks an answer: it
    /// answers before it has read its config. Anything it says that isn't as
    /// Rook set it is an error at once.
    fn wait_until_checked(&self, client: &Client, setup: &Setup) -> Result<String, RuntimeError> {
        let started = Instant::now();
        loop {
            let error = match client.check(&self.children, setup) {
                Ok(version) => return Ok(version),
                Err(error) => error,
            };
            if !self.children.is_running(Name::OpenCode) {
                return Err(RuntimeError::Start(
                    "OpenCode ended while Rook checked it".into(),
                ));
            }
            let settling = matches!(
                error,
                RuntimeError::NotReady(_) | RuntimeError::NotRunning(_) | RuntimeError::TimedOut(_)
            );
            if !settling || started.elapsed() > self.config.opencode.ready_within {
                return Err(error);
            }
            std::thread::sleep(TICK);
        }
    }
}

/// Refuses to run beside a system-wide OpenCode config: it outranks Rook's and
/// OpenCode has no switch to ignore it. One that can't be looked at counts.
fn refuse_system_config(path: &Path) -> Result<(), RuntimeError> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        _ => Err(RuntimeError::Start(format!(
            "{} exists, and its settings would outrank Rook's",
            path.display()
        ))),
    }
}

/// The folders of one launch, under a random name in Rook's data folder.
/// OpenCode loads settings, plugins, agents and instructions from its config
/// folder, and saved approvals and logins from its data folder, so a launch
/// never reads what an earlier one left.
struct LaunchFolder {
    /// The real path, without links.
    root: PathBuf,
    /// What Rook made in it, outermost first.
    made: Vec<PathBuf>,
}

impl LaunchFolder {
    fn new(data: &Path, config: &Value) -> Result<LaunchFolder, RuntimeError> {
        let make = |dir: &Path| {
            let made = file::make_dir(dir);
            made.map_err(|e| RuntimeError::Start(e.to_string()))
        };
        let at = |path: &Path, e: io::Error| {
            let path = path.display();
            RuntimeError::Start(format!("{path}: {e}"))
        };
        let all = data.join("opencode");
        make(data)?;
        make(&all)?;
        let name = random_hex::<16>().map_err(|e| at(&all, e))?;
        let mut folder = LaunchFolder {
            root: all.canonicalize().map_err(|e| at(&all, e))?.join(name),
            made: Vec::new(),
        };
        for dir in ["", "config", CONFIG_DIR, "data", "state", "cache", "work"] {
            let dir = folder.root.join(dir);
            make(&dir)?;
            folder.made.push(dir);
        }
        // Read-only, because OpenCode loads a changed config while it runs.
        let dir = folder.root.join(CONFIG_DIR);
        let file = dir.join(CONFIG_FILE);
        fs::write(&file, config.to_string())
            .and_then(|()| fs::set_permissions(&file, Permissions::from_mode(0o400)))
            .and_then(|()| fs::set_permissions(&dir, Permissions::from_mode(0o500)))
            .map_err(|e| at(&file, e))?;
        Ok(folder)
    }

    /// Removes the config and the folders Rook made, except those that still
    /// hold something: what OpenCode wrote stays. Call it only once OpenCode
    /// has ended, since it would run on without its config. Does nothing if a
    /// link now leads elsewhere.
    fn remove(self) {
        let config = self.root.join(CONFIG_DIR);
        if config.canonicalize().ok().as_ref() != Some(&config) {
            return;
        }
        let _ = fs::set_permissions(&config, Permissions::from_mode(file::DIR_MODE));
        let _ = fs::remove_file(config.join(CONFIG_FILE));
        for dir in self.made.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

/// Gives `program` the folders of this launch, so it never reads the owner's
/// OpenCode config or logins. The password goes in the environment, which only
/// the owner can read; every user can read a command line.
fn prepare(program: &mut Program, folder: &LaunchFolder, password: &str) {
    let env = &mut program.env;
    for (name, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_CACHE_HOME", "cache"),
    ] {
        env.push((name.into(), folder.root.join(dir).into()));
    }
    env.extend(SWITCHES.map(|name| (OsString::from(name), OsString::from("1"))));
    env.push(("OPENCODE_PASSWORD".into(), password.into()));
    program.dir = Some(folder.root.join("work"));
}

/// Standard base64, which HTTP Basic auth needs.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let bits = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        for i in 0..4 {
            if i > chunk.len() {
                out.push('=');
                continue;
            }
            let index = (bits >> (18 - 6 * i)) & 63;
            out.push(char::from(ALPHABET[index as usize]));
        }
    }
    out
}

#[cfg(test)]
mod tests;
