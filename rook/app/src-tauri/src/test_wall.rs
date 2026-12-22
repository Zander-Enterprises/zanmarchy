//! Tests that start or signal processes run only inside the wall of
//! tests/walled (AGENTS.md). `require` stops such a test anywhere else.

/// Panics unless this runs inside the wall tests/pidns.sh makes.
pub fn require() {
    let init = std::fs::read_to_string("/proc/1/comm").unwrap_or_default();
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    assert!(
        is_wall(&init, &mounts, runtime_dir_is_empty()),
        "this test starts processes, so it runs only walled off from the desktop: \
         use rook/verify or tests/walled <command>"
    );
}

/// The wall's marks: PID 1 is not the system's init, `/tmp` is the wall's own
/// tmpfs, and the owner's runtime dir shows none of the desktop's sockets.
fn is_wall(init: &str, mounts: &str, runtime_dir_is_empty: bool) -> bool {
    let own_tmp = mounts.lines().any(|line| {
        line.split(' ').nth(4) == Some("/tmp") && line.contains(" - tmpfs pidns-wall ")
    });
    !matches!(init.trim(), "systemd" | "init" | "") && own_tmp && runtime_dir_is_empty
}

/// Whether the owner's runtime dir is empty or missing. One that can't be
/// read counts as not empty.
fn runtime_dir_is_empty() -> bool {
    // SAFETY: getuid only reads.
    let uid = unsafe { libc::getuid() };
    match std::fs::read_dir(format!("/run/user/{uid}")) {
        Ok(mut entries) => entries.next().is_none(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

#[test]
fn only_the_wall_has_all_its_marks() {
    let wall = "90 80 0:50 / /tmp rw,nosuid,nodev - tmpfs pidns-wall rw,size=1024k\n";
    let host = "30 25 0:27 / /tmp rw,nosuid,nodev shared:9 - tmpfs tmpfs rw\n";
    assert!(is_wall("bash\n", wall, true));
    assert!(!is_wall("systemd\n", wall, true));
    assert!(!is_wall("", wall, true));
    assert!(!is_wall("bash\n", host, true));
    assert!(!is_wall("bash\n", "", true));
    assert!(!is_wall("bash\n", wall, false));
}
