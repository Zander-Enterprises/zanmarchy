//! OpenCode's server, the agent between Rook and Ollama, set up so that a
//! prompt can only reach the one model Rook just found to be local. See
//! "OpenCode" in docs/rook-runtime.md.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Permissions};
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

mod cleanup;

/// OpenCode's fixed port on loopback.
pub const PORT: u16 = 4096;

/// Where OpenCode reads a config that outranks every other one.
pub const SYSTEM_CONFIG: &str = "/etc/opencode";

/// The versions Rook uses, each with where the pass of its real token gate is
/// recorded. Their source was also read for the options, the API and the policy
/// order used here. Any other is refused, and nothing in Rook skips that. A
/// version is added only together with its record: see docs/rook-engines.md.
const KNOWN_VERSIONS: [(&str, &str); 1] = [("2.6.6", "issue #35, comment 7220")];

/// Rook's own provider name. OpenCode's built-in `ollama` provider would also
/// offer Ollama's cloud models.
const PROVIDER: &str = "rook-local";
const PACKAGE: &str = "@opencode/ai/providers/openai-compatible";

/// Turns off what OpenCode would otherwise read or fetch by itself.
const SWITCHES: [&str; 5] = [
    "OPENCODE_CONFIG_PROJECT_DISABLE",
    "OPENCODE_DISABLE_MODELS_FETCH",
    "OPENCODE_DISABLE_FREE_MODELS",
    "OPENCODE_DISABLE_CLAUDE_CODE",
    // For the `git` it runs in a session's folder: fetching a missing object
    // can start a program that the folder's own Git config names.
    "GIT_NO_LAZY_FETCH",
];

/// Every request an adapter may send. A name ending in `_` stands for one ID
/// that starts so. OpenCode's API can also run commands without its shell
/// tool, approve for good and change its config, so nothing else is let
/// through: see "OpenCode" in docs/rook-runtime.md.
const ROUTES: [(&str, &str); 9] = [
    ("POST", "/api/session"),
    ("GET", "/api/session/active"),
    ("GET", "/api/session/ses_"),
    ("POST", "/api/session/ses_/prompt"),
    ("POST", "/api/session/ses_/interrupt"),
    ("GET", "/api/session/ses_/message?order=desc&limit=200"),
    ("GET", "/api/session/ses_/message/msg_"),
    ("GET", "/api/session/ses_/permission"),
    ("POST", "/api/session/ses_/permission/per_/reply"),
];

fn is_route(method: &str, path: &str) -> bool {
    let same = |known: &str, part: &str| match part.strip_prefix(known) {
        Some(id) if known.ends_with('_') => {
            !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
        }
        rest => rest == Some(""),
    };
    ROUTES.iter().any(|(known, route)| {
        *known == method
            && route.split('/').count() == path.split('/').count()
            && route
                .split('/')
                .zip(path.split('/'))
                .all(|(r, p)| same(r, p))
    })
}

/// OpenCode's config inside a launch's folder.
const CONFIG_DIR: &str = "config/opencode";
const CONFIG_FILE: &str = "opencode.json";

pub(super) const CHECK_LIMIT: Duration = Duration::from_secs(10);
const INTERRUPT_LIMIT: Duration = Duration::from_secs(5);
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
    launch: Launch,
    turn: Turn,
}

impl OpenCode<'_> {
    /// The model as OpenCode's API names it.
    pub fn model(&self) -> Value {
        json!({ "providerID": PROVIDER, "id": self.launch.setup.model })
    }

    pub fn launch(&self) -> &Launch {
        &self.launch
    }

    /// The turn, for a request that goes on. `opencode_held` takes it back.
    pub fn into_turn(self) -> Turn {
        self.turn
    }

    /// Sends one of the requests in `ROUTES` with the server's password, and
    /// only to the server Rook started.
    pub fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError> {
        self.launch.call(self.children, method, path, body, limit)
    }
}

/// One start of OpenCode. Its sessions end with it.
#[derive(Clone)]
pub struct Launch {
    setup: Setup,
    client: Client,
}

impl Launch {
    fn call(
        &self,
        children: &Children,
        method: &str,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError> {
        if !is_route(method, path) {
            return Err(RuntimeError::NotAllowed(format!(
                "Rook never sends OpenCode {method} {path}"
            )));
        }
        self.client.call(children, method, path, body, limit)
    }

    /// Checks that the server is a known version and offers its model and
    /// nothing else. Each request may take `limit`. Returns the version.
    fn check(&self, children: &Children, limit: Duration) -> Result<String, RuntimeError> {
        let get = |path| self.client.call(children, "GET", path, None, limit);
        let info = get("/api/info")?;
        let version = info["version"].as_str().unwrap_or_default();
        let known = KNOWN_VERSIONS.map(|(known, _)| known);
        if !known.contains(&version) {
            return Err(RuntimeError::Start(format!(
                "OpenCode {version:?} has no recorded pass of Rook's token gate, the test that \
                 it can't read your sign-ins; Rook needs version {}",
                known.join(" or ")
            )));
        }
        self.setup.check_provider(&get("/api/provider")?)?;
        self.setup.check_model(&get("/api/model")?)?;
        Ok(version.to_string())
    }
}

/// The server Rook started last.
pub(super) struct Launched {
    launch: Launch,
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
        let rule = |action: &str, effect: &str| json!({ "action": action, "resource": "*", "effect": effect });
        let deny = |action: &str| rule(action, "deny");
        let ask = |action: &str| rule(action, "ask");
        json!({
            "update": "disable",
            "share": "disabled",
            "automations": false,
            // Snapshots run git over the whole folder. A formatter or a
            // language server is a program that would start without asking.
            "snapshots": false,
            "formatter": false,
            "lsp": false,
            // Why only `read` stays is in docs/rook-engines.md. One of the
            // plugins removed here also changes a call's input after Rook has
            // seen it. `opencode.tools` can remove worktrees. The last one
            // reads `AGENTS.md` files at the start, through links too.
            "plugins": [
                "-opencode.tool.*",
                "opencode.tool.read",
                "-opencode.tools",
                "-opencode.tools.*",
                "-opencode.config.instruction",
            ],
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
            // The last match wins, so all that isn't named here is off. A path
            // outside the session's folder and its Git worktree asks as
            // "external_directory" first.
            "permissions": [
                deny("*"),
                ask("read"),
                ask("external_directory"),
            ],
            // These rules come after the agents' own and would loosen them.
            "agents": {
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

fn elsewhere(endpoint: &str) -> RuntimeError {
    RuntimeError::NotLocal(format!(
        "OpenCode may use only a model on this machine, not one at {endpoint}"
    ))
}

/// The turn for a model on this machine.
fn local(model: ChatModel) -> Result<Turn, RuntimeError> {
    match model {
        ChatModel::Ready(turn) => Ok(turn),
        ChatModel::LeavesMachine { endpoint } => Err(elsewhere(&endpoint)),
    }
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
        self.opencode_unless(model, context, &|| false)
    }

    /// The same, but gives up, and starts nothing, once `ended` says so.
    pub(crate) fn opencode_unless(
        &self,
        model: &str,
        context: u32,
        ended: &dyn Fn() -> bool,
    ) -> Result<OpenCode<'_>, RuntimeError> {
        let model = ollama::full_name(model);
        let turn = local(self.use_chat_model_unless(&model, ended)?)?;
        // Ollama may have taken a while to unload another model.
        if ended() {
            return Err(RuntimeError::TurnNotWanted);
        }
        let endpoint = self.ollama.endpoint();
        let setup = Setup {
            model,
            context,
            ollama: endpoint
                .loopback()
                .ok_or_else(|| elsewhere(&endpoint.to_string()))?,
        };
        match self.checked_opencode(&setup) {
            Ok(launch) => Ok(OpenCode {
                children: &self.children,
                launch,
                turn,
            }),
            Err(error) => {
                self.stop_opencode();
                Err(error)
            }
        }
    }

    /// The same OpenCode again, checked as `opencode` does. It never starts
    /// one: if `launch` has ended, so have its sessions. One that only didn't
    /// answer in time is not used, but runs on: it may just be busy, and
    /// stopping it would end every conversation in it.
    pub fn opencode_again(&self, launch: &Launch) -> Result<OpenCode<'_>, RuntimeError> {
        self.opencode_again_unless(launch, &|| false)
    }

    /// The same, but gives up waiting for the turn once `ended` says so.
    pub(crate) fn opencode_again_unless(
        &self,
        launch: &Launch,
        ended: &dyn Fn() -> bool,
    ) -> Result<OpenCode<'_>, RuntimeError> {
        let turn = local(self.use_chat_model_unless(&launch.setup.model, ended)?)?;
        // The password is new for each start.
        let same = |l: &Launch| l.client.authorization == launch.client.authorization;
        match self.check_running(same) {
            Ok(Some(launch)) => Ok(OpenCode {
                children: &self.children,
                launch,
                turn,
            }),
            Ok(None) => Err(RuntimeError::NotRunning(
                "the OpenCode this conversation began in has ended, most often because \
                 another model was used since; start a new conversation"
                    .into(),
            )),
            Err(error @ RuntimeError::TimedOut(_)) => Err(error),
            Err(error) => {
                self.stop_opencode();
                Err(error)
            }
        }
    }

    /// Goes on with `launch` and the `turn` that was held since it was checked.
    /// Nothing else could load a model or start another OpenCode meanwhile, so
    /// it isn't checked again.
    pub(crate) fn opencode_held(&self, launch: &Launch, turn: Turn) -> OpenCode<'_> {
        OpenCode {
            children: &self.children,
            launch: launch.clone(),
            turn,
        }
    }

    /// Ends what `session` does now, with "no" for a tool call that waits. It
    /// waits for no turn, since another conversation may hold it.
    pub fn interrupt_opencode(&self, launch: &Launch, session: &str) -> Result<(), RuntimeError> {
        let path = format!("/api/session/{session}/interrupt");
        let answer = launch.call(&self.children, "POST", &path, None, INTERRUPT_LIMIT);
        answer.map(drop)
    }

    /// Whether OpenCode starts with exactly `env` of Rook's own environment.
    pub fn opencode_gets(&self, env: &[(OsString, OsString)]) -> bool {
        let given = self.config.opencode.env.iter();
        given
            .filter(|(name, _)| KEPT_ENV.iter().any(|kept| *name == **kept))
            .eq(env)
    }

    /// The version of the OpenCode Rook runs, or nothing.
    pub(crate) fn opencode_version(&self) -> String {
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
    fn checked_opencode(&self, setup: &Setup) -> Result<Launch, RuntimeError> {
        if let Some(launch) = self.check_running(|l| l.setup == *setup)? {
            return Ok(launch);
        }
        let launch = self.launch_opencode(setup)?;
        let version = self.wait_until_checked(&launch)?;
        if let Some(launched) = lock(&self.opencode).as_mut() {
            launched.version = Some(version);
        }
        Ok(launch)
    }

    /// Checks the OpenCode that runs, if it is the `wanted` one and passed
    /// before. So nothing in it can still be settling, and any error counts.
    fn check_running(
        &self,
        wanted: impl Fn(&Launch) -> bool,
    ) -> Result<Option<Launch>, RuntimeError> {
        if !self.children.is_running(Name::OpenCode) {
            return Ok(None);
        }
        let launch = lock(&self.opencode)
            .as_ref()
            .filter(|l| l.version.is_some() && wanted(&l.launch))
            .map(|l| l.launch.clone());
        if let Some(launch) = &launch {
            refuse_system_config(&self.config.opencode_system_config)?;
            launch.check(&self.children, self.config.opencode_check_limit)?;
        }
        Ok(launch)
    }

    fn launch_opencode(&self, setup: &Setup) -> Result<Launch, RuntimeError> {
        refuse_system_config(&self.config.opencode_system_config)?;
        self.stop_opencode();
        let data = self.config.data.as_deref().ok_or_else(|| {
            RuntimeError::Start("neither XDG_DATA_HOME nor HOME names a folder".into())
        })?;
        for failed in cleanup::sweep(&data.join("opencode")) {
            say_kept(&failed);
        }
        // 256 bits, new for each launch.
        let password = random_hex::<32>()
            .map_err(|e| RuntimeError::Start(format!("no password for OpenCode: {e}")))?;
        let folder = LaunchFolder::new(data, &setup.config())?;
        let mut program = self.config.opencode.clone();
        prepare(&mut program, &folder, &password);
        let launch = Launch {
            setup: setup.clone(),
            client: Client::new(program.addr, &password),
        };
        *lock(&self.opencode) = Some(Launched {
            launch: launch.clone(),
            version: None,
            folder,
        });
        match self.children.start(Name::OpenCode, &program)? {
            Started::Now | Started::Already => Ok(launch),
            Started::NotRooks => Err(foreign_server(program.addr)),
        }
    }

    fn stop_opencode(&self) {
        let ended = self.children.stop(Name::OpenCode);
        self.forget_opencode(ended);
    }

    /// Forgets the server Rook stopped, and removes its folder if it `ended`.
    /// If not, for example because another thread is still stopping it, the
    /// folder stays, locked until Rook exits: OpenCode must not run on without
    /// its config.
    pub(super) fn forget_opencode(&self, ended: bool) {
        let Some(launched) = lock(&self.opencode).take() else {
            return;
        };
        if ended {
            launched.folder.remove();
        } else {
            // Never closed, so the lock ends with Rook's process.
            std::mem::forget(launched.folder.lock);
        }
    }

    /// Repeats the check of a new server while it only lacks an answer: it
    /// answers before it has read its config. Anything it says that isn't as
    /// Rook set it is an error at once.
    fn wait_until_checked(&self, launch: &Launch) -> Result<String, RuntimeError> {
        let started = Instant::now();
        loop {
            let error = match launch.check(&self.children, self.config.opencode_check_limit) {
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

/// Refuses a folder in which OpenCode would run `hg`, since that obeys the
/// folder's own `.hg/hgrc`, which can start any program. Like OpenCode, it
/// looks from the folder upward to the first one with a `.git` or a `.hg`. If
/// both are there, OpenCode takes `.git`, but Rook refuses to be safe.
pub(crate) fn refuse_mercurial(folder: &Path) -> Result<(), RuntimeError> {
    for dir in folder.ancestors() {
        // One that can't be looked at, or a link to nothing, counts.
        let hg = dir.join(".hg").symlink_metadata();
        if !matches!(hg, Err(e) if e.kind() == ErrorKind::NotFound) {
            return Err(RuntimeError::NotAllowed(format!(
                "OpenCode in a Mercurial repository ({}), whose settings could start a program",
                dir.display()
            )));
        }
        // OpenCode goes on past a `.git` that leads to nothing.
        if dir.join(".git").exists() {
            break;
        }
    }
    Ok(())
}

/// The folders of one launch, under a random name in Rook's data folder.
/// OpenCode loads settings, plugins, agents and instructions from its config
/// folder, and saved approvals and logins from its data folder, so a launch
/// never reads what an earlier one left.
struct LaunchFolder {
    /// The real path, without links.
    root: PathBuf,
    /// Shows any Rook that the folder is in use.
    lock: File,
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
        let root = all.canonicalize().map_err(|e| at(&all, e))?.join(&name);
        // OpenCode starts in `work`, so it looks there before any session.
        refuse_mercurial(&root.join("work"))?;
        make(&root)?;
        let lock = cleanup::mark(&root, &name).map_err(|e| at(&root, e))?;
        let folder = LaunchFolder { root, lock };
        for dir in [
            "config", CONFIG_DIR, "data", "state", "cache", "tmp", "work",
        ] {
            make(&folder.root.join(dir))?;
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

    /// Frees the folder, as the end of this Rook does.
    fn release(self) {
        // Not only by closing it: a program that is just being started holds a
        // copy for a moment.
        let _ = self.lock.unlock();
    }

    /// Deletes the folder and all that OpenCode wrote there, chat copies
    /// included. Call it only once OpenCode has ended. If it fails, the folder
    /// stays, and the next launch tries again.
    fn remove(self) {
        let root = self.root.clone();
        self.release();
        let (Some(all), Some(name)) = (root.parent(), root.file_name().and_then(OsStr::to_str))
        else {
            return;
        };
        let mut left = cleanup::MAX_ENTRIES;
        let done = cleanup::open_all(all)
            .map_err(cleanup::Kept::from)
            .and_then(|all| cleanup::clear(&all, name, &mut left));
        if let Err(why) = done {
            say_kept(&format!("{name}: {why}"));
        }
    }
}

/// Tells the owner, in Rook's output, that a launch folder could not be deleted.
fn say_kept(which: &str) {
    eprintln!("rook: a copy of a chat that OpenCode made was kept, in {which}");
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
        // Replaces the owner's: any program can plant files in a shared `/tmp`.
        ("TMPDIR", "tmp"),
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
pub(crate) mod tests;
