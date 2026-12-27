//! Ollama and ComfyUI each in a process-id namespace of their own, made with
//! `bwrap`, so that what they started ends with them, also when Rook crashes.

use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use super::children::Program;
use super::proc::run_with_limit;
use crate::sandbox::BWRAP;

/// The one switch: `None` starts both as they are.
pub(super) const KEEPER: Option<&str> = Some(BWRAP);

/// How long `bwrap` gets to show that it can start the program.
const PROBE_LIMIT: Duration = Duration::from_secs(5);

/// The namespace ends with its parent; files, network and devices stay as they
/// are. `env` gives the program SIGTERM back, which `bwrap` starts ignoring.
const ENTER: [&str; 11] = [
    "--die-with-parent",
    "--unshare-pid",
    "--dev-bind",
    "/",
    "/",
    "--proc",
    "/proc",
    "--",
    "/usr/bin/env",
    "--default-signal=TERM",
    "/usr/bin/sh",
];

/// The command that starts `program` in its namespace, or as it is where
/// `bwrap` can't do that.
pub(super) fn command(program: &Program, bwrap: Option<&Path>) -> Command {
    let Some(bwrap) = bwrap else {
        return program.command();
    };
    if !can_start(bwrap, program) {
        eprintln!(
            "rook: {:?} starts without a process namespace of its own, so what it starts may \
             outlive a crash of Rook",
            program.command
        );
        return program.command();
    }
    let mut command = inside(bwrap, program, r#"exec "$0" "$@""#);
    command.args(&program.args);
    // A stop sends SIGTERM to the group. `bwrap` would die of it and take the
    // program along before it could end by itself.
    // SAFETY: signal is async-signal-safe, and the closure allocates nothing.
    unsafe { command.pre_exec(ignore_sigterm) };
    command
}

/// `bwrap` running the shell `script`, whose `$0` is the program.
fn inside(bwrap: &Path, program: &Program, script: &str) -> Command {
    let mut command = program.command_running(bwrap.as_os_str());
    command
        .args(ENTER)
        .args(["-c", script])
        .arg(&program.command);
    command
}

/// Whether `bwrap` is there, may make the namespace and finds the program in it.
fn can_start(bwrap: &Path, program: &Program) -> bool {
    let probe = inside(bwrap, program, r#"command -v "$0""#);
    matches!(run_with_limit(probe, PROBE_LIMIT), Ok(Some((status, _))) if status.success())
}

fn ignore_sigterm() -> io::Result<()> {
    // SAFETY: ignoring a signal touches no memory.
    if unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) } == libc::SIG_ERR {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
