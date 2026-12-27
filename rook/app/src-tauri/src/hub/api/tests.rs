//! Tests for the server API client: against #157's samples, served by a
//! stand-in on loopback. Those that start a program run only inside the wall.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use serde_json::{Value, json};

use super::answers::{Apps, Blocked, Drives, Reason, ServerFacts, State};
use super::curl::{MAX_BODY, SHIPPED, Seam, failure};
use super::*;
use crate::hub::config::tests::{Home, TOKEN};

// --- The samples

fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../server/hub-api/fixtures")
}

fn read_sample(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// The answer's body in the sample of that name.
pub(crate) fn body_of(name: &str) -> Value {
    read_sample(&samples().join(format!("{name}.json")))["body"].clone()
}

fn healthy() -> String {
    body_of("drives-healthy").to_string()
}

/// `body` with each field at its pointer set, or taken out for None.
fn changed(mut body: Value, changes: &[(&str, Option<Value>)]) -> String {
    for (pointer, value) in changes {
        let (parent, field) = pointer.rsplit_once('/').unwrap();
        let fields = body.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        match value {
            Some(value) => fields.insert(field.to_string(), value.clone()),
            None => fields.remove(field),
        };
    }
    body.to_string()
}

fn drives(body: &str) -> Result<Drives, ApiError> {
    answers::read(200, body.as_bytes())
}

// --- The stand-in server

pub(crate) struct Stand {
    pub(crate) address: String,
    /// The request line, headers and body of each request.
    seen: Arc<Mutex<Vec<String>>>,
}

impl Stand {
    pub(crate) fn requests(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

fn serve(mut handle: impl FnMut(&str, TcpStream) + Send + 'static) -> Stand {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let head = head_of(&stream);
            record.lock().unwrap().push(head.clone());
            handle(&head, stream);
        }
    });
    Stand { address, seen }
}

/// The request up to its empty line, which is two bytes long, then as much body
/// as it announces.
fn head_of(stream: &TcpStream) -> String {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while reader.read_line(&mut head).is_ok_and(|read| read > 2) {}
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length: "))
        .and_then(|length| length.parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    if reader.read_exact(&mut body).is_ok() {
        head.push_str(&String::from_utf8_lossy(&body));
    }
    head
}

/// A stand-in that writes what `respond` returns and hangs up.
pub(crate) fn stand(respond: impl Fn(&str) -> Vec<u8> + Send + 'static) -> Stand {
    serve(move |head, mut stream| {
        let _ = stream.write_all(&respond(head));
    })
}

/// An answer that states its length.
pub(crate) fn answer(status: u16, body: &str) -> Vec<u8> {
    let length = body.len();
    format!("HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}")
        .into_bytes()
}

/// An answer that ends only when the server hangs up.
fn unsized_answer(body: &str) -> Vec<u8> {
    format!("HTTP/1.1 200 X\r\nConnection: close\r\n\r\n{body}").into_bytes()
}

// --- The client

/// A home connected to `address`.
fn connected(address: &str, token: Option<&str>) -> (Home, Files) {
    let home = Home::new();
    let files = Files::find(home.0.var(&[])).unwrap();
    files.connect(address, token.map(String::from)).unwrap();
    (home, files)
}

/// The shipped curl, told to speak plain http.
pub(crate) fn plain() -> Curl {
    Curl {
        seam: Seam {
            plain_http: true,
            ..Seam::default()
        },
        ..SHIPPED
    }
}

/// The shipped settings, with a shell script in curl's place, which gets curl's
/// arguments and `record` as `$0`.
pub(crate) fn script(text: &str, record: &Path) -> Curl {
    Curl {
        program: "/bin/sh",
        seam: Seam {
            before: vec!["-c".into(), text.into(), record.into()],
            ..Seam::default()
        },
        ..SHIPPED
    }
}

/// One read of the drives from `address`, with `curl`.
fn drives_at(address: &str, curl: Curl) -> Result<Reading<Drives>, ApiError> {
    let (_home, files) = connected(address, Some(TOKEN));
    Api::over(&files, curl)?.drives()
}

/// One read of the drives from a stand-in that answers with `response`.
fn drives_from(response: Vec<u8>) -> Result<Reading<Drives>, ApiError> {
    let stand = stand(move |_| response.clone());
    drives_at(&stand.address, plain())
}

// --- What the samples give

/// Reads one sample through the stand-in and holds the data, or the error,
/// against it.
fn check_sample(name: &str, sample: &Value) {
    let status = u16::try_from(sample["status"].as_u64().unwrap()).unwrap();
    let body = sample["body"].to_string();
    let stand = stand(move |_| answer(status, &body));
    let (_home, files) = connected(&stand.address, Some(TOKEN));
    let api = Api::over(&files, plain()).unwrap();
    let path = sample["request"]["path"].as_str().unwrap();
    // The typed data, as it is written for the window.
    let (asked, written) = match path {
        "/api/v1/server" => (path, api.server().map(|read| json!(read.data))),
        "/api/v1/apps" => (path, api.apps().map(|read| json!(read.data))),
        // Also for the sample of a path that isn't there.
        _ => ("/api/v1/drives", api.drives().map(|read| json!(read.data))),
    };
    let head = stand.requests().remove(0);
    assert!(head.starts_with(&format!("GET {asked} HTTP/")), "{head}");
    let signed_in = format!("\r\nAuthorization: Bearer {TOKEN}\r\n");
    assert!(head.contains(&signed_in), "{name}: {head}");

    let expected = match name {
        "unauthorized" => Err(ApiError::TokenRefused),
        "unavailable" => Err(ApiError::Unavailable),
        "not-found" => Err(ApiError::NotFound),
        _ => {
            let mut body = sample["body"].clone();
            body.as_object_mut().unwrap().remove("schema_version");
            Ok(body)
        }
    };
    assert_eq!(written, expected, "{name}");
}

#[test]
fn every_get_sample_is_read_as_typed_data_or_its_error() {
    let mut read = 0;
    for entry in fs::read_dir(samples()).unwrap() {
        let path = entry.unwrap().path();
        let sample = read_sample(&path);
        if sample["request"]["method"] != "GET" {
            continue;
        }
        read += 1;
        check_sample(path.file_stem().unwrap().to_str().unwrap(), &sample);
    }
    assert!(read >= 20, "only {read} samples were read");
}

#[test]
fn the_typed_data_says_what_the_samples_say() {
    for (name, state) in [
        ("drives-healthy", State::Healthy),
        ("drives-requested", State::Healthy),
        ("drives-copying", State::Copying),
        ("drives-copying-no-progress", State::Copying),
        ("drives-failed", State::Failed),
        ("drives-failing", State::Failing),
        ("drives-health-unknown", State::Unknown),
        ("drives-last-run-unknown", State::Unknown),
        ("drives-incomplete", State::Incomplete),
        ("drives-not-connected", State::NotConnected),
        ("drives-not-set-up", State::NotSetUp),
        ("drives-overdue", State::Overdue),
        ("drives-read-errors", State::ReadErrors),
    ] {
        let read = drives(&body_of(name).to_string()).unwrap();
        assert_eq!(read.backups[0].state, state, "{name}");
    }

    let failed = drives(&body_of("drives-failed").to_string()).unwrap();
    let full = &failed.backups[0];
    assert_eq!(
        full.last_run.as_ref().unwrap().reason,
        Some(Reason::NoSpace)
    );
    assert_eq!(full.backup_blocked, Some(Blocked::NoSpace));

    let body = body_of("server").to_string();
    let server: ServerFacts = answers::read(200, body.as_bytes()).unwrap();
    assert_eq!(server.checked_at.seconds(), 1_780_158_600);
    assert_eq!(server.cpu_percent.map(|cpu| cpu.get()), Some(18));
    assert_eq!(server.gpu.unwrap().name.as_str(), "Slate G8");
}

// --- What is refused

#[test]
fn another_version_says_that_rook_needs_an_update() {
    let words = "Rook needs an update for this server";
    assert_eq!(ApiError::NeedsUpdate.to_string(), words);

    let same = |version: Value| {
        changed(
            body_of("drives-healthy"),
            &[("/schema_version", Some(version))],
        )
    };
    for body in [
        same(json!(2)),
        same(json!(0)),
        same(json!("1")),
        same(json!(true)),
        same(json!(1.0)),
        // Nothing else fits version 1 either.
        r#"{"schema_version":2,"figures":[]}"#.to_string(),
    ] {
        for status in [200, 401, 500] {
            let read: Result<Drives, _> = answers::read(status, body.as_bytes());
            assert_eq!(read.err(), Some(ApiError::NeedsUpdate), "{status} {body}");
        }
    }
    let read = drives_from(answer(200, &same(json!(2))));
    assert_eq!(read.err(), Some(ApiError::NeedsUpdate));
}

#[test]
fn a_value_that_does_not_fit_the_schema_is_refused() {
    for (pointer, value) in [
        ("/schema_version", None),
        ("/checked_at", None),
        // A field that may be null must still be there.
        ("/backups/0/copy", None),
        ("/main/serial", Some(json!("made-up"))),
        ("/backups/0/hardware/hours_on", Some(json!("4280"))),
        ("/backups/0/hardware/hours_on", Some(json!(4280.5))),
        ("/backups/0/hardware/hours_on", Some(json!(-1))),
        ("/backups/0/hardware/wear_percent", Some(json!(256))),
        ("/backups/0/hardware/temperature_c", Some(json!(151))),
        ("/backups/0/hardware/temperature_c", Some(json!(-51))),
        ("/checked_at", Some(json!("2026-05-30T16:30:00"))),
        ("/backups/0/daily_at", Some(json!("24:00"))),
        ("/backups/0/daily_at", Some(json!("02:60"))),
        ("/backups/0/id", Some(json!("backup-a\n"))),
        ("/backups/0/id", Some(json!("../a"))),
        ("/backups/0/id", Some(json!("-a"))),
        ("/backups/0/id", Some(json!("Backup"))),
        ("/backups/0/id", Some(json!(""))),
        ("/backups/0/id", Some(json!("a".repeat(33)))),
        ("/main/name", Some(json!(""))),
        ("/main/name", Some(json!("x".repeat(201)))),
        ("/backups/0/state", Some(json!("fine"))),
        ("/backups/0/connection", Some(json!("lost"))),
        ("/backups/0/last_run/result", Some(json!("skipped"))),
        ("/backups/0/read_check/result", Some(json!("fine"))),
        ("/backups/0/backup_blocked", Some(json!("busy"))),
        // The parser alone takes these two shapes.
        ("/backups/0/state", Some(json!({ "healthy": null }))),
        ("/backups/0/space", Some(json!([1, 2]))),
    ] {
        let body = changed(body_of("drives-healthy"), &[(pointer, value.clone())]);
        assert_eq!(
            drives(&body).err(),
            Some(ApiError::Unexpected),
            "{pointer} {value:?}"
        );
    }
    let twice = healthy().replace(
        r#""state":"healthy""#,
        r#""state":"failed","state":"healthy""#,
    );
    for body in [
        twice.as_str(),
        "",
        "null",
        "[1]",
        "{}",
        "not json",
        "<html></html>",
    ] {
        assert_eq!(drives(body).err(), Some(ApiError::Unexpected), "{body}");
    }
}

/// A parsed value keeps the last of two versions, so the text is looked at.
#[test]
fn a_second_schema_version_is_refused() {
    for versions in [
        r#""schema_version":1,"schema_version":1"#,
        r#""schema_version":2,"schema_version":1"#,
        r#""schema_version":1,"schema_version":2"#,
    ] {
        let body = healthy().replace(r#""schema_version":1"#, versions);
        assert_eq!(
            drives(&body).err(),
            Some(ApiError::Unexpected),
            "{versions}"
        );
    }
}

#[test]
fn a_value_at_its_limit_is_taken() {
    let body = changed(
        body_of("drives-healthy"),
        &[
            ("/main/name", Some(json!("é".repeat(200)))),
            ("/backups/0/id", Some(json!("a".repeat(32)))),
            ("/backups/0/hardware/wear_percent", Some(json!(255))),
            ("/backups/0/hardware/temperature_c", Some(json!(-50))),
            ("/main/hardware/temperature_c", Some(json!(150))),
        ],
    );
    drives(&body).unwrap();
}

#[test]
fn a_percentage_over_100_is_refused() {
    for (name, pointer) in [("server", "/cpu_percent"), ("server", "/gpu/used_percent")] {
        for value in [101, -1] {
            let body = changed(body_of(name), &[(pointer, Some(json!(value)))]);
            let read: Result<ServerFacts, _> = answers::read(200, body.as_bytes());
            assert_eq!(read.err(), Some(ApiError::Unexpected), "{pointer} {value}");
        }
    }
    let progress = ("/backups/0/copy/progress_percent", Some(json!(101)));
    let body = changed(body_of("drives-copying"), &[progress]);
    assert_eq!(drives(&body).err(), Some(ApiError::Unexpected));
}

#[test]
fn more_entries_than_allowed_and_one_id_twice_are_refused() {
    let apps = |count: usize| {
        let app = |at: usize| json!({ "id": format!("app-{at}"), "name": "A", "state": "healthy" });
        let list: Vec<Value> = (0..count).map(app).collect();
        let body = changed(body_of("apps"), &[("/apps", Some(json!(list)))]);
        answers::read::<Apps>(200, body.as_bytes())
    };
    assert!(apps(64).is_ok());
    assert_eq!(apps(65).err(), Some(ApiError::Unexpected));
    let twice = changed(
        body_of("apps"),
        &[(
            "/apps",
            Some(json!([
                { "id": "git", "name": "Git", "state": "healthy" },
                { "id": "git", "name": "Git", "state": "stopped" },
            ])),
        )],
    );
    let read: Result<Apps, _> = answers::read(200, twice.as_bytes());
    assert_eq!(read.err(), Some(ApiError::Unexpected));

    let backups = |count: usize| {
        let drive = body_of("drives-healthy")["backups"][0].clone();
        let mut list = vec![drive; count];
        for (at, drive) in list.iter_mut().enumerate() {
            drive["id"] = json!(format!("backup-{at}"));
        }
        drives(&changed(
            body_of("drives-healthy"),
            &[("/backups", Some(json!(list)))],
        ))
    };
    assert!(backups(16).is_ok());
    assert_eq!(backups(17).err(), Some(ApiError::Unexpected));
    let same = ("/backups/1/id", Some(json!("backup-a")));
    let body = changed(body_of("drives-healthy"), &[same]);
    assert_eq!(drives(&body).err(), Some(ApiError::Unexpected));
}

/// Each is a right sample with a few fields changed so that they disagree.
#[test]
fn facts_that_contradict_each_other_are_refused() {
    let set = |pointer, value: Value| (pointer, Some(value));
    let blocked = |why: &str| set("/backups/0/backup_blocked", json!(why));
    let no_run = || set("/backups/0/last_run", Value::Null);
    let good_at = |time: &str| set("/backups/0/last_good_at", json!(time));
    let full = || set("/backups/0/space/used_bytes", json!(2_000_000_000_000_u64));
    let copy = json!({ "started_at": null, "progress_percent": null });
    let cases = [
        (
            "a state worse than the facts",
            "drives-healthy",
            vec![set("/backups/0/state", json!("failed"))],
        ),
        (
            "healthy after a failed run",
            "drives-healthy",
            vec![
                set("/backups/0/last_run/result", json!("failed")),
                set("/backups/0/last_run/reason", json!("other")),
            ],
        ),
        (
            "healthy with files left out",
            "drives-healthy",
            vec![
                set(
                    "/backups/0/last_run/result",
                    json!("completed_with_warnings"),
                ),
                set("/backups/0/last_run/reason", json!("some_files_unreadable")),
            ],
        ),
        (
            "healthy with an unreadable run",
            "drives-healthy",
            vec![set("/backups/0/last_run/result", json!("unknown"))],
        ),
        (
            "healthy with an unreadable check",
            "drives-healthy",
            vec![set("/backups/0/read_check/result", json!("unknown"))],
        ),
        (
            "healthy with unreadable health",
            "drives-healthy",
            vec![set("/backups/0/hardware/health", json!("unknown"))],
        ),
        (
            "healthy with read errors",
            "drives-healthy",
            vec![set("/backups/0/read_check/result", json!("errors_found"))],
        ),
        (
            "healthy while failing",
            "drives-healthy",
            vec![
                set("/backups/0/hardware/health", json!("failing")),
                blocked("failing"),
            ],
        ),
        (
            "healthy while unplugged",
            "drives-healthy",
            vec![
                set("/backups/0/connection", json!("not_connected")),
                blocked("not_connected"),
            ],
        ),
        (
            "healthy and not set up",
            "drives-healthy",
            vec![
                set("/backups/0/connection", json!("not_set_up")),
                blocked("not_set_up"),
            ],
        ),
        (
            "healthy during a copy",
            "drives-healthy",
            vec![
                set("/backups/0/copy", copy),
                blocked("copy_running"),
                set("/backups/1/backup_blocked", json!("copy_running")),
            ],
        ),
        (
            "healthy 36 hours and a second on",
            "drives-healthy",
            vec![no_run(), good_at("2026-05-29T04:29:59Z")],
        ),
        (
            "healthy with a copy from the future",
            "drives-healthy",
            vec![no_run(), good_at("2026-05-30T16:30:01Z")],
        ),
        (
            "healthy with no good copy",
            "drives-healthy",
            vec![no_run(), set("/backups/0/last_good_at", Value::Null)],
        ),
        (
            "a good run with a reason",
            "drives-healthy",
            vec![set("/backups/0/last_run/reason", json!("no_space"))],
        ),
        (
            "an unreadable run with a reason",
            "drives-last-run-unknown",
            vec![set("/backups/0/last_run/reason", json!("other"))],
        ),
        (
            "a failed run without a reason",
            "drives-failed",
            vec![set("/backups/0/last_run/reason", Value::Null)],
        ),
        (
            "warnings without a reason",
            "drives-incomplete",
            vec![set("/backups/0/last_run/reason", Value::Null)],
        ),
        (
            "a good run that is not the last good copy",
            "drives-healthy",
            vec![good_at("2026-05-30T01:00:00Z")],
        ),
        (
            "warnings that are not the last good copy",
            "drives-incomplete",
            vec![good_at("2026-05-30T01:00:00Z")],
        ),
        (
            "a failing drive offered",
            "drives-failing",
            vec![set("/backups/0/backup_blocked", Value::Null)],
        ),
        (
            "an unplugged drive offered",
            "drives-not-connected",
            vec![set("/backups/0/backup_blocked", Value::Null)],
        ),
        (
            "a drive not set up offered",
            "drives-not-set-up",
            vec![set("/backups/0/backup_blocked", Value::Null)],
        ),
        (
            "a second copy offered during a copy",
            "drives-copying",
            vec![set("/backups/1/backup_blocked", Value::Null)],
        ),
        (
            "a second drive blocked for a check during a copy",
            "drives-copying",
            vec![set(
                "/backups/1/backup_blocked",
                json!("read_check_running"),
            )],
        ),
        ("a full drive offered", "drives-healthy", vec![full()]),
        (
            "a full drive blocked only for a moment",
            "drives-healthy",
            vec![full(), blocked("too_soon")],
        ),
        (
            "a drive with room blocked as full",
            "drives-healthy",
            vec![blocked("no_space")],
        ),
        (
            "a healthy drive blocked as failing",
            "drives-healthy",
            vec![blocked("failing")],
        ),
        (
            "a healthy drive blocked as unplugged",
            "drives-healthy",
            vec![blocked("not_connected")],
        ),
        (
            "a healthy drive blocked as not set up",
            "drives-healthy",
            vec![blocked("not_set_up")],
        ),
        (
            "an unplugged drive blocked for a copy",
            "drives-not-connected",
            vec![blocked("copy_running")],
        ),
        (
            "an unplugged drive blocked as not set up",
            "drives-not-connected",
            vec![blocked("not_set_up")],
        ),
        (
            "a drive not set up blocked as unplugged",
            "drives-not-set-up",
            vec![blocked("not_connected")],
        ),
        (
            "a failing drive blocked for a copy",
            "drives-failing",
            vec![blocked("copy_running")],
        ),
    ];
    // All of them, so that a failure names every case that got through.
    let taken: Vec<&str> = cases
        .into_iter()
        .filter(|(_, name, changes)| {
            let body = changed(body_of(name), changes);
            drives(&body).err() != Some(ApiError::Unexpected)
        })
        .map(|(what, ..)| what)
        .collect();
    assert!(taken.is_empty(), "not refused: {taken:#?}");
}

/// Every value of `backup_blocked` on a connected drive that no copy runs on,
/// by how much of it is free.
#[test]
fn a_block_the_facts_allow_is_taken_and_no_other() {
    let space = |used: u64, total: u64| json!({ "used_bytes": used, "total_bytes": total });
    let every = [
        Value::Null,
        json!("not_set_up"),
        json!("not_connected"),
        json!("failing"),
        json!("copy_running"),
        json!("read_check_running"),
        json!("no_space"),
        json!("too_soon"),
    ];
    let room = [
        Value::Null,
        json!("copy_running"),
        json!("read_check_running"),
        json!("too_soon"),
    ];
    let full = [
        json!("copy_running"),
        json!("read_check_running"),
        json!("no_space"),
    ];
    // All of them, so that a failure names every pair that went wrong.
    let mut wrong = Vec::new();
    for (free, allowed) in [
        // Unread space doesn't show a full drive.
        (Value::Null, &room[..]),
        // 1% free is not under it.
        (space(990, 1000), &room[..]),
        (space(991, 1000), &full[..]),
        (space(1000, 1000), &full[..]),
        // More used than there is.
        (space(1001, 1000), &full[..]),
        (space(1, 0), &full[..]),
        (space(0, 0), &room[..]),
        // Sizes that a narrower sum would overflow on.
        (space(0, u64::MAX), &room[..]),
        (space(u64::MAX, u64::MAX), &full[..]),
    ] {
        for why in &every {
            let changes = [
                ("/backups/0/space", Some(free.clone())),
                ("/backups/0/backup_blocked", Some(why.clone())),
            ];
            let body = changed(body_of("drives-healthy"), &changes);
            if drives(&body).is_ok() != allowed.contains(why) {
                wrong.push(format!("{free} {why}"));
            }
        }
    }
    assert!(wrong.is_empty(), "wrongly taken or refused: {wrong:#?}");
}

/// A drive with every cause at once, from which one cause goes at a time, so
/// that each state is seen to come before the next.
#[test]
fn the_first_state_that_applies_is_the_one_taken() {
    let old = "2026-05-01T04:00:00Z";
    let recent = "2026-05-30T04:00:00Z";
    let ran = |result: &str, reason: Value, at: &str| json!({ "result": result, "reason": reason, "started_at": null, "finished_at": at });
    let warned = |at| {
        ran(
            "completed_with_warnings",
            json!("some_files_unreadable"),
            at,
        )
    };
    let copy = json!({ "started_at": null, "progress_percent": null });
    // A drive on its own, as the answer states it, and whether it is taken.
    let is_taken = |drive: &Value, state: &str, blocked: Value| {
        let mut drive = drive.clone();
        drive["state"] = json!(state);
        drive["backup_blocked"] = blocked;
        let alone = [("/backups", Some(json!([drive])))];
        drives(&changed(body_of("drives-healthy"), &alone)).is_ok()
    };
    let healthy_drive = body_of("drives-healthy")["backups"][0].clone();

    let mut drive = healthy_drive.clone();
    drive["connection"] = json!("not_connected");
    drive["hardware"]["health"] = json!("failing");
    drive["read_check"]["result"] = json!("errors_found");
    drive["copy"] = copy.clone();
    drive["last_run"] = ran("failed", json!("other"), old);
    drive["last_good_at"] = json!(old);

    let mut unprepared = drive.clone();
    unprepared["connection"] = json!("not_set_up");
    assert!(is_taken(&unprepared, "not_set_up", json!("not_set_up")));

    // What each step takes away, and the state and block that are left.
    let steps = [
        ("not_connected", json!("not_connected"), vec![]),
        (
            "failing",
            json!("failing"),
            vec![("/connection", json!("connected"))],
        ),
        (
            "read_errors",
            json!("copy_running"),
            vec![("/hardware/health", json!("unknown"))],
        ),
        (
            "copying",
            json!("copy_running"),
            vec![("/read_check/result", json!("passed"))],
        ),
        ("failed", Value::Null, vec![("/copy", Value::Null)]),
        ("overdue", Value::Null, vec![("/last_run", warned(old))]),
        (
            "incomplete",
            Value::Null,
            vec![
                ("/last_good_at", json!(recent)),
                ("/last_run", warned(recent)),
            ],
        ),
        (
            "unknown",
            Value::Null,
            vec![("/last_run", ran("completed", Value::Null, recent))],
        ),
        (
            "healthy",
            Value::Null,
            vec![("/hardware/health", json!("passed"))],
        ),
    ];
    // All of them, so that a failure names every step that went wrong.
    let mut refused = Vec::new();
    for (state, blocked, changes) in steps {
        for (pointer, value) in changes {
            *drive.pointer_mut(pointer).unwrap() = value;
        }
        if !is_taken(&drive, state, blocked) {
            refused.push(state);
        }
    }
    assert!(refused.is_empty(), "not the state taken: {refused:?}");

    // The first copy ever runs before there is a good one.
    let mut first = healthy_drive;
    first["copy"] = copy;
    first["last_run"] = Value::Null;
    first["last_good_at"] = Value::Null;
    assert!(is_taken(&first, "copying", json!("copy_running")));
}

#[test]
fn a_copy_exactly_36_hours_old_is_not_overdue() {
    let body = changed(
        body_of("drives-healthy"),
        &[
            ("/backups/0/last_run", Some(Value::Null)),
            (
                "/backups/0/last_good_at",
                Some(json!("2026-05-29T04:30:00Z")),
            ),
        ],
    );
    assert_eq!(drives(&body).unwrap().backups[0].state, State::Healthy);
}

#[test]
fn an_error_counts_only_with_its_own_status_and_shape() {
    let good = healthy();
    let error = |code: &str, blocked: Value| {
        json!({ "schema_version": 1, "error": { "code": code, "blocked": blocked } }).to_string()
    };
    let with_words = json!({
        "schema_version": 1,
        "error": { "code": "unauthorized", "blocked": null, "message": "made up" },
    });
    for (status, body) in [
        (201, good.clone()),
        (302, good.clone()),
        (401, good.clone()),
        (500, good.clone()),
        (200, error("unauthorized", Value::Null)),
        (401, error("unavailable", Value::Null)),
        (500, error("unauthorized", Value::Null)),
        (503, error("not_found", Value::Null)),
        (401, error("unauthorized", json!("too_soon"))),
        (401, with_words.to_string()),
        // Errors that no read can get.
        (400, error("bad_request", Value::Null)),
        (405, error("method_not_allowed", Value::Null)),
        (409, error("backup_blocked", json!("too_soon"))),
        (409, error("confirmation_invalid", Value::Null)),
    ] {
        let read: Result<Drives, _> = answers::read(status, body.as_bytes());
        assert_eq!(read.err(), Some(ApiError::Unexpected), "{status} {body}");
    }
}

#[test]
fn html_in_a_text_stays_plain_text() {
    let html = r#"<img src=x onerror="alert(1)">&amp;"#;
    let body = changed(
        body_of("drives-healthy"),
        &[("/main/name", Some(json!(html)))],
    );
    let read = drives_from(answer(200, &body)).unwrap();
    assert_eq!(read.data.main.name.as_str(), html);
}

// --- The request

#[test]
fn a_wrong_token_is_refused_and_no_error_repeats_it() {
    let stand = stand(|head| {
        if head.contains(&format!("Bearer {TOKEN}\r\n")) {
            return answer(200, &healthy());
        }
        answer(401, &body_of("unauthorized").to_string())
    });
    let (_home, files) = connected(&stand.address, Some("made-up-wrong-token"));
    let error = Api::over(&files, plain()).unwrap().drives().unwrap_err();
    assert_eq!(error, ApiError::TokenRefused);

    // A server that sends back what it got.
    let page = format!("<html>{TOKEN} {}</html>", stand.address);
    let echoed = drives_from(answer(500, &page)).unwrap_err();
    assert_eq!(echoed, ApiError::Unexpected);
    let words = format!("{error} {error:?} {echoed} {echoed:?}");
    for private in [TOKEN, "made-up-wrong-token", "127.0.0.1", "<html>"] {
        assert!(!words.contains(private), "{private} in {words}");
    }
}

#[test]
fn a_token_with_a_quote_and_a_backslash_arrives_as_saved() {
    let token = r#"made"up\n\token"#;
    let stand = stand(|_| answer(200, &healthy()));
    let (_home, files) = connected(&stand.address, Some(token));
    Api::over(&files, plain()).unwrap().drives().unwrap();
    let head = stand.requests().remove(0);
    let header = format!("\r\nAuthorization: Bearer {token}\r\n");
    assert!(head.contains(&header), "{head}");
}

#[test]
fn an_address_with_a_quote_and_a_backslash_arrives_as_written() {
    let stand = stand(|_| answer(200, "{}"));
    let path = r#"/a"b\c\n"#;
    let url = format!("{}{path}", stand.address);
    plain().get(&url, TOKEN).unwrap();
    let head = stand.requests().remove(0);
    assert!(head.starts_with(&format!("GET {path} HTTP/")), "{head}");
}

#[test]
fn a_saved_address_is_asked_on_the_contracts_paths() {
    let stand = stand(|_| answer(200, &healthy()));
    // A slash after it adds none.
    drives_at(&format!("{}/", stand.address), plain()).unwrap();
    let head = stand.requests().remove(0);
    assert!(head.starts_with("GET /api/v1/drives HTTP/"), "{head}");

    // A path, only there by a hand edit, is refused with no request.
    let (home, files) = connected(&stand.address, Some(TOKEN));
    let edited = json!({ "address": format!("{}/hub/", stand.address), "token": TOKEN });
    home.put("connection.json", &edited.to_string());
    let refused = Api::over(&files, plain()).err();
    assert_eq!(refused, Some(ApiError::Hub(HubError::BadServerAddress)));
    assert_eq!(stand.requests().len(), 1);
}

#[test]
fn a_server_that_never_answers_times_out() {
    let mut held = Vec::new();
    let stand = serve(move |_, stream| held.push(stream));
    let mut curl = plain();
    curl.limit = Duration::from_millis(500);
    let asked = Instant::now();
    let read = drives_at(&stand.address, curl);
    assert_eq!(read.err(), Some(ApiError::TimedOut));
    assert!(asked.elapsed() < Duration::from_secs(4));
}

#[test]
fn a_program_that_outstays_the_limit_is_stopped_and_reaped() {
    let (home, files) = connected("https://hub.example.invalid", Some(TOKEN));
    let record = home.0.root.join("pid");
    home.0.adopt(&record);
    let threads = home.0.root.join("pid.threads");
    home.0.adopt(&threads);
    // It also lists Rook's threads while it runs.
    let stand_in = r#"echo $$ > "$0"; /usr/bin/sleep 0.2
        /usr/bin/cat /proc/$PPID/task/*/comm > "$0.threads"; exec /usr/bin/sleep 30"#;
    let mut curl = script(stand_in, &record);
    curl.limit = Duration::from_secs(2);
    let asked = Instant::now();
    let read = Api::over(&files, curl).unwrap().drives();
    assert_eq!(read.err(), Some(ApiError::TimedOut));
    assert!(asked.elapsed() < Duration::from_secs(10));
    // A child that was stopped but not reaped would still be listed.
    let pid = fs::read_to_string(&record).unwrap();
    assert!(!Path::new("/proc").join(pid.trim()).exists(), "{pid}");

    // The thread that read it was there, and ends once it is stopped.
    let reader = format!("curl-{}", pid.trim());
    let listed = fs::read_to_string(&threads).unwrap();
    assert!(listed.lines().any(|name| name == reader), "{listed}");
    let is_reading = || {
        let mut tasks = fs::read_dir("/proc/self/task").unwrap().flatten();
        tasks.any(|task| {
            fs::read_to_string(task.path().join("comm")).is_ok_and(|name| name.trim() == reader)
        })
    };
    let stopped = Instant::now();
    while is_reading() && stopped.elapsed() < Duration::from_secs(2) {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!is_reading());
}

#[test]
fn the_token_and_address_go_in_on_input_alone() {
    let (home, files) = connected("https://hub.example.invalid", Some(TOKEN));
    let record = home.0.root.join("curl");
    let file = |end: &str| home.0.root.join(format!("curl.{end}"));
    for end in ["args", "env", "input"] {
        home.0.adopt(&file(end));
    }
    let stand_in =
        r#"printf '%s\n' "$@" > "$0.args"; /usr/bin/env > "$0.env"; /usr/bin/cat > "$0.input""#;
    let read = Api::over(&files, script(stand_in, &record))
        .unwrap()
        .drives();
    assert_eq!(read.err(), Some(ApiError::Unexpected));
    let written = |end: &str| fs::read_to_string(file(end)).unwrap();

    // All of the shipped arguments: `-q` first, https only, and neither a
    // redirect nor an unchecked certificate allowed.
    assert_eq!(
        written("args"),
        "-q\n--silent\n--globoff\n--noproxy\n*\n--proto\n=https\n--max-time\n5\n\
         --write-out\n\n%{http_code}\n--config\n-\n"
    );
    assert_eq!(
        written("input"),
        format!(
            "url = \"https://hub.example.invalid/api/v1/drives\"\n\
             header = \"Authorization: Bearer {TOKEN}\"\n"
        )
    );
    // Only what the shell itself sets: nothing of Rook's environment.
    for line in written("env").lines() {
        let name = line.split('=').next().unwrap();
        assert!(["PWD", "OLDPWD", "SHLVL", "_"].contains(&name), "{line}");
    }
}

#[test]
fn a_curlrc_and_proxy_settings_change_nothing() {
    let server = stand(|_| answer(200, &healthy()));
    let proxy = stand(|_| answer(200, &healthy()));
    let home = Home::new();
    let folder = home.0.root.clone();
    home.0
        .file(&folder.join(".curlrc"), "header = \"X-Curlrc: read\"\n");
    let mut curl = plain();
    for name in ["HOME", "CURL_HOME"] {
        curl.seam.env.push((name, folder.clone().into()));
    }
    for name in ["http_proxy", "https_proxy", "ALL_PROXY", "all_proxy"] {
        curl.seam.env.push((name, proxy.address.clone().into()));
    }
    drives_at(&server.address, curl).unwrap();
    let head = server.requests().remove(0);
    assert!(!head.contains("X-Curlrc"), "{head}");
    assert!(proxy.requests().is_empty());
}

#[test]
fn a_redirect_is_not_followed() {
    let second = stand(|_| answer(200, &healthy()));
    let location = format!("{}/api/v1/drives", second.address);
    let first = stand(move |_| {
        format!(
            "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\
             Connection: close\r\n\r\n"
        )
        .into_bytes()
    });
    let read = drives_at(&first.address, plain());
    assert_eq!(read.err(), Some(ApiError::Unexpected));
    assert_eq!(first.requests().len(), 1);
    assert!(second.requests().is_empty());
}

#[test]
fn an_answer_cut_short_is_refused() {
    let body = healthy();
    let length = body.len() + 10;
    let size = format!("{:x}", body.len() + 10);
    for response in [
        // Whole JSON, but less than it said it would send.
        format!("HTTP/1.1 200 X\r\nContent-Length: {length}\r\n\r\n{body}"),
        format!("HTTP/1.1 200 X\r\nTransfer-Encoding: chunked\r\n\r\n{size}\r\n{body}"),
        format!(
            "HTTP/1.1 200 X\r\nConnection: close\r\n\r\n{}",
            &body[..100]
        ),
        String::new(),
    ] {
        let read = drives_from(response.clone().into_bytes());
        let error = read.err();
        // Hanging up without a word is the same as not being reached.
        let expected = if response.is_empty() {
            ApiError::Unreachable
        } else {
            ApiError::Unexpected
        };
        assert_eq!(error, Some(expected), "{response}");
    }
}

#[test]
fn an_answer_over_256_kib_is_refused_even_without_a_length() {
    let padded = |size: usize| {
        let mut body = healthy();
        body.push_str(&" ".repeat(size - body.len()));
        unsized_answer(&body)
    };
    assert_eq!(MAX_BODY, 256 * 1024);
    drives_from(padded(MAX_BODY)).unwrap();
    let over = drives_from(padded(MAX_BODY + 1));
    assert_eq!(over.err(), Some(ApiError::Unexpected));
}

#[test]
fn an_endless_answer_is_not_waited_for() {
    let endless = serve(|_, mut stream| {
        let _ = stream.write_all(&unsized_answer(""));
        while stream.write_all(&[b' '; 8192]).is_ok() {}
    });
    let asked = Instant::now();
    let read = drives_at(&endless.address, plain());
    assert_eq!(read.err(), Some(ApiError::Unexpected));
    assert!(asked.elapsed() < Duration::from_secs(4));
}

#[test]
fn an_http_address_gets_no_request() {
    let stand = stand(|_| answer(200, &healthy()));
    let (_home, files) = connected(&stand.address, Some(TOKEN));
    assert_eq!(Api::new(&files).err(), Some(ApiError::NotHttps));
    assert!(ApiError::NotHttps.to_string().contains("https://"));
    // curl is told the same, should an address ever get that far.
    assert_eq!(SHIPPED.scheme(), "https");
    let url = format!("{}/api/v1/drives", stand.address);
    assert_eq!(SHIPPED.get(&url, TOKEN).err(), Some(ApiError::Unexpected));
    assert!(stand.requests().is_empty());
}

#[test]
fn nothing_is_sent_while_off_or_without_a_token() {
    let stand = stand(|_| answer(200, &healthy()));
    let off = Some(ApiError::Hub(HubError::NotConnected));
    let (_home, files) = connected(&stand.address, Some(TOKEN));
    files.disconnect().unwrap();
    assert_eq!(Api::over(&files, plain()).err(), off);
    assert_eq!(Api::new(&files).err(), off);

    let (_home, files) = connected(&stand.address, None);
    let refused = Api::over(&files, plain()).err();
    assert_eq!(refused, Some(ApiError::NoToken));
    assert!(stand.requests().is_empty());
}

#[test]
fn curl_may_write_no_core_dump() {
    let (home, files) = connected("https://hub.example.invalid", Some(TOKEN));
    let record = home.0.root.join("limits");
    home.0.adopt(&record);
    let stand_in = r#"/usr/bin/cat /proc/$$/limits > "$0""#;
    let read = Api::over(&files, script(stand_in, &record))
        .unwrap()
        .drives();
    assert_eq!(read.err(), Some(ApiError::Unexpected));
    let limits = fs::read_to_string(&record).unwrap();
    let core = limits
        .lines()
        .find_map(|line| line.strip_prefix("Max core file size"))
        .unwrap();
    // The soft limit and the hard one.
    let both: Vec<&str> = core.split_whitespace().take(2).collect();
    assert_eq!(both, ["0", "0"], "{limits}");
}

/// One read of the drives, during which `meanwhile` changes the saved
/// connection, after the server has the request.
fn read_while(response: Vec<u8>, meanwhile: impl Fn(&Files) + Send + 'static) -> Option<ApiError> {
    let home = Home::new();
    let files = Files::find(home.0.var(&[])).unwrap();
    let theirs = Files::find(home.0.var(&[])).unwrap();
    let stand = stand(move |_| {
        meanwhile(&theirs);
        response.clone()
    });
    files.connect(&stand.address, Some(TOKEN.into())).unwrap();
    Api::over(&files, plain()).unwrap().drives().err()
}

#[test]
fn an_answer_is_refused_once_the_connection_has_changed() {
    let good = || answer(200, &healthy());
    assert_eq!(read_while(good(), |_| {}), None);

    let gone = Some(ApiError::Hub(HubError::NotConnected));
    let disconnect = |files: &Files| files.disconnect().unwrap();
    assert_eq!(read_while(good(), disconnect), gone);
    // Also when the request itself failed.
    assert_eq!(read_while(answer(500, ""), disconnect), gone);

    for (server, token) in [
        (None, Some("made-up-other-token")),
        (None, None),
        (Some("https://other.example.invalid"), Some(TOKEN)),
    ] {
        let read = read_while(good(), move |files| {
            let same = || files.connection().unwrap().server.to_string();
            let address = server.map_or_else(same, String::from);
            files.connect(&address, token.map(String::from)).unwrap();
        });
        assert_eq!(read, Some(ApiError::Changed), "{server:?} {token:?}");
    }
}

#[test]
fn nothing_is_sent_once_the_connection_has_changed() {
    let stand = stand(|_| answer(200, &healthy()));
    let (_home, files) = connected(&stand.address, Some(TOKEN));
    let api = Api::over(&files, plain()).unwrap();
    files.disconnect().unwrap();
    let gone = ApiError::Hub(HubError::NotConnected);
    assert_eq!(api.drives().err(), Some(gone));
    assert_eq!(stand.requests(), Vec::<String>::new());
}

/// A server answer with every figure unread.
const NO_FIGURES: &str = concat!(
    r#"{"schema_version":1,"checked_at":"2026-05-30T16:30:00Z","#,
    r#""uptime_seconds":null,"cpu_percent":null,"memory":null,"disk":null,"gpu":null}"#
);

#[test]
fn the_server_and_apps_come_from_one_connection() {
    let apps = r#"{"schema_version":1,"checked_at":"2026-05-30T16:30:00Z","apps":[]}"#;
    let stand = stand(|head| {
        if head.starts_with("GET /api/v1/server") {
            answer(200, NO_FIGURES)
        } else {
            answer(200, apps)
        }
    });
    let (_home, files) = connected(&stand.address, Some(TOKEN));
    let (facts, list) = Api::over(&files, plain())
        .unwrap()
        .server_and_apps()
        .unwrap();
    assert_eq!(facts.data.checked_at.seconds(), 1_780_158_600);
    assert!(list.data.apps.is_empty());
    assert_eq!(stand.requests().len(), 2);
}

#[test]
fn a_disconnect_between_the_two_server_reads_throws_both_away() {
    let home = Home::new();
    let files = Files::find(home.0.var(&[])).unwrap();
    let theirs = Files::find(home.0.var(&[])).unwrap();
    let stand = serve(move |head, mut stream| {
        if head.starts_with("GET /api/v1/server") {
            theirs.disconnect().unwrap();
            let _ = stream.write_all(&answer(200, NO_FIGURES));
        }
    });
    files.connect(&stand.address, Some(TOKEN.into())).unwrap();
    let error = Api::over(&files, plain()).unwrap().server_and_apps().err();
    assert_eq!(error, Some(ApiError::Hub(HubError::NotConnected)));
    assert_eq!(stand.requests().len(), 1);
}

#[test]
fn a_server_that_is_not_there_and_a_missing_curl_are_told_apart() {
    // A port that was just given up, so nothing listens on it.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let read = drives_at(&address, plain());
    assert_eq!(read.err(), Some(ApiError::Unreachable));

    let mut curl = plain();
    curl.program = "/nonexistent/curl";
    assert_eq!(drives_at(&address, curl).err(), Some(ApiError::NoCurl));
}

#[test]
fn each_way_curl_fails_has_its_meaning() {
    for (code, error) in [
        (Some(6), ApiError::Unreachable),
        (Some(7), ApiError::Unreachable),
        (Some(28), ApiError::TimedOut),
        (Some(35), ApiError::Unreachable),
        (Some(52), ApiError::Unreachable),
        (Some(60), ApiError::Certificate),
        // Cut short.
        (Some(18), ApiError::Unexpected),
        (None, ApiError::Unexpected),
    ] {
        assert_eq!(failure(code), error, "{code:?}");
    }
}

#[test]
fn a_reading_ages_from_when_it_came() {
    let reading = drives_from(answer(200, &healthy())).unwrap();
    let pause = Duration::from_millis(50);
    thread::sleep(pause);
    let age = reading.age();
    assert!(age >= pause && age < Duration::from_secs(30), "{age:?}");
}
