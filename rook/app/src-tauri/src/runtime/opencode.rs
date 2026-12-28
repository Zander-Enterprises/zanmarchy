//! OpenCode's server, the agent between Rook and Ollama, set up so that a
//! prompt can only reach the one model Rook just found to be local, and run in
//! the read sandbox. See "OpenCode" in docs/rook-runtime.md.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Permissions};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::children::{Name, Program, Started, lock};
use super::context::Fitted;
use super::locality::Loopback;
use super::{ChatModel, Runtime, RuntimeError, Turn, http, ollama};
use crate::engines::{EngineError, KEPT_ENV, Start};
use crate::git::trash::percent_encoded;
use crate::policy::Refusal;
use crate::random::random_hex;
use crate::sandbox::{Need, Network, SandboxedStart, Shown};
use crate::store::file;

mod cleanup;
mod cloud;

pub(crate) use cloud::CONTEXT as CLOUD_CONTEXT;
pub use cloud::CloudLaunch;
pub(super) use cloud::CloudLaunched;

/// OpenCode's fixed port on loopback.
pub const PORT: u16 = 4096;

/// Where OpenCode reads a config that outranks every other one.
pub const SYSTEM_CONFIG: &str = "/etc/opencode";

/// The versions Rook uses, each with where the pass of its real token gate is
/// recorded. Their source was also read for the options, the API and the policy
/// order used here. Any other is refused, and nothing in Rook skips that. A
/// version is added only together with its record: see docs/rook-engines.md.
const KNOWN_VERSIONS: [(&str, &str); 1] = [("2.6.6", "docs/rook-engines.md, 2026-12-26")];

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
    runtime: &'a Runtime,
    launch: Launch,
    turn: Turn,
    slow: bool,
}

impl OpenCode<'_> {
    /// Whether the check that gave this found the model partly outside the
    /// graphics card. False for a turn that was held, which nothing checked.
    pub(crate) fn is_slow(&self) -> bool {
        self.slow
    }

    /// The model as OpenCode's API names it: Rook's entry for it.
    pub fn model(&self) -> Value {
        json!({ "providerID": PROVIDER, "id": self.launch.setup.model })
    }

    /// The owner's model, which the entry was made from.
    pub(crate) fn source(&self) -> &str {
        &self.launch.setup.source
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
        self.runtime
            .send_opencode(&self.launch, method, path, body, limit)
    }
}

/// One start of OpenCode. Its sessions end with it.
#[derive(Clone)]
pub struct Launch {
    setup: Setup,
    client: Client,
    /// The folder of this start, with OpenCode's copy of the chat.
    root: PathBuf,
    /// What its sandbox shows of the session's folder.
    shown: Shown,
}

impl Launch {
    /// Whether this server will see a new text put in `file`'s place.
    pub(crate) fn sees_changes_to(&self, file: &Path) -> bool {
        self.shown.sees_changes_to(file)
    }

    /// Whether both are the same start. The password is new for each one.
    fn is(&self, other: &Launch) -> bool {
        self.client.authorization == other.client.authorization
    }

    /// The model's context in this start, in tokens.
    pub(crate) fn context(&self) -> u32 {
        self.setup.context
    }

    /// Refused once another folder stands at the path of the one the server
    /// shows.
    pub(crate) fn check_folder(&self) -> Result<(), RuntimeError> {
        check_same_folder(&self.setup.folder, self.setup.folder_id)
    }

    /// Checks that the server is a known version and offers its model and
    /// nothing else. Each request may take `limit`. Returns the version.
    fn check(&self, runtime: &Runtime, limit: Duration) -> Result<String, RuntimeError> {
        let get = |path: &str| runtime.send_to_server(self, "GET", path, None, limit);
        let version = check_version(&get("/api/info")?)?;
        self.setup.offer().check(get)?;
        Ok(version)
    }

    /// OpenCode keeps settings for each folder, so the session's is asked about
    /// too. Once for a start is enough: a start has one folder and model, and a
    /// session goes on only in its own start, so a change of either, or a new
    /// server, is checked again. See docs/rook-runtime.md.
    fn check_session_folder(&self, runtime: &Runtime, limit: Duration) -> Result<(), RuntimeError> {
        let get = |path: &str| runtime.send_to_server(self, "GET", path, None, limit);
        self.setup.offer().check_in_folder(&self.setup.folder, get)
    }
}

/// Refuses unless the folder at `path` is still the one with `id`.
fn check_same_folder(path: &Path, id: (u64, u64)) -> Result<(), RuntimeError> {
    if identity(path)? != id {
        return Err(RuntimeError::Refused(Refusal::new(
            "another folder was put where this conversation's was. Send your message again to \
             go on there"
                .into(),
        )));
    }
    Ok(())
}

/// Whether the launch folder `root` is gone. Only looks: one that can't be
/// looked at is not gone.
fn is_folder_gone(root: &Path) -> bool {
    matches!(root.symlink_metadata(), Err(e) if e.kind() == ErrorKind::NotFound)
}

/// Refuses all that is not in `ROUTES`.
fn refuse_unless_route(method: &str, path: &str) -> Result<(), RuntimeError> {
    if !is_route(method, path) {
        return Err(RuntimeError::NotAllowed(format!(
            "Rook never sends OpenCode {method} {path}"
        )));
    }
    Ok(())
}

/// The version `/api/info` names, if it is one Rook uses.
fn check_version(info: &Value) -> Result<String, RuntimeError> {
    let version = info["version"].as_str().unwrap_or_default();
    let known = KNOWN_VERSIONS.map(|(known, _)| known);
    if !known.contains(&version) {
        return Err(RuntimeError::Start(format!(
            "OpenCode {version:?} has no recorded pass of Rook's token gate, the test that \
             it can't read your sign-ins; Rook needs version {}",
            known.join(" or ")
        )));
    }
    Ok(version.to_string())
}

/// Names the folder by its name only. Of the error, only what Rook worded about
/// an entry is quoted: the rest can hold the folder's whole path.
fn refused_folder(folder: &Path, error: RuntimeError) -> RuntimeError {
    let why = match error {
        RuntimeError::NotLocal(why) => why,
        RuntimeError::TimedOut(_) => "it did not answer in time".into(),
        RuntimeError::NotReady(_) => "it listed nothing for it".into(),
        _ => "it gave no answer Rook can use".into(),
    };
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    RuntimeError::Refused(Refusal::new(format!(
        "OpenCode did not pass Rook's check for the folder {name:?}, so nothing was sent: {why}"
    )))
}

/// The server Rook started last.
pub(super) struct Launched {
    launch: Launch,
    /// `None` until the server passed its first check.
    version: Option<String>,
    folder: LaunchFolder,
    /// The number of the latest request the server serves.
    latest_request: u64,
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
}

/// What one OpenCode server is started for.
#[derive(Clone)]
struct Setup {
    /// Rook's entry for `source`, and the context it was loaded with.
    model: String,
    context: u32,
    /// The owner's model, and the least context a chat with it may have.
    source: String,
    least: u32,
    ollama: Loopback,
    /// The session's folder, which is what its sandbox shows of the owner's
    /// files.
    folder: PathBuf,
    /// Which folder was there. The server keeps showing that one, also once
    /// another is put at its path.
    folder_id: (u64, u64),
    /// Whether the model gets the `write` tool: not where the folder holds the
    /// home folder, since every change is refused there.
    writes: bool,
}

/// The device and inode of the folder at `path`.
fn identity(path: &Path) -> Result<(u64, u64), RuntimeError> {
    let meta =
        fs::metadata(path).map_err(|e| RuntimeError::Start(format!("{}: {e}", path.display())))?;
    Ok((meta.dev(), meta.ino()))
}

impl Setup {
    fn base_url(&self) -> String {
        format!("http://{}/v1", self.ollama)
    }

    fn config(&self) -> Value {
        let provider = json!({
            "name": "Ollama on this PC",
            "package": PACKAGE,
            "settings": { "baseURL": self.base_url() },
            // Room for the answer, inside the context.
            "models": { self.model.as_str(): model_entry(self.context, self.context / 4) },
        });
        config_with(PROVIDER, &self.model, provider, self.writes)
    }

    fn offer(&self) -> Offer<'_> {
        Offer {
            provider: PROVIDER,
            model: &self.model,
            base_url: self.base_url(),
        }
    }
}

/// How the config describes the one model.
fn model_entry(context: u32, output: u32) -> Value {
    json!({
        "capabilities": { "tools": true, "input": ["text"], "output": ["text"] },
        "limit": { "context": context, "output": output },
    })
}

/// Rook's whole OpenCode config, with `entry` as its one provider, `provider`.
/// It is the global config file because the earliest file's policies win: no
/// later one can allow another provider. With `writes`, the model may ask to
/// write a file, which OpenCode asks about as "edit".
fn config_with(provider: &str, model: &str, entry: Value, writes: bool) -> Value {
    let rule =
        |action: &str, effect: &str| json!({ "action": action, "resource": "*", "effect": effect });
    let deny = |action: &str| rule(action, "deny");
    let ask = |action: &str| rule(action, "ask");
    // The last match wins, so all that isn't named here is off. A path outside
    // the session's folder and its Git worktree asks as "external_directory"
    // first.
    let mut plugins = vec!["-opencode.tool.*", "opencode.tool.read"];
    let mut permissions = vec![deny("*"), ask("read"), ask("external_directory")];
    if writes {
        plugins.push("opencode.tool.write");
        permissions.push(ask("edit"));
    }
    // One of the plugins removed here also changes a call's input after Rook has
    // seen it. `opencode.tools` can remove worktrees. The next one reads
    // `AGENTS.md` files at the start, through links too. The last ones bring
    // OpenCode's own providers, such as the owner's Ollama with all its models.
    // It lists them for a moment before the policies below take them away.
    plugins.extend([
        "-opencode.tools",
        "-opencode.tools.*",
        "-opencode.config.instruction",
        "-opencode.provider.*",
    ]);
    json!({
        "update": "disable",
        "share": "disabled",
        "automations": false,
        // Snapshots run git over the whole folder. A formatter or a
        // language server is a program that would start without asking.
        "snapshots": false,
        "formatter": false,
        "lsp": false,
        // Which tools stay, and why, is in docs/rook-engines.md.
        "plugins": plugins,
        "model": format!("{provider}/{model}"),
        "providers": { provider: entry },
        "policies": [
            deny("provider.use"),
            { "action": "provider.use", "resource": provider, "effect": "allow" },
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
        "permissions": permissions,
        // These rules come after the agents' own and would loosen them.
        "agents": {
            "title": { "permissions": [deny("*")] },
            "summary": { "permissions": [deny("*")] },
        },
    })
}

/// The one provider and model that a start's server may offer.
struct Offer<'a> {
    provider: &'static str,
    model: &'a str,
    base_url: String,
}

impl Offer<'_> {
    /// The one rule for what OpenCode may offer, whichever folder it answers for.
    fn check(&self, get: impl Fn(&str) -> Result<Value, RuntimeError>) -> Result<(), RuntimeError> {
        self.check_provider(&get("/api/provider")?)?;
        self.check_model(&get("/api/model")?)
    }

    /// The same for the settings OpenCode has for `folder`.
    fn check_in_folder(
        &self,
        folder: &Path,
        get: impl Fn(&str) -> Result<Value, RuntimeError>,
    ) -> Result<(), RuntimeError> {
        let encoded = percent_encoded(folder.as_os_str().as_bytes());
        let query = format!("?location[directory]={encoded}");
        self.check(|path| {
            let answer = get(&format!("{path}{query}"))?;
            // One that passed over the question would answer for its own folder.
            if answer["location"]["directory"].as_str().map(Path::new) != Some(folder) {
                return Err(RuntimeError::Protocol("another folder".into()));
            }
            Ok(answer)
        })
    }

    fn check_provider(&self, answer: &Value) -> Result<(), RuntimeError> {
        let provider = the_only(answer, "provider")?;
        let expected = provider["id"] == self.provider
            && provider["package"] == PACKAGE
            && provider["settings"]["baseURL"] == self.base_url;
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
        let expected = model["id"] == self.model
            && model["providerID"] == self.provider
            && unset_or(&model["modelID"], self.model)
            && unset_or(&model["package"], PACKAGE)
            && unset_or(&model["settings"]["baseURL"], &self.base_url);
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

/// The error for a server whose model has another context now.
fn resized(model: &str) -> RuntimeError {
    RuntimeError::Refused(Refusal::new(format!(
        "the room for {model} on the graphics card or in memory changed. Send your message again"
    )))
}

/// The error for a conversation whose server is gone. The chat shows it.
fn gone() -> RuntimeError {
    RuntimeError::Refused(Refusal::new(
        "the OpenCode this conversation began in has ended, most often because another chat \
         began a new conversation, which gets one of its own, and Rook runs only one. Send your \
         message again to go on here"
            .into(),
    ))
}

/// The error for a request that a later one got ahead of.
fn overtaken() -> RuntimeError {
    RuntimeError::Refused(Refusal::new(
        "another chat, which asked later, has OpenCode now, and Rook runs only one. Send your \
         message again to use it here"
            .into(),
    ))
}

/// The error for a sandbox whose first program found a gap, with what the owner
/// can do about it.
fn unheld(why: &str) -> RuntimeError {
    RuntimeError::Refused(Refusal::new(format!(
        "OpenCode was not started. Send the message again. If it comes back, Rook can't run \
         OpenCode safely here; report this line:\n{why}"
    )))
}

impl Runtime {
    /// OpenCode for a new conversation: ready to use `model`, a local Ollama
    /// model, and only that, in the sandbox around the folder of `start`. The
    /// model gets as much context as fits on the graphics card, or `least`
    /// tokens slowly; fewer start nothing. It is always a new server, whose
    /// sandbox shows the folder as it is now, and the one that ran is stopped,
    /// so one runs at a time. If its check fails, it is stopped and nothing is
    /// sent to it. A request that a later one got ahead of doesn't replace its
    /// server.
    pub fn opencode(
        &self,
        model: &str,
        least: u32,
        start: &Start,
    ) -> Result<OpenCode<'_>, RuntimeError> {
        self.opencode_unless(model, least, start, &|| false)
    }

    /// The same, but gives up, and starts nothing, once `ended` says so.
    pub(crate) fn opencode_unless(
        &self,
        model: &str,
        least: u32,
        start: &Start,
        ended: &dyn Fn() -> bool,
    ) -> Result<OpenCode<'_>, RuntimeError> {
        self.opencode_for(self.next_request(), model, least, start, ended)
    }

    /// The same, for the owner's message numbered `request`, which may have
    /// been numbered before this call.
    pub(crate) fn opencode_for(
        &self,
        request: u64,
        model: &str,
        least: u32,
        start: &Start,
        ended: &dyn Fn() -> bool,
    ) -> Result<OpenCode<'_>, RuntimeError> {
        // Waits for an answer that another chat is writing, and refuses a model
        // that leaves this machine, before all else.
        let turn = self.opencode_turn(model, ended)?;
        // A later request has a server, so there is nothing to load a model or
        // look through a folder for.
        self.refuse_if_overtaken(request)?;
        // Only here may more room be found: no server has this size yet.
        let room = self.fit_context(model, least, None, ended)?;
        drop(turn);
        let setup = self.setup(model, &room, least, start)?;
        // Looking through the folder can take long, so others may use the GPU
        // meanwhile.
        let ready = self.prepare_opencode(setup.clone(), start, ended)?;
        let turn = self.opencode_turn(model, ended)?;
        self.refuse_if_overtaken(request)?;
        // Another chat may have loaded its model meanwhile.
        let slow = self.check_room(&setup, ended)?;
        let launch = self.start_opencode(ready, request)?;
        let mut opencode = self.opencode_held(&launch, turn);
        opencode.slow = slow;
        Ok(opencode)
    }

    /// Loads the model again where needed, and says whether it is slow now. A
    /// server's limit holds only while its model has that much context. Called
    /// with the turn held.
    fn check_room(&self, setup: &Setup, ended: &dyn Fn() -> bool) -> Result<bool, RuntimeError> {
        let held = Some(setup.context);
        let room = self.fit_context(&setup.source, setup.least, held, ended)?;
        if room.context != setup.context {
            return Err(resized(&setup.source));
        }
        Ok(room.slow)
    }

    /// What a server for this request has to be started for.
    fn setup(
        &self,
        model: &str,
        room: &Fitted,
        least: u32,
        start: &Start,
    ) -> Result<Setup, RuntimeError> {
        let endpoint = self.ollama.endpoint();
        Ok(Setup {
            model: room.entry.clone(),
            context: room.context,
            source: ollama::full_name(model),
            least,
            ollama: endpoint
                .loopback()
                .ok_or_else(|| elsewhere(&endpoint.to_string()))?,
            folder: start.folder().to_path_buf(),
            folder_id: identity(start.folder())?,
            writes: !start.holds_home(),
        })
    }

    /// Takes the turn to start a server for `model`. Only one caller at a time
    /// holds the turn, so only one starts, checks or stops OpenCode.
    fn opencode_turn(&self, model: &str, ended: &dyn Fn() -> bool) -> Result<Turn, RuntimeError> {
        let turn = local(self.check_chat_model(model, ended)?)?;
        // ComfyUI may have taken a while to free its models.
        if ended() {
            return Err(RuntimeError::TurnNotWanted);
        }
        Ok(turn)
    }

    /// Starts the server that is `ready` and checks it, unless a later request
    /// has one. Called with the turn held.
    fn start_opencode(&self, ready: Ready, request: u64) -> Result<Launch, RuntimeError> {
        self.refuse_if_overtaken(request)?;
        let checked = |launch: Launch| {
            let version = self.wait_until_checked(&launch)?;
            if let Some(launched) = lock(&self.opencode).as_mut() {
                launched.version = Some(version);
            }
            Ok(launch)
        };
        let started = self.launch_opencode(ready, request).and_then(checked);
        started.inspect_err(|_| {
            self.stop_opencode();
        })
    }

    /// Numbers the requests for OpenCode in the order they were made.
    pub(crate) fn next_request(&self) -> u64 {
        self.opencode_requests.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Numbers a new request in a conversation that runs already, before it
    /// waits for the turn, and notes that the server of `launch` serves it.
    pub(crate) fn opencode_asked_again(&self, launch: &Launch) -> u64 {
        let request = self.next_request();
        let mut launched = lock(&self.opencode);
        if let Some(launched) = launched.as_mut().filter(|l| l.launch.is(launch)) {
            launched.latest_request = launched.latest_request.max(request);
        }
        request
    }

    /// The newer request may end what the older one does, never the reverse.
    fn refuse_if_overtaken(&self, request: u64) -> Result<(), RuntimeError> {
        // There is one server at a time, for a local model or the cloud one.
        let local = lock(&self.opencode).as_ref().map(|l| l.latest_request);
        let cloud = lock(&self.cloud)
            .as_ref()
            .map(CloudLaunched::latest_request);
        let later = local.max(cloud).is_some_and(|latest| latest > request);
        if later && self.children.is_running(Name::OpenCode) {
            return Err(overtaken());
        }
        Ok(())
    }

    /// The number of the last request, for a test that waits for one.
    #[cfg(test)]
    pub(crate) fn requests_made(&self) -> u64 {
        self.opencode_requests.load(Ordering::SeqCst)
    }

    /// Starts the server of a later request while a test holds the `turn`, as
    /// a chat would that got it first.
    #[cfg(test)]
    pub(crate) fn start_for_a_later_chat(
        &self,
        _turn: &Turn,
        model: &str,
        least: u32,
        start: &Start,
    ) -> Result<(), RuntimeError> {
        let request = self.next_request();
        let room = self.fit_context(model, least, None, &|| false)?;
        let setup = self.setup(model, &room, least, start)?;
        let ready = self.prepare_opencode(setup, start, &|| false)?;
        self.start_opencode(ready, request).map(drop)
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
        launch.check_folder()?;
        let turn = local(self.check_chat_model(&launch.setup.source, ended)?)?;
        match self.check_running(launch) {
            Ok(true) => {
                let slow = self.check_room(&launch.setup, ended)?;
                let mut opencode = self.opencode_held(launch, turn);
                opencode.slow = slow;
                Ok(opencode)
            }
            Ok(false) => Err(gone()),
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
            runtime: self,
            launch: launch.clone(),
            turn,
            slow: false,
        }
    }

    /// Whether `launch` is the start Rook runs now.
    fn is_current(&self, launch: &Launch) -> bool {
        let launched = lock(&self.opencode);
        launched.as_ref().is_some_and(|l| l.launch.is(launch))
    }

    /// Whether the server of `launch` still runs. It waits for no turn, so a
    /// chat can ask while its card is open.
    pub(crate) fn opencode_runs(&self, launch: &Launch) -> Result<(), RuntimeError> {
        if self.is_current(launch) && self.children.is_running(Name::OpenCode) {
            return Ok(());
        }
        Err(gone())
    }

    /// Sends one of the requests in `ROUTES` to the server of `launch`.
    fn send_opencode(
        &self,
        launch: &Launch,
        method: &str,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError> {
        refuse_unless_route(method, path)?;
        self.send_to_server(launch, method, path, body, limit)
    }

    /// Sends a request with the password of `launch`, and only to its own
    /// server.
    fn send_to_server(
        &self,
        launch: &Launch,
        method: &str,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError> {
        let current = || self.is_current(launch);
        self.send_to(&launch.client, &current, (method, path), body, limit)
    }

    /// Sends a request with `client`, if its start is still `current`. That is
    /// checked once the connection stands, so nothing of an older start, an
    /// interrupt either, reaches the server that replaced it.
    fn send_to(
        &self,
        client: &Client,
        current: &dyn Fn() -> bool,
        (method, path): (&str, &str),
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError> {
        let addr = client.addr;
        let check_server = || {
            if !current() {
                return Err(gone());
            }
            if !self.children.listens(Name::OpenCode, addr) {
                return Err(foreign_server(addr));
            }
            Ok(())
        };
        let login = http::Login {
            header: &client.authorization,
            check_server: &check_server,
        };
        http::json_as(addr, Some(login), method, path, body, limit)
    }

    /// Ends what `session` does now, with "no" for a tool call that waits. It
    /// waits for no turn, since another conversation may hold it.
    pub fn interrupt_opencode(&self, launch: &Launch, session: &str) -> Result<(), RuntimeError> {
        let path = format!("/api/session/{session}/interrupt");
        let answer = self.send_opencode(launch, "POST", &path, None, INTERRUPT_LIMIT);
        answer.map(drop)
    }

    /// Ends the server of `launch`, if it is still the one, and removes its
    /// folder, with its copy of the conversation. False if the folder stays.
    pub fn discard_opencode(&self, launch: &Launch) -> bool {
        // A server is stopped only with the turn. One that was replaced needs
        // none, and no turn is waited for.
        let Ok(turn) = self.turn_unless(&|| !self.is_current(launch)) else {
            // The replacement removed its folder, unless that failed.
            return is_folder_gone(&launch.root);
        };
        self.discard_held(launch, turn)
    }

    /// The rest of `discard_opencode`. Another chat's start may have landed just
    /// before the turn was taken, so `launch` is looked at again. With the turn
    /// held, nothing replaces it any more.
    fn discard_held(&self, launch: &Launch, turn: Turn) -> bool {
        self.stop_if_current(self.is_current(launch), &launch.root, turn)
    }

    /// Stops the server if the start whose folder is `root` still is it.
    fn stop_if_current(&self, is_current: bool, root: &Path, _turn: Turn) -> bool {
        if !is_current {
            return is_folder_gone(root);
        }
        self.stop_opencode()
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

    /// Checks the server of `launch` again, if it is the one that runs and it
    /// passed before. So nothing in it can still be settling, and any error
    /// counts. False if it isn't.
    fn check_running(&self, launch: &Launch) -> Result<bool, RuntimeError> {
        if !self.children.is_running(Name::OpenCode) {
            return Ok(false);
        }
        let passed = lock(&self.opencode)
            .as_ref()
            .is_some_and(|l| l.version.is_some() && l.launch.is(launch));
        if passed {
            refuse_system_config(&self.config.opencode_system_config)?;
            launch.check(self, self.config.opencode_check_limit)?;
        }
        Ok(passed)
    }

    /// Makes all ready for a start, without the turn: a new launch folder and
    /// the sandbox around it. Gives up once `ended` says so.
    fn prepare_opencode(
        &self,
        setup: Setup,
        start: &Start,
        ended: &dyn Fn() -> bool,
    ) -> Result<Ready, RuntimeError> {
        let port = setup.ollama.addr().port();
        let server = self.prepare_server(&setup.config(), port, start, ended)?;
        Ok(Ready {
            launch: Launch {
                setup,
                client: Client::new(server.program.addr, &server.password),
                root: server.root.clone(),
                shown: server.sandbox.shown().clone(),
            },
            server,
        })
    }

    /// The part of `prepare_opencode` that any model's start has: a new launch
    /// folder with `config`, and a sandbox that reaches `port` alone.
    fn prepare_server(
        &self,
        config: &Value,
        port: u16,
        start: &Start,
        ended: &dyn Fn() -> bool,
    ) -> Result<Prepared, RuntimeError> {
        refuse_system_config(&self.config.opencode_system_config)?;
        let data = self.config.data.as_deref().ok_or_else(|| {
            RuntimeError::Start("neither XDG_DATA_HOME nor HOME names a folder".into())
        })?;
        // 256 bits, new for each launch.
        let password = random_hex::<32>()
            .map_err(|e| RuntimeError::Start(format!("no password for OpenCode: {e}")))?;
        let folder = LaunchFolder::new(data, config)?;
        let mut program = self.config.opencode.clone();
        prepare(&mut program, &folder, &password);
        let root = folder.root.clone();
        // Deletes the folder again if what follows fails.
        let folder = Unused(Some(folder));
        let sandbox = sandboxed(&program, &root, port, start, ended);
        if ended() {
            return Err(RuntimeError::TurnNotWanted);
        }
        Ok(Prepared {
            sandbox: sandbox?,
            root,
            folder,
            program,
            password,
        })
    }

    /// Replaces the OpenCode that runs, if any, by the one that is `ready`.
    fn launch_opencode(&self, ready: Ready, request: u64) -> Result<Launch, RuntimeError> {
        let launch = ready.launch;
        self.run_server(ready.server, &[], |folder| {
            *lock(&self.opencode) = Some(Launched {
                launch: launch.clone(),
                version: None,
                folder,
                latest_request: request,
            });
        })?;
        Ok(launch)
    }

    /// Stops the server that runs and starts the prepared one. `keep` notes it
    /// first, with its folder. No error quotes its password or one of
    /// `secrets`.
    fn run_server(
        &self,
        mut server: Prepared,
        secrets: &[&str],
        keep: impl FnOnce(LaunchFolder),
    ) -> Result<(), RuntimeError> {
        refuse_system_config(&self.config.opencode_system_config)?;
        self.stop_opencode();
        // What earlier starts left goes now. The new folder is locked, so it
        // stays.
        if let Some(data) = &self.config.data {
            for failed in cleanup::sweep(&data.join("opencode")) {
                say_kept(&failed);
            }
        }
        keep(server.folder.0.take().expect("it is taken only here"));
        let (addr, ready_within) = (server.program.addr, server.program.ready_within);
        let started =
            self.children
                .start_sandboxed(Name::OpenCode, &server.sandbox, addr, ready_within);
        let secrets = secrets.iter().copied().chain([server.password.as_str()]);
        match started.map_err(|error| worded(secrets.fold(error, hide)))? {
            Started::Now | Started::Already => Ok(()),
            Started::NotRooks => Err(foreign_server(addr)),
        }
    }

    /// False if the server's folder stays.
    fn stop_opencode(&self) -> bool {
        let ended = self.children.stop(Name::OpenCode);
        self.forget_opencode(ended, cleanup::WAIT)
    }

    /// Forgets the server Rook stopped, and removes its folder if it `ended`,
    /// waiting at most `wait` for a folder that seems in use. If it did not end,
    /// for example because another thread is still stopping it, the folder
    /// stays, locked until Rook exits: OpenCode must not run on without its
    /// config. False if it stays.
    pub(super) fn forget_opencode(&self, ended: bool, wait: Duration) -> bool {
        // At most one of the two is there.
        let cloud = self.forget_cloud(ended, wait);
        let Some(launched) = lock(&self.opencode).take() else {
            return cloud;
        };
        launched.folder.let_go(ended, wait) && cloud
    }

    /// The checks of a new server, before anything is sent to it: the whole one,
    /// then what it offers in the session's folder.
    fn wait_until_checked(&self, launch: &Launch) -> Result<String, RuntimeError> {
        let limit = self.config.opencode_check_limit;
        let version = self.wait_until_settled(|| launch.check(self, limit))?;
        self.wait_until_settled(|| launch.check_session_folder(self, limit))
            .map_err(|error| refused_folder(&launch.setup.folder, error))?;
        Ok(version)
    }

    /// Repeats `check` while the server only lacks an answer: it answers before
    /// it has read its config. Anything it says that isn't as Rook set it is an
    /// error at once.
    fn wait_until_settled<T>(
        &self,
        check: impl Fn() -> Result<T, RuntimeError>,
    ) -> Result<T, RuntimeError> {
        let started = Instant::now();
        loop {
            let error = match check() {
                Ok(passed) => return Ok(passed),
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

    /// Removes the folder once its OpenCode has `ended`; else keeps it, locked.
    /// False if it stays. `wait` is as for `remove`.
    fn let_go(self, ended: bool, wait: Duration) -> bool {
        if !ended {
            // Never closed, so the lock ends with Rook's process.
            std::mem::forget(self.lock);
            return false;
        }
        self.remove(wait)
    }

    /// Deletes the folder and all that OpenCode wrote there, chat copies
    /// included. Call it only once OpenCode has ended. If it fails, the folder
    /// stays, the next launch tries again, and this is false. `wait` is for a
    /// folder that seems in use.
    fn remove(self, wait: Duration) -> bool {
        let root = self.root.clone();
        self.release();
        let (Some(all), Some(name)) = (root.parent(), root.file_name().and_then(OsStr::to_str))
        else {
            return false;
        };
        let mut left = cleanup::MAX_ENTRIES;
        let done = cleanup::open_all(all)
            .map_err(cleanup::Kept::from)
            .and_then(|all| cleanup::clear(&all, name, &mut left, Instant::now() + wait));
        if let Err(why) = &done {
            say_kept(&format!("{name}: {why}"));
        }
        done.is_ok()
    }
}

/// A launch folder that no OpenCode was started in yet. Dropped, it is deleted.
struct Unused(Option<LaunchFolder>);

impl Drop for Unused {
    fn drop(&mut self) {
        if let Some(folder) = self.0.take() {
            folder.remove(cleanup::WAIT);
        }
    }
}

/// A start of OpenCode with all made ready for it.
struct Ready {
    launch: Launch,
    server: Prepared,
}

/// A server with all made ready for it, whatever its model is.
struct Prepared {
    /// The launch folder's path.
    root: PathBuf,
    folder: Unused,
    program: Program,
    password: String,
    sandbox: SandboxedStart,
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

/// `program` in the read sandbox around the folder of `start`, which shows, of
/// Rook's own, only the launch's folder `own`, with its config and its mark
/// read-only: without the mark no cleanup would delete the folder. It reaches
/// no port but `port`, the model's: Ollama's or a relay's. It listens on none
/// but its own. OpenCode never runs without this.
fn sandboxed(
    program: &Program,
    own: &Path,
    port: u16,
    start: &Start,
    ended: &dyn Fn() -> bool,
) -> Result<SandboxedStart, RuntimeError> {
    let file = find_program(program)?;
    // Below `/usr` the sandbox has it already.
    let read = (!file.starts_with("/usr")).then(|| file.clone());
    let need = Need {
        args: program.args.clone(),
        env: program.env.clone(),
        read: read.into_iter().collect(),
        own_folder: Some(own.to_path_buf()),
        own_read_only: vec![own.join(CONFIG_DIR), own.join(cleanup::MARK)],
        work_in: program.dir.clone(),
        network: Network::Ports {
            tcp: vec![port],
            udp: Vec::new(),
            listen: vec![program.addr.addr().port()],
        },
        ..Need::new(file)
    };
    start.sandbox(&need, ended).map_err(|error| match error {
        // The reason as it is: a limit or a folder, with what to do about it.
        EngineError::Refused(why) => RuntimeError::Refused(why),
        error => RuntimeError::Start(error.to_string()),
    })
}

/// The full path of a program's file, found as a start outside a sandbox finds
/// it: on its own `PATH`, or on Rook's where it keeps Rook's environment. Links
/// are followed: the sandbox shows the file, not a link to it.
pub(super) fn find_program(program: &Program) -> Result<PathBuf, RuntimeError> {
    let named = Path::new(&program.command);
    let runs = |file: &PathBuf| {
        fs::metadata(file)
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    };
    let own = program.env.iter().rev().find(|(name, _)| name == "PATH");
    let path = own.map(|(_, folders)| folders.clone()).or_else(|| {
        (!program.clear_env)
            .then(|| std::env::var_os("PATH"))
            .flatten()
    });
    let found = if named.is_absolute() {
        Some(named.to_path_buf())
    } else {
        path.iter()
            .flat_map(std::env::split_paths)
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(named))
            .find(runs)
    };
    let real = found.and_then(|file| file.canonicalize().ok());
    real.ok_or_else(|| RuntimeError::Start(format!("there is no program {named:?} on PATH")))
}

/// Takes the password out of a message that quotes what OpenCode printed: the
/// chat shows it and saves it.
fn hide(error: RuntimeError, password: &str) -> RuntimeError {
    let without = |why: String| why.replace(password, "<password>");
    match error {
        RuntimeError::Start(why) => RuntimeError::Start(without(why)),
        RuntimeError::Unheld(why) => RuntimeError::Unheld(without(why)),
        error => error,
    }
}

/// Words what a failed start means for the chat.
fn worded(error: RuntimeError) -> RuntimeError {
    match error {
        RuntimeError::Unheld(why) => unheld(&why),
        error => error,
    }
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
