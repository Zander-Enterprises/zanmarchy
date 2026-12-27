//! Tests for the gateway client, against a stand-in on loopback and shell
//! scripts in curl's place. Never the gateway. They run inside the wall.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::client::{Answer, Client, CloudError, GATEWAY, Limits, MODEL, Request, Usage};
use super::key::{Key, Keyring};
use crate::policy::testing::Scratch;

const SECRET: &str = "made-up-gateway-key-123";
const PROMPT: &str = "made-up prompt";

fn key() -> Key {
    let scratch = Scratch::new("cloud-client-key");
    let script = format!("printf %s {SECRET}");
    let keyring = Keyring::stand_in(Duration::from_secs(5), vec!["-c".into(), script.into()]);
    keyring.key(&scratch.var(&[])).unwrap()
}

// --- The stand-in gateway

/// The head and body of each request.
pub(crate) type Seen = Arc<Mutex<Vec<(String, String)>>>;

pub(crate) struct Stand {
    pub address: String,
    pub seen: Seen,
}

pub(super) fn serve(mut handle: impl FnMut(TcpStream) + Send + 'static) -> Stand {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let seen = Seen::default();
    let record = Arc::clone(&seen);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            record.lock().unwrap().push(request_of(&stream));
            handle(stream);
        }
    });
    Stand { address, seen }
}

pub(super) fn request_of(stream: &TcpStream) -> (String, String) {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while reader.read_line(&mut head).is_ok_and(|read| read > 2) {}
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length: "))
        .map_or(0, |length| length.parse().unwrap());
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (head, String::from_utf8(body).unwrap())
}

/// A stand-in that writes `response` and hangs up.
pub(super) fn answering(response: String) -> Stand {
    serve(move |mut stream| {
        let _ = stream.write_all(response.as_bytes());
    })
}

/// A stand-in that writes `response` and then says nothing until curl is gone,
/// which it reports.
pub(super) fn holding(response: String) -> (Stand, mpsc::Receiver<()>) {
    let (gone, left) = mpsc::channel();
    let stand = serve(move |mut stream| {
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.read(&mut [0]);
        let _ = gone.send(());
    });
    (stand, left)
}

pub(super) fn whole(status: u16, body: &str) -> String {
    let length = body.len();
    format!("HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}")
}

/// A stream that ends when the stand-in hangs up.
pub(super) fn streamed(events: &str) -> String {
    format!(
        "HTTP/1.1 200 X\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{events}"
    )
}

pub(super) fn event(data: &Value) -> String {
    format!("data: {data}\n\n")
}

fn word(word: &str) -> Value {
    json!({ "id": "gen_made-up", "choices": [{ "delta": { "content": word } }], "usage": null })
}

// --- The client

pub(super) fn at(address: &str) -> Client {
    let mut client = GATEWAY;
    client.seam.address = Some(address.to_string());
    client
}

fn limited(address: &str, change: impl FnOnce(&mut Limits)) -> Client {
    let mut client = at(address);
    change(&mut client.limits);
    client
}

fn user_says() -> Vec<Value> {
    vec![json!({ "role": "user", "content": PROMPT })]
}

/// One request, and the pieces that came.
fn send(client: &Client, stream: bool) -> (Result<Answer, CloudError>, Vec<String>) {
    let mut pieces = Vec::new();
    let messages = user_says();
    let request = Request {
        messages: &messages,
        tools: &[],
        max_tokens: 100,
        stream,
    };
    let never = AtomicBool::new(false);
    let answer = client.send(&key(), &request, &never, &mut |piece| {
        pieces.push(piece.to_string());
    });
    (answer, pieces)
}

fn error_of(response: String, stream: bool) -> CloudError {
    let stand = answering(response);
    send(&at(&stand.address), stream).0.err().unwrap()
}

#[test]
fn the_body_is_exactly_the_allowed_fields_with_zero_retention() {
    let stand = answering(whole(200, "{}"));
    let messages = vec![
        json!({ "role": "system", "content": "be brief" }),
        json!({ "role": "user", "content": "@/etc/hostname \"quoted\" \\ \n\t é" }),
    ];
    let tools = vec![json!({
        "type": "function",
        "function": { "name": "read", "parameters": { "type": "object" } },
    })];
    for stream in [false, true] {
        let request = Request {
            messages: &messages,
            tools: &tools,
            max_tokens: 42,
            stream,
        };
        let never = AtomicBool::new(false);
        let _ = at(&stand.address).send(&key(), &request, &never, &mut |_| {});
        let (head, body) = stand.seen.lock().unwrap().pop().unwrap();
        let mut expected = json!({
            "model": "deepseek/deepseek-v4.1-flash-1214",
            "messages": messages,
            "tools": tools,
            "max_tokens": 42,
            "stream": stream,
            "providerOptions": { "gateway": { "zeroDataRetention": true } },
        });
        if stream {
            expected["stream_options"] = json!({ "include_usage": true });
        }
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), expected);
        assert!(
            head.starts_with("POST /v1/chat/completions HTTP/"),
            "{head}"
        );
        let signed_in = format!("\r\nAuthorization: Bearer {SECRET}\r\n");
        assert!(head.contains(&signed_in), "{head}");
        assert!(head.contains("\r\nContent-Type: application/json\r\n"));
        assert!(!head.contains("Expect:"), "{head}");
    }
    assert_eq!(MODEL, "deepseek/deepseek-v4.1-flash-1214");
}

/// curl reads the body from one line of its input, which grows with escapes.
#[test]
fn a_body_near_the_limit_arrives_whole() {
    let stand = answering(whole(200, "{}"));
    let text = "\"".repeat(1000 * 1000);
    let messages = vec![json!({ "role": "user", "content": text })];
    let request = Request {
        messages: &messages,
        tools: &[],
        max_tokens: 1,
        stream: false,
    };
    let never = AtomicBool::new(false);
    let answer = at(&stand.address).send(&key(), &request, &never, &mut |_| {});
    assert_eq!(answer.err(), None);
    let (_, body) = stand.seen.lock().unwrap().pop().unwrap();
    let sent: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sent["messages"][0]["content"], text.as_str());
}

#[test]
fn a_request_with_anything_else_is_not_sent() {
    let stand = answering(whole(200, "{}"));
    let fine = json!({ "role": "user", "content": "a" });
    let function = json!({ "name": "read" });
    let tool = json!({ "type": "function", "function": function });
    let cases = [
        (vec![], vec![], 1),
        (vec![fine.clone()], vec![], 0),
        (vec![json!("a")], vec![], 1),
        (
            vec![json!({ "role": "user", "providerOptions": {} })],
            vec![],
            1,
        ),
        (vec![fine.clone()], vec![json!({ "type": "function" })], 1),
        (
            vec![fine.clone()],
            vec![json!({ "type": "web_search", "function": function })],
            1,
        ),
        (
            vec![fine.clone()],
            vec![json!({ "type": "function", "function": function, "x": 1 })],
            1,
        ),
        (
            vec![fine.clone()],
            vec![json!({ "type": "function", "function": { "x": 1 } })],
            1,
        ),
    ];
    let never = AtomicBool::new(false);
    let send = |messages: &[Value], tools: &[Value], max_tokens| {
        let request = Request {
            messages,
            tools,
            max_tokens,
            stream: false,
        };
        let client = at(&stand.address);
        client.send(&key(), &request, &never, &mut |_| {}).err()
    };
    for (messages, tools, max_tokens) in cases {
        let refused = send(&messages, &tools, max_tokens);
        assert_eq!(
            refused,
            Some(CloudError::BadRequest),
            "{messages:?} {tools:?}"
        );
    }
    let huge = json!({ "role": "user", "content": "a".repeat(2 * 1024 * 1024) });
    assert_eq!(send(&[huge], &[], 1), Some(CloudError::RequestTooLarge));
    assert!(stand.seen.lock().unwrap().is_empty());
    // The same parts, rightly put, are sent.
    assert_eq!(send(&[fine], &[tool], 1), None);
    assert_eq!(stand.seen.lock().unwrap().len(), 1);
}

#[test]
fn reasoning_goes_back_only_as_text_beside_tool_calls() {
    let stand = answering(whole(200, "{}"));
    let calls = json!([{ "id": "1", "type": "function", "function": { "name": "read" } }]);
    let turn = |role: &str, calls: Value, reasoning: Value| json!({ "role": role, "content": null, "tool_calls": calls, "reasoning": reasoning });
    let send = |message: &Value| {
        let request = Request {
            messages: std::slice::from_ref(message),
            tools: &[],
            max_tokens: 1,
            stream: false,
        };
        let never = AtomicBool::new(false);
        let client = at(&stand.address);
        client.send(&key(), &request, &never, &mut |_| {}).err()
    };
    for message in [
        turn("user", calls.clone(), json!("thought")),
        turn("assistant", Value::Null, json!("thought")),
        turn("assistant", calls.clone(), json!({ "text": "thought" })),
        json!({ "role": "assistant", "content": "a", "reasoning": "thought" }),
        // OpenCode's name is not the gateway's.
        json!({ "role": "assistant", "tool_calls": [], "reasoning_content": "thought" }),
    ] {
        assert_eq!(send(&message), Some(CloudError::BadRequest), "{message}");
    }
    let huge = turn(
        "assistant",
        calls.clone(),
        json!("a".repeat(2 * 1024 * 1024)),
    );
    assert_eq!(send(&huge), Some(CloudError::RequestTooLarge));
    assert!(stand.seen.lock().unwrap().is_empty());

    let message = turn("assistant", calls, json!("thought"));
    assert_eq!(send(&message), None);
    let (_, body) = stand.seen.lock().unwrap().pop().unwrap();
    let sent: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sent["messages"][0], message);
}

#[test]
fn a_stream_without_usage_is_a_whole_answer() {
    let events = format!("{}data: [DONE]\n\n", event(&word("a")));
    let stand = answering(streamed(&events));
    let (answer, pieces) = send(&at(&stand.address), true);
    assert_eq!(answer.unwrap().usage, None);
    assert_eq!(pieces.len(), 1);
}

#[test]
fn a_refusal_gives_one_request_and_a_fixed_text() {
    let cases = [
        (
            400,
            "no_zdr_providers_available",
            CloudError::NoZeroRetention,
        ),
        (400, "permission_denied", CloudError::Refused),
        (403, "permission_denied", CloudError::NotEligible),
        (403, "no_zdr_providers_available", CloudError::Refused),
        (402, "quota_for_entity_exceeded", CloudError::BudgetSpent),
        (402, "insufficient_funds", CloudError::NoCredit),
        (400, "insufficient_funds", CloudError::Refused),
        (402, "other", CloudError::Refused),
        (401, "other", CloudError::KeyRefused),
        (429, "other", CloudError::Limited),
        (500, "other", CloudError::Unavailable),
        (599, "other", CloudError::Unavailable),
        (302, "other", CloudError::Refused),
        (201, "other", CloudError::Refused),
    ];
    for (status, kind, expected) in cases {
        // The gateway repeats the key and the prompt.
        let body = json!({ "error": { "type": kind, "message": format!("{SECRET} {PROMPT}") } });
        for stream in [false, true] {
            let stand = answering(whole(status, &body.to_string()));
            let (answer, pieces) = send(&at(&stand.address), stream);
            let error = answer.err().unwrap();
            assert_eq!(error, expected, "{status} {kind}");
            let said = format!("{error:?} {error}");
            assert!(!said.contains(SECRET) && !said.contains(PROMPT), "{said}");
            assert!(pieces.is_empty());
            assert_eq!(stand.seen.lock().unwrap().len(), 1, "{status} {kind}");
        }
    }
}

#[test]
fn a_redirect_is_not_followed() {
    let second = answering(whole(200, "{}"));
    let location = format!("{}/v1/chat/completions", second.address);
    let first = answering(format!(
        "HTTP/1.1 307 X\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    ));
    let (answer, _) = send(&at(&first.address), false);
    assert_eq!(answer.err(), Some(CloudError::Refused));
    assert!(second.seen.lock().unwrap().is_empty());
}

#[test]
fn a_stream_comes_piece_by_piece_with_its_number_and_usage() {
    let used = json!({
        "id": "gen_made-up",
        "choices": [],
        "usage": { "prompt_tokens": 7, "completion_tokens": 2 },
    });
    let events = format!(
        ": keep-alive\n\n{}{}{}data: [DONE]\n\n",
        event(&word("a")),
        event(&word("b")),
        event(&used)
    );
    let stand = answering(streamed(&events));
    let (answer, pieces) = send(&at(&stand.address), true);
    let answer = answer.unwrap();
    assert_eq!(answer.id.as_deref(), Some("gen_made-up"));
    let usage = Usage {
        prompt_tokens: 7,
        completion_tokens: 2,
    };
    assert_eq!(answer.usage, Some(usage));
    assert!(answer.whole.is_none());
    let sent = [word("a"), word("b"), used].map(|data| data.to_string());
    assert_eq!(pieces, sent);
}

#[test]
fn the_first_piece_is_passed_on_before_the_answer_ends() {
    let (stand, _left) = holding(streamed(&event(&word("a"))));
    let stop = AtomicBool::new(false);
    let messages = user_says();
    let request = Request {
        messages: &messages,
        tools: &[],
        max_tokens: 1,
        stream: true,
    };
    let mut pieces = 0;
    let answer = at(&stand.address).send(&key(), &request, &stop, &mut |_| {
        pieces += 1;
        stop.store(true, Ordering::SeqCst);
    });
    assert_eq!(answer.err(), Some(CloudError::Stopped));
    assert_eq!(pieces, 1);
}

#[test]
fn usage_and_number_that_did_not_come_are_missing_not_zero() {
    let half = json!({ "usage": { "prompt_tokens": 7 }, "id": "a b" });
    let long = json!({ "id": "a".repeat(201) });
    for body in [json!({}), half, long, json!({ "id": "" })] {
        let stand = answering(whole(200, &body.to_string()));
        let answer = send(&at(&stand.address), false).0.unwrap();
        assert_eq!(answer.usage, None, "{body}");
        assert_eq!(answer.id, None, "{body}");
        assert_eq!(answer.whole, Some(body));
    }
    let full = json!({ "id": "gen_1", "usage": { "prompt_tokens": 0, "completion_tokens": 3 } });
    let stand = answering(whole(200, &full.to_string()));
    let answer = send(&at(&stand.address), false).0.unwrap();
    assert_eq!(answer.id.as_deref(), Some("gen_1"));
    assert_eq!(answer.usage.unwrap().completion_tokens, 3);
}

#[test]
fn a_cut_stream_ends_cleanly() {
    let events = event(&word("a"));
    let size = events.len() + 10;
    for response in [
        streamed(&events),
        // Half a line.
        streamed(&format!("{events}data: [DO")),
        format!("HTTP/1.1 200 X\r\nTransfer-Encoding: chunked\r\n\r\n{size:x}\r\n{events}"),
        format!("HTTP/1.1 200 X\r\nContent-Length: {size}\r\n\r\n{events}"),
    ] {
        assert_eq!(
            error_of(response.clone(), true),
            CloudError::CutShort,
            "{response}"
        );
    }
    let short = "HTTP/1.1 200 X\r\nContent-Length: 12\r\n\r\n{}".to_string();
    assert_eq!(error_of(short, false), CloudError::CutShort);
}

#[test]
fn an_answer_that_is_none_is_refused() {
    for (response, error) in [
        (String::new(), CloudError::Unreachable),
        (
            "HTTP/1.1 200 X\r\nContent-".to_string(),
            CloudError::Unexpected,
        ),
        ("made up\r\n\r\n".to_string(), CloudError::Unexpected),
        (whole(200, "[1]"), CloudError::Unexpected),
        (whole(200, "not json"), CloudError::Unexpected),
    ] {
        assert_eq!(error_of(response.clone(), false), error, "{response}");
    }
    let failed = json!({ "error": { "message": format!("{SECRET} {PROMPT}") } });
    assert_eq!(
        error_of(whole(200, &failed.to_string()), false),
        CloudError::Failed
    );
    for (events, error) in [
        (event(&failed), CloudError::Failed),
        ("data: not json\n\n".to_string(), CloudError::Unexpected),
    ] {
        let stand = answering(streamed(&events));
        let (answer, pieces) = send(&at(&stand.address), true);
        assert_eq!(answer.err(), Some(error), "{events}");
        assert!(pieces.is_empty());
    }
}

#[test]
fn an_answer_before_the_real_one_is_passed_over() {
    let response = format!("HTTP/1.1 100 Continue\r\n\r\n{}", whole(200, "{}"));
    let stand = answering(response);
    assert!(send(&at(&stand.address), false).0.is_ok());
}

#[test]
fn an_oversized_line_and_answer_end_cleanly() {
    let long = "a".repeat(2000);
    for events in [
        // With and without its end.
        format!("data: {long}\n\n"),
        format!("data: {long}"),
    ] {
        let (stand, left) = holding(streamed(&events));
        let client = limited(&stand.address, |limits| limits.line = 1024);
        assert_eq!(send(&client, true).0.err(), Some(CloudError::TooLarge));
        left.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    let endless = serve(|mut stream| {
        let _ = stream.write_all(streamed("").as_bytes());
        while stream.write_all(b": more\n\n").is_ok() {}
    });
    let client = limited(&endless.address, |limits| limits.answer = 64 * 1024);
    assert_eq!(send(&client, true).0.err(), Some(CloudError::TooLarge));
}

#[test]
fn a_slow_server_is_not_waited_for() {
    let short = Duration::from_millis(400);
    let long = Duration::from_secs(20);
    // Silence after a beginning, then silence from the start.
    for response in [streamed(&event(&word("a"))), String::new()] {
        let (stand, left) = holding(response);
        let client = limited(&stand.address, |limits| limits.idle = short);
        let asked = Instant::now();
        assert_eq!(send(&client, true).0.err(), Some(CloudError::TimedOut));
        assert!(asked.elapsed() < long / 2);
        left.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    // Never silent, but never done.
    let trickle = serve(|mut stream| {
        let _ = stream.write_all(streamed("").as_bytes());
        while stream.write_all(b": more\n\n").is_ok() {
            thread::sleep(Duration::from_millis(20));
        }
    });
    let client = limited(&trickle.address, |limits| limits.total = short);
    let asked = Instant::now();
    assert_eq!(send(&client, true).0.err(), Some(CloudError::TimedOut));
    assert!(asked.elapsed() < long / 2);
    // An answer that isn't streamed has the whole time, not the idle one.
    let late = serve(|mut stream| {
        thread::sleep(Duration::from_millis(600));
        let _ = stream.write_all(whole(200, "{}").as_bytes());
    });
    let client = limited(&late.address, |limits| {
        limits.idle = Duration::from_millis(100)
    });
    assert!(send(&client, false).0.is_ok());
}

#[test]
fn a_stop_ends_curl_at_any_time() {
    let (stand, left) = holding(String::new());
    let stop = Arc::new(AtomicBool::new(false));
    let stopper = Arc::clone(&stop);
    let seen = Arc::clone(&stand.seen);
    let waiting = thread::spawn(move || {
        while seen.lock().unwrap().is_empty() {
            thread::sleep(Duration::from_millis(10));
        }
        stopper.store(true, Ordering::SeqCst);
    });
    let messages = user_says();
    let request = Request {
        messages: &messages,
        tools: &[],
        max_tokens: 1,
        stream: true,
    };
    let answer = at(&stand.address).send(&key(), &request, &stop, &mut |_| {});
    assert_eq!(answer.err(), Some(CloudError::Stopped));
    left.recv_timeout(Duration::from_secs(5)).unwrap();
    waiting.join().unwrap();

    // Already stopped: nothing is sent.
    let answer = at(&stand.address).send(&key(), &request, &stop, &mut |_| {});
    assert_eq!(answer.err(), Some(CloudError::Stopped));
    assert_eq!(stand.seen.lock().unwrap().len(), 1);
}

#[test]
fn the_key_and_body_go_in_on_input_alone() {
    let scratch = Scratch::new("cloud-client-script");
    let record = scratch.root.join("curl");
    let file = |end: &str| scratch.root.join(format!("curl.{end}"));
    for end in ["args", "env", "input", "limits", "runs"] {
        scratch.adopt(&file(end));
    }
    let script = r#"echo run >> "$0.runs"; printf '%s\n' "$@" > "$0.args"; /usr/bin/env > "$0.env"
        /usr/bin/cat /proc/$$/limits > "$0.limits"; /usr/bin/cat > "$0.input"; exit 7"#;
    let client = Client::stand_in(vec!["-c".into(), script.into(), record.into()]);
    assert_eq!(send(&client, false).0.err(), Some(CloudError::Unreachable));
    let written = |end: &str| fs::read_to_string(file(end)).unwrap();

    // All of the shipped arguments: https only, one request, no redirect.
    assert_eq!(
        written("args"),
        "-q\n--silent\n--globoff\n--noproxy\n*\n--proto\n=https\n--max-time\n600\n\
         --no-buffer\n--include\n--config\n-\n"
    );
    assert_eq!(written("runs"), "run\n");
    let input = written("input");
    let start = format!(
        "url = \"https://ai-gateway.vercel.sh/v1/chat/completions\"\n\
         header = \"Authorization: Bearer {SECRET}\"\n\
         header = \"Content-Type: application/json\"\nheader = \"Expect:\"\ndata-raw = \"{{"
    );
    assert!(input.starts_with(&start), "{input}");
    assert!(input.contains(r#"\"zeroDataRetention\":true"#), "{input}");
    for line in written("env").lines() {
        let name = line.split('=').next().unwrap();
        assert!(["PWD", "OLDPWD", "SHLVL", "_"].contains(&name), "{line}");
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
fn each_way_curl_fails_has_its_meaning() {
    for (end, error) in [
        ("exit 6", CloudError::Unreachable),
        ("exit 7", CloudError::Unreachable),
        ("exit 28", CloudError::TimedOut),
        ("exit 35", CloudError::Unreachable),
        ("exit 52", CloudError::Unreachable),
        ("exit 60", CloudError::Certificate),
        ("exit 1", CloudError::Unexpected),
        // Its output ends, but it doesn't.
        ("exec >&-; exec /usr/bin/sleep 30", CloudError::TimedOut),
    ] {
        let script = format!("/usr/bin/cat >/dev/null; {end}");
        let mut client = Client::stand_in(vec!["-c".into(), script.into()]);
        client.limits.total = Duration::from_secs(2);
        assert_eq!(send(&client, false).0.err(), Some(error), "{end}");
    }
    let (answer, _) = send(&Client::missing(), false);
    assert_eq!(answer.err(), Some(CloudError::NoCurl));
}
