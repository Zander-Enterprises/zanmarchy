//! The relay's stand-ins, for tests outside this module: never the gateway and
//! never the real keyring.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde_json::json;

use super::client::MODEL;
pub(crate) use super::client_tests::Stand;
use super::client_tests::{answering, at, event, holding, streamed, whole};
use super::key::Keyring;
use super::relay::{Relay, Upstream};

/// What the stand-in keyring holds.
pub(crate) const KEY: &str = "made-up-gateway-key-123";

/// A gateway that answers every request with an empty object.
pub(crate) fn gateway() -> Stand {
    answering(whole(200, "{}"))
}

/// Sends `relay` one request for an answer, as its OpenCode does, and returns
/// the status.
pub(crate) fn ask(relay: &Relay) -> u16 {
    let mut stream = open(relay.address().socket(), relay.token());
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer.split(' ').nth(1).unwrap().parse().unwrap()
}

/// A gateway that takes a request and then says nothing, and reports when the
/// relay has hung up on it.
pub(crate) fn silent_gateway() -> (Stand, Receiver<()>) {
    holding(String::new())
}

/// The same request to the relay at `host`, its connection left open.
pub(crate) fn open(host: SocketAddr, token: &str) -> TcpStream {
    open_for(host, token, false)
}

/// The same, for an answer that comes as a `stream` or as one object.
pub(crate) fn open_for(host: SocketAddr, token: &str, stream: bool) -> TcpStream {
    let body = json!({
        "stream": stream,
        "model": MODEL,
        "messages": [{ "role": "user", "content": "made up" }],
        // Without one the relay takes it for a title request.
        "tools": [{ "type": "function", "function": { "name": "read", "parameters": {} } }],
    });
    let body = body.to_string();
    let mut stream = TcpStream::connect(host).unwrap();
    let limit = Duration::from_secs(10);
    stream.set_read_timeout(Some(limit)).unwrap();
    write!(
        stream,
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        token,
        body.len()
    )
    .unwrap();
    stream
}

/// A gateway that refuses every request with this status and type of error.
pub(crate) fn refusing_gateway(status: u16, kind: &str) -> Stand {
    let body = json!({ "error": { "type": kind } }).to_string();
    answering(whole(status, &body))
}

/// A gateway whose stream says `word` and then ends without its last line.
pub(crate) fn cut_gateway(word: &str) -> Stand {
    let data = json!({ "choices": [{ "delta": { "content": word } }] });
    answering(streamed(&event(&data)))
}

/// `upstream` with a keyring whose program runs `script` instead.
pub(crate) fn with_keyring(upstream: Upstream, script: &str) -> Upstream {
    Upstream {
        keyring: Keyring::stand_in(Duration::from_secs(5), vec!["-c".into(), script.into()]),
        ..upstream
    }
}

/// `upstream` with a gateway at an address where nothing listens.
pub(crate) fn unreachable(upstream: Upstream) -> Upstream {
    Upstream {
        // Port 1 takes a listener only from root, and none is in the wall.
        client: at("http://127.0.0.1:1"),
        ..upstream
    }
}

/// What a relay sends to `gateway` with, saying `yes` to each request or not.
pub(crate) fn upstream(gateway: &Stand, yes: bool) -> Upstream {
    let script = format!("printf %s {KEY}");
    Upstream {
        client: at(&gateway.address),
        keyring: Keyring::stand_in(Duration::from_secs(5), vec!["-c".into(), script.into()]),
        var: Box::new(|_| None),
        may_send: Box::new(move || yes),
    }
}
