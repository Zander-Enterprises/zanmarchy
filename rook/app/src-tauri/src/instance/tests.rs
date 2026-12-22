//! Tests for the single-instance channel. Each one uses its own temporary
//! folder. The "running Rook" is a real `Instance` serving in this process,
//! or in a child for the crash test; tests/single_instance.rs starts the real
//! `rook` binary as the second call.

use super::*;
use std::os::unix::fs::symlink;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

/// A private temporary folder for one test, which may use it or `rook` in it
/// as the channel. When the test ends it removes only the files the channel
/// makes, then the folders.
pub(crate) struct Scratch {
    pub(crate) root: PathBuf,
}

impl Scratch {
    pub(crate) fn new() -> Scratch {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        // Short, because a socket path may not pass about 100 bytes.
        let root = std::env::temp_dir().join(format!("rk-{}-{n}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&root).unwrap();
        Scratch { root }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for dir in [&self.root.join("rook"), &self.root] {
            let _ = fs::remove_file(dir.join(SOCKET_NAME));
            let _ = fs::remove_file(dir.join(LOCK_NAME));
            let _ = fs::remove_dir(dir);
        }
    }
}

/// Starts the first Rook and returns what it receives.
fn running(dir: &Path) -> Receiver<String> {
    let Ok(Claim::First(instance)) = claim(dir, "") else {
        panic!("expected to be the first Rook");
    };
    let (tx, rx) = channel();
    instance.serve(move |text| tx.send(text).is_ok());
    rx
}

/// The lock as another Rook would hold it, until the file is dropped.
fn held_lock(dir: &Path) -> File {
    let lock = open_lock(dir).unwrap();
    lock.try_lock().unwrap();
    lock
}

fn hand_over(dir: &Path, text: &str) {
    assert!(matches!(claim(dir, text), Ok(Claim::HandedOver)));
}

fn assert_received(received: &Receiver<String>, text: &str) {
    assert_eq!(
        received.recv_timeout(HAND_OVER_WAIT).as_deref(),
        Ok(text),
        "what the running Rook received"
    );
}

#[test]
fn text_reaches_the_running_rook_exactly_as_sent() {
    let scratch = Scratch::new();
    let received = running(&scratch.root);
    for text in [
        "",
        "plain",
        "it's \"quoted\" and `ticked`",
        "line one\nline two\r\n\ttabbed\n",
        "--ask -h -- $(touch pwned); rm -rf / | cat > x",
        "-n",
        "grüße, 日本語, Ελληνικά, 🙂, עברית",
        "x\u{0}y with a NUL",
        &"x".repeat(MAX_ASK_BYTES),
    ] {
        hand_over(&scratch.root, text);
        assert_received(&received, text);
    }
}

#[test]
fn something_else_where_the_socket_was_does_not_stop_the_next_start() {
    let scratch = Scratch::new();
    fs::write(scratch.root.join(SOCKET_NAME), "junk").unwrap();
    assert!(matches!(claim(&scratch.root, ""), Ok(Claim::First(_))));
}

#[test]
fn a_rook_that_holds_the_lock_and_does_not_answer_is_reported() {
    let scratch = Scratch::new();
    let _lock = held_lock(&scratch.root);
    let result = claim_within(&scratch.root, "", Duration::from_millis(200));
    assert!(matches!(result, Err(Error::NotAnswering)));
}

#[test]
fn a_request_the_running_rook_refuses_is_not_reported_as_done() {
    let scratch = Scratch::new();
    let Ok(Claim::First(instance)) = claim(&scratch.root, "") else {
        panic!("expected to be the first Rook");
    };
    instance.serve(|_| false);
    let result = claim_within(&scratch.root, "too late", Duration::from_millis(200));
    assert!(matches!(result, Err(Error::NotAnswering)));
}

#[test]
fn a_call_made_while_the_running_rook_closes_becomes_the_next_rook() {
    let scratch = Scratch::new();
    let lock = held_lock(&scratch.root);
    let closing = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        drop(lock);
    });
    let result = claim(&scratch.root, "next");
    assert!(matches!(result, Ok(Claim::First(_))));
    closing.join().unwrap();
}

/// Tells `rook_to_be_killed` which folder to use.
const KILLED_ROOK_DIR: &str = "ROOK_TEST_KILLED_ROOK_DIR";

/// Not a test by itself: the child process of the test below. Without the
/// variable that test sets, it does nothing.
#[test]
#[ignore = "run by a_killed_rook_does_not_stop_the_next_start"]
fn rook_to_be_killed() {
    let Some(dir) = std::env::var_os(KILLED_ROOK_DIR) else {
        return;
    };
    let _received = running(Path::new(&dir));
    // Ends by itself when the test that started it goes away.
    let _ = std::io::stdin().read(&mut [0u8; 1]);
}

#[test]
fn a_killed_rook_does_not_stop_the_next_start() {
    crate::test_wall::require();
    let scratch = Scratch::new();
    let mut rook = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "instance::tests::rook_to_be_killed", "--ignored"])
        .env(KILLED_ROOK_DIR, &scratch.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    // It makes the socket after it has the lock, so this test can't take the
    // lock first.
    let start = Instant::now();
    while !scratch.root.join(SOCKET_NAME).exists() {
        assert!(start.elapsed() < Duration::from_secs(10), "it never ran");
        thread::sleep(Duration::from_millis(10));
    }
    hand_over(&scratch.root, "");

    // Our own child, not reaped yet, leading a group of its own.
    let pid = rook.id() as libc::pid_t;
    assert_eq!(crate::group_signal::signal(pid, libc::SIGKILL), Ok(()));
    assert_eq!(rook.wait().unwrap().signal(), Some(libc::SIGKILL));
    assert!(scratch.root.join(SOCKET_NAME).exists());
    assert!(scratch.root.join(LOCK_NAME).exists());

    let received = running(&scratch.root);
    hand_over(&scratch.root, "after the crash");
    assert_received(&received, "after the crash");
}

#[test]
fn a_second_call_that_comes_while_the_first_is_starting_waits_for_it() {
    let scratch = Scratch::new();
    let dir = scratch.root.clone();
    let lock = held_lock(&dir);
    let (tx, rx) = channel();
    let starter = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        let listener = listen(&dir.join(SOCKET_NAME)).unwrap();
        Instance { listener, lock }.serve(move |text| tx.send(text).is_ok());
    });
    hand_over(&scratch.root, "early");
    starter.join().unwrap();
    assert_received(&rx, "early");
}

#[test]
fn rook_makes_its_folder_lock_and_socket_private() {
    let scratch = Scratch::new();
    let dir = scratch.root.join("rook");
    let _running = running(&dir);
    let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join(SOCKET_NAME)), 0o600);
    assert_eq!(mode(&dir.join(LOCK_NAME)), 0o600);
}

#[test]
fn a_folder_others_can_enter_or_a_link_is_refused() {
    let scratch = Scratch::new();
    let open = scratch.root.join("open");
    fs::create_dir(&open).unwrap();
    // Set after making it, so the umask has no say.
    fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(claim(&open, ""), Err(Error::UnsafeDir(_))));
    fs::remove_dir(&open).unwrap();

    let link = scratch.root.join("link");
    symlink(&scratch.root, &link).unwrap();
    assert!(matches!(claim(&link, ""), Err(Error::UnsafeDir(_))));
    fs::remove_file(&link).unwrap();
}

#[test]
fn bad_requests_are_dropped_and_the_next_one_is_served() {
    let scratch = Scratch::new();
    let received = running(&scratch.root);
    let mut too_long = ((MAX_ASK_BYTES + 1) as u32).to_be_bytes().to_vec();
    too_long.resize(4 + MAX_ASK_BYTES + 1, b'x');
    let not_utf8 = [0, 0, 0, 2, 0xff, 0xfe];
    let cut_short = [0, 0, 0, 2, b'x'];
    for bad in [&b"hello"[..], &too_long, &not_utf8, &cut_short] {
        // As another program might: raw bytes, then a wait for the answer.
        let mut stream = UnixStream::connect(scratch.root.join(SOCKET_NAME)).unwrap();
        stream.set_read_timeout(Some(HAND_OVER_WAIT)).unwrap();
        // Fails when Rook hangs up before it has read everything.
        let _ = stream.write_all(bad);
        let answer = stream.read_exact(&mut [0u8; 1]).map_err(|e| e.kind());
        assert!(
            matches!(
                answer,
                Err(ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset)
            ),
            "{:?}: {answer:?}",
            &bad[..bad.len().min(6)]
        );
    }
    hand_over(&scratch.root, "still here");
    assert_received(&received, "still here");
    assert!(received.try_recv().is_err(), "a bad request reached Rook");
}

#[test]
fn a_client_that_trickles_bytes_does_not_hold_up_the_next_call() {
    let scratch = Scratch::new();
    let received = running(&scratch.root);
    // First in the queue: it says 100 bytes are coming and sends ten a second.
    let mut slow = UnixStream::connect(scratch.root.join(SOCKET_NAME)).unwrap();
    slow.write_all(&100u32.to_be_bytes()).unwrap();
    let trickle = thread::spawn(move || {
        for _ in 0..40 {
            if slow.write_all(b"x").is_err() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    });
    let start = Instant::now();
    hand_over(&scratch.root, "next");
    let waited = start.elapsed();
    assert_received(&received, "next");
    trickle.join().unwrap();
    assert!(waited < Duration::from_secs(3), "waited {waited:?}");
}
