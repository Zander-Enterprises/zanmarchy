//! Rook's runtime: the one module that talks to Ollama, ComfyUI and OpenCode,
//! knows which model is loaded and decides whether a model is local. See
//! docs/rook-runtime.md.

pub mod children;
pub mod comfyui;
mod context;
mod http;
pub mod locality;
mod memory;
pub mod ollama;
pub mod omarchy_models;
pub mod opencode;
pub(crate) mod proc;
#[cfg(test)]
pub(crate) mod testing;

use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

/// Where the runtimes answer and how Rook starts its children.
pub struct Config {
    pub ollama: Endpoint,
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
}

impl Config {
    /// The fixed names and ports from docs/rook-runtime.md. `OLLAMA_HOST`
    /// picks Ollama's endpoint, as it does for the `ollama` command, and
    /// `ROOK_COMFYUI_DIR` ComfyUI's folder (default `~/ComfyUI`).
    pub fn from_env() -> Config {
        let ollama_host = std::env::var("OLLAMA_HOST").unwrap_or_else(|_| "127.0.0.1".into());
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let comfyui_dir = std::env::var_os("ROOK_COMFYUI_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("ComfyUI"));
        Config {
            ollama: Endpoint::parse(&ollama_host, ollama::DEFAULT_PORT),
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
        }
    }

    fn program(&self, name: Name) -> &Program {
        match name {
            Name::ComfyUi => &self.comfyui,
            Name::OpenCode => &self.opencode,
        }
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
        /// Whether Rook started it (ComfyUI, OpenCode) or found it running.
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

/// The runtime Rook holds in Tauri's state.
pub struct Runtime {
    ollama: Ollama,
    local_ollama: Ollama,
    children: Children,
    config: Config,
    /// The OpenCode server Rook started last.
    opencode: Mutex<Option<opencode::Launched>>,
    /// How many requests for OpenCode there have been, which orders them.
    opencode_requests: AtomicU64,
    /// The context found for each model, until Rook ends.
    contexts: Mutex<HashMap<String, context::Found>>,
    /// What fits of each model took, for the memory check.
    measured: Mutex<HashMap<String, context::Measured>>,
    /// Whether someone has the one `Turn`.
    taken: Arc<AtomicBool>,
    /// How many callers of `turn_unless` found it taken, for tests that need
    /// one to wait.
    #[cfg(test)]
    pub(crate) waited: std::sync::atomic::AtomicUsize,
}

impl Runtime {
    pub fn new(config: Config) -> Runtime {
        Runtime {
            ollama: Ollama::new(config.ollama.clone()),
            local_ollama: Ollama::new(config.local_ollama.clone()),
            children: Children::default(),
            config,
            opencode: Mutex::new(None),
            opencode_requests: AtomicU64::new(0),
            contexts: Mutex::default(),
            measured: Mutex::default(),
            taken: Arc::default(),
            #[cfg(test)]
            waited: Default::default(),
        }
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
            started_by_rook: false,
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
            self.ollama.unload_others(Some(model))?;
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
        match ollama.unload_others(None) {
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

    /// Stops every child. Rook calls it on exit.
    pub fn stop_all(&self) {
        let ended = self.children.stop_all();
        self.forget_opencode(ended);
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
