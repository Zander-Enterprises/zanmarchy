//! One Rook at a time. The first Rook holds a lock and listens on a private
//! socket; a second call sends its text there and exits. Two Rooks would
//! share one conversation database and load the models twice.
//!
//! The lock is a `flock` on a file (what `File::try_lock` is on Linux), which
//! the system drops when its holder dies, so a crash leaves nothing that stops
//! the next start. The socket file a crash leaves behind is replaced by the
//! next Rook that holds the lock. The channel is a folder only the owner can
//! enter, a socket only the owner can open, and a check of the connecting user
//! on every connection.

use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, IntoRawFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// The longest text a call may send, in bytes. A question, not a file.
pub const MAX_ASK_BYTES: usize = 1 << 20;

const SOCKET_NAME: &str = "rook.sock";
const LOCK_NAME: &str = "rook.lock";

/// How long a second call keeps trying while a Rook holds the lock but is
/// still starting, or is closing. Closing can take the 3 seconds the runtime
/// gives a child to stop; if two are slow, the call fails instead. It is also
/// the wait for one answer, so a call that timed out never sends twice.
const HAND_OVER_WAIT: Duration = Duration::from_secs(5);
/// How long the running Rook gives one connection to send its whole request.
/// Well under `HAND_OVER_WAIT`, so a stuck one doesn't fail the call behind it.
const REQUEST_WAIT: Duration = Duration::from_secs(1);
/// How long the running Rook waits after it could not accept a connection.
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

const ACK: u8 = b'K';

#[derive(Debug)]
pub enum Error {
    /// The channel's folder is not a private folder of this user.
    UnsafeDir(PathBuf),
    /// A Rook holds the lock but did not confirm the request in time.
    NotAnswering,
    Io(io::Error),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Error {
        Error::Io(error)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::UnsafeDir(dir) => {
                write!(f, "{} is not a private folder of yours", dir.display())
            }
            Error::NotAnswering => write!(
                f,
                "Rook is running but did not confirm in time; the text may still appear"
            ),
            Error::Io(error) => write!(f, "{error}"),
        }
    }
}

/// The first Rook: it holds the lock for as long as this lives, and from
/// `serve` on until the process ends.
pub struct Instance {
    listener: UnixListener,
    lock: File,
}

pub enum Claim {
    /// No Rook was running; this one is now the only one.
    First(Instance),
    /// A Rook was running and has taken the request.
    HandedOver,
}

/// Where the lock and the socket live: a folder of Rook's inside the owner's
/// runtime folder, which only the owner can enter. There is no fallback to a
/// shared folder such as /tmp.
pub fn channel_dir() -> Option<PathBuf> {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    runtime.is_absolute().then(|| runtime.join("rook"))
}

/// Makes `dir` if needed and checks it is a real folder, not a link, owned by
/// this user, that nobody else can enter.
fn private_dir(dir: &Path) -> Result<(), Error> {
    match DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e.into()),
        _ => {}
    }
    let meta = fs::symlink_metadata(dir)?;
    // SAFETY: geteuid only reads the process's user id.
    let me = unsafe { libc::geteuid() };
    if !meta.is_dir() || meta.uid() != me || meta.mode() & 0o077 != 0 {
        return Err(Error::UnsafeDir(dir.to_path_buf()));
    }
    Ok(())
}

fn open_lock(dir: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join(LOCK_NAME))
}

/// Makes the socket. Only for the holder of the lock: whatever is there now
/// belongs to a Rook that is gone.
fn listen(socket: &Path) -> io::Result<UnixListener> {
    match fs::remove_file(socket) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(socket)?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Sends `text` to the running Rook, a four-byte big-endian length first, and
/// waits until it confirms.
fn send(socket: &Path, text: &str) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(HAND_OVER_WAIT))?;
    stream.set_write_timeout(Some(HAND_OVER_WAIT))?;
    stream.write_all(&(text.len() as u32).to_be_bytes())?;
    stream.write_all(text.as_bytes())?;
    let mut ack = [0u8; 1];
    stream.read_exact(&mut ack)?;
    if ack[0] == ACK {
        Ok(())
    } else {
        Err(ErrorKind::InvalidData.into())
    }
}

/// Becomes the first Rook, or hands `text` to the one that is running. Either
/// way that Rook comes forward; empty text asks for nothing more.
pub fn claim(dir: &Path, text: &str) -> Result<Claim, Error> {
    claim_within(dir, text, HAND_OVER_WAIT)
}

fn claim_within(dir: &Path, text: &str, wait: Duration) -> Result<Claim, Error> {
    private_dir(dir)?;
    let lock = open_lock(dir)?;
    let socket = dir.join(SOCKET_NAME);
    let give_up = Instant::now() + wait;
    loop {
        match lock.try_lock() {
            Ok(()) => {
                let listener = listen(&socket)?;
                return Ok(Claim::First(Instance { listener, lock }));
            }
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        if send(&socket, text).is_ok() {
            return Ok(Claim::HandedOver);
        }
        if Instant::now() >= give_up {
            return Err(Error::NotAnswering);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// True when the other end of the connection is this user.
fn is_me(stream: &UnixStream) -> bool {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `size` are valid for the size given.
    let got = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &mut size,
        )
    };
    // SAFETY: geteuid only reads the process's user id.
    got == 0 && cred.uid == unsafe { libc::geteuid() }
}

/// Reads from a connection until a fixed moment, however slowly bytes arrive.
/// A socket's own timeout starts again with every byte.
struct ReadUntil<'a> {
    stream: &'a UnixStream,
    deadline: Instant,
}

impl Read for ReadUntil<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buffer)
    }
}

/// Reads what `send` wrote. The text is never parsed, only copied.
fn read_text(from: &mut impl Read) -> io::Result<String> {
    let mut len = [0u8; 4];
    from.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_ASK_BYTES {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut text = vec![0u8; len];
    from.read_exact(&mut text)?;
    String::from_utf8(text).map_err(|_| ErrorKind::InvalidData.into())
}

/// Reads one request and confirms it only once `on_text` has taken it, so a
/// second call never reports success for text that was dropped.
fn answer(mut stream: UnixStream, on_text: impl Fn(String) -> bool) -> io::Result<()> {
    if !is_me(&stream) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let text = read_text(&mut ReadUntil {
        stream: &stream,
        deadline: Instant::now() + REQUEST_WAIT,
    })?;
    if on_text(text) {
        // One byte into an empty socket buffer, so this never waits.
        stream.write_all(&[ACK])?;
    }
    Ok(())
}

impl Instance {
    /// Calls `on_text` on a thread of its own with the text of every request
    /// that arrives, in order. It returns whether it took the request. A bad
    /// connection is dropped and the next one served.
    pub fn serve(self, on_text: impl Fn(String) -> bool + Send + 'static) {
        let Instance { listener, lock } = self;
        // Left open on purpose: only the end of the process may drop the lock,
        // so a panic on the thread below can't let a second Rook start.
        let _ = lock.into_raw_fd();
        thread::spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        // The other side sees a missing confirmation.
                        let _ = answer(stream, &on_text);
                    }
                    // Too many open files, say: wait rather than spin.
                    Err(_) => thread::sleep(ACCEPT_RETRY),
                }
            }
        });
    }
}

#[cfg(test)]
pub(crate) mod tests;
