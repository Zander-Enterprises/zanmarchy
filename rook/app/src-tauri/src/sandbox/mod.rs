//! The operating system's sandbox for the engines Rook starts, made with
//! bubblewrap (`bwrap`): an engine sees its session's folder, the system's
//! programs and its own sign-in, and nothing else of the owner's. If it can't
//! be set up, or its first program finds a gap from inside, the engine doesn't
//! start. See "The sandbox" in docs/rook-engines.md, also for what it leaves
//! open.

mod kernel;
mod plan;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

pub use crate::policy::SignIn;
use crate::policy::{Policy, Refusal, View, plain, shown_of_owner};
use plan::{Plan, Show, source};

/// By its full path: a `bwrap` found through `PATH` could be anyone's.
pub(crate) const BWRAP: &str = "/usr/bin/bwrap";

/// Looks from inside whether the sandbox holds, then becomes the engine.
const PROBE: &str = include_str!("probe.sh");

/// The exit status of a sandbox whose probe found a gap. The reason is on
/// standard error, after "rook-sandbox:".
pub const REFUSED_STATUS: i32 = 97;

/// `bwrap` stops at 9000 arguments, its own name and the engine's included.
const ARGUMENT_LIMIT: usize = 8_900;

/// The system's settings that programs need to start, to know the user and to
/// find and trust servers. The rest of `/etc` stays out.
const ETC: [&str; 11] = [
    "ld.so.cache",
    "passwd",
    "group",
    "nsswitch.conf",
    "localtime",
    "hosts",
    "host.conf",
    "services",
    "resolv.conf",
    "ssl",
    "ca-certificates",
];

/// What `bwrap` makes anew in every sandbox, with the option that asks for it.
const MADE: [(&str, &str); 3] = [("--proc", "/proc"), ("--dev", "/dev"), ("--tmpfs", "/tmp")];

/// The folders it makes in that `/dev`.
const IN_DEV: [&str; 2] = ["/dev/shm", "/dev/pts"];

/// What every sandbox mounts of the system, and whether it has to be there.
fn system_mounts() -> impl Iterator<Item = (PathBuf, bool)> {
    let etc = ETC.iter().map(|name| (Path::new("/etc").join(name), false));
    std::iter::once((PathBuf::from("/usr"), true)).chain(etc)
}

/// What an engine may reach over the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Network {
    /// Nothing, not even this PC's own servers.
    Off,
    /// The PC's network, but only these remote ports at any address, and only
    /// these TCP ports to listen on. It holds back ordinary programs, not one
    /// that is out to get past it: see "Network" in docs/rook-engines.md.
    Ports {
        tcp: Vec<u16>,
        udp: Vec<u16>,
        listen: Vec<u16>,
    },
}

/// What an adapter asks of the sandbox. `Need::new` asks for the least.
#[derive(Clone)]
pub struct Need {
    /// The engine's full path. Below `/usr` it is there already; elsewhere it
    /// must be in `read`. It may not be where an engine can write.
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Variables besides the ones every engine gets.
    pub env: Vec<(OsString, OsString)>,
    /// More files and folders to read, such as the engine's own program.
    pub read: Vec<PathBuf>,
    /// The folder Rook made for this one start, which the engine may write.
    pub own_folder: Option<PathBuf>,
    /// What it may only read in there, such as the settings Rook wrote.
    pub own_read_only: Vec<PathBuf>,
    /// Where the engine starts, if not in the session's folder: a folder in
    /// there or in `own_folder`.
    pub work_in: Option<PathBuf>,
    pub sign_in: Option<OwnSignIn>,
    /// Whether it may write in the session's folder.
    pub writes: bool,
    pub network: Network,
}

/// The engine's own sign-in file. The engine may write it, since it renews its
/// sign-in.
#[derive(Clone, Debug)]
pub struct OwnSignIn {
    pub engine: SignIn,
    /// The engine's config folder that has the file.
    pub home: PathBuf,
    /// The folder the engine finds it in, if not in `home`: one in
    /// `own_folder` that it may write, or a new one below `/tmp`. The adapter
    /// tells the engine, as with `CODEX_HOME`. In `own_folder` an empty file
    /// of that name stays behind.
    pub shown_in: Option<PathBuf>,
}

impl Need {
    pub fn new(program: impl Into<PathBuf>) -> Need {
        Need {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
            read: Vec::new(),
            own_folder: None,
            own_read_only: Vec::new(),
            work_in: None,
            sign_in: None,
            writes: false,
            network: Network::Off,
        }
    }
}

/// Leaves out the values of the variables: one may be a password.
impl fmt::Debug for Need {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Need")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("env", &names(&self.env))
            .field("read", &self.read)
            .field("own_folder", &self.own_folder)
            .field("own_read_only", &self.own_read_only)
            .field("work_in", &self.work_in)
            .field("sign_in", &self.sign_in)
            .field("writes", &self.writes)
            .field("network", &self.network)
            .finish()
    }
}

/// An engine's start, ready to run in its sandbox.
#[derive(Clone)]
pub struct SandboxedStart {
    bwrap: PathBuf,
    args: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
    network: Network,
    frozen: Vec<PathBuf>,
    shown: Shown,
}

/// What a sandbox shows of the session's folder: each place that is mounted
/// there, and whether it is a rebuilt folder.
#[derive(Clone)]
pub struct Shown(Arc<BTreeMap<PathBuf, bool>>);

impl Shown {
    /// Whether the engine will see a new text put in `file`'s place. It won't
    /// where the file is mounted on its own, which keeps the old one, or where
    /// its folder was rebuilt, which gets nothing new, or where nothing shown
    /// holds it.
    pub(crate) fn sees_changes_to(&self, file: &Path) -> bool {
        let nearest = file.ancestors().find_map(|at| Some((at, *self.0.get(at)?)));
        nearest.is_some_and(|(at, rebuilt)| at != file && !rebuilt)
    }
}

/// Leaves out the values of the variables, as for `Need`.
impl fmt::Debug for SandboxedStart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SandboxedStart")
            .field("bwrap", &self.bwrap)
            .field("args", &self.args)
            .field("env", &names(&self.env))
            .field("network", &self.network)
            .field("frozen", &self.frozen)
            .finish()
    }
}

fn names(env: &[(OsString, OsString)]) -> Vec<&OsString> {
    env.iter().map(|(name, _)| name).collect()
}

impl SandboxedStart {
    /// The command that starts the sandbox and the engine in it, with standard
    /// input, output and error closed unless the caller sets them.
    ///
    /// Pipe standard error and read it: if the sandbox is refused, the reason
    /// is there and nowhere else, with `REFUSED_STATUS`. It isn't piped here,
    /// since an engine would hang on a full pipe that nobody reads.
    ///
    /// Start it as every child of Rook's, in a session of its own that ends
    /// with Rook (`runtime::proc`). Its process is `bwrap`, not the engine.
    /// Everything in the sandbox ends with it.
    pub fn command(&self) -> io::Result<Command> {
        let mut command = self.not_closed_off();
        kernel::close_off(&mut command, &self.network)?;
        Ok(command)
    }

    /// The folders in the session's folder in which the engine can't make,
    /// rename, delete or change a file, although it may write elsewhere. The
    /// adapter can tell the owner.
    pub fn frozen(&self) -> &[PathBuf] {
        &self.frozen
    }

    /// See `Shown`. It goes for as long as this start of the engine does.
    pub(crate) fn shown(&self) -> &Shown {
        &self.shown
    }

    fn not_closed_off(&self) -> Command {
        let mut command = Command::new(&self.bwrap);
        command
            .args(&self.args)
            .env_clear()
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }
}

/// Prepares the sandbox for a session in `folder`, with `env` as the engine's
/// environment. It holds what is there now: prepare it anew for each start.
/// Looking through a large folder takes long, so it gives up once `ended` says
/// that nothing waits for it.
pub(crate) fn prepare_unless(
    policy: &Policy,
    folder: &Path,
    env: &[(OsString, OsString)],
    need: &Need,
    ended: &dyn Fn() -> bool,
) -> Result<SandboxedStart, Refusal> {
    let folder = policy.session_folder(folder)?;
    let layout = lay_out(policy, &folder, need, ended)?;

    let mut args = Args::default();
    args.system(&need.network);
    args.files(&layout.plan);
    args.add(["--remount-ro".as_ref(), Path::new("/")]);
    args.add(["--chdir".as_ref(), &layout.work_in]);
    args.probe(&need.network, &layout);
    args.0.push(need.program.clone().into());
    args.0.extend(need.args.iter().cloned());
    if args.0.len() > ARGUMENT_LIMIT {
        return Err(too_crowded(&folder, &layout.plan, layout.way_out));
    }

    // Rook's own temporary folder isn't in there, but `/tmp` is.
    let mut env: Vec<_> = env
        .iter()
        .filter(|(name, _)| name != "TMPDIR")
        .cloned()
        .collect();
    env.push(("TMPDIR".into(), "/tmp".into()));
    env.extend(need.env.iter().cloned());
    let shown: BTreeMap<PathBuf, bool> = layout
        .plan
        .shown
        .into_iter()
        .filter(|(path, _)| path.starts_with(&folder))
        .map(|(path, how)| (path, how == Show::Rebuilt))
        .collect();
    let rebuilt = shown.iter().filter(|(_, rebuilt)| **rebuilt);
    Ok(SandboxedStart {
        bwrap: BWRAP.into(),
        args: args.0,
        env,
        network: need.network.clone(),
        frozen: rebuilt.map(|(path, _)| path.clone()).collect(),
        shown: Shown(Arc::new(shown)),
    })
}

/// Names what takes up the most arguments, and the way out of that.
fn too_crowded(folder: &Path, plan: &Plan, way_out: &str) -> Refusal {
    let why = match plan.most_crowded() {
        Some((path, n)) if n > plan.guarded => format!(
            "In a folder with something private Rook shows every other entry one by one. The \
             most crowded is {path:?} with {n}. {way_out}, or move what is private there, or \
             most of the rest, into a folder of its own."
        ),
        _ => format!(
            "The engine may write there, so Rook protects each Git directory, hooks folder and \
             engine's settings on its own, and there are {}. {way_out}, or let the engine only \
             read.",
            plan.guarded
        ),
    };
    Refusal::new(format!(
        "a sandbox for {folder:?} needs more than {ARGUMENT_LIMIT} arguments, the limit of \
         `bwrap`. {why}"
    ))
}

/// What the engine sees of the owner's files.
struct Layout {
    plan: Plan,
    /// What must not be there.
    hidden: Vec<PathBuf>,
    work_in: PathBuf,
    /// What the owner can do about a limit that is passed.
    way_out: &'static str,
}

fn lay_out(
    policy: &Policy,
    folder: &Path,
    need: &Need,
    ended: &dyn Fn() -> bool,
) -> Result<Layout, Refusal> {
    let mut view = policy.view(folder, need.writes)?;
    let own_folder = match &need.own_folder {
        Some(named) => Some(OwnFolder {
            named: named.clone(),
            real: view.launch_folder(named)?,
        }),
        None => None,
    };
    let session = need.writes.then_some(folder);
    let writable = session
        .into_iter()
        .chain(own_folder.iter().map(|own| &*own.real));
    check_program(&need.program, writable)?;

    let mut wanted = Vec::new();
    for path in shown_of_owner(folder, &need.read)? {
        wanted.push((view.follow(&path)?, need.writes && path == folder));
    }
    let mut plan = Plan::default();
    plan.add_all(&mut view, wanted, ended)?;

    // The two exceptions from the deny list.
    let mut own = Vec::new();
    if let Some(folder) = &own_folder {
        plan.require(&folder.real, source(&folder.real, true));
        own.push(folder.real.clone());
    }
    for path in &need.own_read_only {
        let found = own_folder.as_ref().and_then(|own| own.find(path));
        let Some(real) = found.filter(|real| !own.contains(real)) else {
            return Err(outside(path, "the engine's own folder"));
        };
        plan.require(&real, source(&real, false));
        plan.pin_above(&real, &own[0], |folder| source(folder, true));
    }
    if let Some(sign_in) = &need.sign_in {
        let (named, real) = sign_in_file(&view, sign_in, own_folder.as_ref())?;
        plan.require(&named, Show::Write(real));
        own.push(named);
    }
    // Empty, unless the session is in it or above it.
    plan.show(view.home(), Show::Rebuilt);

    // The folders above an exception are there, with nothing else in them.
    let above_own: HashSet<&Path> = own.iter().flat_map(|path| path.ancestors()).collect();
    let mut hidden: Vec<PathBuf> = plan
        .left_out
        .iter()
        .chain(view.private_names())
        .filter(|path| !above_own.contains(path.as_path()))
        .cloned()
        .collect();
    hidden.sort();
    hidden.dedup();
    Ok(Layout {
        plan,
        way_out: view.way_out(),
        hidden,
        work_in: work_folder(need, folder, own_folder.as_ref())?,
    })
}

/// The folder Rook made for this start, by the name the adapter uses and by
/// its real one.
struct OwnFolder {
    named: PathBuf,
    real: PathBuf,
}

impl OwnFolder {
    /// The real path of something in it, unless a link leads there.
    fn find(&self, path: &Path) -> Option<PathBuf> {
        let below = path
            .strip_prefix(&self.named)
            .or_else(|_| path.strip_prefix(&self.real));
        let real = self.real.join(below.ok()?);
        fs::canonicalize(&real).ok().filter(|found| *found == real)
    }
}

/// An engine that could write its own program would choose what runs next time.
fn check_program<'a>(
    program: &Path,
    mut writable: impl Iterator<Item = &'a Path>,
) -> Result<(), Refusal> {
    if !program.is_absolute() {
        return Err(Refusal::new(format!("{program:?} is not a full path")));
    }
    let real = fs::canonicalize(program)
        .map_err(|e| Refusal::new(format!("the engine {program:?} can't be found: {e}")))?;
    if writable.any(|folder| program.starts_with(folder) || real.starts_with(folder)) {
        return Err(Refusal::new(format!(
            "the engine {program:?} is in a folder it could write"
        )));
    }
    Ok(())
}

/// Where the engine finds its sign-in file, and the real file.
fn sign_in_file(
    view: &View,
    sign_in: &OwnSignIn,
    own_folder: Option<&OwnFolder>,
) -> Result<(PathBuf, PathBuf), Refusal> {
    let (named, real) = view.sign_in(sign_in.engine, &sign_in.home)?;
    let (Some(folder), Some(name)) = (&sign_in.shown_in, named.file_name()) else {
        return Ok((named, real));
    };
    let below_tmp = || folder.starts_with("/tmp") && plain(folder) == *folder;
    let shown_in = own_folder
        .and_then(|own| own.find(folder))
        .or_else(|| below_tmp().then(|| folder.clone()))
        .ok_or_else(|| outside(folder, "the engine's own folder or /tmp"))?;
    Ok((shown_in.join(name), real))
}

fn work_folder(
    need: &Need,
    folder: &Path,
    own_folder: Option<&OwnFolder>,
) -> Result<PathBuf, Refusal> {
    let Some(work_in) = &need.work_in else {
        return Ok(folder.to_path_buf());
    };
    let in_session = || {
        let real = fs::canonicalize(work_in).ok()?;
        real.starts_with(folder).then_some(real)
    };
    own_folder
        .and_then(|own| own.find(work_in))
        .or_else(in_session)
        .ok_or_else(|| outside(work_in, "the session's folder or the engine's own"))
}

fn outside(path: &Path, wanted: &str) -> Refusal {
    Refusal::new(format!("{path:?} is missing or not in {wanted}"))
}

/// Whether every sandbox has what is at `path`, so that it can't be hidden.
fn shown_to_all(path: &Path) -> bool {
    fs::canonicalize(path).is_ok_and(|real| in_every_sandbox(path, &real))
}

/// The same by the name and the real path: one of them lies in a mount of the
/// system, or holds such a mount or a folder `bwrap` makes. What only lies in
/// one of those, such as a file in `/tmp`, is the sandbox's own.
fn in_every_sandbox(named: &Path, real: &Path) -> bool {
    [named, real].into_iter().any(|at| {
        let mut made = MADE.iter().map(|(_, path)| *path).chain(IN_DEV);
        system_mounts().any(|(shown, _)| at.starts_with(&shown) || shown.starts_with(at))
            || made.any(|made| Path::new(made).starts_with(at))
    })
}

/// The arguments for `bwrap`. They are no secret: every user on the PC can read
/// a command line. So nothing from the environment may go in here.
#[derive(Default)]
struct Args(Vec<OsString>);

impl Args {
    fn add<const N: usize>(&mut self, words: [&Path; N]) {
        self.0.extend(words.map(OsString::from));
    }

    fn words(&mut self, words: &[&str]) {
        self.0.extend(words.iter().map(OsString::from));
    }

    /// Everything but the owner's files.
    fn system(&mut self, network: &Network) {
        self.words(&[
            "--unshare-user",
            "--unshare-pid",
            "--unshare-ipc",
            "--unshare-uts",
            "--unshare-cgroup-try",
            // The engine and all it started go when `bwrap` or Rook does.
            "--die-with-parent",
            // A group of its own, so a `kill 0` in there stays in there.
            "--new-session",
        ]);
        if *network == Network::Off {
            self.words(&["--unshare-net"]);
        }
        for (path, needed) in system_mounts() {
            let bind = if needed { "--ro-bind" } else { "--ro-bind-try" };
            self.add([bind.as_ref(), &path, &path]);
        }
        for (target, link) in [
            ("usr/bin", "/bin"),
            ("usr/bin", "/sbin"),
            ("usr/lib", "/lib"),
            ("usr/lib", "/lib64"),
        ] {
            self.words(&["--symlink", target, link]);
        }
        for (option, path) in MADE {
            self.words(&[option, path]);
        }
    }

    fn files(&mut self, plan: &Plan) {
        for (path, how) in &plan.shown {
            // A piece that is gone by now is left out, and nothing of the
            // owner's is under it. What the plan requires must be there.
            let [read, write] = if plan.required.contains(path) {
                ["--ro-bind", "--bind"]
            } else {
                ["--ro-bind-try", "--bind-try"]
            };
            match how {
                Show::Read(source) => self.add([read.as_ref(), source, path]),
                Show::Write(source) => self.add([write.as_ref(), source, path]),
                Show::Link(target) => self.add(["--symlink".as_ref(), target, path]),
                Show::Covered => self.add(["--ro-bind".as_ref(), "/dev/null".as_ref(), path]),
                Show::Rebuilt => self.add(["--tmpfs".as_ref(), path]),
            }
        }
        // Last, since each mount needs its place made in the folder first.
        for (path, how) in &plan.shown {
            if *how == Show::Rebuilt {
                self.add(["--remount-ro".as_ref(), path]);
            }
        }
    }

    /// The probe and what it checks. The engine follows.
    fn probe(&mut self, network: &Network, layout: &Layout) {
        let network = match network {
            Network::Off => "off",
            Network::Ports { .. } => "ports",
        };
        self.words(&["--", "/usr/bin/sh", "-c", PROBE, "rook-sandbox", network]);
        self.list(layout.hidden.iter());
        let shown = |wanted: fn(&Show) -> bool| {
            let shown = layout.plan.shown.iter();
            shown
                .filter(move |(_, how)| wanted(how))
                .map(|(path, _)| path)
        };
        self.list(shown(|how| matches!(how, Show::Read(_) | Show::Rebuilt)));
        self.list(shown(|how| *how == Show::Covered));
    }

    /// A count and that many paths.
    fn list<'a>(&mut self, paths: impl Iterator<Item = &'a PathBuf>) {
        let paths: Vec<OsString> = paths.map(OsString::from).collect();
        self.0.push(paths.len().to_string().into());
        self.0.extend(paths);
    }
}
