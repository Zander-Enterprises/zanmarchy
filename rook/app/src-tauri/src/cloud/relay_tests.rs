//! Tests for the relay, with a socket in OpenCode's place and the client's
//! stand-ins in the gateway's. They run inside the wall.

use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::client::{Client, CloudError, MAX_REQUEST, MODEL};
use super::client_tests::{answering, at, event, holding, streamed, whole};
use super::key::{KeyError, Keyring};
use super::relay::{Bounds, Failure, Relay, Unfit, Upstream};
use crate::policy::testing::Scratch;
use crate::port;
use crate::runtime::locality::{self, Endpoint, Locality};

const SECRET: &str = "made-up-gateway-key-123";
const PROMPT: &str = "made-up prompt";
const SOON: Duration = Duration::from_secs(5);

const BOUNDS: Bounds = Bounds {
    open: 8,
    head: 16 * 1024,
    arrival: SOON,
    write: SOON,
};

fn keyring() -> Keyring {
    let script = format!("printf %s {SECRET}");
    Keyring::stand_in(SOON, vec!["-c".into(), script.into()])
}

fn upstream(client: Client) -> Upstream {
    Upstream {
        client,
        keyring: keyring(),
        var: Box::new(|_| None),
        may_send: Box::new(|| true),
    }
}

fn relay(client: Client) -> Relay {
    Relay::start_within(upstream(client), BOUNDS).unwrap()
}

/// A relay to a gateway that must hear nothing, and how often it was asked for
/// permission.
fn closed_off(bounds: Bounds) -> (Relay, super::client_tests::Stand, Arc<AtomicUsize>) {
    let stand = answering(whole(200, "{}"));
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let mut upstream = upstream(at(&stand.address));
    upstream.may_send = Box::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        true
    });
    let relay = Relay::start_within(upstream, bounds).unwrap();
    (relay, stand, asked)
}

// --- OpenCode's side

/// A request as for an answer: it offers a tool.
fn asking(stream: bool) -> Value {
    json!({
        "model": MODEL,
        "stream": stream,
        "messages": [{ "role": "user", "content": PROMPT }],
        "tools": [{
            "type": "function",
            "function": { "name": "read", "parameters": { "type": "object" } },
        }],
    })
}

/// A request as for a title: it offers none.
fn titling(stream: bool) -> Value {
    let mut request = asking(stream);
    request.as_object_mut().unwrap().remove("tools");
    request
}

fn headers(relay: &Relay, length: usize) -> Vec<String> {
    vec![
        "POST /v1/chat/completions HTTP/1.1".into(),
        format!("Host: {}", relay.address().socket()),
        format!("Authorization: Bearer {}", relay.token()),
        "Content-Type: application/json".into(),
        "User-Agent: made-up".into(),
        format!("Content-Length: {length}"),
    ]
}

fn joined(lines: &[String], body: &str) -> Vec<u8> {
    format!("{}\r\n\r\n{body}", lines.join("\r\n")).into_bytes()
}

fn request(relay: &Relay, body: &str) -> Vec<u8> {
    joined(&headers(relay, body.len()), body)
}

fn send(relay: &Relay, bytes: &[u8]) -> TcpStream {
    let mut stream = TcpStream::connect(relay.address().socket()).unwrap();
    stream.set_read_timeout(Some(SOON)).unwrap();
    // A refused request may not be taken whole.
    let _ = stream.write_all(bytes);
    stream
}

/// The status and all of the answer.
fn answer_on(mut stream: TcpStream) -> (u16, String) {
    let mut all = Vec::new();
    stream.read_to_end(&mut all).unwrap();
    let all = String::from_utf8(all).unwrap();
    let status = all.split(' ').nth(1).unwrap().parse().unwrap();
    (status, all)
}

fn exchange(relay: &Relay, bytes: &[u8]) -> (u16, String) {
    answer_on(send(relay, bytes))
}

fn ask(relay: &Relay, body: &Value) -> (u16, String) {
    exchange(relay, &request(relay, &body.to_string()))
}

fn body_of(answer: &str) -> &str {
    answer.split_once("\r\n\r\n").unwrap().1
}

fn message_of(answer: &str) -> String {
    let body: Value = serde_json::from_str(body_of(answer)).unwrap();
    body["error"]["message"].as_str().unwrap().to_string()
}

/// Reads until `word` has come.
fn read_until(stream: &mut TcpStream, word: &str) -> String {
    let mut all = String::new();
    let mut chunk = [0; 1024];
    while !all.contains(word) {
        let read = stream.read(&mut chunk).unwrap();
        assert_ne!(read, 0, "ended before {word}: {all}");
        all.push_str(std::str::from_utf8(&chunk[..read]).unwrap());
    }
    all
}

fn until(done: impl Fn() -> bool) {
    let deadline = Instant::now() + SOON;
    while !done() {
        assert!(Instant::now() < deadline, "it never happened");
        thread::sleep(Duration::from_millis(10));
    }
}

// --- Who may ask

#[test]
fn it_listens_on_loopback_with_a_new_long_token() {
    let (first, second) = (relay(at("http://127.0.0.1:1")), relay(Client::missing()));
    for relay in [&first, &second] {
        assert_eq!(
            relay.address().socket().ip(),
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        );
        assert_ne!(relay.address().socket().port(), 0);
        assert_eq!(relay.token().len(), 64);
        assert!(relay.token().bytes().all(|byte| byte.is_ascii_hexdigit()));
        let base = format!("http://{}/v1", relay.address().socket());
        assert_eq!(relay.address().base_url(), base);
    }
    assert_ne!(first.token(), second.token());
}

#[test]
fn anyone_else_gets_one_fixed_refusal_and_nothing_is_sent() {
    let (relay, stand, asked) = closed_off(BOUNDS);
    let body = asking(false).to_string();
    let good = headers(&relay, body.len());
    let port = relay.address().socket().port();
    let token = relay.token().to_string();
    let other = format!(
        "{}{}",
        &token[..63],
        if token.ends_with('0') { 1 } else { 0 }
    );
    let changed = |at: usize, line: &str| {
        let mut lines = good.clone();
        lines[at] = line.to_string();
        lines
    };
    let with = |line: &str| {
        let mut lines = good.clone();
        lines.push(line.to_string());
        lines
    };
    let without = |at: usize| {
        let mut lines = good.clone();
        lines.remove(at);
        lines
    };
    let length = body.len();
    let cases = [
        changed(0, "GET /v1/chat/completions HTTP/1.1"),
        changed(0, "POST /v1/completions HTTP/1.1"),
        changed(0, "POST /v1/chat/completions?x=1 HTTP/1.1"),
        changed(0, "POST /v1/chat/completions HTTP/1.0"),
        without(1),
        // A name that a web page could point at this PC.
        changed(1, &format!("Host: example.test:{port}")),
        changed(1, &format!("Host: localhost:{port}")),
        with(&good[1]),
        without(2),
        changed(2, "Authorization: Bearer "),
        changed(2, &format!("Authorization: Bearer {other}")),
        changed(2, &format!("Authorization: Bearer {token}0")),
        changed(2, &format!("Authorization: Bearer {}", &token[..63])),
        changed(2, &format!("Authorization: {token}")),
        with(&good[2]),
        // A web page's requests.
        with("Origin: http://example.test"),
        with("origin: null"),
        without(3),
        changed(3, "Content-Type: text/plain"),
        with(&good[3]),
        // Ambiguous framing.
        without(5),
        with(&good[5]),
        with("Content-Length: 0"),
        with("content-length: 0"),
        with("Transfer-Encoding: chunked"),
        changed(5, "Transfer-Encoding: chunked"),
        with("Content-Encoding: gzip"),
        with("Expect: 100-continue"),
        with("Upgrade: websocket"),
        changed(5, &format!("Content-Length: +{length}")),
        changed(5, &format!("Content-Length: {length}, {length}")),
        changed(5, "Content-Length: 0x10"),
        changed(5, "Content-Length: "),
        changed(5, "Content-Length: 99999999999999999999999"),
        changed(5, &format!("Content-Length : {length}")),
        with(" folded: onto the line before"),
        with("no colon"),
        with("X-Made-Up: a\nOrigin: b"),
        with("X-Made-Up: a\rb"),
        with("X-Made-Up: \u{e9}"),
        with(&format!("X-Made-Up: {}", "a".repeat(20_000))),
    ];
    let mut answers = Vec::new();
    for lines in cases {
        let (status, answer) = exchange(&relay, &joined(&lines, &body));
        assert_eq!(status, 403, "{lines:?} {answer}");
        answers.push(answer);
    }
    answers.dedup();
    assert_eq!(answers.len(), 1);
    assert_eq!(message_of(&answers[0]), "Rook refused this request.");
    assert!(answers[0].contains("\r\nx-should-retry: false\r\n"));
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    assert!(stand.seen.lock().unwrap().is_empty());

    // Each case differed from this by what it names alone.
    assert_eq!(exchange(&relay, &joined(&good, &body)).0, 200);
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[test]
fn the_refusal_does_not_wait_for_a_body() {
    let (relay, _stand, _) = closed_off(Bounds {
        arrival: Duration::from_secs(60),
        ..BOUNDS
    });
    let mut lines = headers(&relay, 1_000_000);
    lines[2] = "Authorization: Bearer made-up".into();
    let asked = Instant::now();
    assert_eq!(exchange(&relay, &joined(&lines, "")).0, 403);
    assert!(asked.elapsed() < SOON);
}

#[test]
fn a_body_that_does_not_fit_its_length_is_not_sent() {
    let (relay, stand, asked) = closed_off(BOUNDS);
    let body = asking(false).to_string();
    let large = joined(&headers(&relay, 2 * 1024 * 1024 + 1), &body);
    let (status, answer) = exchange(&relay, &large);
    assert_eq!(status, 400);
    assert_eq!(message_of(&answer), CloudError::RequestTooLarge.to_string());

    let longer = joined(&headers(&relay, body.len() - 1), &body);
    assert_eq!(exchange(&relay, &longer).0, 400);

    // Cut off: the sender ends before all has come.
    let stream = send(&relay, &joined(&headers(&relay, body.len() + 1), &body));
    stream.shutdown(Shutdown::Write).unwrap();
    assert_eq!(answer_on(stream).0, 400);

    assert_eq!(asked.load(Ordering::SeqCst), 0);
    assert!(stand.seen.lock().unwrap().is_empty());
}

#[test]
fn a_slow_sender_is_not_waited_for() {
    let (relay, stand, _) = closed_off(Bounds {
        arrival: Duration::from_millis(300),
        ..BOUNDS
    });
    let body = asking(false).to_string();
    let half_head = b"POST /v1/chat/completions HTTP/1.1\r\nHost:";
    let half_body = joined(&headers(&relay, body.len()), &body[..5]);
    for (bytes, status) in [(half_head.to_vec(), 403), (half_body, 400)] {
        let asked = Instant::now();
        assert_eq!(exchange(&relay, &bytes).0, status);
        assert!(asked.elapsed() >= Duration::from_millis(300));
        assert!(asked.elapsed() < SOON);
    }
    // A byte now and then does not put the end off.
    let mut stream = send(&relay, b"");
    let asked = Instant::now();
    while asked.elapsed() < SOON && stream.write_all(b"a").is_ok() {
        thread::sleep(Duration::from_millis(50));
    }
    assert!(asked.elapsed() < SOON);
    assert!(stand.seen.lock().unwrap().is_empty());
}

#[test]
fn only_so_many_connections_are_open_at_once() {
    let (relay, _stand, _) = closed_off(Bounds { open: 2, ..BOUNDS });
    let first = send(&relay, b"POST ");
    let second = send(&relay, b"POST ");
    let (status, answer) = exchange(&relay, b"");
    assert_eq!(status, 503);
    assert!(answer.contains("\r\nx-should-retry: false\r\n"));
    // One that ends makes room. Until then a request may be reset, as the
    // relay does not read what it turns away.
    drop(first);
    let bytes = request(&relay, &asking(false).to_string());
    until(|| {
        let mut answer = Vec::new();
        let _ = send(&relay, &bytes).read_to_end(&mut answer);
        answer.starts_with(b"HTTP/1.1 200 ")
    });
    drop(second);
}

// --- What goes out

#[test]
fn what_goes_out_is_named_and_nothing_else() {
    let stand = answering(whole(200, "{}"));
    let relay = relay(at(&stand.address));
    let call = json!({
        "id": "1", "type": "function",
        "function": { "name": "read", "arguments": "{}" },
    });
    let tool = json!({
        "type": "function",
        "function": { "name": "read", "parameters": { "type": "object" } },
    });
    let system = json!({ "role": "system", "content": "be brief" });
    let user = json!({ "role": "user", "content": [{ "type": "text", "text": PROMPT }] });
    let result = json!({ "role": "tool", "tool_call_id": "1", "content": "text" });
    let asked = json!({
        "model": MODEL,
        "messages": [
            system, user,
            { "role": "assistant", "content": null, "tool_calls": [call],
              "reasoning_content": "thought" },
            result,
            { "role": "assistant", "content": "a", "reasoning_content": "gone" },
            { "role": "assistant", "content": "b", "tool_calls": [], "reasoning": "gone" },
            { "role": "assistant", "content": "c", "tool_calls": null, "reasoning_content": "" },
        ],
        "tools": [tool],
        "tool_choice": "auto",
        "max_completion_tokens": 1_000_000,
        "stream": false,
        "stream_options": { "include_usage": true },
        "temperature": 1, "top_p": 1, "frequency_penalty": 0, "presence_penalty": 0,
        "seed": 1, "stop": ["x"], "store": false, "parallel_tool_calls": true,
        "reasoning_effort": "high", "prompt_cache_key": "k",
    });
    let (status, answer) = ask(&relay, &asked);
    assert_eq!(status, 200, "{answer}");
    let (head, body) = stand.seen.lock().unwrap().pop().unwrap();
    assert!(!head.contains(relay.token()) && !body.contains(relay.token()));
    let sent: Value = serde_json::from_str(&body).unwrap();
    let expected = json!({
        "model": "deepseek/deepseek-v4.1-flash-1214",
        "messages": [
            system, user,
            { "role": "assistant", "content": null, "tool_calls": [call],
              "reasoning": "thought" },
            result,
            { "role": "assistant", "content": "a" },
            { "role": "assistant", "content": "b" },
            { "role": "assistant", "content": "c" },
        ],
        "tools": [tool],
        "max_tokens": 32768,
        "stream": false,
        "providerOptions": { "gateway": { "zeroDataRetention": true } },
    });
    assert_eq!(sent, expected);

    // The default limit, a smaller one, and no tools where none may be called.
    for (field, value, tokens) in [
        ("tool_choice", json!("none"), 8192),
        ("max_tokens", json!(7), 7),
        ("max_tokens", Value::Null, 8192),
    ] {
        let mut asked = asking(false);
        asked["tools"] = json!([tool]);
        asked[field] = value;
        assert_eq!(ask(&relay, &asked).0, 200, "{asked}");
        let (_, body) = stand.seen.lock().unwrap().pop().unwrap();
        let sent: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(sent["max_tokens"], tokens);
        assert_eq!(sent.get("tools").is_some(), field != "tool_choice");
    }
}

#[test]
fn a_request_with_anything_else_is_refused() {
    let (relay, stand, asked) = closed_off(BOUNDS);
    let text = CloudError::BadRequest.to_string();
    let model = "Rook asks the cloud for one model only, not this one.";
    let media = "Rook can't send pictures or files to the cloud model yet.";
    let changed = |field: &str, value: Value| {
        let mut body = asking(false);
        body[field] = value;
        body.to_string()
    };
    let message = |message: Value| changed("messages", json!([message]));
    let part = |part: Value| message(json!({ "role": "user", "content": [part] }));
    let calls = |call: Value| message(json!({ "role": "assistant", "tool_calls": [call] }));
    let function = json!({ "name": "read", "arguments": "{}" });
    let mut cases = vec![
        ("not json".to_string(), text.as_str()),
        ("[]".to_string(), &text),
        (changed("model", json!("deepseek/another")), model),
        (changed("model", Value::Null), model),
        (changed("providerOptions", json!({})), &text),
        (changed("metadata", json!({})), &text),
        (changed("user", json!("a")), &text),
        (changed("n", json!(2)), &text),
        (changed("tool_choice", json!("required")), &text),
        (changed("stream", json!("yes")), &text),
        (changed("max_tokens", json!(0)), &text),
        (changed("max_tokens", json!(1.5)), &text),
        (changed("messages", json!([])), &text),
        (changed("messages", json!("a")), &text),
        (changed("tools", json!([{ "type": "web_search" }])), &text),
        (message(json!("a")), &text),
        (
            message(json!({ "role": "developer", "content": "a" })),
            &text,
        ),
        (
            message(json!({ "role": "user", "content": "a", "x": 1 })),
            &text,
        ),
        (message(json!({ "role": "user", "content": {} })), &text),
        (
            message(json!({ "role": "user", "content": "a", "name": 1 })),
            &text,
        ),
        (
            message(json!({ "role": "assistant", "reasoning_details": [] })),
            &text,
        ),
        (
            message(json!({ "role": "assistant", "reasoning": "a", "reasoning_content": "a" })),
            &text,
        ),
        (
            message(json!({ "role": "assistant", "reasoning_content": {} })),
            &text,
        ),
        (part(json!({ "type": "image_url", "image_url": {} })), media),
        (part(json!({ "type": "file", "file": {} })), media),
        (part(json!({ "type": "input_audio" })), media),
        (part(json!({ "type": "video" })), &text),
        (
            part(json!({ "type": "text", "text": "a", "cache_control": {} })),
            &text,
        ),
        (calls(json!({ "id": "1", "type": "function" })), &text),
        (
            calls(json!({ "id": "1", "type": "function", "function": function, "x": 1 })),
            &text,
        ),
        (
            calls(json!({ "id": "1", "type": "function",
                "function": { "name": "read", "arguments": "{}", "x": 1 } })),
            &text,
        ),
        (
            message(json!({ "role": "user", "tool_calls": [
                { "id": "1", "type": "function", "function": function }] })),
            &text,
        ),
    ];
    let mut both = asking(false);
    both["max_tokens"] = json!(1);
    both["max_completion_tokens"] = json!(1);
    cases.push((both.to_string(), &text));
    for (body, said) in cases {
        let (status, answer) = exchange(&relay, &request(&relay, &body));
        assert_eq!(status, 400, "{body}");
        assert_eq!(message_of(&answer), said, "{body}");
    }
    assert!(stand.seen.lock().unwrap().is_empty());
    // Only the tool is the client's to refuse, after permission and key.
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[test]
fn nothing_is_sent_without_permission() {
    let stand = answering(whole(200, "{}"));
    let allowed = Arc::new(AtomicBool::new(false));
    let says = Arc::clone(&allowed);
    let mut upstream = upstream(at(&stand.address));
    upstream.may_send = Box::new(move || says.load(Ordering::SeqCst));
    // Reading it would fail otherwise than by the refusal.
    upstream.keyring = Keyring::missing();
    let relay = Relay::start(upstream).unwrap();
    let (status, answer) = ask(&relay, &asking(true));
    assert_eq!(status, 403);
    assert_eq!(message_of(&answer), "Rook may not send this to the cloud.");
    // It is asked anew for each request.
    allowed.store(true, Ordering::SeqCst);
    let (status, answer) = ask(&relay, &asking(true));
    assert_eq!(status, 401);
    assert_eq!(message_of(&answer), KeyError::NoProgram.to_string());
    assert!(stand.seen.lock().unwrap().is_empty());
}

// --- What comes back

fn piece(delta: Value) -> Value {
    json!({ "id": "gen_1", "choices": [{ "index": 0, "delta": delta }] })
}

#[test]
fn a_stream_passes_on_thinking_and_tool_calls_and_ends_with_done() {
    let call = json!([{ "index": 0, "id": "1", "type": "function",
        "function": { "name": "read", "arguments": "{}" } }]);
    let used = json!({ "choices": [], "usage": { "prompt_tokens": 1, "completion_tokens": 2 } });
    let events = [
        piece(json!({ "reasoning": "thought", "reasoning_details": [{}], "content": null })),
        piece(json!({ "tool_calls": call, "reasoning": null })),
        used.clone(),
    ];
    let events: String = events.iter().map(event).collect();
    let stand = answering(streamed(&format!("{events}data: [DONE]\n\n")));
    let relay = relay(at(&stand.address));
    let (status, answer) = ask(&relay, &asking(true));
    assert_eq!(status, 200);
    assert!(answer.contains("\r\nContent-Type: text/event-stream\r\n"));
    let passed = [
        piece(json!({ "reasoning_content": "thought", "content": null })),
        piece(json!({ "tool_calls": call })),
        used,
    ];
    let passed: String = passed.iter().map(event).collect();
    assert_eq!(body_of(&answer), format!("{passed}data: [DONE]\n\n"));

    // An answer with no piece is still a stream.
    let stand = answering(streamed("data: [DONE]\n\n"));
    let relay = self::relay(at(&stand.address));
    let (_, answer) = ask(&relay, &asking(true));
    assert_eq!(body_of(&answer), "data: [DONE]\n\n");
}

#[test]
fn a_whole_answer_passes_on_thinking() {
    let gateway = json!({ "id": "gen_1", "choices": [{ "message": {
        "role": "assistant", "content": "a", "reasoning": "thought", "reasoning_details": [] } }] });
    let stand = answering(whole(200, &gateway.to_string()));
    let relay = relay(at(&stand.address));
    let (status, answer) = ask(&relay, &asking(false));
    assert_eq!(status, 200);
    let passed = json!({ "id": "gen_1", "choices": [{ "message": {
        "role": "assistant", "content": "a", "reasoning_content": "thought" } }] });
    assert_eq!(
        serde_json::from_str::<Value>(body_of(&answer)).unwrap(),
        passed
    );
}

#[test]
fn a_hang_up_halfway_ends_curl() {
    let first = event(&piece(json!({ "content": "word" })));
    // Halfway through the answer, then before the first word.
    for (response, word) in [(streamed(&first), "word"), (String::new(), "")] {
        let (stand, left) = holding(response);
        let relay = relay(at(&stand.address));
        let mut stream = send(&relay, &request(&relay, &asking(true).to_string()));
        until(|| !stand.seen.lock().unwrap().is_empty());
        read_until(&mut stream, word);
        assert!(left.try_recv().is_err());
        drop(stream);
        left.recv_timeout(SOON).unwrap();
    }
}

#[test]
fn stopping_the_turn_ends_curl_and_says_so() {
    let first = event(&piece(json!({ "content": "word" })));
    for (response, word, status) in [(streamed(&first), "word", 200), (String::new(), "", 503)] {
        let (stand, left) = holding(response);
        let relay = relay(at(&stand.address));
        let mut stream = send(&relay, &request(&relay, &asking(true).to_string()));
        until(|| !stand.seen.lock().unwrap().is_empty());
        let begun = read_until(&mut stream, word);
        relay.stop_answers();
        left.recv_timeout(SOON).unwrap();
        let (_, rest) = answer_on_after(stream, begun);
        assert!(rest.starts_with(&format!("HTTP/1.1 {status} ")), "{rest}");
        assert!(rest.contains("\"message\":\"Stopped.\""), "{rest}");
        assert!(!rest.contains("[DONE]"), "{rest}");
        // A stop is no refusal.
        assert_eq!(kept(&relay), None);
    }
}

fn answer_on_after(mut stream: TcpStream, mut begun: String) -> (TcpStream, String) {
    stream.read_to_string(&mut begun).unwrap();
    (stream, begun)
}

#[test]
fn the_end_of_the_relay_ends_curl_and_the_port() {
    let (stand, left) = holding(String::new());
    let relay = relay(at(&stand.address));
    let held = port::testing::second_hold(relay.address().socket());
    let _stream = send(&relay, &request(&relay, &asking(true).to_string()));
    until(|| !stand.seen.lock().unwrap().is_empty());
    let _silent = send(&relay, b"POST ");
    let ending = Instant::now();
    drop(relay);
    // Rook closes a relay on its main thread when it exits.
    assert!(ending.elapsed() < Duration::from_secs(1));
    left.recv_timeout(SOON).unwrap();
    port::testing::assert_not_listening(&held);
}

/// A request that waits for the permission or the keyring can't be stopped.
#[test]
fn the_end_of_the_relay_waits_only_so_long_for_a_request_that_hangs() {
    let stand = answering(whole(200, "{}"));
    let waiting = Arc::new(AtomicBool::new(false));
    let asked = Arc::clone(&waiting);
    let mut upstream = upstream(at(&stand.address));
    upstream.may_send = Box::new(move || {
        asked.store(true, Ordering::SeqCst);
        thread::sleep(Duration::from_secs(8));
        false
    });
    let relay = Relay::start_within(upstream, BOUNDS).unwrap();
    let held = port::testing::second_hold(relay.address().socket());
    let _stream = send(&relay, &request(&relay, &asking(true).to_string()));
    until(|| waiting.load(Ordering::SeqCst));
    let ending = Instant::now();
    drop(relay);
    assert!(ending.elapsed() < Duration::from_secs(3));
    port::testing::assert_not_listening(&held);
    assert!(stand.seen.lock().unwrap().is_empty());
}

/// Why the relay says it last refused, which it says once.
fn kept(relay: &Relay) -> Option<Failure> {
    let failures = relay.failures();
    let kept = failures.take();
    assert_eq!(failures.take(), None);
    kept
}

/// The answer to one request, which must be refused once and never repeated,
/// and what the relay keeps of that.
fn failing(client: Client) -> (u16, String, Option<Failure>) {
    let relay = relay(client);
    let (status, answer) = ask(&relay, &asking(true));
    assert!(answer.contains("\r\nx-should-retry: false\r\n"), "{answer}");
    assert!(
        !answer.contains(SECRET) && !answer.contains(PROMPT),
        "{answer}"
    );
    (status, message_of(&answer), kept(&relay))
}

fn told(status: u16, error: CloudError) -> (u16, String, Option<Failure>) {
    (status, error.to_string(), Some(Failure::Cloud(error)))
}

#[test]
fn each_refusal_of_the_launchs_own_request_is_kept_by_its_kind() {
    let stand = answering(whole(200, "{}"));
    // Permission and the key.
    let mut refusing = upstream(at(&stand.address));
    refusing.may_send = Box::new(|| false);
    let relay = Relay::start(refusing).unwrap();
    assert_eq!(ask(&relay, &asking(true)).0, 403);
    assert_eq!(kept(&relay), Some(Failure::NotAllowed));

    let shell = |script: &str| Keyring::stand_in(SOON, vec!["-c".into(), script.into()]);
    let slow = Keyring::stand_in(
        Duration::from_millis(100),
        vec!["-c".into(), "exec /usr/bin/sleep 5".into()],
    );
    for (keyring, error) in [
        (Keyring::missing(), KeyError::NoProgram),
        (shell("exit 1"), KeyError::NoKey),
        (shell("echo no >&2; exit 1"), KeyError::Refused),
        (slow, KeyError::TooSlow),
        (shell("printf 'a b'"), KeyError::Unusable),
    ] {
        let mut without = upstream(at(&stand.address));
        without.keyring = keyring;
        let relay = Relay::start(without).unwrap();
        assert_eq!(ask(&relay, &asking(true)).0, 401);
        assert_eq!(kept(&relay), Some(Failure::Key(error)));
    }

    // What OpenCode sent. The latest refusal is the one kept.
    let relay = self::relay(at(&stand.address));
    let mut other = asking(true);
    other["model"] = "other".into();
    assert_eq!(ask(&relay, &other).0, 400);
    let mut more = asking(true);
    more["made_up"] = PROMPT.into();
    assert_eq!(ask(&relay, &more).0, 400);
    assert_eq!(kept(&relay), Some(Failure::Unfit(Unfit::Request)));
    assert_eq!(ask(&relay, &other).0, 400);
    assert_eq!(kept(&relay), Some(Failure::Unfit(Unfit::Model)));
    let mut picture = asking(true);
    picture["messages"][0]["content"] = json!([{ "type": "image_url" }]);
    assert_eq!(ask(&relay, &picture).0, 400);
    assert_eq!(kept(&relay), Some(Failure::Unfit(Unfit::Media)));

    // A body that does not fit the head.
    let longer = joined(&headers(&relay, 1), "{}");
    assert_eq!(exchange(&relay, &longer).0, 400);
    let bad = Failure::Cloud(CloudError::BadRequest);
    assert_eq!(kept(&relay), Some(bad));
    let huge = joined(&headers(&relay, MAX_REQUEST + 1), "");
    assert_eq!(exchange(&relay, &huge).0, 400);
    let large = Failure::Cloud(CloudError::RequestTooLarge);
    assert_eq!(kept(&relay), Some(large));
    assert!(stand.seen.lock().unwrap().is_empty());
}

/// The title request goes beside the answer, so its refusal would be mistaken
/// for the answer's.
#[test]
fn a_title_request_neither_replaces_nor_plants_why_an_answer_was_refused() {
    let gateway = answering(whole(200, "{}"));
    let allowed = Arc::new(AtomicBool::new(false));
    let may = Arc::clone(&allowed);
    let mut upstream = upstream(at(&gateway.address));
    upstream.may_send = Box::new(move || may.load(Ordering::SeqCst));
    let relay = Relay::start_within(upstream, BOUNDS).unwrap();
    let mut other = titling(true);
    other["model"] = "other".into();
    // Refused once it is read: nothing is planted.
    assert_eq!(ask(&relay, &titling(true)).0, 403);
    assert_eq!(kept(&relay), None);
    // Nor replaced.
    assert_eq!(ask(&relay, &other).0, 400);
    assert_eq!(ask(&relay, &titling(true)).0, 403);
    assert_eq!(kept(&relay), Some(Failure::Unfit(Unfit::Model)));
    // Tools that none may call still make it the answer's request.
    let mut last_step = asking(true);
    last_step["tool_choice"] = "none".into();
    assert_eq!(ask(&relay, &last_step).0, 403);
    assert_eq!(kept(&relay), Some(Failure::NotAllowed));

    // A stream that fails once it has begun.
    let first = event(&piece(json!({ "content": "word" })));
    let cut = answering(streamed(&first));
    let relay = self::relay(at(&cut.address));
    assert_eq!(ask(&relay, &titling(true)).0, 200);
    assert_eq!(kept(&relay), None);
    assert_eq!(ask(&relay, &asking(true)).0, 200);
    assert_eq!(kept(&relay), Some(Failure::Cloud(CloudError::CutShort)));
}

/// Anyone on this PC can reach the port, so none of theirs is kept.
#[test]
fn what_comes_without_the_token_is_not_kept() {
    let (relay, _stand, _) = closed_off(Bounds { open: 2, ..BOUNDS });
    let mut lines = headers(&relay, 2);
    lines[2] = "Authorization: Bearer wrong".into();
    assert_eq!(exchange(&relay, &joined(&lines, "{}")).0, 403);
    assert_eq!(kept(&relay), None);
    let _first = send(&relay, b"POST ");
    let _second = send(&relay, b"POST ");
    assert_eq!(exchange(&relay, b"").0, 503);
    assert_eq!(kept(&relay), None);
}

#[test]
fn each_client_error_has_a_status_and_rooks_own_words() {
    let refused = [
        (
            400,
            "no_zdr_providers_available",
            400,
            CloudError::NoZeroRetention,
        ),
        (403, "permission_denied", 403, CloudError::NotEligible),
        (
            402,
            "quota_for_entity_exceeded",
            402,
            CloudError::BudgetSpent,
        ),
        (402, "insufficient_funds", 402, CloudError::NoCredit),
        (401, "other", 401, CloudError::KeyRefused),
        (429, "other", 429, CloudError::Limited),
        (500, "other", 503, CloudError::Unavailable),
        (418, "other", 502, CloudError::Refused),
    ];
    for (gateway, kind, status, error) in refused {
        let body = json!({ "error": { "type": kind, "message": format!("{SECRET} {PROMPT}") } });
        let stand = answering(whole(gateway, &body.to_string()));
        assert_eq!(failing(at(&stand.address)), told(status, error));
        assert_eq!(stand.seen.lock().unwrap().len(), 1);
    }
    for (response, error) in [
        (streamed("data: {\"error\":{}}\n\n"), CloudError::Failed),
        (streamed(""), CloudError::CutShort),
        ("made up\r\n\r\n".to_string(), CloudError::Unexpected),
    ] {
        let stand = answering(response);
        assert_eq!(failing(at(&stand.address)), told(502, error));
    }
    let stand = answering(streamed(&format!("data: {}\n\n", "a".repeat(2000))));
    let mut client = at(&stand.address);
    client.limits.line = 1024;
    assert_eq!(failing(client), told(502, CloudError::TooLarge));

    let curl = |end: &str| {
        let script = format!("/usr/bin/cat >/dev/null; {end}");
        Client::stand_in(vec!["-c".into(), script.into()])
    };
    for (end, status, error) in [
        ("exit 7", 502, CloudError::Unreachable),
        ("exit 28", 504, CloudError::TimedOut),
        ("exit 60", 502, CloudError::Certificate),
    ] {
        assert_eq!(failing(curl(end)), told(status, error));
    }
    assert_eq!(failing(Client::missing()), told(500, CloudError::NoCurl));
}

#[test]
fn an_error_in_a_begun_stream_is_an_event_that_is_not_retried() {
    let first = piece(json!({ "content": "a" }));
    let failed = json!({ "error": { "message": format!("{SECRET} {PROMPT}") } });
    let stand = answering(streamed(&format!("{}{}", event(&first), event(&failed))));
    let relay = relay(at(&stand.address));
    let (status, answer) = ask(&relay, &asking(true));
    assert_eq!(status, 200);
    let error = json!({ "error": {
        "code": 400, "type": "rook_relay", "message": CloudError::Failed.to_string() } });
    assert_eq!(
        body_of(&answer),
        format!("{}{}", event(&first), event(&error))
    );
    assert_eq!(stand.seen.lock().unwrap().len(), 1);
    assert_eq!(kept(&relay), Some(Failure::Cloud(CloudError::Failed)));
}

#[test]
fn the_key_is_in_no_argument_and_read_for_each_request() {
    let scratch = Scratch::new("cloud-relay-key");
    let record = scratch.root.join("run");
    let file = |end: &str| scratch.root.join(format!("run.{end}"));
    for end in ["args", "keys"] {
        scratch.adopt(&file(end));
    }
    let curl = r#"printf '%s\n' "$@" >> "$0.args"; /usr/bin/cat >/dev/null; exit 7"#;
    let tool = format!(r#"echo read >> "$0.keys"; printf %s {SECRET}"#);
    let mut upstream = upstream(Client::stand_in(vec![
        "-c".into(),
        curl.into(),
        record.clone().into(),
    ]));
    upstream.keyring = Keyring::stand_in(SOON, vec!["-c".into(), tool.into(), record.into()]);
    let relay = Relay::start(upstream).unwrap();
    for _ in 0..2 {
        let (status, answer) = ask(&relay, &asking(false));
        assert_eq!(status, 502);
        assert!(!answer.contains(SECRET));
    }
    assert_eq!(fs::read_to_string(file("keys")).unwrap(), "read\nread\n");
    let args = fs::read_to_string(file("args")).unwrap();
    assert!(!args.contains(SECRET) && !args.contains(PROMPT), "{args}");
    assert!(!args.contains(relay.token()), "{args}");
}

// --- Never a local model

/// The address is on loopback, but nothing there can describe a model, and a
/// model that is not described is not local. The type is no `Loopback`, so the
/// runtime can't be handed it by mistake.
#[test]
fn the_relay_is_never_a_local_model() {
    let (relay, stand, asked) = closed_off(BOUNDS);
    // What Rook asks a runtime before it counts a model as local.
    for line in ["GET /api/tags HTTP/1.1", "POST /api/show HTTP/1.1"] {
        let mut lines = headers(&relay, 0);
        lines[0] = line.into();
        assert_eq!(exchange(&relay, &joined(&lines, "")).0, 403);
    }
    let endpoint = Endpoint::parse(&relay.address().base_url(), 11434);
    let checked = locality::check(&endpoint, MODEL, &[]);
    assert!(matches!(checked, Locality::Refused { .. }), "{checked:?}");
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    assert!(stand.seen.lock().unwrap().is_empty());
}
