//! A small HTTP/1.1 client for the runtimes' JSON APIs. It takes only a
//! `Loopback` address, so nothing here can send a prompt off the machine.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::RuntimeError;
use super::locality::Loopback;

/// The most a runtime's answer may hold.
const MAX_BODY: usize = 32 << 20;

/// Sends one request with an optional JSON body and returns the JSON answer.
/// Any status other than 2xx is an error.
pub(crate) fn json(
    addr: Loopback,
    method: &str,
    path: &str,
    body: Option<&Value>,
    limit: Duration,
) -> Result<Value, RuntimeError> {
    json_as(addr, None, method, path, body, limit)
}

/// An `Authorization` header, and the check that the server is the one it is
/// for. The check runs once the connection is open; if it fails, nothing is
/// sent.
#[derive(Clone, Copy)]
pub(crate) struct Login<'a> {
    pub header: &'a str,
    pub check_server: &'a dyn Fn() -> Result<(), RuntimeError>,
}

/// Like `json`, with a login.
pub(crate) fn json_as(
    addr: Loopback,
    login: Option<Login>,
    method: &str,
    path: &str,
    body: Option<&Value>,
    limit: Duration,
) -> Result<Value, RuntimeError> {
    let (status, body) = request(addr, login, method, path, body, limit)?;
    let text = String::from_utf8_lossy(&body);
    if status == 401 && login.is_some() {
        return Err(RuntimeError::WrongPassword(format!(
            "{method} {path} on {addr}"
        )));
    }
    if status == 503 {
        return Err(RuntimeError::NotReady(format!(
            "{method} {path} on {addr} answered 503"
        )));
    }
    if !(200..300).contains(&status) {
        let detail: String = text.chars().take(200).collect();
        return Err(RuntimeError::Protocol(format!(
            "{method} {path} answered {status}: {detail}"
        )));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|e| RuntimeError::Protocol(format!("{method} {path} sent no JSON: {e}")))
}

/// Sends one request and returns the status and body, within `limit`.
fn request(
    addr: Loopback,
    login: Option<Login>,
    method: &str,
    path: &str,
    body: Option<&Value>,
    limit: Duration,
) -> Result<(u16, Vec<u8>), RuntimeError> {
    let addr = addr.addr();
    let deadline = Instant::now() + limit;
    let mut stream = TcpStream::connect_timeout(&addr, limit).map_err(|e| io_error(addr, e))?;
    if let Some(login) = login {
        (login.check_server)()?;
    }
    stream
        .set_write_timeout(Some(limit))
        .map_err(|e| io_error(addr, e))?;
    let payload = body.map(Value::to_string).unwrap_or_default();
    let authorization = login
        .map(|login| format!("Authorization: {}\r\n", login.header))
        .unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAccept: application/json\r\n\
         {authorization}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        payload.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(payload.as_bytes()))
        .map_err(|e| io_error(addr, e))?;
    let raw = read_until_closed(&mut stream, deadline).map_err(|e| io_error(addr, e))?;
    parse_response(&raw)
}

/// Reads the whole answer; the server closes the connection after it.
fn read_until_closed(stream: &mut TcpStream, deadline: Instant) -> std::io::Result<Vec<u8>> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(raw);
        }
        raw.extend_from_slice(&chunk[..n]);
        if raw.len() > MAX_BODY {
            return Err(std::io::Error::other("the answer is too large"));
        }
    }
}

fn io_error(addr: SocketAddr, error: std::io::Error) -> RuntimeError {
    match error.kind() {
        ErrorKind::ConnectionRefused => {
            RuntimeError::NotRunning(format!("nothing answers on {addr}"))
        }
        ErrorKind::TimedOut | ErrorKind::WouldBlock => {
            RuntimeError::TimedOut(format!("{addr} did not answer in time"))
        }
        _ => RuntimeError::Protocol(format!("{addr}: {error}")),
    }
}

/// Splits the status line, headers and body, and undoes chunked encoding.
fn parse_response(raw: &[u8]) -> Result<(u16, Vec<u8>), RuntimeError> {
    let bad = |what: &str| RuntimeError::Protocol(format!("a malformed answer: {what}"));
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| bad("no end of headers"))?;
    let head = String::from_utf8_lossy(&raw[..split]).to_ascii_lowercase();
    let body = &raw[split + 4..];
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| bad("no status"))?;
    let header = |name: &str| {
        lines
            .clone()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.trim() == name)
            .map(|(_, value)| value.trim().to_string())
    };
    if header("transfer-encoding").is_some_and(|v| v.contains("chunked")) {
        return Ok((status, dechunk(body).ok_or_else(|| bad("broken chunks"))?));
    }
    match header("content-length") {
        Some(length) => {
            let length: usize = length.parse().map_err(|_| bad("content-length"))?;
            let body = body.get(..length).ok_or_else(|| bad("cut short"))?;
            Ok((status, body.to_vec()))
        }
        None => Ok((status, body.to_vec())),
    }
}

/// Joins the chunks of a `Transfer-Encoding: chunked` body.
fn dechunk(mut body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = body.windows(2).position(|w| w == b"\r\n")?;
        let size_text = std::str::from_utf8(&body[..line_end]).ok()?;
        let size_text = size_text.split(';').next()?.trim();
        let size = usize::from_str_radix(size_text, 16).ok()?;
        body = &body[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(body.get(..size)?);
        body = body.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;
    use crate::runtime::testing;

    fn listener() -> (TcpListener, Loopback) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = Loopback::new(listener.local_addr().unwrap()).unwrap();
        (listener, addr)
    }

    #[test]
    fn a_server_that_never_replies_times_out() {
        let (_listener, addr) = listener();
        let asked = Instant::now();
        let answer = json(addr, "GET", "/", None, Duration::from_millis(200));
        assert!(
            matches!(answer, Err(RuntimeError::TimedOut(_))),
            "{answer:?}"
        );
        assert!(asked.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_401_means_a_wrong_password_only_when_one_was_sent() {
        let server = testing::serve(|_, _, _| (401, Value::Null));
        let limit = Duration::from_secs(5);
        let answer = json(server.addr, "GET", "/", None, limit);
        assert!(
            matches!(&answer, Err(RuntimeError::Protocol(m)) if m.contains("401")),
            "{answer:?}"
        );
        let login = Login {
            header: "Basic eDp5",
            check_server: &|| Ok(()),
        };
        let answer = json_as(server.addr, Some(login), "GET", "/", None, limit);
        assert!(
            matches!(answer, Err(RuntimeError::WrongPassword(_))),
            "{answer:?}"
        );
    }

    #[test]
    fn an_answer_over_the_size_cap_is_refused() {
        let (listener, addr) = listener();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            // The request is read first, so closing doesn't reset the connection.
            let _ = stream.read(&mut [0u8; 4096]);
            let part = vec![b'x'; 1 << 20];
            for _ in 0..(MAX_BODY >> 20) + 8 {
                if stream.write_all(&part).is_err() {
                    return;
                }
            }
        });
        let answer = json(addr, "GET", "/", None, Duration::from_secs(30));
        assert!(
            matches!(&answer, Err(RuntimeError::Protocol(m)) if m.contains("too large")),
            "{answer:?}"
        );
    }

    #[test]
    fn answers_are_read_with_a_length_or_in_chunks() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}extra";
        assert_eq!(parse_response(plain).unwrap(), (200, b"{}".to_vec()));
        let chunked =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n4;x=1\r\n\":1}\r\n0\r\n\r\n";
        assert_eq!(
            parse_response(chunked).unwrap(),
            (200, b"{\"a\":1}".to_vec())
        );
        let short = b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n{}";
        assert!(parse_response(short).is_err());
    }
}
