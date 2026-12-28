//! The way from OpenCode, which never sees the gateway key, to the one request
//! that carries it: a small server on loopback for one launch of OpenCode. See
//! "The relay" in docs/rook-cloud.md.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::json;

use self::translate::Translated;
pub use self::translate::Unfit;
use super::SLICE;
use super::client::{Client, CloudError, MAX_REQUEST, Request};
use super::key::{KeyError, Keyring};
use crate::port;
use crate::random::random_hex;

mod translate;

/// What OpenCode may make of one connection, and how long it may take.
#[derive(Clone, Copy)]
pub(super) struct Bounds {
    /// Connections open at once.
    pub open: usize,
    /// The request line and headers.
    pub head: usize,
    /// For all of a request to arrive.
    pub arrival: Duration,
    /// For OpenCode to take in a part of the answer.
    pub write: Duration,
}

const BOUNDS: Bounds = Bounds {
    open: 8,
    head: 16 * 1024,
    arrival: Duration::from_secs(30),
    write: Duration::from_secs(30),
};

/// The head of a streamed answer. It ends when the connection does.
const STREAM_HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
    Cache-Control: no-store\r\nx-should-retry: false\r\nConnection: close\r\n\r\n";

/// Reads one variable of Rook's environment.
type Var = Box<dyn Fn(&str) -> Option<OsString> + Send + Sync>;

/// What the relay sends a request with.
pub struct Upstream {
    pub client: Client,
    pub keyring: Keyring,
    /// For the keyring.
    pub var: Var,
    /// Asked before each request. Nothing is sent once it says no.
    pub may_send: Box<dyn Fn() -> bool + Send + Sync>,
}

/// Where the relay listens. A type of its own: it is the way off this PC, so it
/// is never the `Loopback` address of a local model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayAddress(SocketAddr);

impl RelayAddress {
    pub fn socket(self) -> SocketAddr {
        self.0
    }

    /// What OpenCode's provider is told.
    pub fn base_url(self) -> String {
        format!("http://{}/v1", self.0)
    }
}

/// One launch's relay. Dropping it closes the port and stops every answer.
pub struct Relay {
    shared: Arc<Shared>,
    acceptor: Option<JoinHandle<()>>,
}

struct Shared {
    upstream: Upstream,
    bounds: Bounds,
    address: RelayAddress,
    token: String,
    closed: AtomicBool,
    open: Mutex<HashMap<u64, Open>>,
    failures: Failures,
}

/// A connection being served: enough to stop it from outside.
struct Open {
    stream: TcpStream,
    stop: Arc<AtomicBool>,
}

/// Why a request gets no answer. No kind holds anything of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Not the launch's OpenCode asking the one thing it may ask.
    Outsider,
    Busy,
    Unfit(Unfit),
    NotAllowed,
    Key(KeyError),
    Cloud(CloudError),
}

/// Rook's own words, which hold nothing of the request.
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.told().1)
    }
}

/// Why the latest refused request of the launch's OpenCode got no answer, title
/// requests aside, until Rook takes it. It outlasts the relay.
#[derive(Clone, Default)]
pub struct Failures(Arc<Mutex<Option<Failure>>>);

impl Failures {
    pub fn take(&self) -> Option<Failure> {
        self.kept().take()
    }

    /// Not an outsider's: anyone on this PC could choose the word with one. Nor
    /// a stop, which is no refusal and would hide the one before it.
    fn keep(&self, failure: Failure) {
        let is_stop = failure == Failure::Cloud(CloudError::Stopped);
        if failure != Failure::Outsider && !is_stop {
            *self.kept() = Some(failure);
        }
    }

    fn kept(&self) -> MutexGuard<'_, Option<Failure>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Relay {
    pub fn start(upstream: Upstream) -> io::Result<Relay> {
        Relay::start_within(upstream, BOUNDS)
    }

    pub(super) fn start_within(upstream: Upstream, bounds: Bounds) -> io::Result<Relay> {
        #[cfg(test)]
        crate::test_wall::require();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let shared = Arc::new(Shared {
            upstream,
            bounds,
            address: RelayAddress(listener.local_addr()?),
            // 256 bits, new for each launch.
            token: random_hex::<32>()?,
            closed: AtomicBool::new(false),
            open: Mutex::default(),
            failures: Failures::default(),
        });
        let theirs = Arc::clone(&shared);
        let acceptor = thread::Builder::new()
            .name("cloud-relay".into())
            .spawn(move || accept(&theirs, listener))?;
        Ok(Relay {
            shared,
            acceptor: Some(acceptor),
        })
    }

    pub fn address(&self) -> RelayAddress {
        self.shared.address
    }

    /// What OpenCode's provider sends as its key.
    pub fn token(&self) -> &str {
        &self.shared.token
    }

    /// Where this relay keeps why it refused.
    pub fn failures(&self) -> Failures {
        self.shared.failures.clone()
    }

    /// Ends every answer being written, as when Rook stops the turn. Later
    /// requests are served.
    pub fn stop_answers(&self) {
        for open in self.shared.open().values() {
            open.stop.store(true, Ordering::SeqCst);
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        // It closes the port before it ends.
        if let Some(acceptor) = self.acceptor.take() {
            let _ = acceptor.join();
        }
        self.stop_answers();
        for open in self.shared.open().values() {
            let _ = open.stream.shutdown(Shutdown::Both);
        }
        // Give each curl the time to be ended.
        let deadline = Instant::now() + Duration::from_secs(2);
        while !self.shared.open().is_empty() && Instant::now() < deadline {
            thread::sleep(SLICE);
        }
    }
}

impl Shared {
    fn open(&self) -> MutexGuard<'_, HashMap<u64, Open>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Takes connections until the relay closes, each on a thread of its own.
fn accept(shared: &Arc<Shared>, listener: TcpListener) {
    let mut number = 0;
    while !shared.closed.load(Ordering::SeqCst) {
        let Ok((stream, _)) = listener.accept() else {
            thread::sleep(SLICE);
            continue;
        };
        number += 1;
        admit(shared, stream, number);
    }
    port::close(listener);
}

fn admit(shared: &Arc<Shared>, mut stream: TcpStream, number: u64) {
    if stream.set_write_timeout(Some(shared.bounds.write)).is_err() {
        return;
    }
    if shared.open().len() >= shared.bounds.open {
        // A new socket takes this much without waiting.
        refuse(&mut stream, Failure::Busy);
        return;
    }
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let stop = Arc::new(AtomicBool::new(false));
    let open = Open {
        stream: clone,
        stop: Arc::clone(&stop),
    };
    shared.open().insert(number, open);
    let theirs = Arc::clone(shared);
    let spawned = thread::Builder::new()
        .name("cloud-relay-request".into())
        .spawn(move || {
            serve(&theirs, stream, &stop);
            theirs.open().remove(&number);
        });
    if spawned.is_err() {
        shared.open().remove(&number);
    }
}

fn serve(shared: &Shared, mut stream: TcpStream, stop: &AtomicBool) {
    // A title request says nothing of why the answer beside it failed.
    let mut beside_the_answer = false;
    let answered = read_request(shared, &mut stream).and_then(|request| {
        beside_the_answer = !request.offers_tools;
        forward(shared, &mut stream, &request, stop)
    });
    match answered {
        Ok(()) => _ = stream.shutdown(Shutdown::Write),
        Err(failure) => {
            // Before OpenCode hears of it, so that it is there once it has.
            if !beside_the_answer {
                shared.failures.keep(failure);
            }
            refuse(&mut stream, failure);
            discard(&mut stream);
        }
    }
}

/// Reads one request. Nothing of its body is looked at before its head is
/// found to be the launch's.
fn read_request(shared: &Shared, stream: &mut TcpStream) -> Result<Translated, Failure> {
    let deadline = Instant::now() + shared.bounds.arrival;
    let mut received = Vec::new();
    let end = loop {
        let end = received.windows(4).position(|four| four == b"\r\n\r\n");
        if let Some(end) = end.filter(|end| *end <= shared.bounds.head) {
            break end;
        }
        let too_long = end.is_some() || received.len() > shared.bounds.head;
        if too_long || !read_more(stream, deadline, &mut received) {
            return Err(Failure::Outsider);
        }
    };
    let host = shared.address.socket().to_string();
    let authorization = format!("Bearer {}", shared.token);
    let length = admitted(&received[..end], &host, &authorization).ok_or(Failure::Outsider)?;
    if length > MAX_REQUEST {
        return Err(Failure::Cloud(CloudError::RequestTooLarge));
    }
    let mut body = received.split_off(end + 4);
    while body.len() < length {
        if !read_more(stream, deadline, &mut body) {
            return Err(Failure::Cloud(CloudError::BadRequest));
        }
    }
    // More than it said it would send: where it ends is not certain.
    if body.len() > length {
        return Err(Failure::Cloud(CloudError::BadRequest));
    }
    translate::request(&body).map_err(Failure::Unfit)
}

/// Takes in the next bytes. False once no more come in time.
fn read_more(stream: &mut TcpStream, deadline: Instant, into: &mut Vec<u8>) -> bool {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
        return false;
    }
    let mut chunk = [0; 8192];
    match stream.read(&mut chunk) {
        Ok(0) => false,
        Ok(read) => {
            into.extend_from_slice(&chunk[..read]);
            true
        }
        Err(error) => error.kind() == ErrorKind::Interrupted,
    }
}

/// The length of the body, if `head` is a chat request with this relay's Host
/// and token, from no web page, and framed in only one way.
fn admitted(head: &[u8], host: &str, authorization: &str) -> Option<usize> {
    let head = std::str::from_utf8(head).ok()?;
    let mut lines = head.split("\r\n");
    if lines.next()? != "POST /v1/chat/completions HTTP/1.1" {
        return None;
    }
    let [mut named_host, mut login, mut length, mut kind] = [None; 4];
    for line in lines {
        let (name, value) = header(line)?;
        let slot = match name.to_ascii_lowercase().as_str() {
            "host" => &mut named_host,
            "authorization" => &mut login,
            "content-length" => &mut length,
            "content-type" => &mut kind,
            // A browser names the page that asks. The rest change the framing.
            "origin" | "transfer-encoding" | "content-encoding" | "expect" | "upgrade" => {
                return None;
            }
            _ => continue,
        };
        // Said twice, even alike, it is ambiguous.
        if slot.replace(value).is_some() {
            return None;
        }
    }
    let ours = named_host? == host && same(login?.as_bytes(), authorization.as_bytes());
    let json = kind?.split(';').next()?.trim() == "application/json";
    let length = length?;
    let digits = !length.is_empty() && length.bytes().all(|byte| byte.is_ascii_digit());
    (ours && json && digits).then(|| length.parse().ok())?
}

/// A header's name and value, if the line is nothing but one of each. A folded
/// line, a space before the colon and a stray line break are not.
fn header(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.split_once(':')?;
    let token = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
    let plain = |byte: u8| byte == b'\t' || (b' '..=b'~').contains(&byte);
    let fine = !name.is_empty() && name.bytes().all(token) && value.bytes().all(plain);
    fine.then(|| (name, value.trim_matches([' ', '\t'])))
}

/// Whether both are equal, in a time that tells only their lengths.
fn same(given: &[u8], expected: &[u8]) -> bool {
    let differs = given
        .iter()
        .zip(expected)
        .fold(0, |all, (a, b)| std::hint::black_box(all | (a ^ b)));
    given.len() == expected.len() && differs == 0
}

/// Sends `request` to the gateway and its answer to OpenCode. An error after
/// the answer has begun goes into it; one before is returned.
fn forward(
    shared: &Shared,
    stream: &mut TcpStream,
    request: &Translated,
    stop: &AtomicBool,
) -> Result<(), Failure> {
    let done = AtomicBool::new(false);
    let watched = stream.try_clone().map_err(|_| Failure::Outsider)?;
    thread::scope(|scope| {
        scope.spawn(|| watch(watched, stop, &done));
        let forwarded = send(shared, stream, request, stop);
        done.store(true, Ordering::SeqCst);
        forwarded
    })
}

/// Sets `stop` as soon as OpenCode hangs up, so that no more is paid for. It
/// has sent its whole request, so anything more counts as the same.
fn watch(mut stream: TcpStream, stop: &AtomicBool, done: &AtomicBool) {
    if stream.set_read_timeout(Some(SLICE)).is_err() {
        stop.store(true, Ordering::SeqCst);
        return;
    }
    while !done.load(Ordering::SeqCst) {
        match stream.read(&mut [0]) {
            Err(error) if is_waiting(&error) => {}
            _ => {
                stop.store(true, Ordering::SeqCst);
                return;
            }
        }
    }
}

fn is_waiting(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

fn send(
    shared: &Shared,
    stream: &mut TcpStream,
    request: &Translated,
    stop: &AtomicBool,
) -> Result<(), Failure> {
    let upstream = &shared.upstream;
    if !(upstream.may_send)() {
        return Err(Failure::NotAllowed);
    }
    // Read for this request alone, and gone when it ends.
    let key = upstream.keyring.key(&upstream.var).map_err(Failure::Key)?;
    let outgoing = Request {
        messages: &request.messages,
        tools: &request.tools,
        max_tokens: request.max_tokens,
        stream: request.stream,
    };
    let mut begun = false;
    let sent = upstream.client.send(&key, &outgoing, stop, &mut |piece| {
        // The client has read it as JSON already.
        let Ok(mut object) = serde_json::from_str(piece) else {
            return;
        };
        translate::answer(&mut object);
        if write_event(stream, &mut begun, &object.to_string()).is_err() {
            stop.store(true, Ordering::SeqCst);
        }
    });
    let answer = match sent {
        Ok(answer) => answer,
        Err(error) if begun => {
            if request.offers_tools {
                shared.failures.keep(Failure::Cloud(error));
            }
            let failed = write_event(stream, &mut begun, &error_in_stream(error));
            // A connection that takes nothing gets no word of it.
            drop(failed);
            return Ok(());
        }
        Err(error) => return Err(Failure::Cloud(error)),
    };
    let written = match answer.whole {
        Some(mut whole) => {
            translate::answer(&mut whole);
            write_whole(stream, 200, &whole.to_string())
        }
        None => write_event(stream, &mut begun, "[DONE]"),
    };
    // The answer is paid for, whether or not OpenCode still takes it.
    drop(written);
    Ok(())
}

fn write_event(stream: &mut TcpStream, begun: &mut bool, data: &str) -> io::Result<()> {
    if !*begun {
        stream.write_all(STREAM_HEAD.as_bytes())?;
        *begun = true;
    }
    stream.write_all(format!("data: {data}\n\n").as_bytes())
}

/// An error inside an answer that has begun. OpenCode reads `code` as a status,
/// and tries again after some: never after 400.
fn error_in_stream(error: CloudError) -> String {
    error_body(&error.to_string(), 400)
}

fn error_body(message: &str, code: u16) -> String {
    json!({ "error": { "message": message, "type": "rook_relay", "code": code } }).to_string()
}

/// A whole response. `x-should-retry` tells OpenCode not to ask again, which
/// would cost money.
fn write_whole(stream: &mut TcpStream, status: u16, body: &str) -> io::Result<()> {
    let response = format!(
        "HTTP/1.1 {status} Rook\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         x-should-retry: false\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes())
}

fn refuse(stream: &mut TcpStream, failure: Failure) {
    let (status, message) = failure.told();
    let written = write_whole(stream, status, &error_body(&message, status));
    drop(written);
}

/// Reads away what is left of a refused request: closing with bytes unread
/// would reset the connection, and the refusal could be lost with it.
fn discard(stream: &mut TcpStream) {
    let _ = stream.shutdown(Shutdown::Write);
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut read = 0;
    let mut away = Vec::new();
    while read <= MAX_REQUEST && read_more(stream, deadline, &mut away) {
        read += away.len();
        away.clear();
    }
}

impl Failure {
    /// The status and Rook's own words. No status is 413, after which OpenCode
    /// would summarize the conversation by another paid request and try again.
    fn told(self) -> (u16, String) {
        match self {
            Failure::Outsider => (403, "Rook refused this request.".into()),
            Failure::Busy => (503, "Rook's relay takes no more connections now.".into()),
            Failure::Unfit(unfit) => (400, unfit.to_string()),
            Failure::NotAllowed => (403, "Rook may not send this to the cloud.".into()),
            Failure::Key(error) => (401, error.to_string()),
            Failure::Cloud(error) => (status_of(error), error.to_string()),
        }
    }
}

fn status_of(error: CloudError) -> u16 {
    match error {
        CloudError::BadRequest | CloudError::RequestTooLarge | CloudError::NoZeroRetention => 400,
        CloudError::KeyRefused => 401,
        CloudError::BudgetSpent | CloudError::NoCredit => 402,
        CloudError::NotEligible => 403,
        CloudError::Limited => 429,
        CloudError::NoCurl => 500,
        CloudError::Stopped | CloudError::Unavailable => 503,
        CloudError::TimedOut => 504,
        CloudError::Unreachable
        | CloudError::Certificate
        | CloudError::Refused
        | CloudError::Failed
        | CloudError::CutShort
        | CloudError::TooLarge
        | CloudError::Unexpected => 502,
    }
}
