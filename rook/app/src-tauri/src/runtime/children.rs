//! Ollama, OpenCode and ComfyUI as Rook's child processes (P-D10): started on
//! demand, stopped when Rook exits, and gone even when Rook crashes.

use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::RuntimeError;
use super::locality::Loopback;
use super::namespace;
use super::proc::{Proc, own_session_ending_with_rook};
use crate::sandbox::{BWRAP, REFUSED_STATUS, SandboxedStart};

const TICK: Duration = Duration::from_millis(50);
/// How long a stop waits for what still holds a stopped child's stderr.
const GONE: Duration = Duration::from_secs(5);
/// How many of a child's last stderr lines are kept for an error message.
const STDERR_LINES: usize = 20;
/// The most bytes kept as one line; a longer line is kept in pieces.
const LINE_BYTES: u64 = 4096;

/// The fixed names of the programs Rook runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Name {
    Ollama,
    OpenCode,
    ComfyUi,
}

/// How to start one program, and the loopback address it answers on once it
/// is ready.
#[derive(Debug, Clone)]
pub struct Program {
    pub command: OsString,
    pub args: Vec<OsString>,
    pub dir: Option<PathBuf>,
    pub env: Vec<(OsString, OsString)>,
    /// Whether the program gets only `env`, and nothing of Rook's own
    /// environment.
    pub clear_env: bool,
    pub addr: Loopback,
    pub ready_within: Duration,
}

impl Program {
    /// The command that starts it as it is, outside any sandbox.
    pub(super) fn command(&self) -> Command {
        let mut command = self.command_running(&self.command);
        command.args(&self.args);
        command
    }

    /// `first` with the program's environment and folder, and no arguments.
    pub(super) fn command_running(&self, first: &OsStr) -> Command {
        let mut command = Command::new(first);
        if self.clear_env {
            command.env_clear();
        }
        command.envs(self.env.iter().map(|(k, v)| (k, v)));
        if let Some(dir) = &self.dir {
            command.current_dir(dir);
        }
        command
    }
}

/// What `start` found or did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    /// Rook started it now.
    Now,
    /// Rook had already started it.
    Already,
    /// Another program, not Rook's, answers on its address. Rook never stops
    /// it, and uses it as ComfyUI or Ollama.
    NotRooks,
}

struct Running {
    /// Tells this child from a later one with the same name.
    generation: u64,
    addr: Loopback,
    proc: Proc,
    stderr: Arc<Mutex<VecDeque<String>>>,
    stderr_closed: mpsc::Receiver<()>,
}

type SpawnRequest = (Command, mpsc::Sender<io::Result<Child>>);

/// The children Rook runs. Dropping it stops them.
pub struct Children {
    running: Mutex<HashMap<Name, Running>>,
    /// How many children were taken out of `running` to be stopped and may
    /// still run. Raised only with `running` locked, so a caller that finds no
    /// child there sees that another thread is still stopping it.
    stopping: AtomicUsize,
    spawner: Mutex<Option<(mpsc::Sender<SpawnRequest>, JoinHandle<()>)>>,
    exiting: AtomicBool,
    next_generation: AtomicU64,
    grace: Duration,
    /// The `bwrap` that gives an unsandboxed child its namespace, if any.
    bwrap: Option<PathBuf>,
}

impl Default for Children {
    fn default() -> Self {
        Children::with_grace(Duration::from_secs(3))
    }
}

impl Children {
    /// `grace` is how long a child gets to end after SIGTERM before SIGKILL.
    pub fn with_grace(grace: Duration) -> Children {
        Children {
            running: Mutex::new(HashMap::new()),
            stopping: AtomicUsize::new(0),
            spawner: Mutex::new(None),
            exiting: AtomicBool::new(false),
            next_generation: AtomicU64::new(0),
            grace,
            bwrap: namespace::KEEPER.map(PathBuf::from),
        }
    }

    /// Starts `name` unless it runs already, and waits until it answers.
    pub fn start(&self, name: Name, program: &Program) -> Result<Started, RuntimeError> {
        let command = || Ok(namespace::command(program, self.bwrap.as_deref()));
        self.start_with(name, program.addr, program.ready_within, command)
    }

    /// The same for a program in its sandbox, which answers on `addr`. There
    /// is no other way to start it if the sandbox fails.
    pub(crate) fn start_sandboxed(
        &self,
        name: Name,
        sandbox: &SandboxedStart,
        addr: Loopback,
        ready_within: Duration,
    ) -> Result<Started, RuntimeError> {
        self.start_with(name, addr, ready_within, || sandbox.command())
    }

    fn start_with(
        &self,
        name: Name,
        addr: Loopback,
        ready_within: Duration,
        command: impl FnOnce() -> io::Result<Command>,
    ) -> Result<Started, RuntimeError> {
        let (started, generation) = {
            let mut running = lock(&self.running);
            if self.exiting.load(Ordering::SeqCst) {
                return Err(RuntimeError::Exiting);
            }
            match running.get(&name) {
                Some(child) if !child.proc.has_ended() => (Started::Already, child.generation),
                _ => {
                    if let Some(mut ended) = running.remove(&name) {
                        ended.proc.stop(Duration::ZERO);
                    }
                    if answers(addr) {
                        return Ok(Started::NotRooks);
                    }
                    let command =
                        command().map_err(|e| RuntimeError::Start(format!("{name:?}: {e}")))?;
                    let program = command.get_program().to_owned();
                    let child = self.spawn(command, addr);
                    let child = child.map_err(|e| not_spawned(&program, &e))?;
                    let generation = child.generation;
                    running.insert(name, child);
                    (Started::Now, generation)
                }
            }
        };
        self.wait_ready(name, generation, addr, ready_within)?;
        Ok(started)
    }

    /// Whether Rook's own `name` is running.
    pub fn is_running(&self, name: Name) -> bool {
        let running = lock(&self.running);
        running.get(&name).is_some_and(|c| !c.proc.has_ended())
    }

    /// The PID of Rook's own `name`, for tests.
    #[cfg(test)]
    pub(crate) fn pid(&self, name: Name) -> Option<u32> {
        let running = lock(&self.running);
        running.get(&name).map(|c| c.proc.pid())
    }

    /// Whether Rook's own `name`, and no other process, listens on `addr`.
    pub fn listens(&self, name: Name, addr: Loopback) -> bool {
        let running = lock(&self.running);
        running.get(&name).is_some_and(|c| c.proc.listens_on(addr))
    }

    /// Stops Rook's own `name`, and everything it started. False if a child
    /// may still run, because a signal was refused or another thread is still
    /// stopping one.
    pub fn stop(&self, name: Name) -> bool {
        let child = {
            let mut running = lock(&self.running);
            self.take(&mut running, name)
        };
        if let Some(mut child) = child {
            self.end(&mut child);
        }
        self.all_ended()
    }

    /// Stops every child and refuses new ones. Rook calls it on exit. False if
    /// one may still run, as for `stop`.
    pub fn stop_all(&self) -> bool {
        self.exiting.store(true, Ordering::SeqCst);
        let all: Vec<Running> = {
            let mut running = lock(&self.running);
            self.stopping.fetch_add(running.len(), Ordering::SeqCst);
            running.drain().map(|(_, child)| child).collect()
        };
        for mut child in all {
            self.end(&mut child);
        }
        self.all_ended()
    }

    /// Takes `name` out of `running` for `end`.
    fn take(&self, running: &mut HashMap<Name, Running>, name: Name) -> Option<Running> {
        let child = running.remove(&name)?;
        self.stopping.fetch_add(1, Ordering::SeqCst);
        Some(child)
    }

    /// Stops a child taken out of `running`. One that refused a signal counts
    /// as being stopped from then on, since it may never end.
    fn end(&self, child: &mut Running) -> Option<ExitStatus> {
        let status = child.proc.stop(self.grace)?;
        // What runs in a sandbox is outside `bwrap`'s group and ends just after
        // it. All of it holds stderr, so wait until that closes: then nothing
        // uses its folder.
        let since = Instant::now();
        let _ = child.stderr_closed.recv_timeout(GONE);
        // The kernel can free its port a moment later, and a new server is
        // started on the same one.
        while answers(child.addr) && since.elapsed() < GONE {
            std::thread::sleep(TICK);
        }
        self.stopping.fetch_sub(1, Ordering::SeqCst);
        Some(status)
    }

    fn all_ended(&self) -> bool {
        self.stopping.load(Ordering::SeqCst) == 0
    }

    /// Starts the program on the spawner thread, with stdin closed, stdout
    /// dropped and the last lines of stderr kept.
    fn spawn(&self, mut command: Command, addr: Loopback) -> io::Result<Running> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        own_session_ending_with_rook(&mut command);
        let mut child = self.spawn_on_thread(command)?;
        let stderr = Arc::new(Mutex::new(VecDeque::new()));
        let pipe = child.stderr.take().expect("stderr is piped");
        let lines = Arc::clone(&stderr);
        let (closed, stderr_closed) = mpsc::channel();
        std::thread::spawn(move || {
            keep_last_lines(pipe, &lines);
            let _ = closed.send(());
        });
        Ok(Running {
            generation: self.next_generation.fetch_add(1, Ordering::SeqCst),
            addr,
            proc: Proc::new(child),
            stderr,
            stderr_closed,
        })
    }

    /// The kernel's "stop me when my parent ends" follows the thread that
    /// started a child, not the process. So every child is started by one
    /// thread that lives as long as these children.
    fn spawn_on_thread(&self, command: Command) -> io::Result<Child> {
        let mut spawner = lock(&self.spawner);
        let (requests, _) = spawner.get_or_insert_with(|| {
            let (requests, incoming) = mpsc::channel::<SpawnRequest>();
            let thread = std::thread::spawn(move || {
                for (mut command, reply) in incoming {
                    let _ = reply.send(command.spawn());
                }
            });
            (requests, thread)
        });
        let (reply, answer) = mpsc::channel();
        requests
            .send((command, reply))
            .map_err(|_| io::Error::other("the spawner thread ended"))?;
        answer
            .recv()
            .map_err(|_| io::Error::other("the spawner thread ended"))?
    }

    /// Waits until the child answers on its address. If it ends or takes too
    /// long, it is stopped and the error carries its last stderr lines. A
    /// later child with the same name is left alone.
    fn wait_ready(
        &self,
        name: Name,
        generation: u64,
        addr: Loopback,
        ready_within: Duration,
    ) -> Result<(), RuntimeError> {
        let started = Instant::now();
        loop {
            if answers(addr) {
                return Ok(());
            }
            let ended = {
                let running = lock(&self.running);
                match running.get(&name) {
                    Some(child) if child.generation == generation => child.proc.has_ended(),
                    _ => return Err(self.stopped_meanwhile(name)),
                }
            };
            // This also bounds a sandbox's probe, which has no limit of its own.
            let late = started.elapsed() > ready_within;
            if ended || late {
                return Err(self.failed(name, generation, addr, ended));
            }
            std::thread::sleep(TICK);
        }
    }

    /// The error when a child was stopped by someone else while its caller
    /// waited for it.
    fn stopped_meanwhile(&self, name: Name) -> RuntimeError {
        if self.exiting.load(Ordering::SeqCst) {
            return RuntimeError::Exiting;
        }
        RuntimeError::Start(format!("{name:?} was stopped before it answered"))
    }

    fn failed(&self, name: Name, generation: u64, addr: Loopback, ended: bool) -> RuntimeError {
        let child = {
            let mut running = lock(&self.running);
            match running.get(&name) {
                Some(child) if child.generation == generation => self.take(&mut running, name),
                _ => None,
            }
        };
        let Some(mut child) = child else {
            return self.stopped_meanwhile(name);
        };
        let status = self.end(&mut child);
        let tail: Vec<String> = lock(&child.stderr).iter().cloned().collect();
        let tail = tail.join("\n");
        if status.and_then(|status| status.code()) == Some(REFUSED_STATUS)
            && tail.contains("rook-sandbox:")
        {
            let probe = tail.lines().filter(|line| line.contains("rook-sandbox:"));
            return RuntimeError::Unheld(probe.collect::<Vec<_>>().join("\n"));
        }
        let what = if ended {
            "ended before it answered"
        } else {
            "did not answer in time"
        };
        RuntimeError::Start(format!("{name:?} {what} on {addr}: {tail}"))
    }
}

/// The error for a `program` that couldn't be started at all.
fn not_spawned(program: &OsStr, error: &io::Error) -> RuntimeError {
    if error.kind() == io::ErrorKind::NotFound {
        if program == BWRAP {
            return RuntimeError::Start(format!(
                "{program:?}: {error}. Install the bubblewrap package: Rook runs no engine without it"
            ));
        }
        return RuntimeError::Start(format!(
            "{} is not installed: {error}",
            program.to_string_lossy()
        ));
    }
    RuntimeError::Start(format!("{program:?}: {error}"))
}

impl Drop for Children {
    fn drop(&mut self) {
        self.stop_all();
        let spawner = lock(&self.spawner).take();
        if let Some((requests, thread)) = spawner {
            drop(requests);
            let _ = thread.join();
        }
    }
}

/// Locks `mutex` even after a thread panicked while holding it: the children
/// must still be found and stopped then.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether something accepts connections on `addr`.
pub(crate) fn answers(addr: Loopback) -> bool {
    TcpStream::connect_timeout(&addr.addr(), Duration::from_millis(200)).is_ok()
}

/// Reads `pipe` to its end, whatever bytes it holds: a child whose stderr
/// nobody reads would be stopped by its next write.
fn keep_last_lines(pipe: impl Read, lines: &Mutex<VecDeque<String>>) {
    let mut pipe = BufReader::new(pipe);
    loop {
        let mut line = Vec::new();
        let read = pipe.by_ref().take(LINE_BYTES).read_until(b'\n', &mut line);
        if !matches!(read, Ok(1..)) {
            return;
        }
        let line = String::from_utf8_lossy(&line);
        let mut lines = lock(lines);
        if lines.len() == STDERR_LINES {
            lines.pop_front();
        }
        lines.push_back(line.trim_end_matches(['\r', '\n']).to_string());
    }
}

#[cfg(test)]
mod tests;
