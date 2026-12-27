//! Tests for Back up now: the commands as the window calls them, against the
//! samples served by a stand-in on loopback. Only inside the wall.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tauri::WebviewWindow;
use tauri::test::MockRuntime;

use super::super::super::api::curl::Curl;
use super::super::super::api::tests::{Stand, answer, body_of, plain, script, stand};
use super::super::super::config::Files;
use super::super::super::config::tests::{Home, TOKEN};
use super::super::tests::app_with;
use super::*;
use crate::confirm::Confirmations;
use crate::tests::call;

/// The made-up confirmation of the samples.
const CODE: &str = "made-up-confirmation-000000000000";

fn sample(name: &str, status: u16) -> Vec<u8> {
    answer(status, &body_of(name).to_string())
}

/// What the stand-in answers to the asking step, and to the confirming one.
#[derive(Clone)]
struct Replies {
    ask: Vec<u8>,
    confirm: Vec<u8>,
}

fn started() -> Replies {
    Replies {
        ask: sample("backup-ask", 200),
        confirm: sample("backup-confirm", 202),
    }
}

/// Rook connected to a stand-in that gives `replies`.
struct Rook {
    home: Home,
    stand: Stand,
    replies: Arc<Mutex<Replies>>,
    window: WebviewWindow<MockRuntime>,
    _app: tauri::App<MockRuntime>,
}

fn server(replies: Replies) -> (Stand, Arc<Mutex<Replies>>) {
    let replies = Arc::new(Mutex::new(replies));
    let now = Arc::clone(&replies);
    let stand = stand(move |request| {
        let replies = now.lock().unwrap();
        match request.contains("\"confirmation\"") {
            true => replies.confirm.clone(),
            false => replies.ask.clone(),
        }
    });
    (stand, replies)
}

fn rook(replies: Replies) -> Rook {
    rook_with(replies, |_| {})
}

/// `set` changes the hub before Rook takes it.
fn rook_with(replies: Replies, set: impl FnOnce(&mut Hub)) -> Rook {
    let home = Home::new();
    let mut hub = Hub::new(home.0.var(&[]));
    hub.curl = plain;
    set(&mut hub);
    let (app, window) = app_with(&home, hub);
    let (stand, replies) = server(replies);
    let connect = json!({ "address": stand.address, "token": TOKEN });
    assert_eq!(call(&window, "hub_connect", connect), Ok(Value::Null));
    Rook {
        home,
        stand,
        replies,
        window,
        _app: app,
    }
}

impl Rook {
    fn ask(&self, drive: &str) -> Result<Value, Value> {
        call(&self.window, "hub_ask_backup", json!({ "drive": drive }))
    }

    /// The token of a fresh question about Backup A.
    fn token(&self) -> Value {
        self.ask("backup-a").unwrap()["token"].clone()
    }

    fn yes(&self, drive: &str, token: &Value) -> Result<Value, Value> {
        let arguments = json!({ "drive": drive, "confirmation": token });
        call(&self.window, "hub_back_up", arguments)
    }

    /// How many confirming requests arrived.
    fn sent(&self) -> usize {
        let is_yes = |request: &String| request.contains("\"confirmation\"");
        self.stand
            .requests()
            .iter()
            .filter(|one| is_yes(one))
            .count()
    }
}

fn body(request: &str) -> Value {
    serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap()
}

#[test]
fn asking_starts_nothing_and_a_yes_sends_the_confirmation_once() {
    let rook = rook(started());
    let question = rook.ask("backup-a").unwrap();
    assert_eq!(question["kind"], "question");
    assert_eq!(question["name"], "Backup A");
    assert_eq!(question["last_good_at"], "2026-05-30T02:30:00Z");
    assert!(!question.to_string().contains(CODE), "{question}");
    assert_eq!(rook.stand.requests().len(), 1);

    let done = rook.yes("backup-a", &question["token"]);
    let requested = json!({ "kind": "started", "requested_at": "2026-05-30T16:30:30Z" });
    assert_eq!(done, Ok(requested));
    let requests = rook.stand.requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        let line = "POST /api/v1/drives/backup-a/backup HTTP/";
        assert!(request.starts_with(line), "{request}");
        let signed_in = format!("\r\nAuthorization: Bearer {TOKEN}\r\n");
        assert!(request.contains(&signed_in), "{request}");
        assert!(request.contains("\r\nContent-Type: application/json\r\n"));
    }
    assert_eq!(body(&requests[0]), json!({}));
    assert_eq!(body(&requests[1]), json!({ "confirmation": CODE }));

    // The token is used up: a second click sends nothing.
    let again = rook.yes("backup-a", &question["token"]);
    assert_eq!(again, Err(json!(Refused::Unknown.to_string())));
    assert_eq!(rook.stand.requests().len(), 2);
}

#[test]
fn nothing_is_sent_without_the_newest_question_for_that_drive() {
    let rook = rook(started());
    let unasked = rook.yes("backup-a", &json!("never given"));
    assert_eq!(unasked, Err(json!(Refused::Unknown.to_string())));
    assert!(rook.stand.requests().is_empty());

    let replaced = rook.token();
    let latest = rook.token();
    assert!(rook.yes("backup-a", &replaced).is_err());
    assert_eq!(rook.sent(), 0);

    // A yes for one drive is none for another.
    let other = rook.yes("backup-b", &latest);
    assert_eq!(other, Err(json!(Refused::OtherAction.to_string())));
    assert_eq!(rook.sent(), 0);

    // Another drive's question takes over what a yes sends.
    let first = rook.token();
    let mut second = body_of("backup-ask");
    second["drive"]["id"] = json!("backup-b");
    rook.replies.lock().unwrap().ask = answer(200, &second.to_string());
    assert_eq!(rook.ask("backup-b").unwrap()["kind"], "question");
    let old = rook.yes("backup-a", &first);
    assert_eq!(old, Err(json!(Refused::Unknown.to_string())));
    assert_eq!(rook.sent(), 0);
}

#[test]
fn a_yes_after_the_connection_changed_is_sent_nowhere() {
    let first = rook(started());
    let token = first.token();
    let connect = json!({ "address": first.stand.address, "token": TOKEN });
    assert_eq!(call(&first.window, "hub_connect", connect), Ok(Value::Null));
    let refused = first.yes("backup-a", &token);
    assert_eq!(refused, Err(json!(super::super::CONNECTED_SINCE)));

    // The saved connection edited by hand, which no connect counts.
    let token = first.token();
    let (other, _) = server(started());
    let files = Files::find(first.home.0.var(&[])).unwrap();
    files.connect(&other.address, Some(TOKEN.into())).unwrap();
    let refused = first.yes("backup-a", &token);
    assert_eq!(refused, Err(json!(ApiError::Changed.to_string())));
    assert!(other.requests().is_empty());
    assert_eq!(first.sent(), 0);
}

#[test]
fn a_disconnect_leaves_no_way_to_send() {
    let rook = rook(started());
    let token = rook.token();
    let question = call(&rook.window, "hub_ask_disconnect", json!({})).unwrap();
    let confirm = json!({ "confirmation": question["token"] });
    assert_eq!(
        call(&rook.window, "hub_disconnect", confirm),
        Ok(Value::Null)
    );
    let refused = rook.yes("backup-a", &token);
    assert_eq!(refused, Err(json!("No server is connected.")));
    assert_eq!(rook.sent(), 0);
}

#[test]
fn a_drive_id_that_could_leave_its_path_is_refused_before_any_request() {
    let rook = rook(started());
    for drive in ["../server", "backup-a/backup", "", "Backup"] {
        assert!(rook.ask(drive).is_err(), "{drive}");
    }
    assert!(rook.stand.requests().is_empty());
}

#[test]
fn asking_says_why_there_is_no_question() {
    let rook = rook(started());
    let reply = |response: Vec<u8>| {
        rook.replies.lock().unwrap().ask = response;
        rook.ask("backup-a")
    };
    let blocked = json!({ "kind": "blocked", "blocked": "copy_running" });
    assert_eq!(reply(sample("backup-ask-blocked", 409)), Ok(blocked));

    let mut other = body_of("backup-ask");
    other["drive"]["id"] = json!("backup-b");
    let mut short = body_of("backup-ask");
    short["confirmation"] = json!("too-short");
    let mut odd = body_of("backup-ask");
    odd["confirmation"] = json!("made up confirmation 000000000000");
    let unreadable = ApiError::Unexpected.to_string();
    for response in [
        answer(200, &other.to_string()),
        answer(200, &short.to_string()),
        answer(200, &odd.to_string()),
        sample("backup-confirm-invalid", 409),
        sample("backup-ask", 202),
    ] {
        assert_eq!(reply(response), Err(json!(unreadable)));
    }
    let token = reply(sample("unauthorized", 401));
    assert_eq!(token, Err(json!(ApiError::TokenRefused.to_string())));
    assert!(reply(Vec::new()).is_err(), "a lost answer to the question");
    assert_eq!(rook.sent(), 0);
}

#[test]
fn a_yes_says_only_what_the_answer_shows() {
    let rook = rook(started());
    let mut elsewhere = body_of("backup-confirm");
    elsewhere["drive_id"] = json!("backup-b");
    let mut newer = body_of("backup-confirm");
    newer["schema_version"] = json!(2);
    let mut no_reason = body_of("backup-confirm-blocked");
    no_reason["error"]["blocked"] = Value::Null;
    let mut reasoned = body_of("backup-confirm-invalid");
    reasoned["error"]["blocked"] = json!("failing");
    let unknown = Ok(json!({ "kind": "unknown" }));
    let cases = [
        (
            sample("backup-confirm-blocked", 409),
            Ok(json!({ "kind": "blocked", "blocked": "read_check_running" })),
        ),
        (
            sample("backup-confirm-invalid", 409),
            Ok(json!({ "kind": "not_counted" })),
        ),
        (
            sample("unauthorized", 401),
            Err(json!(ApiError::TokenRefused.to_string())),
        ),
        (
            sample("not-found", 404),
            Err(json!(ApiError::NotFound.to_string())),
        ),
        // The request may have been handed over before any of these.
        (sample("unavailable", 503), unknown.clone()),
        (Vec::new(), unknown.clone()),
        (answer(202, "not json"), unknown.clone()),
        (sample("backup-confirm", 200), unknown.clone()),
        (answer(202, &elsewhere.to_string()), unknown.clone()),
        (answer(202, &newer.to_string()), unknown.clone()),
        (answer(409, &no_reason.to_string()), unknown.clone()),
        (answer(409, &reasoned.to_string()), unknown.clone()),
    ];
    for (at, (response, expected)) in cases.into_iter().enumerate() {
        rook.replies.lock().unwrap().confirm = response;
        let token = rook.token();
        let before = rook.sent();
        assert_eq!(rook.yes("backup-a", &token), expected, "case {at}");
        // Sent once, never again by itself.
        assert_eq!(rook.sent(), before + 1, "case {at}");
    }
}

#[test]
fn a_yes_after_the_time_to_answer_sends_nothing() {
    let rook = rook_with(started(), |hub| {
        hub.confirmations = Confirmations::with_time(Duration::ZERO);
    });
    let token = rook.token();
    let late = rook.yes("backup-a", &token);
    assert_eq!(late, Ok(json!({ "kind": "too_late" })));
    assert_eq!(rook.sent(), 0);
}

static DEAD: AtomicBool = AtomicBool::new(false);

/// The stand-in's curl, until `DEAD` makes the sending thread die.
fn dying() -> Curl {
    assert!(!DEAD.load(Ordering::SeqCst), "made to die by the test");
    plain()
}

#[test]
fn a_sending_thread_that_dies_is_unknown() {
    let rook = rook_with(started(), |hub| hub.curl = dying);
    let token = rook.token();
    DEAD.store(true, Ordering::SeqCst);
    let lost = rook.yes("backup-a", &token);
    assert_eq!(lost, Ok(json!({ "kind": "unknown" })));
}

/// The step itself, for what no stand-in server can do.
fn confirm_at(
    address: &str,
    curl: Curl,
    meanwhile: impl FnOnce(&Files),
) -> Result<Confirmed, ApiError> {
    let home = Home::new();
    let files = Files::find(home.0.var(&[])).unwrap();
    files.connect(address, Some(TOKEN.into())).unwrap();
    let api = Api::over(&files, curl).unwrap();
    meanwhile(&files);
    let drive: Id = serde_json::from_value(json!("backup-a")).unwrap();
    let code: Confirmation = serde_json::from_value(json!(CODE)).unwrap();
    api.confirm_backup(&drive, &code)
}

#[test]
fn a_request_that_never_left_is_an_error_and_not_unknown() {
    let (other, _) = server(started());
    let at = other.address.clone();
    let changed = confirm_at("http://127.0.0.1:9", plain(), |files| {
        files.connect(&at, Some(TOKEN.into())).unwrap();
    });
    assert_eq!(changed, Err(ApiError::Changed));
    assert!(other.requests().is_empty());

    let missing = Curl {
        program: "/nonexistent/curl",
        ..plain()
    };
    let started = confirm_at("http://127.0.0.1:9", missing, |_| {});
    assert_eq!(started, Err(ApiError::NoCurl));

    let distrusted = script("exit 60", Path::new("/"));
    let refused = confirm_at("https://hub.example.invalid", distrusted, |_| {});
    assert_eq!(refused, Err(ApiError::Certificate));

    // Any other way curl ends may be after the server heard it.
    let timed_out = script("exit 28", Path::new("/"));
    let lost = confirm_at("https://hub.example.invalid", timed_out, |_| {});
    assert_eq!(lost, Ok(Confirmed::Unknown));
}

#[test]
fn a_connection_changed_while_the_yes_is_on_its_way_is_unknown() {
    let home = Home::new();
    let files = Files::find(home.0.var(&[])).unwrap();
    let meanwhile = files.clone();
    let stand = stand(move |_| {
        meanwhile
            .connect("http://127.0.0.1:9", Some(TOKEN.into()))
            .unwrap();
        sample("backup-confirm", 202)
    });
    files.connect(&stand.address, Some(TOKEN.into())).unwrap();
    let api = Api::over(&files, plain()).unwrap();
    let drive: Id = serde_json::from_value(json!("backup-a")).unwrap();
    let code: Confirmation = serde_json::from_value(json!(CODE)).unwrap();
    assert_eq!(api.confirm_backup(&drive, &code), Ok(Confirmed::Unknown));
    assert_eq!(stand.requests().len(), 1);

    // Nor does a card come from a connection that changed while asking.
    files.connect(&stand.address, Some(TOKEN.into())).unwrap();
    let api = Api::over(&files, plain()).unwrap();
    assert_eq!(api.ask_backup(&drive).err(), Some(ApiError::Changed));
}
