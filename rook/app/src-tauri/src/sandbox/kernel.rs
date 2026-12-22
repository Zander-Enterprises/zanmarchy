//! What the kernel takes away from the sandbox before `bwrap` starts: Rook's
//! open files, all kernel keyrings and, where the engine gets the PC's network,
//! all but a few ports. `bwrap` does none of these.

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::process::Command;

use libc::{BPF_ABS, BPF_JEQ, BPF_JGE, BPF_JMP, BPF_K, BPF_LD, BPF_RET, BPF_W};
use libc::{SECCOMP_RET_ALLOW, SECCOMP_RET_ERRNO, SECCOMP_RET_KILL_PROCESS};
use libc::{c_int, c_long, c_ushort, sock_filter, sock_fprog};

use super::Network;

// linux/landlock.h and linux/keyctl.h; the libc crate doesn't have them.
const BIND_TCP: u64 = 1 << 0;
const CONNECT_TCP: u64 = 1 << 1;
const SEND_UDP: u64 = 1 << 3;
const SCOPE_ABSTRACT_SOCKETS: u64 = 1 << 0;
const RULE_NET_PORT: c_long = 2;
const JOIN_SESSION_KEYRING: c_long = 1;

/// AUDIT_ARCH_X86_64 in linux/audit.h. Other processors number their calls
/// differently, so without a filter for them Rook doesn't build there.
#[cfg(target_arch = "x86_64")]
const THIS_ABI: u32 = 0xC000_003E;
/// The bit that marks a call of x32, a second ABI under the same name.
const X32: u32 = 0x4000_0000;

/// The first descriptor after standard input, output and error.
const FIRST_OTHER: c_long = 3;
/// System calls take whole registers, so a plain `0` or `1` would be too short.
const NONE: c_long = 0;
const ON: c_long = 1;

/// `struct landlock_ruleset_attr`, as far as it is used here.
#[repr(C)]
struct Handled {
    files: u64,
    net: u64,
    scoped: u64,
}

/// `struct landlock_net_port_attr`.
#[repr(C)]
struct PortRule {
    allowed: u64,
    port: u64,
}

/// Makes `command` give these up just before it runs. If the kernel refuses
/// one of the steps, the command doesn't start.
pub fn close_off(command: &mut Command, network: &Network) -> io::Result<()> {
    let ports = match network {
        Network::Off => None,
        Network::Ports { tcp, udp, listen } => Some(port_rules(tcp, udp, listen)?),
    };
    let calls = call_rules();
    // SAFETY: the closure only makes system calls that are async-signal-safe,
    // and allocates nothing. `rules` points to `calls`, which the closure owns.
    unsafe {
        command.pre_exec(move || {
            // Closed by the exec, not now: Rust still reports an error through
            // one of them.
            check(libc::syscall(
                libc::SYS_close_range,
                FIRST_OTHER,
                c_long::from(libc::c_uint::MAX),
                c_long::from(libc::CLOSE_RANGE_CLOEXEC),
            ))?;
            // A new, empty one. The keyring of a login is handed on otherwise.
            check(libc::syscall(libc::SYS_keyctl, JOIN_SESSION_KEYRING, NONE))?;
            // The kernel wants this before a normal user sets either limit.
            let set = libc::prctl(libc::PR_SET_NO_NEW_PRIVS, ON, NONE, NONE, NONE);
            check(set.into())?;
            if let Some(ports) = &ports {
                check(libc::syscall(
                    libc::SYS_landlock_restrict_self,
                    c_long::from(ports.as_raw_fd()),
                    NONE,
                ))?;
            }
            // Last, since it forbids the call that makes the new keyring.
            let rules = sock_fprog {
                len: calls.len() as c_ushort,
                filter: calls.as_ptr().cast_mut(),
            };
            check(libc::syscall(
                libc::SYS_seccomp,
                c_long::from(libc::SECCOMP_SET_MODE_FILTER),
                NONE,
                &raw const rules,
            ))?;
            Ok(())
        });
    }
    Ok(())
}

/// A seccomp filter against the three calls that reach the kernel's keyrings:
/// any program of the same user can ask for a key there by its number, and no
/// namespace keeps it out. The calls have other numbers in the 32-bit ABI, so
/// a program that uses that one is ended. x32 is as if the kernel had none.
fn call_rules() -> [sock_filter; 11] {
    // Where `struct seccomp_data` has the call's number and its ABI.
    const NUMBER: u32 = 0;
    const ABI: u32 = 4;
    let rule = |code: u32, k: u32, jt: u8, jf: u8| sock_filter {
        code: code as u16,
        jt,
        jf,
        k,
    };
    // A jump names how many rules it leaves out if the answer is yes, or no.
    let load = |offset| rule(BPF_LD | BPF_W | BPF_ABS, offset, 0, 0);
    let equal = |k, yes, no| rule(BPF_JMP | BPF_JEQ | BPF_K, k, yes, no);
    let at_least = |k, yes| rule(BPF_JMP | BPF_JGE | BPF_K, k, yes, 0);
    let answer = |k| rule(BPF_RET | BPF_K, k, 0, 0);
    [
        load(ABI),
        equal(THIS_ABI, 0, 8),
        load(NUMBER),
        at_least(X32, 5),
        equal(libc::SYS_keyctl as u32, 3, 0),
        equal(libc::SYS_add_key as u32, 2, 0),
        equal(libc::SYS_request_key as u32, 1, 0),
        answer(SECCOMP_RET_ALLOW),
        answer(SECCOMP_RET_ERRNO | libc::EPERM as u32),
        answer(SECCOMP_RET_ERRNO | libc::ENOSYS as u32),
        answer(SECCOMP_RET_KILL_PROCESS),
    ]
}

/// A landlock ruleset that allows these ports, at any address, and no abstract
/// socket from outside the sandbox. It holds no file rule, because that would
/// forbid `bwrap` to mount anything. A kernel that doesn't know one of these
/// limits returns an error; the one on UDP is the newest.
fn port_rules(tcp: &[u16], udp: &[u16], listen: &[u16]) -> io::Result<File> {
    let handled = Handled {
        files: 0,
        net: BIND_TCP | CONNECT_TCP | SEND_UDP,
        scoped: SCOPE_ABSTRACT_SOCKETS,
    };
    // SAFETY: `handled` outlives the call, and the size is its own.
    let fd = check(unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &raw const handled,
            size_of::<Handled>(),
            NONE,
        )
    })
    .map_err(|e| {
        let why = "this kernel can't limit the network (landlock ABI 10 needed)";
        io::Error::new(e.kind(), format!("{why}: {e}"))
    })?;
    // SAFETY: the kernel just gave Rook this descriptor, and nothing else owns it.
    let rules = unsafe { File::from_raw_fd(fd as c_int) };
    for (ports, allowed) in [(tcp, CONNECT_TCP), (udp, SEND_UDP), (listen, BIND_TCP)] {
        for &port in ports {
            let rule = PortRule {
                allowed,
                port: port.into(),
            };
            // SAFETY: `rule` outlives the call.
            check(unsafe {
                libc::syscall(
                    libc::SYS_landlock_add_rule,
                    c_long::from(rules.as_raw_fd()),
                    RULE_NET_PORT,
                    &raw const rule,
                    NONE,
                )
            })?;
        }
    }
    Ok(rules)
}

fn check(result: c_long) -> io::Result<c_long> {
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(result)
}
