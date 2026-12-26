//! Tests for the cloud module, against stand-ins alone: never the gateway and
//! never the real keyring. They start programs, so they run inside the wall.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::key::{KEYRING, Key, KeyError, Keyring};
use crate::policy::testing::Scratch;

const SECRET: &str = "made-up-gateway-key-123";

/// A shell script in secret-tool's place. It gets secret-tool's arguments and a
/// path in `scratch` as `$0`, beside which it may write what it saw.
fn script(scratch: &Scratch, limit: Duration, text: &str) -> Keyring {
    let record = record(scratch, "");
    for end in ["args", "env", "limits"] {
        scratch.adopt(&self::record(scratch, end));
    }
    Keyring::stand_in(limit, vec!["-c".into(), text.into(), record.into()])
}

fn record(scratch: &Scratch, end: &str) -> PathBuf {
    let name = if end.is_empty() {
        "tool".to_string()
    } else {
        format!("tool.{end}")
    };
    scratch.root.join(name)
}

fn looked_up(text: &str) -> Result<Key, KeyError> {
    let scratch = Scratch::new("cloud-key");
    script(&scratch, Duration::from_secs(5), text).key(&scratch.var(&[]))
}

#[test]
fn the_key_is_read_with_fixed_attributes_and_next_to_no_environment() {
    let scratch = Scratch::new("cloud-key-env");
    let text = format!(
        r#"printf '%s\n' "$@" > "$0.args"; /usr/bin/env > "$0.env"
           /usr/bin/cat /proc/$$/limits > "$0.limits"; printf '%s\n' {SECRET}"#
    );
    let var = scratch.var(&[
        (
            "DBUS_SESSION_BUS_ADDRESS",
            OsString::from("unix:path=/fake"),
        ),
        ("XDG_RUNTIME_DIR", OsString::from("/fake")),
        ("GH_TOKEN", OsString::from("made-up")),
    ]);
    let keyring = script(&scratch, Duration::from_secs(5), &text);
    let key = keyring.key(&var).unwrap();
    // The line break that ends it is not part of it.
    assert_eq!(key.secret(), SECRET);
    let written = |end: &str| fs::read_to_string(record(&scratch, end)).unwrap();
    assert_eq!(
        written("args"),
        "lookup\napplication\nrook\npurpose\nai-gateway\n"
    );
    let env = written("env");
    assert!(env.contains("DBUS_SESSION_BUS_ADDRESS=unix:path=/fake\n"));
    assert!(env.contains("XDG_RUNTIME_DIR=/fake\n"));
    for line in env.lines() {
        let name = line.split('=').next().unwrap();
        let shells = ["PWD", "OLDPWD", "SHLVL", "_"];
        assert!(
            shells.contains(&name)
                || ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"].contains(&name),
            "{line}"
        );
    }
    let limits = written("limits");
    let core = limits
        .lines()
        .find_map(|line| line.strip_prefix("Max core file size"))
        .unwrap();
    let both: Vec<&str> = core.split_whitespace().take(2).collect();
    assert_eq!(both, ["0", "0"], "{limits}");
}

#[test]
fn each_way_without_a_key_has_its_own_state() {
    let cases = [
        // Found nothing: a failure with no word.
        ("exit 1", KeyError::NoKey),
        ("exit 0", KeyError::NoKey),
        ("echo", KeyError::NoKey),
        // A failure with words is the keyring refusing.
        ("echo 'secret-tool: made up' >&2; exit 1", KeyError::Refused),
        // Nothing that was printed is a key after a failure.
        ("echo made-up; exit 1", KeyError::NoKey),
        ("printf 'two words'", KeyError::Unusable),
        ("printf 'a\\nb'", KeyError::Unusable),
        ("printf 'a\\r\\n'", KeyError::Unusable),
        ("printf '%0600d' 0", KeyError::Unusable),
        // Far more than is read.
        ("while :; do echo made-up; done", KeyError::Unusable),
    ];
    for (text, error) in cases {
        assert_eq!(looked_up(text).err(), Some(error), "{text}");
    }
    assert_eq!(looked_up("printf '%0512d' 0").unwrap().secret().len(), 512);

    let scratch = Scratch::new("cloud-key-missing");
    let read = Keyring::missing().key(&scratch.var(&[]));
    assert_eq!(read.err(), Some(KeyError::NoProgram));
}

#[test]
fn a_keyring_that_does_not_answer_is_not_waited_for() {
    for text in [
        "exec /usr/bin/sleep 30",
        // Its output ends, but it doesn't.
        "exec >&- 2>&-; exec /usr/bin/sleep 30",
    ] {
        let scratch = Scratch::new("cloud-key-slow");
        let asked = Instant::now();
        let read = script(&scratch, Duration::from_millis(300), text).key(&scratch.var(&[]));
        assert_eq!(read.err(), Some(KeyError::TooSlow), "{text}");
        assert!(asked.elapsed() < Duration::from_secs(10), "{text}");
    }
}

#[test]
fn neither_a_key_nor_an_error_prints_what_was_read() {
    let key = looked_up(&format!("printf %s {SECRET}")).unwrap();
    assert_eq!(format!("{key:?} {key}"), "Key(hidden) (hidden)");
    let refused = looked_up(&format!("echo {SECRET} >&2; exit 1"))
        .err()
        .unwrap();
    assert!(!format!("{refused:?} {refused}").contains(SECRET));
    // The shipped lookup runs the system's program by its full path.
    assert_eq!(KEYRING.program, "/usr/bin/secret-tool");
}
