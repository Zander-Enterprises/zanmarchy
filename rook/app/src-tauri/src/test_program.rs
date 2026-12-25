//! Writes test programs through a child process, so Linux lets them run while
//! other test threads start programs.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// Writes `text` to `path` through a child and makes it executable.
///
/// A file this process has open for writing passes to what another test thread
/// starts, and Linux won't run it meanwhile (ETXTBSY).
pub fn write(path: &Path, text: &str) {
    crate::test_wall::require();
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1""#, "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let sent = writer.stdin.take().unwrap().write_all(text.as_bytes());
    let wrote = writer.wait_with_output().unwrap();
    assert!(
        wrote.status.success() && sent.is_ok(),
        "could not write {}: {}",
        path.display(),
        String::from_utf8_lossy(&wrote.stderr)
    );
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
