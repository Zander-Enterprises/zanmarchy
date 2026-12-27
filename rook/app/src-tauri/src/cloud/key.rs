//! The gateway key, read from the desktop keyring for one request. The owner
//! stores it; Rook never stores or asks for it. See docs/rook-cloud.md.

use std::ffi::OsString;
use std::fmt;
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::hub::api::curl::{Reaped, leave_no_core_dump};

/// A full path, so that no other `secret-tool` on PATH answers for it.
const PROGRAM: &str = "/usr/bin/secret-tool";
/// What the owner stores the key under.
const LOOKUP: [&str; 5] = ["lookup", "application", "rook", "purpose", "ai-gateway"];
/// All that secret-tool gets of Rook's environment: the way to the session bus.
const KEPT_ENV: [&str; 2] = ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"];
/// The longest key taken.
const MAX_KEY: usize = 512;

/// The key. It is never printed, and only the client reads it.
pub struct Key(String);

/// Why there is no key. No kind holds anything the program wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyError {
    NoProgram,
    NoKey,
    Refused,
    TooSlow,
    Unusable,
}

/// How secret-tool is started.
pub struct Keyring {
    pub(super) program: &'static str,
    limit: Duration,
    /// Arguments before secret-tool's own, for a stand-in program.
    #[cfg(test)]
    pub(super) before: Vec<OsString>,
}

pub const KEYRING: Keyring = Keyring {
    program: PROGRAM,
    limit: Duration::from_secs(10),
    #[cfg(test)]
    before: Vec::new(),
};

impl Keyring {
    #[cfg(test)]
    pub(super) fn stand_in(limit: Duration, before: Vec<OsString>) -> Keyring {
        Keyring {
            program: "/bin/sh",
            limit,
            before,
        }
    }

    #[cfg(test)]
    pub(super) fn missing() -> Keyring {
        Keyring {
            program: "/nonexistent/secret-tool",
            ..KEYRING
        }
    }

    /// The stored key. `var` reads one variable of Rook's environment.
    pub fn key(&self, var: &dyn Fn(&str) -> Option<OsString>) -> Result<Key, KeyError> {
        let deadline = Instant::now() + self.limit;
        #[cfg(test)]
        crate::test_wall::require();
        let spawned = self.command(var).spawn();
        let mut child = Reaped(spawned.map_err(|_| KeyError::NoProgram)?);
        let output = child.0.stdout.take().ok_or(KeyError::Refused)?;
        let complaint = child.0.stderr.take().ok_or(KeyError::Refused)?;
        // Read aside, so that the time limit holds while a prompt is open.
        let (sender, receiver) = mpsc::channel();
        let reader = thread::Builder::new().name(format!("key-{}", child.0.id()));
        let spawned = reader.spawn(move || {
            let _ = sender.send(read_both(output, complaint));
        });
        spawned.map_err(|_| KeyError::Refused)?;
        let (output, complained) = receiver
            .recv_timeout(self.limit)
            .map_err(|_| KeyError::TooSlow)?
            .map_err(|_| KeyError::Refused)?;
        if output.len() > MAX_KEY + 1 {
            return Err(KeyError::Unusable);
        }
        let status = super::ended_by(&mut child.0, deadline).ok_or(KeyError::TooSlow)?;
        if status.success() {
            return usable(output);
        }
        // secret-tool says nothing when it finds nothing.
        Err(if complained {
            KeyError::Refused
        } else {
            KeyError::NoKey
        })
    }

    fn command(&self, var: &dyn Fn(&str) -> Option<OsString>) -> Command {
        let mut command = Command::new(self.program);
        command.env_clear();
        #[cfg(test)]
        command.args(&self.before);
        command
            .args(LOOKUP)
            .envs(KEPT_ENV.iter().filter_map(|name| Some((name, var(name)?))))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        leave_no_core_dump(&mut command);
        command
    }
}

/// The output, up to one byte more than a key and its line break may have, and
/// whether anything was written to the error output.
fn read_both(output: impl Read, complaint: impl Read) -> io::Result<(Vec<u8>, bool)> {
    let mut all = Vec::new();
    output.take(MAX_KEY as u64 + 2).read_to_end(&mut all)?;
    let mut first = Vec::new();
    complaint.take(1).read_to_end(&mut first)?;
    Ok((all, !first.is_empty()))
}

/// The key in `output`: printable ASCII alone, so that it can't add a line to
/// what curl is told.
fn usable(mut output: Vec<u8>) -> Result<Key, KeyError> {
    if output.last() == Some(&b'\n') {
        output.pop();
    }
    if output.is_empty() {
        return Err(KeyError::NoKey);
    }
    if output.len() > MAX_KEY || !output.iter().all(u8::is_ascii_graphic) {
        return Err(KeyError::Unusable);
    }
    String::from_utf8(output)
        .map(Key)
        .map_err(|_| KeyError::Unusable)
}

impl Key {
    /// The key itself, for the request that carries it.
    pub(super) fn secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(hidden)")
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("(hidden)")
    }
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            KeyError::NoProgram => "Rook can't run /usr/bin/secret-tool, which reads the keyring.",
            KeyError::NoKey => {
                "The keyring gave no AI Gateway key. Unlock the keyring, or store the key by \
                 typing this in a terminal: secret-tool store --label='Rook: AI Gateway key' \
                 application rook purpose ai-gateway"
            }
            KeyError::Refused => {
                "Rook can't read the keyring. It may be locked, or access was refused."
            }
            KeyError::TooSlow => "The keyring didn't answer in time.",
            KeyError::Unusable => "What the keyring holds for the AI Gateway is not a key.",
        })
    }
}

impl std::error::Error for KeyError {}
