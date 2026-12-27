//! The relay's stand-ins, for tests outside this module: never the gateway and
//! never the real keyring.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use serde_json::json;

use super::client::MODEL;
use super::client_tests::{Stand, answering, at, whole};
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
    let body = json!({
        "model": MODEL,
        "messages": [{ "role": "user", "content": "made up" }],
        // Without one the relay takes it for a title request.
        "tools": [{ "type": "function", "function": { "name": "read", "parameters": {} } }],
    });
    let body = body.to_string();
    let host = relay.address().socket();
    let mut stream = TcpStream::connect(host).unwrap();
    let limit = Duration::from_secs(10);
    stream.set_read_timeout(Some(limit)).unwrap();
    write!(
        stream,
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        relay.token(),
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer.split(' ').nth(1).unwrap().parse().unwrap()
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
