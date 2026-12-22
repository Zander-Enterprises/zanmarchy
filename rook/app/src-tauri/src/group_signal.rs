//! The one place that signals a process group. Git calls and the runtime's
//! children both go through it, so no other code may call `kill`.

use std::io::{Error, ErrorKind, Result as IoResult};

/// Why a group was not signalled.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoSignal {
    /// 0 or 1: kill(0) is this process's own group and kill(-1) every process
    /// the user owns.
    Reserved,
    /// `waitid` failed: not this process's child, or reaped already, so the
    /// number may name someone else's group by now.
    NotOurChild,
    /// `getpgid` failed.
    NoGroup,
    /// It no longer leads a group of its own.
    NotLeader,
}

/// Sends `signal` to the process group `leader` leads, only while `leader` is
/// this process's own child, not yet reaped, and still the leader of its
/// group. An unreaped child keeps its PID, and with it the group's number, out
/// of anyone else's hands. Only the caller may reap it, and only after this.
pub(crate) fn signal(leader: libc::pid_t, signal: libc::c_int) -> Result<(), NoSignal> {
    may_signal(
        leader,
        |pid| exited(pid).map(|_| ()),
        |pid| {
            // SAFETY: getpgid only reads.
            match unsafe { libc::getpgid(pid) } {
                -1 => Err(Error::last_os_error()),
                group => Ok(group),
            }
        },
    )?;
    // SAFETY: kill has no memory effects; the negative pid names the group its
    // leader, our unreaped child, made with setsid.
    unsafe { libc::kill(-leader, signal) };
    Ok(())
}

/// The checks `signal` makes, with `waitid` and `getpgid` passed in so each
/// refusal can be tested on its own. Any error refuses.
fn may_signal(
    leader: libc::pid_t,
    still_ours: impl FnOnce(libc::pid_t) -> IoResult<()>,
    group_of: impl FnOnce(libc::pid_t) -> IoResult<libc::pid_t>,
) -> Result<(), NoSignal> {
    if leader <= 1 {
        return Err(NoSignal::Reserved);
    }
    still_ours(leader).map_err(|_| NoSignal::NotOurChild)?;
    match group_of(leader) {
        Err(_) => Err(NoSignal::NoGroup),
        Ok(group) if group != leader => Err(NoSignal::NotLeader),
        Ok(_) => Ok(()),
    }
}

/// Whether our child `pid` has ended, without reaping it
/// (`waitid(WEXITED | WNOHANG | WNOWAIT)`). An error means it is not an
/// unreaped child of this process.
pub(crate) fn exited(pid: libc::pid_t) -> IoResult<bool> {
    if pid <= 0 {
        return Err(Error::from(ErrorKind::InvalidInput));
    }
    loop {
        // SAFETY: an all-zero siginfo_t is valid; waitid only writes into it.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: WNOWAIT leaves the child unreaped; `info` outlives the call.
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result == 0 {
            // SAFETY: waitid filled `info`; si_pid stays 0 while it runs.
            return Ok(unsafe { info.si_pid() } != 0);
        }
        let error = Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Whether anything in the process group still runs. A group leader that has
/// ended but is not reaped does not count. True when /proc can't be read.
pub(crate) fn still_runs(group: libc::pid_t) -> bool {
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return true;
    };
    let group = group.to_string();
    processes.flatten().any(|process| {
        let stat = std::fs::read(process.path().join("stat")).unwrap_or_default();
        let stat = String::from_utf8_lossy(&stat);
        // `<pid> (<name>) <state> <parent> <group> ...`; the name can hold `)`.
        let after_name = stat.rsplit(')').next().unwrap_or_default();
        let mut fields = after_name.split_whitespace();
        !matches!(fields.next(), Some("Z" | "X")) && fields.nth(1) == Some(&group)
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    fn ours(_: libc::pid_t) -> std::io::Result<()> {
        Ok(())
    }
    fn leads(pid: libc::pid_t) -> std::io::Result<libc::pid_t> {
        Ok(pid)
    }
    fn failed<T>(_: libc::pid_t) -> std::io::Result<T> {
        Err(std::io::Error::from_raw_os_error(libc::ECHILD))
    }

    // Each case passes every other check, so it fails if its own guard goes.
    #[test]
    fn each_check_alone_refuses_a_group_signal() {
        for reserved in [-1, 0, 1] {
            assert_eq!(
                may_signal(reserved, ours, leads),
                Err(NoSignal::Reserved),
                "group {reserved}"
            );
        }
        // waitid failed: reaped, not our child, or an error.
        assert_eq!(may_signal(4242, failed, leads), Err(NoSignal::NotOurChild));
        // getpgid failed.
        assert_eq!(may_signal(4242, ours, failed), Err(NoSignal::NoGroup));
        // It joined another group.
        assert_eq!(
            may_signal(4242, ours, |_| Ok(4243)),
            Err(NoSignal::NotLeader)
        );
        assert_eq!(may_signal(4242, ours, leads), Ok(()));
    }

    /// `cat` waiting on a pipe: it runs until the pipe closes, and is never
    /// signalled to end. With `own_group`, it leads a session of its own.
    fn waiting_child(own_group: bool) -> std::process::Child {
        let mut command = Command::new("cat");
        command.stdin(Stdio::piped()).stdout(Stdio::null());
        if own_group {
            // SAFETY: setsid is async-signal-safe and touches no memory.
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        command.spawn().unwrap()
    }

    // Signal 0 only: these send nothing, they ask whether a signal would go.
    #[test]
    fn a_group_is_signalled_only_while_its_leader_is_an_unreaped_child() {
        crate::test_wall::require();
        let mut child = waiting_child(true);
        let pid = child.id() as libc::pid_t;
        assert!(!exited(pid).unwrap(), "cat still runs");
        assert_eq!(signal(pid, 0), Ok(()), "a running child's own group");

        // Ended but not reaped: the zombie still holds the group's number.
        drop(child.stdin.take());
        let start = Instant::now();
        while !exited(pid).unwrap() {
            assert!(start.elapsed() < Duration::from_secs(5), "cat did not end");
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(signal(pid, 0), Ok(()), "an ended, unreaped child");

        // Reaped: the number is free for anyone, so it is never signalled.
        child.wait().unwrap();
        assert!(exited(pid).is_err());
        assert_eq!(signal(pid, 0), Err(NoSignal::NotOurChild));

        // A child in this process's group leads no group of its own.
        let mut child = waiting_child(false);
        let pid = child.id() as libc::pid_t;
        assert_eq!(signal(pid, 0), Err(NoSignal::NotLeader));
        drop(child.stdin.take());
        child.wait().unwrap();

        assert_eq!(signal(0, 0), Err(NoSignal::Reserved));
        assert_eq!(signal(1, 0), Err(NoSignal::Reserved));
        assert!(exited(0).is_err() && exited(-1).is_err());
    }
}
