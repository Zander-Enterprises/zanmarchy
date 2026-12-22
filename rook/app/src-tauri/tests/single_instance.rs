//! The real `rook` binary as a second call: what it hands over and the exit
//! code it ends with. The running Rook is a real `Instance` in this process.
//! Every call here ends before `rook` gets to its window, because its command
//! line or channel is refused or this process holds the lock.

use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use rook_lib::cli::{EXIT_NO_CHANNEL, EXIT_NOT_ANSWERING, EXIT_OK, EXIT_USAGE};
use rook_lib::instance::{Claim, Instance, claim};

#[path = "../src/test_wall.rs"]
mod test_wall;

/// A runtime folder of the test's own, with Rook's folder in it. When the test
/// ends it removes only the files Rook makes, then the folders.
struct RuntimeDir(PathBuf);

impl RuntimeDir {
    fn new(name: &str) -> RuntimeDir {
        // Short, because a socket path may not pass about 100 bytes.
        let root = std::env::temp_dir().join(format!("rs-{}-{name}", std::process::id()));
        let mut private = fs::DirBuilder::new();
        private.mode(0o700);
        private.create(&root).unwrap();
        private.create(root.join("rook")).unwrap();
        RuntimeDir(root)
    }

    /// Takes the lock, so no `rook` started here can become the running Rook.
    fn hold(&self) -> Instance {
        match claim(&self.0.join("rook"), "") {
            Ok(Claim::First(instance)) => instance,
            _ => panic!("expected to be the first Rook"),
        }
    }

    fn running(&self) -> Receiver<String> {
        let (tx, rx) = channel();
        self.hold().serve(move |text| tx.send(text).is_ok());
        rx
    }

    /// Runs `rook` until it ends, with nothing of the session in its
    /// environment: no display, no bus.
    fn rook(&self, args: &[&str]) -> Output {
        rook_command(args)
            .env("XDG_RUNTIME_DIR", &self.0)
            .output()
            .unwrap()
    }
}

impl Drop for RuntimeDir {
    fn drop(&mut self) {
        let rook = self.0.join("rook");
        let _ = fs::remove_file(rook.join("rook.sock"));
        let _ = fs::remove_file(rook.join("rook.lock"));
        let _ = fs::remove_dir(rook);
        let _ = fs::remove_dir(&self.0);
    }
}

fn rook_command(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rook"));
    command.args(args).env_clear().stdin(Stdio::null());
    command
}

fn exit_code(output: &Output) -> Option<u8> {
    output.status.code().and_then(|code| code.try_into().ok())
}

#[test]
fn a_second_rook_reaches_the_running_one_and_exits() {
    test_wall::require();
    let dir = RuntimeDir::new("second");
    let received = dir.running();
    let output = dir.rook(&[]);
    assert_eq!(exit_code(&output), Some(EXIT_OK), "{output:?}");
    assert_eq!(
        received.recv_timeout(Duration::from_secs(5)),
        Ok(String::new())
    );
}

#[test]
fn ask_text_goes_through_the_command_line_unchanged() {
    test_wall::require();
    let dir = RuntimeDir::new("ask");
    let received = dir.running();
    for text in [
        "",
        "it's \"quoted\" and `ticked`",
        "line one\nline two\r\n\ttabbed\n",
        "--help",
        "-n --ask -- -x",
        "$(touch pwned); rm x | cat > y",
        "grüße, 日本語, Ελληνικά, 🙂, עברית",
    ] {
        let output = dir.rook(&["--ask", text]);
        assert_eq!(exit_code(&output), Some(EXIT_OK), "{text:?}: {output:?}");
        assert_eq!(
            received.recv_timeout(Duration::from_secs(5)),
            Ok(text.into())
        );
    }
}

#[test]
fn a_hand_over_that_fails_has_its_own_exit_code() {
    test_wall::require();
    let dir = RuntimeDir::new("codes");
    // It holds the lock and never answers.
    let _silent = dir.hold();
    let code = |args: &[&str]| exit_code(&dir.rook(args));
    assert_eq!(code(&["--ask", "x"]), Some(EXIT_NOT_ANSWERING));
    assert_eq!(code(&["--help"]), Some(EXIT_OK));
    assert_eq!(code(&["--ask"]), Some(EXIT_USAGE));
    assert_eq!(code(&["hello"]), Some(EXIT_USAGE));

    let no_runtime_dir = rook_command(&["--ask", "x"]).output().unwrap();
    assert_eq!(exit_code(&no_runtime_dir), Some(EXIT_NO_CHANNEL));

    let rook = dir.0.join("rook");
    fs::set_permissions(&rook, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(code(&["--ask", "x"]), Some(EXIT_NO_CHANNEL));
}
