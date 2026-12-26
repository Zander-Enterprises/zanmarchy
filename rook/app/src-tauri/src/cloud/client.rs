//! One chat request to the gateway by the system's curl, as Rook has no TLS of
//! its own. The key and the body go in on its input. See docs/rook-cloud.md.

use std::fmt;
use std::io::{self, Read, Write};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::key::Key;
use crate::hub::api::curl::{Reaped, leave_no_core_dump, quoted};

/// The one model asked for, by its dated name. No list of others is ever sent.
pub const MODEL: &str = "deepseek/deepseek-v4.1-flash-1214";
/// A full path, so that no other `curl` on PATH is handed the key.
const PROGRAM: &str = "/usr/bin/curl";
/// The one place a request goes.
const URL: &str = "https://ai-gateway.vercel.sh/v1/chat/completions";
/// The most a request's body may hold.
pub(super) const MAX_REQUEST: usize = 2 * 1024 * 1024;
/// The fields a message may have, and a tool's function.
const MESSAGE_FIELDS: [&str; 5] = ["role", "content", "name", "tool_calls", "tool_call_id"];
const FUNCTION_FIELDS: [&str; 4] = ["name", "description", "parameters", "strict"];

/// What the caller may choose. The client adds everything else.
pub struct Request<'a> {
    /// In the form of the chat completions API.
    pub messages: &'a [Value],
    pub tools: &'a [Value],
    /// The most the model may write, in tokens.
    pub max_tokens: u32,
    pub stream: bool,
}

/// The tokens the gateway counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

/// A finished answer. No `Debug`: it holds the answer's text.
#[derive(Default)]
pub struct Answer {
    /// The gateway's number for this generation, if it sent one.
    pub id: Option<String>,
    /// None means that the gateway didn't say, not that nothing was used.
    pub usage: Option<Usage>,
    /// The whole answer of a request without streaming.
    pub whole: Option<Value>,
}

/// Why there is no answer. No kind holds the gateway's words or the prompt's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudError {
    BadRequest,
    RequestTooLarge,
    NoCurl,
    Stopped,
    TimedOut,
    Unreachable,
    Certificate,
    NoZeroRetention,
    NotEligible,
    BudgetSpent,
    NoCredit,
    KeyRefused,
    Limited,
    Unavailable,
    Refused,
    /// The gateway reported an error inside an answer it had begun.
    Failed,
    CutShort,
    TooLarge,
    Unexpected,
}

/// How long and how much an answer may be.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub total: Duration,
    /// Without a word, while streaming.
    pub idle: Duration,
    pub line: usize,
    pub answer: usize,
}

/// How curl is started.
pub struct Client {
    program: &'static str,
    pub(super) limits: Limits,
    #[cfg(test)]
    pub(super) seam: Seam,
}

/// What tests change. None of it is in the shipped program.
#[cfg(test)]
#[derive(Default)]
pub(super) struct Seam {
    /// A stand-in on loopback, spoken to in plain http.
    pub address: Option<String>,
    /// Arguments before curl's own, for a stand-in program.
    pub before: Vec<std::ffi::OsString>,
}

pub const GATEWAY: Client = Client {
    program: PROGRAM,
    limits: Limits {
        total: Duration::from_secs(600),
        idle: Duration::from_secs(120),
        line: 256 * 1024,
        answer: 32 * 1024 * 1024,
    },
    #[cfg(test)]
    seam: Seam {
        address: None,
        before: Vec::new(),
    },
};

impl Client {
    #[cfg(test)]
    pub(super) fn stand_in(before: Vec<std::ffi::OsString>) -> Client {
        Client {
            program: "/bin/sh",
            seam: Seam {
                address: None,
                before,
            },
            ..GATEWAY
        }
    }

    #[cfg(test)]
    pub(super) fn missing() -> Client {
        Client {
            program: "/nonexistent/curl",
            ..GATEWAY
        }
    }

    /// Sends `request` once, never again, whatever comes back. Each piece of a
    /// streamed answer goes to `piece` as the JSON text the gateway sent.
    /// Setting `stop` ends curl.
    pub fn send(
        &self,
        key: &Key,
        request: &Request<'_>,
        stop: &AtomicBool,
        piece: &mut dyn FnMut(&str),
    ) -> Result<Answer, CloudError> {
        let body = body(request)?;
        if stop.load(Ordering::SeqCst) {
            return Err(CloudError::Stopped);
        }
        #[cfg(test)]
        crate::test_wall::require();
        let spawned = self.command().spawn();
        let mut child = Reaped(spawned.map_err(|_| CloudError::NoCurl)?);
        hand_over(&mut child.0, self.config(key, &body))?;
        let idle = if request.stream {
            self.limits.idle
        } else {
            self.limits.total
        };
        let mut incoming = Incoming::new(&mut child.0, self.limits, idle, stop)?;
        let Some(status) = incoming.status()? else {
            return Err(incoming.never_answered(&mut child.0));
        };
        if status != 200 {
            return Err(refusal(status, &incoming.rest()?));
        }
        if request.stream {
            incoming.pieces(&mut child.0, piece)
        } else {
            incoming.whole(&mut child.0)
        }
    }

    fn url(&self) -> String {
        #[cfg(test)]
        if let Some(address) = &self.seam.address {
            assert!(address.starts_with("http://127.0.0.1:"), "loopback only");
            return format!("{address}/v1/chat/completions");
        }
        URL.to_string()
    }

    fn scheme(&self) -> &'static str {
        #[cfg(test)]
        if self.seam.address.is_some() {
            return "http";
        }
        "https"
    }

    /// curl with no environment, so no proxy or other setting of Rook's reaches
    /// it. Redirects are followed only with `--location`, and a request is
    /// repeated only with `--retry`; neither is given.
    fn command(&self) -> Command {
        let mut command = Command::new(self.program);
        command.env_clear();
        #[cfg(test)]
        command.args(&self.seam.before);
        command
            // First, so that no curlrc is read.
            .arg("-q")
            .args(["--silent", "--globoff", "--noproxy", "*"])
            .args(["--proto", &format!("={}", self.scheme())])
            .args(["--max-time", &self.limits.total.as_secs_f64().to_string()])
            .args(["--no-buffer", "--include", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        leave_no_core_dump(&mut command);
        command
    }

    /// What curl reads. `data-raw`, so that no body names a file to send.
    fn config(&self, key: &Key, body: &str) -> String {
        let authorization = format!("Authorization: Bearer {}", key.secret());
        format!(
            "url = {}\nheader = {}\nheader = \"Content-Type: application/json\"\n\
             header = \"Expect:\"\ndata-raw = {}\n",
            quoted(&self.url()),
            quoted(&authorization),
            quoted(body),
        )
    }
}

/// The body sent: these fields and no others, and always with zero retention.
fn body(request: &Request<'_>) -> Result<String, CloudError> {
    let allowed = !request.messages.is_empty()
        && request.max_tokens > 0
        && request.messages.iter().all(is_message)
        && request.tools.iter().all(is_function);
    if !allowed {
        return Err(CloudError::BadRequest);
    }
    let mut body = json!({
        "model": MODEL,
        "messages": request.messages,
        "max_tokens": request.max_tokens,
        "stream": request.stream,
        "providerOptions": { "gateway": { "zeroDataRetention": true } },
    });
    if request.stream {
        // Without it a stream does not say what it used.
        body["stream_options"] = json!({ "include_usage": true });
    }
    if !request.tools.is_empty() {
        body["tools"] = json!(request.tools);
    }
    let body = body.to_string();
    if body.len() > MAX_REQUEST {
        return Err(CloudError::RequestTooLarge);
    }
    Ok(body)
}

fn has_only(value: &Value, allowed: &[&str]) -> bool {
    value
        .as_object()
        .is_some_and(|fields| fields.keys().all(|name| allowed.contains(&name.as_str())))
}

/// The allowed fields, and the `reasoning` that the model may ask to get back
/// with its own tool calls: as text, and nowhere else.
fn is_message(message: &Value) -> bool {
    let Some(fields) = message.as_object() else {
        return false;
    };
    let calls_tools = message["role"] == "assistant" && message["tool_calls"].is_array();
    fields.iter().all(|(name, value)| {
        MESSAGE_FIELDS.contains(&name.as_str())
            || (name == "reasoning" && calls_tools && value.is_string())
    })
}

/// A tool that the caller runs itself, never one the gateway would run.
fn is_function(tool: &Value) -> bool {
    has_only(tool, &["type", "function"])
        && tool["type"] == "function"
        && has_only(&tool["function"], &FUNCTION_FIELDS)
}

/// Writes `config` to curl from a thread, so that the time limits hold even if
/// it isn't read. Ending curl ends the thread.
fn hand_over(child: &mut Child, config: String) -> Result<(), CloudError> {
    let mut input = child.stdin.take().ok_or(CloudError::Unexpected)?;
    let writer = thread::Builder::new().name(format!("cloud-in-{}", child.id()));
    // A curl that ended early is judged by how it ended.
    let spawned = writer.spawn(move || {
        let _ = input.write_all(config.as_bytes());
    });
    spawned.map(|_| ()).map_err(|_| CloudError::Unexpected)
}

/// What curl writes, read within the limits.
struct Incoming<'a> {
    chunks: Receiver<io::Result<Vec<u8>>>,
    held: Vec<u8>,
    taken: usize,
    limits: Limits,
    idle: Duration,
    deadline: Instant,
    stop: &'a AtomicBool,
}

impl<'a> Incoming<'a> {
    fn new(
        child: &mut Child,
        limits: Limits,
        idle: Duration,
        stop: &'a AtomicBool,
    ) -> Result<Self, CloudError> {
        let output = child.stdout.take().ok_or(CloudError::Unexpected)?;
        let (sender, chunks) = mpsc::sync_channel(4);
        let reader = thread::Builder::new().name(format!("cloud-out-{}", child.id()));
        let spawned = reader.spawn(move || pass_on(output, |chunk| sender.send(chunk).is_ok()));
        spawned.map_err(|_| CloudError::Unexpected)?;
        Ok(Incoming {
            chunks,
            held: Vec::new(),
            taken: 0,
            limits,
            idle,
            deadline: Instant::now() + limits.total,
            stop,
        })
    }

    fn check(&self) -> Result<(), CloudError> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(CloudError::Stopped);
        }
        if Instant::now() >= self.deadline {
            return Err(CloudError::TimedOut);
        }
        Ok(())
    }

    /// Takes in the next bytes. False when curl has written all.
    fn more(&mut self) -> Result<bool, CloudError> {
        let silent = Instant::now() + self.idle;
        loop {
            self.check()?;
            match self.chunks.recv_timeout(super::SLICE) {
                Ok(Ok(chunk)) => {
                    self.taken += chunk.len();
                    if self.taken > self.limits.answer {
                        return Err(CloudError::TooLarge);
                    }
                    self.held.extend(chunk);
                    return Ok(true);
                }
                Ok(Err(_)) => return Err(CloudError::Unexpected),
                Err(RecvTimeoutError::Disconnected) => return Ok(false),
                Err(RecvTimeoutError::Timeout) if Instant::now() >= silent => {
                    return Err(CloudError::TimedOut);
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// The next whole line without its break. None when no other one comes.
    fn line(&mut self) -> Result<Option<String>, CloudError> {
        loop {
            self.check()?;
            let end = self.held.iter().position(|byte| *byte == b'\n');
            if end.unwrap_or(self.held.len()) > self.limits.line {
                return Err(CloudError::TooLarge);
            }
            if let Some(end) = end {
                let mut line: Vec<u8> = self.held.drain(..=end).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                let line = String::from_utf8(line).map_err(|_| CloudError::Unexpected)?;
                return Ok(Some(line));
            }
            if !self.more()? {
                return Ok(None);
            }
        }
    }

    /// All that is left.
    fn rest(&mut self) -> Result<Vec<u8>, CloudError> {
        while self.more()? {}
        Ok(std::mem::take(&mut self.held))
    }

    /// The status, once its headers have passed. None if curl wrote no whole
    /// set of headers.
    fn status(&mut self) -> Result<Option<u16>, CloudError> {
        loop {
            let Some(first) = self.line()? else {
                return Ok(None);
            };
            let status: u16 = first
                .split(' ')
                .nth(1)
                .filter(|_| first.starts_with("HTTP/"))
                .and_then(|code| code.parse().ok())
                .ok_or(CloudError::Unexpected)?;
            loop {
                match self.line()? {
                    None => return Ok(None),
                    Some(header) if header.is_empty() => break,
                    Some(_) => {}
                }
            }
            // A 1xx answer comes before the real one.
            if status >= 200 {
                return Ok(Some(status));
            }
        }
    }

    /// curl's exit code, once its output has ended.
    fn exit_code(&self, child: &mut Child) -> Result<Option<i32>, CloudError> {
        loop {
            self.check()?;
            let soon = Instant::now() + super::SLICE;
            if let Some(status) = super::ended_by(child, soon) {
                return Ok(status.code());
            }
        }
    }

    /// Why curl's output ended without an answer.
    fn never_answered(&self, child: &mut Child) -> CloudError {
        match self.exit_code(child) {
            Err(error) => error,
            Ok(Some(28)) => CloudError::TimedOut,
            // The name, the connection or TLS setup failed, or it hung up unheard.
            Ok(Some(6 | 7 | 35 | 52)) => CloudError::Unreachable,
            Ok(Some(60)) => CloudError::Certificate,
            Ok(_) => CloudError::Unexpected,
        }
    }

    /// An answer that came as one object.
    fn whole(mut self, child: &mut Child) -> Result<Answer, CloudError> {
        let body = self.rest()?;
        match self.exit_code(child)? {
            Some(0) => {}
            Some(28) => return Err(CloudError::TimedOut),
            _ => return Err(CloudError::CutShort),
        }
        let mut answer = Answer::default();
        let whole = answer.note(&body)?;
        answer.whole = Some(whole);
        Ok(answer)
    }

    /// A streamed answer, which is whole only once it says `[DONE]`.
    fn pieces(
        mut self,
        child: &mut Child,
        piece: &mut dyn FnMut(&str),
    ) -> Result<Answer, CloudError> {
        let mut answer = Answer::default();
        while let Some(line) = self.line()? {
            // Other lines are comments that keep the connection open, or empty.
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data == "[DONE]" {
                return Ok(answer);
            }
            answer.note(data.as_bytes())?;
            piece(data);
        }
        match self.exit_code(child)? {
            Some(28) => Err(CloudError::TimedOut),
            _ => Err(CloudError::CutShort),
        }
    }
}

/// Reads curl's output to its end, or until no one takes it.
fn pass_on(mut output: ChildStdout, take: impl Fn(io::Result<Vec<u8>>) -> bool) {
    let mut chunk = [0; 8192];
    loop {
        match output.read(&mut chunk) {
            Ok(0) => return,
            Ok(read) => {
                if !take(Ok(chunk[..read].to_vec())) {
                    return;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                take(Err(error));
                return;
            }
        }
    }
}

impl Answer {
    /// Reads one object of the answer and keeps its number and usage.
    fn note(&mut self, text: &[u8]) -> Result<Value, CloudError> {
        let object: Value = serde_json::from_slice(text).map_err(|_| CloudError::Unexpected)?;
        if !object.is_object() {
            return Err(CloudError::Unexpected);
        }
        if !object["error"].is_null() {
            return Err(CloudError::Failed);
        }
        if let Some(id) = object["id"].as_str().filter(|id| is_id(id)) {
            self.id = Some(id.to_string());
        }
        let count = |name: &str| object["usage"][name].as_u64();
        if let (Some(prompt_tokens), Some(completion_tokens)) =
            (count("prompt_tokens"), count("completion_tokens"))
        {
            self.usage = Some(Usage {
                prompt_tokens,
                completion_tokens,
            });
        }
        Ok(object)
    }
}

/// Short, and nothing but what such a number is made of.
fn is_id(text: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
    !text.is_empty() && text.len() <= 200 && text.bytes().all(plain)
}

/// What a status that isn't 200 means. Only the error's type is looked at.
fn refusal(status: u16, body: &[u8]) -> CloudError {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    match (status, body["error"]["type"].as_str()) {
        (400, Some("no_zdr_providers_available")) => CloudError::NoZeroRetention,
        (403, Some("permission_denied")) => CloudError::NotEligible,
        (402, Some("quota_for_entity_exceeded")) => CloudError::BudgetSpent,
        (402, Some("insufficient_funds")) => CloudError::NoCredit,
        (401, _) => CloudError::KeyRefused,
        (429, _) => CloudError::Limited,
        (500..=599, _) => CloudError::Unavailable,
        _ => CloudError::Refused,
    }
}

impl fmt::Display for CloudError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CloudError::BadRequest => "Rook won't send this request to the AI Gateway.",
            CloudError::RequestTooLarge => "This request is too large for the AI Gateway.",
            CloudError::NoCurl => "Rook can't run /usr/bin/curl, which it reaches the cloud with.",
            CloudError::Stopped => "Stopped.",
            CloudError::TimedOut => "The AI Gateway didn't answer in time.",
            CloudError::Unreachable => "Rook can't reach the AI Gateway.",
            CloudError::Certificate => "The AI Gateway's certificate isn't trusted.",
            CloudError::NoZeroRetention => {
                "The AI Gateway has no provider for this model that keeps no data, \
                 so nothing was answered."
            }
            CloudError::NotEligible => "Your AI Gateway account may not use this.",
            CloudError::BudgetSpent => "The spending limit set at Vercel is reached.",
            CloudError::NoCredit => {
                "The AI Gateway's credit is used up. You can add some at Vercel."
            }
            CloudError::KeyRefused => "The AI Gateway refused the key.",
            CloudError::Limited => "The AI Gateway takes no more requests for now.",
            CloudError::Unavailable => "The AI Gateway can't answer right now.",
            CloudError::Refused => "The AI Gateway refused the request.",
            CloudError::Failed => "The AI Gateway ended the answer with an error.",
            CloudError::CutShort => "The answer from the AI Gateway was cut short.",
            CloudError::TooLarge => "The answer from the AI Gateway is too large.",
            CloudError::Unexpected => "Rook can't read the AI Gateway's answer.",
        })
    }
}

impl std::error::Error for CloudError {}
