//! Made-up copies only: the real one is never read here.

use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{App, Builder};

use super::*;
use crate::tests::{call, main_window};

/// A folder of the test's own, removed with the files the tests make in it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("rook-{name}-{}-{n}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Scratch(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for name in ["status.json", "link.json", "pipe"] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

/// 2026-12-27T10:00:00Z.
const AT: i64 = 1_798_365_600;
const TIME: &str = "2026-12-27T10:00:00+00:00";

fn good() -> Value {
    json!({
        "version": 1,
        "time": TIME,
        "counts": {"PASS": 2, "FAIL": 1, "SKIP": 1, "WARN": 1, "INFO": 1},
        "results": [
            {"id": "tpm", "status": "INFO", "count": 1, "summary": "Security chip"},
            {"id": "firewall", "status": "PASS", "count": 2, "summary": "Firewall"},
            {"id": "swap", "status": "SKIP", "count": 1, "summary": "Encrypted swap"},
            {"id": "reboot", "status": "WARN", "count": 1, "summary": "Restart after upgrade"},
            {"id": "sshd", "status": "FAIL", "count": 1, "summary": "OpenSSH server"}
        ]
    })
}

/// A file in a folder of its own, with `mode`; and its owner.
fn file(scratch: &Scratch, text: &[u8], mode: u32) -> (PathBuf, u32) {
    let path = scratch.0.join("status.json");
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    let owner = fs::metadata(&path).unwrap().uid();
    (path, owner)
}

fn read(copy: &Value) -> State {
    let scratch = Scratch::new("security");
    let (path, owner) = file(&scratch, copy.to_string().as_bytes(), 0o640);
    report(&path, owner, AT)
}

fn refused(why: Refusal) -> State {
    State::Refused { why }
}

#[test]
fn the_fixed_place_owner_and_mode_are_the_publishers() {
    assert_eq!(COPY, "/var/lib/zempire-public/status.json");
    assert_eq!((ROOT, MODE), (0, 0o640));
    let publisher = include_str!("../../../../security/bin/security-publish");
    for line in [
        "public=/var/lib/zempire-public\n",
        "target=$public/status.json\n",
        "chmod 0640 \"$fresh\"\n",
        "{version: 1, time,",
    ] {
        assert!(publisher.contains(line), "{line}");
    }
}

/// Rook as it is registered, after `builder`.
fn app(builder: Builder<MockRuntime>) -> App<MockRuntime> {
    crate::register(builder)
        .build(mock_context(noop_assets()))
        .unwrap()
}

#[test]
fn the_command_reads_the_fixed_place_as_roots() {
    let app = app(mock_builder());
    let source = app.state::<Source>();
    assert_eq!(source.path, Path::new(COPY));
    assert_eq!(source.owner, ROOT);
}

// With a made-up source, so the real copy is never read.
#[test]
fn the_command_checks_its_source_against_the_clock() {
    let scratch = Scratch::new("security-command");
    let old = changed(|c| c["time"] = json!("2020-01-01T00:00:00+00:00"));
    let (path, owner) = file(&scratch, old.to_string().as_bytes(), 0o640);
    for (expected, state, age) in [
        (owner, "report", json!("old")),
        (owner + 1, "refused", Value::Null),
    ] {
        let source = Source {
            path: path.clone(),
            owner: expected,
        };
        let app = app(mock_builder().manage(source));
        let answer = call(&main_window(&app), "security_report", json!({})).unwrap();
        assert_eq!((&answer["state"], &answer["age"]), (&json!(state), &age));
    }
}

#[test]
fn a_failed_stat_is_unreadable() {
    let failed = Err(io::Error::other("stat"));
    assert_eq!(trusted(failed, 0), Err(State::Unreadable));
}

#[test]
fn a_good_copy_is_reported_worst_first() {
    let State::Report { age, time, results } = read(&good()) else {
        panic!("not a report");
    };
    assert_eq!((age, time.as_str()), (Age::Fresh, TIME));
    let order: Vec<_> = results.iter().map(|check| check.id.as_str()).collect();
    assert_eq!(order, ["sshd", "reboot", "swap", "tpm", "firewall"]);
    assert_eq!(results[4].count, 2);
}

#[test]
fn a_missing_copy_is_no_audit_and_another_failure_is_unreadable() {
    let scratch = Scratch::new("security-missing");
    assert_eq!(report(&scratch.0.join("status.json"), 0, AT), State::None);
    let (path, owner) = file(&scratch, b"x", 0o640);
    assert_eq!(report(&path.join("under"), owner, AT), State::Unreadable);
}

#[test]
fn a_link_is_refused() {
    let scratch = Scratch::new("security-link");
    let (path, owner) = file(&scratch, good().to_string().as_bytes(), 0o640);
    let link = scratch.0.join("link.json");
    symlink(&path, &link).unwrap();
    assert_eq!(report(&link, owner, AT), refused(Refusal::Link));
}

#[test]
fn a_folder_or_a_pipe_is_refused_without_waiting() {
    crate::test_wall::require();
    let scratch = Scratch::new("security-kind");
    let owner = fs::metadata(&scratch.0).unwrap().uid();
    assert_eq!(report(&scratch.0, owner, AT), refused(Refusal::NotAFile));
    let pipe = scratch.0.join("pipe");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(report(&pipe, owner, AT), refused(Refusal::NotAFile));
}

#[test]
fn another_owner_is_refused() {
    let scratch = Scratch::new("security-owner");
    let (path, owner) = file(&scratch, good().to_string().as_bytes(), 0o640);
    assert_eq!(report(&path, owner + 1, AT), refused(Refusal::Owner));
}

#[test]
fn another_mode_is_refused() {
    for mode in [0o600, 0o644, 0o660, 0o4640] {
        let scratch = Scratch::new("security-mode");
        let (path, owner) = file(&scratch, good().to_string().as_bytes(), mode);
        assert_eq!(report(&path, owner, AT), refused(Refusal::Mode), "{mode:o}");
    }
}

#[test]
fn a_file_over_the_limit_is_refused_and_one_at_it_is_read() {
    let scratch = Scratch::new("security-size");
    let mut text = good().to_string().into_bytes();
    text.resize(MOST_BYTES as usize, b' ');
    let (path, owner) = file(&scratch, &text, 0o640);
    assert!(matches!(report(&path, owner, AT), State::Report { .. }));
    text.push(b' ');
    let (path, owner) = file(&scratch, &text, 0o640);
    assert_eq!(report(&path, owner, AT), refused(Refusal::TooLarge));
}

#[test]
fn a_read_that_fails_is_unreadable() {
    struct Broken;
    impl io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("disk"))
        }
    }
    assert_eq!(limited(Broken), Err(State::Unreadable));
}

#[test]
fn another_version_is_unknown() {
    let mut copy = good();
    copy["version"] = json!(2);
    copy["new"] = json!(true);
    assert_eq!(read(&copy), State::UnknownVersion);
}

/// `good()` with one thing changed.
fn changed(change: impl FnOnce(&mut Value)) -> Value {
    let mut copy = good();
    change(&mut copy);
    copy
}

#[test]
fn a_shape_that_is_not_the_publishers_is_damaged() {
    let scratch = Scratch::new("security-json");
    let (path, owner) = file(&scratch, b"{\"version\": 1", 0o640);
    assert_eq!(report(&path, owner, AT), State::Damaged);
    let cases = [
        ("no version", json!({})),
        ("text version", changed(|c| c["version"] = json!("1"))),
        ("extra field", changed(|c| c["host"] = json!("x"))),
        (
            "extra result field",
            changed(|c| c["results"][0]["hint"] = json!("x")),
        ),
        (
            "unknown status",
            changed(|c| c["results"][0]["status"] = json!("OK")),
        ),
        ("bad time", changed(|c| c["time"] = json!("yesterday"))),
        ("no id", changed(|c| c["results"][0]["id"] = json!(""))),
        (
            "no summary",
            changed(|c| c["results"][0]["summary"] = json!("")),
        ),
        (
            "zero count",
            changed(|c| {
                c["results"][0]["count"] = json!(0);
                c["counts"]["INFO"] = json!(0);
            }),
        ),
        (
            "twice",
            changed(|c| {
                let again = c["results"][0].clone();
                c["results"].as_array_mut().unwrap().push(again);
                c["counts"]["INFO"] = json!(2);
            }),
        ),
        ("wrong total", changed(|c| c["counts"]["PASS"] = json!(1))),
        (
            "total too big",
            changed(|c| {
                c["results"][0]["status"] = json!("PASS");
                c["results"][1]["count"] = json!(u64::MAX);
            }),
        ),
        (
            "nothing",
            changed(|c| {
                c["results"] = json!([]);
                c["counts"] = json!({});
            }),
        ),
    ];
    let passed: Vec<_> = cases
        .iter()
        .filter(|(_, copy)| read(copy) != State::Damaged)
        .map(|(name, _)| *name)
        .collect();
    assert!(passed.is_empty(), "not damaged: {passed:?}");
}

#[test]
fn a_copy_is_old_after_36_hours_and_ahead_past_the_clocks_slack() {
    // 36 hours is 129 600 seconds.
    assert_eq!(age_of(AT, AT + 129_599), Age::Fresh);
    assert_eq!(age_of(AT, AT + 129_600), Age::Fresh);
    assert_eq!(age_of(AT, AT + 129_601), Age::Old);
    assert_eq!(age_of(AT, AT - AHEAD), Age::Fresh);
    assert_eq!(age_of(AT, AT - AHEAD - 1), Age::Ahead);
}

#[test]
fn a_time_is_read_with_its_offset() {
    assert_eq!(seconds_of(TIME), Some(AT));
    assert_eq!(seconds_of("2026-12-27T12:30:00+02:30"), Some(AT));
    assert_eq!(seconds_of("2026-12-27T07:00:00-03:00"), Some(AT));
    assert_eq!(seconds_of("2028-02-29T00:00:00+00:00"), Some(1_835_395_200));
}

#[test]
fn any_other_text_or_an_impossible_time_is_refused() {
    let mut read = vec![
        "2026-12-27T10:00:00Z",
        "2026-12-27T10:00:00+00:00\n",
        "2026-12-27 10:00:00+00:00",
        "2026-12-27T10:00:00 00:00",
        "202x-12-27T10:00:00+00:00",
        "2026-12-27T+1:00:00+00:00",
        "2026-13-27T10:00:00+00:00",
        "2026-02-29T10:00:00+00:00",
        "2026-12-00T10:00:00+00:00",
        "2026-12-27T24:00:00+00:00",
        "2026-12-27T10:60:00+00:00",
        "2026-12-27T10:00:60+00:00",
        "2026-12-27T10:00:00+24:00",
        "2026-12-27T10:00:00+00:60",
        "2026-12-27T10:00:00+00:0é",
    ];
    read.retain(|time| seconds_of(time).is_some());
    assert!(read.is_empty(), "read as a time: {read:?}");
}
