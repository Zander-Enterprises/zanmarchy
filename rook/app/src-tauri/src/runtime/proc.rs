//! Starting and stopping the programs the runtime runs. Each starts in a
//! session of its own, so it and what it starts form one process group that
//! is stopped together, and no other process is ever signalled.

use std::cell::Cell;
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::group_signal;

const TICK: Duration = Duration::from_millis(20);

/// Makes `command` start in a session of its own, and the kernel send it
/// SIGKILL when the thread that started it ends, so it goes when Rook crashes.
/// SIGKILL rather than SIGTERM, so a child that ignores SIGTERM can't outlive
/// Rook. What the child itself started is not reached; see
/// docs/rook-runtime.md.
pub(crate) fn own_session_ending_with_rook(command: &mut Command) {
    let rook = std::process::id() as libc::pid_t;
    // SAFETY: setsid, prctl and getppid are async-signal-safe, and the
    // closure allocates nothing.
    unsafe {
        command.pre_exec(move || {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) == -1 {
                return Err(io::Error::last_os_error());
            }
            // Rook may have ended before prctl took effect.
            if libc::getppid() != rook {
                return Err(io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
}

/// A child Rook started. Until it is reaped its PID and process group stay
/// reserved, so signalling the group reaches only what this child started.
/// Once it is reaped, or can't be shown to be ours, it is never signalled or
/// waited for again.
pub(crate) struct Proc {
    child: Child,
    reaped: Option<ExitStatus>,
    /// It could not be shown to be our unreaped child, so its PID may already
    /// name another process.
    lost: Cell<bool>,
}

impl Proc {
    pub(crate) fn new(child: Child) -> Proc {
        Proc {
            child,
            reaped: None,
            lost: Cell::new(false),
        }
    }

    #[cfg(test)]
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Whether the child has ended, without reaping it.
    pub(crate) fn has_ended(&self) -> bool {
        if self.reaped.is_some() || self.lost.get() {
            return true;
        }
        group_signal::exited(self.child.id() as libc::pid_t).unwrap_or_else(|_| {
            self.lost.set(true);
            true
        })
    }

    /// Stops the child and its whole group: SIGTERM, up to `grace` for it to
    /// end, then SIGKILL for whatever is left. The child is reaped last. If a
    /// signal is refused, nothing more is sent and the child is not waited
    /// for, since it might never end.
    pub(crate) fn stop(&mut self, grace: Duration) -> Option<ExitStatus> {
        if self.reaped.is_some() || !self.signal(libc::SIGTERM) {
            return self.reaped;
        }
        let asked = Instant::now();
        while !self.has_ended() && asked.elapsed() < grace {
            std::thread::sleep(TICK);
        }
        if !self.signal(libc::SIGKILL) {
            return None;
        }
        match self.child.wait() {
            Ok(status) => self.reaped = Some(status),
            Err(_) => self.lost.set(true),
        }
        self.reaped
    }

    /// Signals the child's group after `group_signal`'s checks. A refusal
    /// marks the child lost.
    fn signal(&self, signal: libc::c_int) -> bool {
        if self.lost.get() {
            return false;
        }
        let sent = group_signal::signal(self.child.id() as libc::pid_t, signal).is_ok();
        self.lost.set(!sent);
        sent
    }
}

/// Runs a short command and returns its exit status and standard output, or
/// `None` if it did not end within `limit` (it is then stopped).
pub(crate) fn run_with_limit(
    mut command: Command,
    limit: Duration,
) -> io::Result<Option<(ExitStatus, Vec<u8>)>> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // This thread starts the command and stays until it is reaped, so the
    // kernel ends it early only if Rook itself dies.
    own_session_ending_with_rook(&mut command);
    let mut child = command.spawn()?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let (sender, output) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = (&mut stdout).take(1 << 20).read_to_end(&mut buffer);
        let _ = sender.send(buffer);
    });
    let mut proc = Proc::new(child);
    let started = Instant::now();
    while !proc.has_ended() {
        if started.elapsed() > limit {
            proc.stop(Duration::from_secs(1));
            return Ok(None);
        }
        std::thread::sleep(TICK);
    }
    // Anything it left running in its group goes too.
    let Some(status) = proc.stop(Duration::ZERO) else {
        return Err(io::Error::other("it could not be waited for"));
    };
    let stdout = output
        .recv_timeout(Duration::from_secs(1))
        .unwrap_or_default();
    Ok(Some((status, stdout)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::testing::{read_pid, temp_file, wait_gone};

    /// `cat` waiting on a pipe, in a session of its own or in this test's.
    fn waiting(own_session: bool) -> Proc {
        let mut command = Command::new("cat");
        command.stdin(Stdio::piped()).stdout(Stdio::null());
        if own_session {
            own_session_ending_with_rook(&mut command);
        }
        Proc::new(command.spawn().unwrap())
    }

    #[test]
    fn a_child_reaped_elsewhere_is_never_signalled() {
        crate::test_wall::require();
        let mut proc = waiting(true);
        assert!(proc.signal(0), "a running child of ours");
        drop(proc.child.stdin.take());
        // SAFETY: waits for this test's own child and keeps no status.
        let reaped = unsafe { libc::waitpid(proc.pid() as i32, std::ptr::null_mut(), 0) };
        assert_eq!(reaped, proc.pid() as i32);

        // Signal 0 sends nothing; it asks whether a signal would go.
        assert!(!proc.signal(0));
        assert!(proc.lost.get());
        assert_eq!(proc.stop(Duration::ZERO), None);
    }

    #[test]
    fn a_refused_signal_is_not_followed_by_waiting() {
        crate::test_wall::require();
        // It leads no group of its own, so stopping it is refused.
        let mut proc = waiting(false);
        let stdin = proc.child.stdin.take();
        let (sender, stopped) = mpsc::channel();
        let stopper = std::thread::spawn(move || {
            let _ = sender.send(proc.stop(Duration::ZERO));
            proc
        });
        let answer = stopped.recv_timeout(Duration::from_secs(5));
        // Lets cat end, so that nothing is left even if stop() waited.
        drop(stdin);
        let mut proc = stopper.join().unwrap();
        let _ = proc.child.wait();
        assert_eq!(answer, Ok(None), "stop() waited for a child it can't stop");
    }

    /// Not a test: a stand-in for Rook that ends while a short command runs.
    /// Does nothing when run by hand.
    #[test]
    #[ignore]
    fn fake_rook_asking() {
        let Some(pid_file) = std::env::var_os("ROOK_FAKE_PID_FILE") else {
            return;
        };
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "echo $$ > \"$1\"; exec sleep 300", "sh"])
            .arg(&pid_file);
        std::thread::spawn(move || run_with_limit(command, Duration::from_secs(300)));
        read_pid(&pid_file.into());
        // Ends the process at once: no destructor runs, as in a crash.
        std::process::exit(0);
    }

    #[test]
    fn a_short_command_goes_when_rook_crashes() {
        crate::test_wall::require();
        let pid_file = temp_file("asking");
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "runtime::proc::tests::fake_rook_asking",
            ])
            .env("ROOK_FAKE_PID_FILE", &pid_file)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let command = read_pid(&pid_file);
        assert!(wait_gone(command), "the command outlived Rook");
        let _ = std::fs::remove_file(pid_file);
    }
}
