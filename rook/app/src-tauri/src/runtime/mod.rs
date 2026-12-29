//! Rook's runtime: the one module that talks to Ollama, ComfyUI and OpenCode,
//! knows which model is loaded and decides whether a model is local. See
//! docs/rook-runtime.md.

pub mod children;
pub mod comfyui;
mod context;
mod http;
pub mod locality;
pub mod machines;
mod memory;
mod namespace;
pub mod ollama;
pub mod omarchy_models;
pub mod opencode;
pub(crate) mod proc;
mod service;
#[cfg(test)]
pub(crate) mod testing;

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::plugin::TauriPlugin;
use tauri::{Manager, RunEvent, State};

use children::{Children, Name, Program, Started};
use locality::{Endpoint, Locality, Loopback};
use ollama::Ollama;
use omarchy_models::OmarchyModels;

use crate::policy::Refusal;
use crate::store::file;

/// How often a caller that waits for the turn looks whether it still should.
const TURN_TICK: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    NotRunning(String),
    TimedOut(String),
    Protocol(String),
    /// The server answers, but can't do its work yet.
    NotReady(String),
    /// The model or endpoint is not local and may not be used here.
    NotLocal(String),
    /// These models stayed loaded after Rook asked to unload them.
    StillLoaded(Vec<String>),
    /// A job runs there, so its models can't be unloaded now.
    Busy(String),
    Start(String),
    /// Rook won't do it. The reason is in full sentences, shown as they are.
    /// What only the owner reads of it stays out of `to_string`.
    Refused(Refusal),
    /// A sandbox's first program found a gap from inside, and names it.
    Unheld(String),
    /// The server refused the password Rook sent.
    WrongPassword(String),
    /// A request Rook may not send there.
    NotAllowed(String),
    /// The caller no longer wanted the turn it waited for.
    TurnNotWanted,
    /// Rook is exiting, so nothing new starts.
    Exiting,
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RuntimeError::NotRunning(m) => write!(f, "not running: {m}"),
            RuntimeError::TimedOut(m) => write!(f, "timed out: {m}"),
            RuntimeError::Protocol(m) => write!(f, "unexpected answer: {m}"),
            RuntimeError::NotReady(m) => write!(f, "not ready: {m}"),
            RuntimeError::NotLocal(m) => write!(f, "not local: {m}"),
            RuntimeError::StillLoaded(names) => {
                write!(f, "still loaded after unloading: {}", names.join(", "))
            }
            RuntimeError::Busy(m) => write!(f, "busy: {m}"),
            RuntimeError::Start(m) => write!(f, "could not start: {m}"),
            RuntimeError::Refused(why) => why.fmt(f),
            RuntimeError::Unheld(m) => write!(f, "the sandbox did not hold: {m}"),
            RuntimeError::WrongPassword(m) => write!(f, "password refused: {m}"),
            RuntimeError::NotAllowed(m) => write!(f, "not allowed: {m}"),
            RuntimeError::TurnNotWanted => f.write_str("ended while it waited for the GPU"),
            RuntimeError::Exiting => f.write_str("Rook is exiting"),
        }
    }
}

impl std::error::Error for RuntimeError {}

/// How long Rook gives `ollama serve` to answer on its address.
const OLLAMA_READY: Duration = Duration::from_secs(30);

/// Where the runtimes answer and how Rook starts its children.
pub struct Config {
    pub ollama: Endpoint,
    /// `ollama serve` on the loopback address of `ollama`.
    pub ollama_program: Program,
    /// Where an Ollama on this machine answers by default. Its models use this
    /// GPU even when `ollama` is another machine's.
    pub local_ollama: Endpoint,
    pub comfyui: Program,
    /// OpenCode without its password and folders, which each launch adds.
    pub opencode: Program,
    /// The system-wide OpenCode config, which would outrank Rook's.
    pub opencode_system_config: PathBuf,
    /// How long each request of OpenCode's check may take.
    pub opencode_check_limit: Duration,
    /// Rook's data folder, or `None` when the environment names none.
    pub data: Option<PathBuf>,
    /// `omarchy`, with any leading arguments.
    pub omarchy: Vec<OsString>,
    /// Where the free memory is read, before a model is loaded.
    pub meminfo: PathBuf,
    /// A local model kept loaded beside the chat's, where both fit on the card.
    pub second_model: Option<String>,
    /// The graphics card and settings, which a kept size is tied to.
    pub(crate) machine: context::Machine,
}

impl Config {
    /// The fixed names and ports from docs/rook-runtime.md. `OLLAMA_HOST`
    /// picks Ollama's endpoint, as it does for the `ollama` command, and
    /// `ROOK_COMFYUI_DIR` ComfyUI's folder (default `~/Tools/ComfyUI`).
    /// `ROOK_SECOND_MODEL` names the model kept beside the chat's (default none).
    pub fn from_env() -> Config {
        let ollama_host = std::env::var("OLLAMA_HOST").unwrap_or_else(|_| "127.0.0.1".into());
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let comfyui_dir = std::env::var_os("ROOK_COMFYUI_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("Tools/ComfyUI"));
        let ollama = Endpoint::parse(&ollama_host, ollama::DEFAULT_PORT);
        Config {
            ollama,
            ollama_program: ollama_program(),
            local_ollama: Endpoint::parse("127.0.0.1", ollama::DEFAULT_PORT),
            comfyui: comfyui_program(comfyui_dir),
            opencode: opencode::program(|name| std::env::var_os(name)),
            opencode_system_config: opencode::SYSTEM_CONFIG.into(),
            opencode_check_limit: opencode::CHECK_LIMIT,
            data: file::data_home(|name| std::env::var_os(name))
                .ok()
                .map(|dir| dir.join(file::DIR_NAME)),
            omarchy: vec!["omarchy".into()],
            meminfo: memory::MEMINFO.into(),
            second_model: std::env::var("ROOK_SECOND_MODEL")
                .ok()
                .filter(|name| !name.trim().is_empty()),
            machine: context::Machine::from_env(),
        }
    }

    fn program(&self, name: Name) -> &Program {
        match name {
            Name::Ollama => &self.ollama_program,
            Name::ComfyUi => &self.comfyui,
            Name::OpenCode => &self.opencode,
        }
    }

    /// `ollama serve` on the loopback address of `ollama`, or None when
    /// `ollama` is another machine's.
    fn ollama_child(&self) -> Option<Program> {
        let addr = self.ollama.loopback()?;
        let mut env: Vec<(OsString, OsString)> = self
            .ollama_program
            .env
            .iter()
            .filter(|(name, _)| name.as_os_str() != OsStr::new("OLLAMA_HOST"))
            .cloned()
            .collect();
        env.push(("OLLAMA_HOST".into(), addr.to_string().into()));
        Some(Program {
            addr,
            env,
            ..self.ollama_program.clone()
        })
    }
}

/// The `ollama serve` command. Its address and `OLLAMA_HOST` are set in
/// `Config::ollama_child`, since they depend on `config.ollama`.
fn ollama_program() -> Program {
    Program {
        command: "ollama".into(),
        args: vec!["serve".into()],
        dir: None,
        env: Vec::new(),
        clear_env: false,
        addr: Loopback::port(ollama::DEFAULT_PORT),
        ready_within: OLLAMA_READY,
    }
}

/// ComfyUI from its own venv, listening on loopback only.
fn comfyui_program(dir: PathBuf) -> Program {
    let port = comfyui::PORT.to_string();
    Program {
        command: dir.join(".venv/bin/python").into(),
        args: ["main.py", "--listen", "127.0.0.1", "--port", &port]
            .map(OsString::from)
            .into(),
        dir: Some(dir),
        env: Vec::new(),
        clear_env: false,
        addr: Loopback::port(comfyui::PORT),
        ready_within: Duration::from_secs(120),
    }
}

/// One runtime as the owner sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Service {
    Running {
        /// Empty for an OpenCode that Rook hasn't started and checked.
        version: String,
        /// Whether Rook started it (Ollama, ComfyUI, OpenCode) or found it running.
        started_by_rook: bool,
    },
    NotRunning,
    /// Its endpoint is not on this machine.
    LeavesMachine {
        endpoint: String,
    },
    Error {
        message: String,
    },
}

/// Which models Ollama holds in memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Loaded {
    Known {
        models: Vec<LoadedModel>,
    },
    /// Ollama could not be asked, so nothing is claimed about memory.
    Unknown {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoadedModel {
    pub name: String,
    pub locality: Locality,
}

/// Where a model's answers are worked out. No model that leaves this machine is
/// offered yet, so there is one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// It runs on this PC. Only `locality::check` decides this.
    ThisPc,
}

/// One model the owner may choose now, from one engine. The engine is there
/// for other engines later (#70, #81); only OpenCode has entries today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelEntry {
    pub name: String,
    pub engine: String,
    pub place: Place,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    pub ollama: Service,
    pub loaded: Loaded,
    pub comfyui: Service,
    pub opencode: Service,
    pub omarchy_models: OmarchyModels,
}

/// The right to use the GPU for a chat model or an image job. Hold it until
/// the chat request or the image job is done: until it is dropped, every other
/// caller waits, so asking twice on one thread never returns.
/// It may move to another thread, as a chat does that goes on there. Waiting
/// for one blocks, so do that in `spawn_blocking`.
#[must_use = "the GPU is free for others as soon as this is dropped"]
#[derive(Debug)]
pub struct Turn {
    taken: Arc<AtomicBool>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.taken.store(false, Ordering::Release);
    }
}

/// What `use_chat_model` found.
#[derive(Debug)]
pub enum ChatModel {
    /// The model is local, and no other model is loaded.
    Ready(Turn),
    /// The endpoint is not on this machine: only for the cloud preview.
    LeavesMachine { endpoint: String },
}

/// How the background start of Ollama that Rook makes at startup stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum OllamaStart {
    /// Nobody asked Rook to start Ollama in the background.
    Idle,
    /// A start is under way.
    Starting,
    /// Ollama answers at Rook's endpoint.
    Started,
    /// The last start failed; a chat tries again.
    Failed(String),
    /// Rook is exiting, so nothing starts.
    Exiting,
}

/// The runtime Rook holds in Tauri's state.
pub struct Runtime {
    ollama: Ollama,
    local_ollama: Ollama,
    children: Children,
    config: Config,
    /// How the background start of Ollama stands.
    ollama_start: Mutex<OllamaStart>,
    /// Wakes chats that wait for that start.
    ollama_started: Condvar,
    /// The OpenCode server Rook started last.
    opencode: Mutex<Option<opencode::Launched>>,
    /// The same for a server for the cloud model. One of the two runs at a time.
    cloud: Mutex<Option<opencode::CloudLaunched>>,
    /// How many requests for OpenCode there have been, which orders them.
    opencode_requests: AtomicU64,
    /// The context found for each model, also kept in Rook's data folder.
    contexts: Mutex<HashMap<String, context::Found>>,
    /// What fits of each model took, for the memory check.
    measured: Mutex<HashMap<String, context::Measured>>,
    /// The context last found for each model, alone or beside another. A size
    /// only loaded again for a server that holds it isn't noted.
    last_contexts: Mutex<HashMap<String, u32>>,
    /// How each model got on beside the second one.
    pairs: Mutex<HashMap<String, context::Pairing>>,
    /// Whether someone has the one `Turn`.
    taken: Arc<AtomicBool>,
    /// How many callers of `turn_unless` found it taken, for tests that need
    /// one to wait.
    #[cfg(test)]
    pub(crate) waited: std::sync::atomic::AtomicUsize,
    /// Keeps the watch over a cloud relay from starting, for a test.
    #[cfg(test)]
    pub(crate) no_watch: AtomicBool,
}

impl Runtime {
    pub fn new(config: Config) -> Runtime {
        Runtime {
            ollama: Ollama::new(config.ollama.clone()),
            local_ollama: Ollama::new(config.local_ollama.clone()),
            children: Children::default(),
            config,
            ollama_start: Mutex::new(OllamaStart::Idle),
            ollama_started: Condvar::new(),
            opencode: Mutex::new(None),
            cloud: Mutex::new(None),
            opencode_requests: AtomicU64::new(0),
            contexts: Mutex::default(),
            measured: Mutex::default(),
            last_contexts: Mutex::default(),
            pairs: Mutex::default(),
            taken: Arc::default(),
            #[cfg(test)]
            waited: Default::default(),
            #[cfg(test)]
            no_watch: Default::default(),
        }
    }

    /// Whether the file that a start of `name` would run is there. Nothing is run.
    pub fn has_program(&self, name: Name) -> bool {
        opencode::find_program(self.config.program(name)).is_ok()
    }

    pub fn status(&self) -> Status {
        let (ollama, loaded) = self.ollama_status();
        Status {
            ollama,
            loaded,
            comfyui: self.child_status(Name::ComfyUi),
            opencode: self.child_status(Name::OpenCode),
            omarchy_models: omarchy_models::detect(&self.config.omarchy),
        }
    }

    fn ollama_status(&self) -> (Service, Loaded) {
        if !self.ollama.endpoint().is_loopback() {
            let endpoint = self.ollama.endpoint().to_string();
            let reason = format!("Ollama at {endpoint} is not on this machine");
            return (
                Service::LeavesMachine { endpoint },
                Loaded::Unknown { reason },
            );
        }
        let version = match self.ollama.version() {
            Ok(version) => version,
            Err(RuntimeError::NotRunning(_)) => {
                return (Service::NotRunning, Loaded::Known { models: Vec::new() });
            }
            Err(error) => {
                let reason = error.to_string();
                return (service_error(error), Loaded::Unknown { reason });
            }
        };
        let running = Service::Running {
            version,
            started_by_rook: self.children.is_running(Name::Ollama),
        };
        let loaded = match self.ollama.loaded() {
            Ok(names) => Loaded::Known {
                models: names
                    .into_iter()
                    .map(|name| LoadedModel {
                        locality: self.ollama.check(&name).unwrap_or_else(|error| {
                            Locality::Refused {
                                reason: error.to_string(),
                            }
                        }),
                        name,
                    })
                    .collect(),
            },
            Err(error) => Loaded::Unknown {
                reason: error.to_string(),
            },
        };
        (running, loaded)
    }

    /// Whether a child program answers on its port, whether Rook started
    /// it, and its version where Rook knows it.
    fn child_status(&self, name: Name) -> Service {
        let addr = self.config.program(name).addr;
        if !children::answers(addr) {
            return Service::NotRunning;
        }
        let version = match name {
            Name::Ollama => self.ollama.version(),
            Name::ComfyUi => comfyui::version(addr),
            Name::OpenCode => Ok(self.opencode_version()),
        };
        match version {
            Ok(version) => Service::Running {
                version,
                started_by_rook: self.children.is_running(name),
            },
            Err(error) => service_error(error),
        }
    }

    /// Makes `model` the one loaded model: refuses it unless it is local,
    /// frees ComfyUI's models and unloads every other Ollama model. A model
    /// that leaves the machine is returned as such, for the cloud preview, and
    /// waits for no turn: Rook never contacts that endpoint.
    pub fn use_chat_model(&self, model: &str) -> Result<ChatModel, RuntimeError> {
        let found = self.check_chat_model(model, &|| false)?;
        if let ChatModel::Ready(_) = found {
            self.ollama.unload_others(&[model])?;
        }
        Ok(found)
    }

    /// The part of `use_chat_model` before other Ollama models are unloaded:
    /// the turn, the locality check and ComfyUI's models.
    fn check_chat_model(
        &self,
        model: &str,
        ended: &dyn Fn() -> bool,
    ) -> Result<ChatModel, RuntimeError> {
        let endpoint = self.ollama.endpoint();
        if !endpoint.is_loopback() {
            return Ok(ChatModel::LeavesMachine {
                endpoint: endpoint.to_string(),
            });
        }
        self.wait_for_ollama(ended)?;
        let turn = self.turn_unless(ended)?;
        match self.ollama.check(model)? {
            Locality::Refused { reason } => return Err(RuntimeError::NotLocal(reason)),
            Locality::LeavesMachine { endpoint } => {
                return Ok(ChatModel::LeavesMachine { endpoint });
            }
            Locality::Local => {}
        }
        match comfyui::free(self.config.comfyui.addr, comfyui::RELEASE_LIMIT) {
            Ok(()) | Err(RuntimeError::NotRunning(_)) => {}
            Err(error) => return Err(error),
        }
        Ok(ChatModel::Ready(turn))
    }

    /// Unloads every Ollama model on this machine before a ComfyUI job, and
    /// fails if one stays loaded. When Rook uses another machine's Ollama, one
    /// may still run here, so the default address is asked instead.
    pub fn before_image_job(&self) -> Result<Turn, RuntimeError> {
        let turn = self.turn();
        let endpoint = self.ollama.endpoint();
        let ollama = if endpoint.is_loopback() {
            &self.ollama
        } else if endpoint.may_be_this_machine() {
            return Err(RuntimeError::NotLocal(format!(
                "Ollama at {endpoint} may use this GPU, but Rook asks only a loopback address \
                 such as 127.0.0.1:11434"
            )));
        } else {
            &self.local_ollama
        };
        match ollama.unload_others(&[]) {
            Ok(()) | Err(RuntimeError::NotRunning(_)) => Ok(turn),
            Err(error) => Err(error),
        }
    }

    /// Waits until no one else has the turn.
    fn turn(&self) -> Turn {
        loop {
            if let Some(turn) = self.free_turn() {
                return turn;
            }
            std::thread::sleep(TURN_TICK);
        }
    }

    /// Waits until no one else has the turn or `ended` is true.
    fn turn_unless(&self, ended: &dyn Fn() -> bool) -> Result<Turn, RuntimeError> {
        #[cfg(test)]
        if self.taken.load(Ordering::Acquire) {
            self.waited.fetch_add(1, Ordering::SeqCst);
        }
        loop {
            if ended() {
                return Err(RuntimeError::TurnNotWanted);
            }
            if let Some(turn) = self.free_turn() {
                return Ok(turn);
            }
            std::thread::sleep(TURN_TICK);
        }
    }

    /// The turn, if no one has it.
    pub(crate) fn free_turn(&self) -> Option<Turn> {
        if self.taken.swap(true, Ordering::AcqRel) {
            return None;
        }
        Some(Turn {
            taken: Arc::clone(&self.taken),
        })
    }

    /// Starts ComfyUI on demand, unless it runs already. OpenCode starts only
    /// through `opencode`, which checks it before use.
    pub fn start_comfyui(&self) -> Result<Started, RuntimeError> {
        self.children.start(Name::ComfyUi, &self.config.comfyui)
    }

    /// Starts Ollama on the loopback address where it isn't running already.
    /// Another program that answers there is left alone and never stopped by
    /// Rook; a non-loopback endpoint starts nothing.
    #[cfg(test)]
    fn start_ollama(&self) -> Result<Started, RuntimeError> {
        let Some(program) = self.config.ollama_child() else {
            return Ok(Started::NotRooks);
        };
        {
            let mut start = children::lock(&self.ollama_start);
            if matches!(*start, OllamaStart::Exiting) {
                return Err(RuntimeError::Exiting);
            }
            *start = OllamaStart::Starting;
        }
        self.start_ollama_now(&program)
    }

    /// Starts Ollama and records how that went, once the state says a start is
    /// under way.
    fn start_ollama_now(&self, program: &Program) -> Result<Started, RuntimeError> {
        let result = self.children.start(Name::Ollama, program);
        let next = match &result {
            Ok(_) => OllamaStart::Started,
            Err(RuntimeError::Exiting) => OllamaStart::Exiting,
            Err(RuntimeError::Start(message)) => OllamaStart::Failed(message.clone()),
            Err(error) => OllamaStart::Failed(error.to_string()),
        };
        {
            let mut start = children::lock(&self.ollama_start);
            // Exiting stays final, also when the start finishes just after it.
            if !matches!(*start, OllamaStart::Exiting) {
                *start = next;
            }
        }
        self.ollama_started.notify_all();
        result
    }

    /// Starts Ollama on a thread of its own, so the window opens at once.
    /// Only Rook's real startup calls this, never `register`.
    pub fn start_ollama_in_background(self: &Arc<Self>) {
        let Some(program) = self.config.ollama_child() else {
            return;
        };
        {
            let mut start = children::lock(&self.ollama_start);
            if !matches!(*start, OllamaStart::Idle) {
                return;
            }
            // Chats sent from here on wait for the start.
            *start = OllamaStart::Starting;
        }
        let runtime = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("rook-ollama-start".into())
            .spawn(move || {
                let _ = runtime.start_ollama_now(&program);
            });
        if let Err(error) = spawned {
            let mut start = children::lock(&self.ollama_start);
            if matches!(*start, OllamaStart::Starting) {
                *start = OllamaStart::Failed(format!(
                    "Rook could not start a thread for Ollama: {error}"
                ));
            }
            drop(start);
            self.ollama_started.notify_all();
        }
    }

    /// The installed model a chat uses when none is pinned; see `Ollama::choose`.
    /// It waits for an Ollama that is still starting.
    pub fn choose_model(&self, families: &[&str]) -> Result<String, RuntimeError> {
        self.ready_to_look()?;
        let chosen = self.ollama.choose(families);
        chosen.map_err(|error| self.explain_no_model(error))
    }

    /// The chat models that can be used now, in the order `choose_model` takes
    /// them. Cloud models, models that can't chat and Rook's own entries are
    /// left out, so each one listed runs on this PC.
    pub fn models(&self, families: &[&str]) -> Result<Vec<ModelEntry>, RuntimeError> {
        self.ready_to_look()?;
        let mut entries = Vec::new();
        let mut unreadable = None;
        for name in self.ollama.chat_candidates(families)? {
            match self.ollama.serves_chat(&name) {
                Ok(true) => entries.push(ModelEntry {
                    name,
                    engine: "opencode".into(),
                    place: Place::ThisPc,
                }),
                Ok(false) => {}
                Err(error) => unreadable = unreadable.or(Some(error)),
            }
        }
        if entries.is_empty()
            && let Some(error) = unreadable
        {
            return Err(error);
        }
        Ok(entries)
    }

    /// Whether `model` can answer a chat on this PC now. A model that is gone,
    /// or that Ollama can't show to be local, reads as false.
    pub fn can_use_chat_model(&self, model: &str) -> Result<bool, RuntimeError> {
        self.ready_to_look()?;
        self.ollama.serves_chat(model)
    }

    /// Before Ollama is asked about models: only on this machine, and started.
    fn ready_to_look(&self) -> Result<(), RuntimeError> {
        let endpoint = self.ollama.endpoint();
        if !endpoint.is_loopback() {
            return Err(RuntimeError::NotLocal(format!(
                "Ollama at {endpoint} is not on this machine"
            )));
        }
        self.wait_for_ollama(&|| false)
    }

    /// Loads `model` now with the least context, freeing the card from any
    /// other model: one model loads at a time. Used when the owner chooses.
    pub fn load_chat_model(&self, model: &str, least: u32) -> Result<(), RuntimeError> {
        let ended = || false;
        let ChatModel::Ready(turn) = self.check_chat_model(model, &ended)? else {
            return Err(RuntimeError::NotLocal(format!(
                "{model} leaves this machine, so it is not loaded here"
            )));
        };
        self.fit_context(model, least, None, &ended).map(drop)?;
        drop(turn);
        Ok(())
    }

    /// Waits for the background start of Ollama, within the time it has to
    /// answer, so a chat sent while it starts isn't refused as not running. A
    /// failed start, or one that later ended, is tried again once for the chat.
    pub(crate) fn wait_for_ollama(&self, ended: &dyn Fn() -> bool) -> Result<(), RuntimeError> {
        let limit = self.config.ollama_program.ready_within;
        let Some(addr) = self.config.ollama.loopback() else {
            return Ok(());
        };
        let timed_out = || {
            RuntimeError::TimedOut(format!(
                "Ollama did not start within {} seconds",
                limit.as_secs()
            ))
        };
        let deadline = Instant::now() + limit;
        let mut start = children::lock(&self.ollama_start);
        let mut waited = false;
        loop {
            let retry = match &*start {
                OllamaStart::Idle => return Ok(()),
                OllamaStart::Exiting => return Err(RuntimeError::Exiting),
                OllamaStart::Started if children::answers(addr) => return Ok(()),
                OllamaStart::Started => true,
                OllamaStart::Failed(reason) => {
                    // A chat that waited for a start takes its failure; one
                    // that finds a failure from before tries again.
                    if waited {
                        return Err(RuntimeError::Start(reason.clone()));
                    }
                    true
                }
                OllamaStart::Starting => false,
            };
            if retry {
                if ended() {
                    return Err(RuntimeError::TurnNotWanted);
                }
                let now = Instant::now();
                if now >= deadline {
                    return Err(timed_out());
                }
                // Only this chat starts Ollama; another that finds the failure
                // sees Starting and waits for this one.
                *start = OllamaStart::Starting;
                drop(start);
                let Some(mut program) = self.config.ollama_child() else {
                    return Ok(());
                };
                program.ready_within = deadline - now;
                return self.start_ollama_now(&program).map(drop);
            }
            if ended() {
                return Err(RuntimeError::TurnNotWanted);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(timed_out());
            }
            let left = (deadline - now).min(Duration::from_millis(50));
            let (next, _) = self
                .ollama_started
                .wait_timeout(start, left)
                .unwrap_or_else(PoisonError::into_inner);
            start = next;
            waited = true;
        }
    }

    /// Whether `stop_all` was called.
    fn is_exiting(&self) -> bool {
        matches!(*children::lock(&self.ollama_start), OllamaStart::Exiting)
    }

    /// Stops every child. Rook calls it on exit.
    pub fn stop_all(&self) {
        {
            let mut start = children::lock(&self.ollama_start);
            *start = OllamaStart::Exiting;
        }
        self.ollama_started.notify_all();
        let ended = self.children.stop_all();
        // This is Tauri's main thread: no wait for a folder that is held. The
        // next start of OpenCode deletes it.
        self.forget_opencode(ended, Duration::ZERO);
    }
}

fn service_error(error: RuntimeError) -> Service {
    match error {
        RuntimeError::NotRunning(_) => Service::NotRunning,
        error => Service::Error {
            message: error.to_string(),
        },
    }
}

/// Holds the runtime in Tauri's state and stops Rook's children when Rook
/// exits.
pub fn plugin<R: tauri::Runtime>(config: Config) -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-runtime")
        .setup(|app, _| {
            app.manage(Arc::new(Runtime::new(config)));
            Ok(())
        })
        .on_event(|app, event| {
            if let RunEvent::Exit = event
                && let Some(runtime) = app.try_state::<Arc<Runtime>>()
            {
                runtime.stop_all();
            }
        })
        .build()
}

/// The status of every runtime, for the window. It talks to the runtimes,
/// so it runs off the main thread.
#[tauri::command]
pub async fn runtime_status(runtime: State<'_, Arc<Runtime>>) -> Result<Status, String> {
    let runtime = Arc::clone(&runtime);
    tauri::async_runtime::spawn_blocking(move || runtime.status())
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
