//! Rook's children against stand-in servers. They start and signal
//! processes, so each runs only inside the wall of tests/walled.

use std::net::TcpListener;

use super::*;
use crate::runtime::proc::with_descendants;
use crate::runtime::testing::{fake_program, free_port, is_gone, read_pid, temp_file, wait_gone};

fn pid_of(children: &Children, name: Name) -> u32 {
    children.pid(name).expect("Rook runs it")
}

/// The child and every process below it, as this PID namespace numbers them.
/// A PID a program in Rook's namespace reports itself means nothing out here.
fn family_of(children: &Children, name: Name) -> Vec<u32> {
    with_descendants(pid_of(children, name))
}

/// `server` started by a shell that runs `script` with the server's command
/// line as `"$@"`.
fn under_a_shell(script: &str, server: Program) -> Program {
    let mut args: Vec<OsString> = vec![
        "-c".into(),
        script.into(),
        "sh".into(),
        server.command.clone(),
    ];
    args.extend(server.args.clone());
    Program {
        command: "/bin/sh".into(),
        args,
        ..server
    }
}

/// Children that start every program as it is, without a namespace.
fn without_namespaces() -> Children {
    let mut children = Children::default();
    children.bwrap = None;
    children
}

/// Not a test: a stand-in for Rook that starts a child and then ends
/// without stopping it, as a crash would. Does nothing when run by hand.
#[test]
#[ignore]
fn fake_rook() {
    let (Ok(addr), Ok(pid_file)) = (
        std::env::var("ROOK_FAKE_CHILD_ADDR"),
        std::env::var("ROOK_FAKE_PID_FILE"),
    ) else {
        return;
    };
    let children = match std::env::var_os("ROOK_FAKE_NO_NAMESPACE") {
        Some(_) => without_namespaces(),
        None => Children::default(),
    };
    let addr = Loopback::new(addr.parse().unwrap()).unwrap();
    // The child ignores SIGTERM, so only the SIGKILL of the parent-death signal
    // ends it. What it started is not told that its parent ended.
    let program = under_a_shell("sleep 30 & exec \"$@\"", fake_program(addr, None, true));
    let started = children.start(Name::ComfyUi, &program).unwrap();
    assert_eq!(started, Started::Now);
    let family = family_of(&children, Name::ComfyUi);
    let family: Vec<String> = family.iter().map(u32::to_string).collect();
    std::fs::write(pid_file, family.join(" ")).unwrap();
    // Ends the process at once: no destructor runs, as in a crash.
    std::process::exit(0);
}

/// Runs `fake_rook` to its crash and returns its child's family.
fn family_of_a_crashed_rook(namespace: bool) -> Vec<u32> {
    let pid_file = temp_file("crash");
    let mut rook = Command::new(std::env::current_exe().unwrap());
    rook.args([
        "--ignored",
        "--exact",
        "runtime::children::tests::fake_rook",
    ])
    .env("ROOK_FAKE_CHILD_ADDR", free_port().to_string())
    .env("ROOK_FAKE_PID_FILE", &pid_file)
    .stdout(Stdio::null());
    if !namespace {
        rook.env("ROOK_FAKE_NO_NAMESPACE", "1");
    }
    assert!(rook.status().unwrap().success());
    let family = std::fs::read_to_string(&pid_file).unwrap();
    let _ = std::fs::remove_file(pid_file);
    family.split(' ').map(|pid| pid.parse().unwrap()).collect()
}

#[test]
fn children_and_what_they_started_are_gone_after_rook_exits() {
    crate::test_wall::require();
    let grandchild = temp_file("grandchild");
    let children = Children::default();
    let opencode = fake_program(free_port(), Some(&grandchild), false);
    let comfyui = fake_program(free_port(), None, false);
    assert_eq!(children.start(Name::OpenCode, &opencode), Ok(Started::Now));
    assert_eq!(children.start(Name::ComfyUi, &comfyui), Ok(Started::Now));
    assert_eq!(
        children.start(Name::ComfyUi, &comfyui),
        Ok(Started::Already)
    );
    // The sleep has started once its PID is written.
    read_pid(&grandchild);
    let mut pids = family_of(&children, Name::OpenCode);
    pids.extend(family_of(&children, Name::ComfyUi));
    // Two of `bwrap` and one server each, and the sleep.
    assert_eq!(pids.len(), 7, "{pids:?}");

    children.stop_all();
    for pid in pids {
        assert!(wait_gone(pid), "{pid} still runs");
    }
    assert!(!answers(opencode.addr));
    let _ = std::fs::remove_file(grandchild);
}

#[test]
fn only_the_childs_own_socket_counts_as_its_server() {
    crate::test_wall::require();
    let children = Children::default();
    let program = fake_program(free_port(), None, false);
    assert!(!children.listens(Name::OpenCode, program.addr));
    assert_eq!(children.start(Name::OpenCode, &program), Ok(Started::Now));
    assert!(children.listens(Name::OpenCode, program.addr));
    assert!(!children.listens(Name::ComfyUi, program.addr));

    let theirs = TcpListener::bind("127.0.0.1:0").unwrap();
    let their_addr = Loopback::new(theirs.local_addr().unwrap()).unwrap();
    assert!(!children.listens(Name::OpenCode, their_addr));
    assert!(children.stop(Name::OpenCode));
    assert!(!children.listens(Name::OpenCode, program.addr));
}

/// In a sandbox the server is below `bwrap`, not `bwrap` itself.
#[test]
fn a_socket_of_a_process_below_the_child_counts_too() {
    crate::test_wall::require();
    let addr = free_port();
    let server = fake_program(addr, None, false);
    let mut args = vec![
        "-c".into(),
        "\"$@\" & wait".into(),
        "sh".into(),
        server.command.clone(),
    ];
    args.extend(server.args.clone());
    let program = Program {
        command: "/bin/sh".into(),
        args,
        ..server
    };
    let children = Children::default();
    assert_eq!(children.start(Name::OpenCode, &program), Ok(Started::Now));
    assert!(children.listens(Name::OpenCode, addr));
    assert!(children.stop(Name::OpenCode));
    assert!(!answers(addr));
}

/// What a sandbox runs is in no group Rook can signal, and ends on its own
/// just after `bwrap`.
#[test]
fn a_stop_waits_for_what_the_child_left_outside_its_group() {
    crate::test_wall::require();
    let pid_file = temp_file("outside");
    let server = fake_program(free_port(), None, false);
    let mut args: Vec<OsString> = vec![
        "-c".into(),
        "setsid sleep 3 & echo $! > \"$1\"; shift; exec \"$@\"".into(),
        "sh".into(),
        pid_file.clone().into(),
        server.command.clone(),
    ];
    args.extend(server.args.clone());
    let program = Program {
        command: "/bin/sh".into(),
        args,
        ..server
    };
    let children = without_namespaces();
    assert_eq!(children.start(Name::OpenCode, &program), Ok(Started::Now));
    let outside = read_pid(&pid_file);
    assert!(!is_gone(outside), "it ended too soon to prove anything");
    assert!(children.stop(Name::OpenCode));
    // It closes stderr a moment before it counts as ended. Without the wait it
    // would sleep on for seconds.
    let stopped = Instant::now();
    while !is_gone(outside) {
        let waited = stopped.elapsed() < Duration::from_millis(500);
        assert!(waited, "the stop didn't wait for it");
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = std::fs::remove_file(pid_file);
}

/// The kernel can free a port a moment after stderr closes. The next server
/// must not find it taken.
#[test]
fn a_stop_waits_until_the_childs_address_is_free() {
    crate::test_wall::require();
    let server = fake_program(free_port(), None, false);
    // The server leaves the child's group and lets go of stderr, so only its
    // address shows that it still runs. It ends by itself after a second.
    let mut args: Vec<OsString> = vec![
        "-c".into(),
        "setsid timeout --foreground 1 \"$@\" 2>/dev/null & exec sleep 30".into(),
        "sh".into(),
        server.command.clone(),
    ];
    args.extend(server.args.clone());
    let program = Program {
        command: "/bin/sh".into(),
        args,
        ..server
    };
    let children = without_namespaces();
    assert_eq!(children.start(Name::OpenCode, &program), Ok(Started::Now));
    assert!(children.stop(Name::OpenCode));
    assert!(!answers(program.addr), "the stop left the address taken");
}

/// The other half of what keeps a stopped OpenCode's folder while it may run.
#[test]
fn a_stop_in_another_thread_is_not_called_done() {
    crate::test_wall::require();
    let children = Children::with_grace(Duration::from_secs(1));
    let stubborn = fake_program(free_port(), None, true);
    assert_eq!(children.start(Name::ComfyUi, &stubborn), Ok(Started::Now));
    std::thread::scope(|scope| {
        let other = scope.spawn(|| children.stop(Name::ComfyUi));
        let began = Instant::now();
        while children.pid(Name::ComfyUi).is_some() {
            assert!(began.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!children.stop_all(), "it still runs");
        assert!(other.join().unwrap());
    });
}

/// The status and the line are the probe's own, as `sandbox/probe.sh` has them.
/// Both are needed: the engine may end with that status too.
#[test]
fn only_the_probes_status_and_line_say_that_a_sandbox_did_not_hold() {
    crate::test_wall::require();
    let children = Children::default();
    let ends = |script: &str| Program {
        command: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        dir: None,
        env: Vec::new(),
        clear_env: false,
        addr: free_port(),
        ready_within: Duration::from_secs(10),
    };
    let line = "rook-sandbox: refused: /x is there";
    let probe = ends(&format!("echo before >&2; echo '{line}' >&2; exit 97"));
    let refused = children.start(Name::OpenCode, &probe);
    assert_eq!(refused, Err(RuntimeError::Unheld(line.to_string())));

    for other in [
        format!("echo '{line}' >&2; exit 3"),
        "echo 'refused: /x is there' >&2; exit 97".to_string(),
    ] {
        let error = children.start(Name::OpenCode, &ends(&other)).unwrap_err();
        assert!(
            matches!(&error, RuntimeError::Start(m) if m.contains("ended before")),
            "{error:?}"
        );
    }
}

#[test]
fn a_program_that_cant_be_started_is_named_and_so_is_a_missing_bubblewrap() {
    crate::test_wall::require();
    let children = Children::default();
    let missing = Program {
        command: "/nowhere/rook-made-up".into(),
        args: Vec::new(),
        dir: None,
        env: Vec::new(),
        clear_env: false,
        addr: free_port(),
        ready_within: Duration::from_secs(10),
    };
    let error = children.start(Name::ComfyUi, &missing).unwrap_err();
    assert!(
        matches!(&error, RuntimeError::Start(m) if m.contains("/nowhere/rook-made-up")
            && m.contains("is not installed")
            && !m.contains("bubblewrap")),
        "{error:?}"
    );

    let not_found = io::Error::from(io::ErrorKind::NotFound);
    let error = not_spawned(OsStr::new(BWRAP), &not_found).to_string();
    assert!(error.contains(BWRAP), "{error}");
    assert!(error.contains("Install the bubblewrap package"), "{error}");
    // Another fault of `bwrap` is not a missing package.
    let denied = io::Error::from(io::ErrorKind::PermissionDenied);
    let error = not_spawned(OsStr::new(BWRAP), &denied).to_string();
    assert!(!error.contains("Install"), "{error}");
}

#[test]
fn dropping_the_children_stops_them() {
    crate::test_wall::require();
    let children = Children::default();
    let started = children
        .start(Name::ComfyUi, &fake_program(free_port(), None, false))
        .unwrap();
    assert_eq!(started, Started::Now);
    let pid = pid_of(&children, Name::ComfyUi);
    drop(children);
    assert!(wait_gone(pid));
}

/// The gap the namespace closes: without it the parent-death signal reaches the
/// child alone. The sleep left behind ends by itself.
#[test]
fn without_a_namespace_what_the_child_started_outlives_a_crash() {
    crate::test_wall::require();
    let family = family_of_a_crashed_rook(false);
    let [child, sleep] = family[..] else {
        panic!("not the child and its sleep: {family:?}");
    };
    assert!(wait_gone(child), "the child outlived Rook");
    assert!(!is_gone(sleep), "nothing is left to show the gap");
}

#[test]
fn a_child_and_what_it_started_go_when_rook_crashes() {
    crate::test_wall::require();
    let family = family_of_a_crashed_rook(true);
    assert_eq!(family.len(), 4, "`bwrap` twice, child, sleep: {family:?}");
    for pid in family {
        assert!(wait_gone(pid), "{pid} outlived Rook");
    }
}

/// A signal to the child's group doesn't reach a process that left it.
#[test]
fn a_stop_ends_what_left_the_childs_group() {
    crate::test_wall::require();
    let server = fake_program(free_port(), None, false);
    let program = under_a_shell("setsid sleep 30 & exec \"$@\"", server);
    let children = Children::default();
    assert_eq!(children.start(Name::Ollama, &program), Ok(Started::Now));
    let family = family_of(&children, Name::Ollama);
    assert_eq!(family.len(), 4, "{family:?}");
    assert!(children.stop(Name::Ollama));
    for pid in family {
        assert!(wait_gone(pid), "{pid} still runs");
    }
}

/// And so does one whose program ends by itself.
#[test]
fn what_a_child_started_goes_when_the_child_ends_by_itself() {
    crate::test_wall::require();
    let server = fake_program(free_port(), None, false);
    // The shell ends after three seconds, and the server and sleep stay behind.
    let program = under_a_shell("sleep 30 & \"$@\" & sleep 3", server);
    let children = Children::default();
    assert_eq!(children.start(Name::Ollama, &program), Ok(Started::Now));
    let family = family_of(&children, Name::Ollama);
    for pid in family {
        assert!(wait_gone(pid), "{pid} still runs");
    }
    assert!(!children.is_running(Name::Ollama));
}

#[test]
fn a_stop_lets_the_program_end_by_itself_before_anything_is_killed() {
    crate::test_wall::require();
    let ended = temp_file("ended");
    let server = fake_program(free_port(), None, false);
    let mut program = under_a_shell(
        "trap 'sleep 0.3; echo done > \"$ROOK_ENDED\"; exit 0' TERM; \"$@\" & wait",
        server,
    );
    program
        .env
        .push(("ROOK_ENDED".into(), ended.clone().into()));
    let children = Children::default();
    assert_eq!(children.start(Name::Ollama, &program), Ok(Started::Now));
    let asked = Instant::now();
    assert!(children.stop(Name::Ollama));
    assert!(asked.elapsed() < Duration::from_secs(3), "it was not done");
    assert_eq!(std::fs::read_to_string(&ended).unwrap(), "done\n");
    let _ = std::fs::remove_file(ended);
}

/// The switch off, `bwrap` missing, and `bwrap` that can't make a namespace.
#[test]
fn where_there_is_no_namespace_the_program_starts_as_it_is() {
    crate::test_wall::require();
    for bwrap in [None, Some("/nowhere/bwrap"), Some("/usr/bin/false")] {
        let mut children = Children::default();
        children.bwrap = bwrap.map(PathBuf::from);
        let program = fake_program(free_port(), None, false);
        assert_eq!(children.start(Name::Ollama, &program), Ok(Started::Now));
        let family = family_of(&children, Name::Ollama);
        assert_eq!(family.len(), 1, "{bwrap:?}: {family:?}");
        assert!(children.stop(Name::Ollama));
        assert!(wait_gone(family[0]));
    }
}

/// A folder of ComfyUI's may have any name, and it runs `main.py` in there.
#[test]
fn the_program_starts_in_its_folder_whatever_it_is_called() {
    crate::test_wall::require();
    let dir = temp_file("folder");
    std::fs::create_dir(&dir).unwrap();
    let command = dir.join("a=b");
    std::os::unix::fs::symlink(std::env::current_exe().unwrap(), &command).unwrap();
    let program = Program {
        command: command.into(),
        dir: Some(dir.clone()),
        ..fake_program(free_port(), None, false)
    };
    let children = Children::default();
    assert_eq!(children.start(Name::ComfyUi, &program), Ok(Started::Now));
    let family = family_of(&children, Name::ComfyUi);
    assert_eq!(family.len(), 3, "{family:?}");
    let folder = std::fs::read_link(format!("/proc/{}/cwd", family[2])).unwrap();
    assert_eq!(folder, std::fs::canonicalize(&dir).unwrap());
    assert!(children.stop(Name::ComfyUi));
    std::fs::remove_file(dir.join("a=b")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn a_child_that_ignores_sigterm_is_killed_after_the_grace() {
    crate::test_wall::require();
    let children = Children::with_grace(Duration::from_millis(300));
    let started = children
        .start(Name::ComfyUi, &fake_program(free_port(), None, true))
        .unwrap();
    assert_eq!(started, Started::Now);
    let family = family_of(&children, Name::ComfyUi);
    let asked = Instant::now();
    children.stop(Name::ComfyUi);
    assert!(asked.elapsed() >= Duration::from_millis(300));
    for pid in family {
        assert!(wait_gone(pid), "{pid} still runs");
    }
    assert!(!children.is_running(Name::ComfyUi));
}

#[test]
fn a_program_already_on_the_port_is_used_and_never_stopped() {
    crate::test_wall::require();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = Loopback::new(listener.local_addr().unwrap()).unwrap();
    let children = Children::default();
    let program = fake_program(addr, None, false);
    assert_eq!(
        children.start(Name::ComfyUi, &program),
        Ok(Started::NotRooks)
    );
    assert!(!children.is_running(Name::ComfyUi));
    drop(children);
    assert!(answers(addr));
}

#[test]
fn a_child_that_fails_to_start_is_explained_and_cleaned_up() {
    crate::test_wall::require();
    let program = Program {
        command: "/bin/sh".into(),
        args: vec!["-c".into(), "echo boom >&2; exit 3".into()],
        dir: None,
        env: Vec::new(),
        clear_env: false,
        addr: free_port(),
        ready_within: Duration::from_secs(10),
    };
    let children = Children::default();
    let error = children.start(Name::OpenCode, &program).unwrap_err();
    assert!(
        matches!(&error, RuntimeError::Start(m) if m.contains("ended before") && m.contains("boom")),
        "{error:?}"
    );
    assert!(children.running.lock().unwrap().is_empty());

    let missing = Program {
        command: "/nonexistent/opencode".into(),
        ..program
    };
    assert!(matches!(
        children.start(Name::OpenCode, &missing),
        Err(RuntimeError::Start(_))
    ));
}

#[test]
fn a_child_that_never_answers_is_explained_and_stopped() {
    crate::test_wall::require();
    let pid_file = temp_file("silent");
    let program = Program {
        command: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            "echo $$ > \"$1\"; echo waiting >&2; exec sleep 300".into(),
            "sh".into(),
            pid_file.clone().into(),
        ],
        dir: None,
        env: Vec::new(),
        clear_env: false,
        addr: free_port(),
        ready_within: Duration::from_secs(1),
    };
    // Without a namespace, so that the PID it writes is the one out here.
    let children = without_namespaces();
    let error = children.start(Name::OpenCode, &program).unwrap_err();
    assert!(
        matches!(&error, RuntimeError::Start(m) if m.contains("did not answer in time") && m.contains("waiting")),
        "{error:?}"
    );
    assert!(wait_gone(read_pid(&pid_file)), "the child still runs");
    assert!(!children.is_running(Name::OpenCode));
    let _ = std::fs::remove_file(pid_file);
}

#[test]
fn a_late_caller_leaves_a_replacement_alone() {
    crate::test_wall::require();
    let children = Children::default();
    let program = fake_program(free_port(), None, false);
    let generation = || {
        let running = children.running.lock().unwrap();
        running[&Name::ComfyUi].generation
    };
    assert_eq!(children.start(Name::ComfyUi, &program), Ok(Started::Now));
    let first = generation();
    children.stop(Name::ComfyUi);
    assert_eq!(children.start(Name::ComfyUi, &program), Ok(Started::Now));
    assert_ne!(generation(), first);

    // What a caller still waiting for the first child would do now.
    let silent = Program {
        addr: free_port(),
        ..program.clone()
    };
    let asked = Instant::now();
    for error in [
        children.failed(Name::ComfyUi, first, program.addr, true),
        children
            .wait_ready(Name::ComfyUi, first, silent.addr, silent.ready_within)
            .unwrap_err(),
    ] {
        assert!(
            matches!(&error, RuntimeError::Start(m) if m.contains("was stopped")),
            "{error:?}"
        );
    }
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "it waited for the replacement"
    );
    assert!(children.is_running(Name::ComfyUi));
}

#[test]
fn stderr_is_read_to_its_end_whatever_it_holds() {
    let mut stderr = b"first\r\n\xff\xfe broken\nafter\n".to_vec();
    stderr.extend(vec![b'x'; 3 * LINE_BYTES as usize]);
    let mut pipe = stderr.as_slice();
    let lines = Mutex::new(VecDeque::new());
    keep_last_lines(&mut pipe, &lines);
    assert!(pipe.is_empty());
    let lines = lines.into_inner().unwrap();
    assert_eq!(lines[0], "first");
    assert_eq!(lines[1], "\u{fffd}\u{fffd} broken");
    assert_eq!(lines[2], "after");
    assert_eq!(lines.len(), 6);
    assert!(lines.iter().all(|line| line.len() <= LINE_BYTES as usize));

    let lines = Mutex::new(VecDeque::new());
    keep_last_lines("line\n".repeat(100).as_bytes(), &lines);
    assert_eq!(lines.into_inner().unwrap().len(), STDERR_LINES);
}

#[test]
fn nothing_starts_after_rook_began_to_exit() {
    crate::test_wall::require();
    let children = Children::default();
    children.stop_all();
    assert_eq!(
        children.start(Name::OpenCode, &fake_program(free_port(), None, false)),
        Err(RuntimeError::Exiting)
    );
}

#[test]
fn a_panic_that_poisoned_the_lock_still_leaves_no_child_behind() {
    crate::test_wall::require();
    let children = Children::default();
    let program = fake_program(free_port(), None, false);
    assert_eq!(children.start(Name::ComfyUi, &program), Ok(Started::Now));
    let pid = pid_of(&children, Name::ComfyUi);
    std::thread::scope(|scope| {
        let holder = scope.spawn(|| {
            let _held = children.running.lock().unwrap();
            panic!("on purpose: poisons the lock");
        });
        assert!(holder.join().is_err());
    });
    assert!(children.running.is_poisoned());
    drop(children);
    assert!(wait_gone(pid), "the child outlived Rook");
}
