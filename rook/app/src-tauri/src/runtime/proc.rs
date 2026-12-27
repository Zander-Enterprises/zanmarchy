//! Starting and stopping the programs the runtime runs. Each starts in a
//! session of its own, so it and what it starts form one process group that
//! is stopped together, and no other process is ever signalled.

use std::cell::Cell;
use std::io::{self, Read};
use std::net::{IpAddr, SocketAddr};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::locality::Loopback;
use crate::group_signal;

const TICK: Duration = Duration::from_millis(20);

/// Makes `command` start in a session of its own, and the kernel send it
/// SIGKILL when the thread that started it ends, so it goes when Rook crashes.
/// SIGKILL rather than SIGTERM, so a child that ignores SIGTERM can't outlive
/// Rook. This alone does not reach what the child itself started; see "When
/// Rook crashes" in docs/rook-runtime.md.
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

    /// Whether this child or a process below it, and no other, listens on the
    /// IPv4 address `addr`. In a sandbox the server is a child of a child of
    /// `bwrap`. False when that can't be read.
    pub(crate) fn listens_on(&self, addr: Loopback) -> bool {
        if self.has_ended() {
            return false;
        }
        let Ok(table) = std::fs::read_to_string("/proc/net/tcp") else {
            return false;
        };
        // A process that can't be read holds nothing as far as Rook knows.
        let held: Vec<PathBuf> = with_descendants(self.child.id())
            .into_iter()
            .filter_map(|pid| std::fs::read_dir(format!("/proc/{pid}/fd")).ok())
            .flat_map(|files| files.flatten())
            .filter_map(|file| std::fs::read_link(file.path()).ok())
            .collect();
        let sockets = listeners(&table, addr.addr());
        !sockets.is_empty() && sockets.iter().all(|socket| held.contains(socket))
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

/// `pid` and every process below it, as `/proc` names their parents now.
pub(crate) fn with_descendants(pid: u32) -> Vec<u32> {
    let parent_of = |entry: std::fs::DirEntry| {
        let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
        let stat = std::fs::read(entry.path().join("stat")).ok()?;
        // `<pid> (<name>) <state> <parent> ...`; the name can hold `)`.
        let stat = String::from_utf8_lossy(&stat);
        let parent = stat.rsplit(')').next()?.split_whitespace().nth(1)?;
        Some((pid, parent.parse::<u32>().ok()?))
    };
    let parents: Vec<(u32, u32)> = std::fs::read_dir("/proc")
        .map(|all| all.flatten().filter_map(parent_of).collect())
        .unwrap_or_default();
    let mut family = vec![pid];
    let mut next = 0;
    while let Some(&above) = family.get(next) {
        let below = parents.iter().filter(|(_, parent)| *parent == above);
        family.extend(below.map(|(child, _)| *child));
        next += 1;
    }
    family
}

/// The sockets that listen on `addr` in the text of /proc/net/tcp, named as
/// the links in /proc/<pid>/fd name them.
fn listeners(table: &str, addr: SocketAddr) -> Vec<PathBuf> {
    let IpAddr::V4(ip) = addr.ip() else {
        return Vec::new();
    };
    // The kernel prints the four bytes as one number in the CPU's byte order.
    let ip = u32::from_ne_bytes(ip.octets());
    let local = format!("{ip:08X}:{:04X}", addr.port());
    let mut sockets = Vec::new();
    for line in table.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        // Local address, remote address, state (0A is LISTEN), ..., inode.
        if let [_, at, _, "0A", _, _, _, _, _, inode, ..] = fields[..]
            && at == local
        {
            sockets.push(format!("socket:[{inode}]").into());
        }
    }
    sockets
}

/// How much of a short command's output is kept.
pub(crate) const MOST_OUTPUT: usize = 1 << 20;

/// Runs a short command and returns its exit status and standard output, at most
/// `MOST_OUTPUT` of it, or `None` if it did not end within `limit` (it is then stopped).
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
        let _ = (&mut stdout)
            .take(MOST_OUTPUT as u64)
            .read_to_end(&mut buffer);
        // The rest is dropped, so a program that writes more can still end.
        let _ = io::copy(&mut stdout, &mut io::sink());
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
    fn only_listening_sockets_on_the_address_count() {
        // 127.0.0.1:4096 as the kernel prints it.
        let at = format!("{:08X}:1000", u32::from_ne_bytes([127, 0, 0, 1]));
        let row = |local: &str, state: &str, inode: u32| {
            format!(
                "   0: {local} 00000000:0000 {state} 00000000:00000000 00:00000000 00000000  \
                 1000        0 {inode} 1 0000000000000000 100 0 0 10 0\n"
            )
        };
        let table = [
            "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   \
             uid  timeout inode\n"
                .to_string(),
            row(&at, "0A", 11),
            row(&at, "01", 12),
            row(&at.replace(":1000", ":1001"), "0A", 13),
            row("00000000:1000", "0A", 14),
        ]
        .concat();
        let addr = Loopback::port(4096).addr();
        assert_eq!(listeners(&table, addr), [PathBuf::from("socket:[11]")]);
        assert!(listeners(&table, "[::1]:4096".parse().unwrap()).is_empty());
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
