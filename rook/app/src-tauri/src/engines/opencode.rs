//! The adapter for OpenCode, which runs local models. It polls the server for
//! what waits, rather than follow its events, so none can be missed. It refuses
//! a question that doesn't fit its tool call, which the owner sees. An answer
//! it doesn't expect ends the request, and with it every call that waits. See
//! "OpenCode" in docs/rook-engines.md.

use std::collections::{HashSet, VecDeque};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Answer, Engine, EngineError, EngineSession, Event, RequestId, Start, Stopper};
use crate::policy::{Action, Field, Refusal, Tool, plain};
use crate::runtime::opencode::{Launch, OpenCode, refuse_mercurial};
use crate::runtime::{Runtime, RuntimeError};

/// Rook's OpenCode config offers this one and no other tool.
pub static TOOLS: [Tool; 1] = [Tool {
    name: "read",
    action: Action::Read,
    fields: &[
        ("path", Field::Path),
        ("offset", Field::Shown),
        ("limit", Field::Shown),
    ],
}];

/// For one request to the server.
const LIMIT: Duration = Duration::from_secs(10);
/// How long OpenCode may be idle without having said how the answer ended, and
/// how long it may still work on an earlier request.
const SETTLE: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(100);
/// The most messages OpenCode lists at once. The runtime allows this number
/// only.
const PAGE: usize = 200;

/// OpenCode for one local model with `context` tokens.
pub struct Adapter {
    runtime: Arc<Runtime>,
    model: String,
    context: u32,
    /// `SETTLE`, except in tests.
    settle: Duration,
}

impl Adapter {
    pub fn new(runtime: Arc<Runtime>, model: &str, context: u32) -> Adapter {
        Adapter {
            runtime,
            model: model.to_string(),
            context,
            settle: SETTLE,
        }
    }

    #[cfg(test)]
    fn settling_within(mut self, settle: Duration) -> Adapter {
        self.settle = settle;
        self
    }
}

impl Engine for Adapter {
    fn tools(&self) -> &'static [Tool] {
        &TOOLS
    }

    fn start(&mut self, start: &Start) -> Result<Box<dyn EngineSession>, EngineError> {
        if !self.runtime.opencode_gets(start.env()) {
            return Err(odd("it would start with another environment"));
        }
        let folder = start.folder();
        let directory = folder
            .to_str()
            .ok_or_else(|| odd("it can't be given a folder whose name isn't UTF-8"))?;
        refuse_mercurial(folder).map_err(failed)?;
        let opencode = self
            .runtime
            .opencode(&self.model, self.context)
            .map_err(failed)?;
        let body = json!({
            "model": opencode.model(), "location": { "directory": directory },
        });
        let session = opencode
            .call("POST", "/api/session", Some(&body), LIMIT)
            .map_err(failed)?;
        Ok(Box::new(Session {
            runtime: Arc::clone(&self.runtime),
            launch: opencode.launch().clone(),
            id: text(&session["data"]["id"])?.to_string(),
            folder: folder.to_path_buf(),
            model: self.model.clone(),
            settle: self.settle,
            request: Arc::new(Mutex::new(Request::Over)),
            before: None,
            events: VecDeque::new(),
            open: None,
            answered: HashSet::new(),
        }))
    }
}

/// How the last request stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    Runs,
    /// Its stopper was called.
    Stopped,
    /// It is complete, failed, or was replaced by the next one.
    Over,
}

struct Session {
    runtime: Arc<Runtime>,
    /// The start of OpenCode that knows this session.
    launch: Launch,
    id: String,
    folder: PathBuf,
    model: String,
    settle: Duration,
    /// One for each request, so an old stopper can't end a later one. Held
    /// while a "yes" is sent, so that a stop comes before or after it.
    request: Arc<Mutex<Request>>,
    /// The newest message from before the request.
    before: Option<String>,
    events: VecDeque<Event>,
    /// The permission request Rook has to answer.
    open: Option<RequestId>,
    /// Every permission request that got its one answer.
    answered: HashSet<String>,
}

impl EngineSession for Session {
    fn folder(&mut self) -> Result<PathBuf, EngineError> {
        let runtime = Arc::clone(&self.runtime);
        let opencode = runtime.opencode_again(&self.launch).map_err(failed)?;
        let session = self.get(&opencode, "")?;
        Ok(text(&session["data"]["location"]["directory"])?.into())
    }

    fn send(&mut self, model: &str, prompt: &str) -> Result<Stopper, EngineError> {
        self.give_up();
        self.events.clear();
        self.open = None;
        if model != self.model {
            return Err(odd(&format!("it was started for {}", self.model)));
        }
        // OpenCode may look at the folder afresh for each request.
        refuse_mercurial(&self.folder).map_err(failed)?;
        let runtime = Arc::clone(&self.runtime);
        let opencode = runtime.opencode_again(&self.launch).map_err(failed)?;
        self.wait_until_idle(&opencode)?;
        let messages = self.messages(&opencode)?;
        self.before = match messages.first() {
            Some(newest) => Some(text(&newest["id"])?.to_string()),
            None => None,
        };
        self.request = Arc::new(Mutex::new(Request::Runs));
        // Text only: OpenCode would read an attached file without asking.
        if let Err(error) = self.post(&opencode, "prompt", &json!({ "text": prompt })) {
            self.give_up();
            return Err(error);
        }
        Ok(self.stopper())
    }

    fn next_event(&mut self) -> Result<Event, EngineError> {
        self.still_runs()?;
        if self.open.is_some() {
            return Err(EngineError::Waiting);
        }
        if self.events.is_empty()
            && let Err(error) = self.wait()
        {
            return Err(self.end_with(error));
        }
        let event = self
            .events
            .pop_front()
            .ok_or_else(|| odd("it said nothing"))?;
        if let Event::Done { .. } = event {
            *lock(&self.request) = Request::Over;
        }
        Ok(event)
    }

    fn answer(&mut self, id: &RequestId, answer: Answer) -> Result<(), EngineError> {
        self.still_runs()?;
        if self.open.as_ref() != Some(id) {
            return Err(EngineError::NothingToAnswer);
        }
        self.open = None;
        let sent = self.send_answer(&id.0, &answer);
        sent.map_err(|error| self.end_with(error))
    }
}

impl Session {
    fn stopper(&self) -> Stopper {
        let runtime = Arc::clone(&self.runtime);
        let request = Arc::clone(&self.request);
        let (launch, id) = (self.launch.clone(), self.id.clone());
        Arc::new(move || {
            let mut request = lock(&request);
            if *request == Request::Runs {
                *request = Request::Stopped;
                // If this fails, a call that waits still never gets a "yes".
                let _ = runtime.interrupt_opencode(&launch, &id);
            }
        })
    }

    /// Ends the request, unless it is over.
    fn give_up(&self) {
        let mut request = lock(&self.request);
        if *request != Request::Over {
            *request = Request::Over;
            let _ = self.runtime.interrupt_opencode(&self.launch, &self.id);
        }
    }

    /// Ends the request because of `error`, or says that it was stopped.
    fn end_with(&self, error: EngineError) -> EngineError {
        if *lock(&self.request) == Request::Stopped {
            return EngineError::Stopped;
        }
        self.give_up();
        error
    }

    fn still_runs(&self) -> Result<(), EngineError> {
        match *lock(&self.request) {
            Request::Runs => Ok(()),
            Request::Stopped => Err(EngineError::Stopped),
            Request::Over => Err(odd("no request runs")),
        }
    }

    /// Waits until there is an event, or an error that ends the request.
    fn wait(&mut self) -> Result<(), EngineError> {
        let runtime = Arc::clone(&self.runtime);
        let opencode = runtime.opencode_again(&self.launch).map_err(failed)?;
        let mut idle_since = None;
        loop {
            self.still_runs()?;
            if self.read_ask(&opencode)? {
                return Ok(());
            }
            if self.is_active(&opencode)? {
                idle_since = None;
            } else {
                if self.read_answer(&opencode)? {
                    return Ok(());
                }
                if idle_since.get_or_insert_with(Instant::now).elapsed() > self.settle {
                    return Err(odd("it stopped without saying how the answer ended"));
                }
            }
            thread::sleep(TICK);
        }
    }

    fn wait_until_idle(&self, opencode: &OpenCode<'_>) -> Result<(), EngineError> {
        let started = Instant::now();
        while self.is_active(opencode)? || !self.asks(opencode)?.is_empty() {
            if started.elapsed() > self.settle {
                return Err(odd("it still works on an earlier request"));
            }
            thread::sleep(TICK);
        }
        Ok(())
    }

    /// Takes the first permission request that waits, if any. One that doesn't
    /// fit its tool call is refused here. Returns whether there is an event.
    fn read_ask(&mut self, opencode: &OpenCode<'_>) -> Result<bool, EngineError> {
        let asks = self.asks(opencode)?;
        let Some(ask) = asks.first() else {
            return Ok(false);
        };
        let id = text(&ask["id"])?;
        if ask["sessionID"] != self.id.as_str() {
            return Err(odd("it asked for another session"));
        }
        if self.answered.contains(id) {
            return Err(odd("it asked what was already answered"));
        }
        let call = self.call_of(opencode, ask)?;
        let name = tool_name(call.as_ref(), ask);
        match self.input_of(ask, call.as_ref()) {
            Ok(input) => {
                let id = RequestId(id.to_string());
                self.open = Some(id.clone());
                self.events.push_back(Event::Tool { id, name, input });
            }
            Err(why) => {
                self.reply(opencode, id, &no(why))?;
                self.push_refused(name, why);
                self.note_others(opencode, &asks, id)?;
            }
        }
        Ok(true)
    }

    /// The tool call a permission request is for, if it is clear which.
    fn call_of(&self, opencode: &OpenCode<'_>, ask: &Value) -> Result<Option<Value>, EngineError> {
        let source = &ask["source"];
        let (Some(message), Some(call)) = (source["messageID"].as_str(), source["id"].as_str())
        else {
            return Ok(None);
        };
        let message = self.get(opencode, &format!("/message/{message}"))?;
        // The model picks a call's ID, so two could share one.
        let mut same = list(&message["data"]["content"])?
            .iter()
            .filter(|part| part["type"] == "tool" && part["id"] == call);
        match (same.next(), same.next()) {
            (Some(part), None) => Ok(Some(part.clone())),
            _ => Ok(None),
        }
    }

    /// The whole input of `call`, or why the permission request for it is
    /// refused.
    fn input_of(&self, ask: &Value, call: Option<&Value>) -> Result<Value, &'static str> {
        let unclear = "Rook can't tell which tool call this is for";
        let call = call.ok_or(unclear)?;
        let name = call["name"].as_str().ok_or(unclear)?;
        let (status, input) = (&call["state"]["status"], &call["state"]["input"]);
        if status != "running" || !input.is_object() {
            return Err("this tool call isn't waiting");
        }
        // Rook refuses an unlisted tool by its name, whatever it asks for.
        if TOOLS.iter().any(|tool| tool.name == name) {
            let path = input["path"].as_str().unwrap_or_default();
            if !fits(&self.folder, ask, path) {
                return Err("OpenCode asked for another file than the call names");
            }
            if brings_linked_instructions(&self.folder, path) {
                return Err("OpenCode would also read an AGENTS.md beside it, which is a link");
            }
        }
        Ok(input.clone())
    }

    /// After a "no" to the request `refused`, OpenCode also refuses the others
    /// in `asks` that belong to the same message. The owner sees each of them.
    fn note_others(
        &mut self,
        opencode: &OpenCode<'_>,
        asks: &[Value],
        refused: &str,
    ) -> Result<(), EngineError> {
        let Some(first) = asks.iter().find(|ask| ask["id"] == refused) else {
            return Ok(());
        };
        // Without one, none is known to belong to it.
        let Some(message) = first["source"]["messageID"].as_str() else {
            return Ok(());
        };
        for ask in asks {
            let id = text(&ask["id"])?;
            if id == refused || ask["source"]["messageID"] != message {
                continue;
            }
            self.answered.insert(id.to_string());
            let call = self.call_of(opencode, ask)?;
            self.push_refused(
                tool_name(call.as_ref(), ask),
                "OpenCode refuses it together with the refused call beside it",
            );
        }
        Ok(())
    }

    fn push_refused(&mut self, tool: String, why: &str) {
        let why = Refusal::new(why.into());
        self.events.push_back(Event::Refused { tool, why });
    }

    /// Reads the answer once it has ended. Returns whether it has.
    fn read_answer(&mut self, opencode: &OpenCode<'_>) -> Result<bool, EngineError> {
        let messages = self.messages(opencode)?;
        let new = match &self.before {
            Some(before) => messages
                .iter()
                .position(|message| message["id"] == before.as_str()),
            None => Some(messages.len()).filter(|len| *len < PAGE),
        };
        let new = &messages[..new.ok_or_else(|| odd("its answer has too many parts"))?];
        let Some(end) = new.iter().find(|message| message["type"] == "idle") else {
            return Ok(false);
        };
        if end["outcome"] != "succeeded" {
            let why = end["error"]["message"]
                .as_str()
                .unwrap_or("it gave no reason");
            return Err(odd(&format!("its answer ended early: {why}")));
        }
        let asked = opencode.model();
        let mut events = VecDeque::new();
        let mut model = None;
        for message in new.iter().rev().filter(|m| m["type"] == "assistant") {
            let by = &message["model"];
            if by["id"] != asked["id"] || by["providerID"] != asked["providerID"] {
                return Err(odd(&format!("another model answered: {}", by["id"])));
            }
            model = Some(text(&by["id"])?.to_string());
            for part in list(&message["content"])? {
                if part["type"] == "text" {
                    events.push_back(Event::Text(text(&part["text"])?.to_string()));
                }
            }
        }
        if model.is_none() {
            return Err(odd("no model answered"));
        }
        events.push_back(Event::Done { model });
        self.events = events;
        Ok(true)
    }

    /// Sends Rook's answer, unless a stop came first.
    fn send_answer(&mut self, id: &str, answer: &Answer) -> Result<(), EngineError> {
        let runtime = Arc::clone(&self.runtime);
        // It may wait for another conversation, so before the lock.
        let opencode = runtime.opencode_again(&self.launch).map_err(failed)?;
        let (body, asks) = match answer {
            Answer::Allow(_) => (json!({ "decision": "once" }), Vec::new()),
            Answer::Refuse(why) => (no(&why.to_string()), self.asks(&opencode)?),
        };
        let request = Arc::clone(&self.request);
        let request = lock(&request);
        if *request != Request::Runs {
            return Err(EngineError::Stopped);
        }
        self.reply(&opencode, id, &body)?;
        drop(request);
        self.note_others(&opencode, &asks, id)
    }

    /// Sends the one answer a permission request gets.
    fn reply(
        &mut self,
        opencode: &OpenCode<'_>,
        id: &str,
        body: &Value,
    ) -> Result<(), EngineError> {
        if !self.answered.insert(id.to_string()) {
            return Err(odd("it asked what was already answered"));
        }
        self.post(opencode, &format!("permission/{id}/reply"), body)
    }

    fn is_active(&self, opencode: &OpenCode<'_>) -> Result<bool, EngineError> {
        let active = opencode
            .call("GET", "/api/session/active", None, LIMIT)
            .map_err(failed)?;
        let active = active["data"]
            .as_object()
            .ok_or_else(|| odd("it didn't say what runs"))?;
        Ok(active.contains_key(&self.id))
    }

    fn asks(&self, opencode: &OpenCode<'_>) -> Result<Vec<Value>, EngineError> {
        let asks = self.get(opencode, "/permission")?;
        list(&asks["data"]).cloned()
    }

    /// The newest first.
    fn messages(&self, opencode: &OpenCode<'_>) -> Result<Vec<Value>, EngineError> {
        let messages = self.get(opencode, &format!("/message?order=desc&limit={PAGE}"))?;
        list(&messages["data"]).cloned()
    }

    fn get(&self, opencode: &OpenCode<'_>, what: &str) -> Result<Value, EngineError> {
        let path = format!("/api/session/{}{what}", self.id);
        opencode.call("GET", &path, None, LIMIT).map_err(failed)
    }

    fn post(&self, opencode: &OpenCode<'_>, what: &str, body: &Value) -> Result<(), EngineError> {
        let path = format!("/api/session/{}/{what}", self.id);
        let answer = opencode.call("POST", &path, Some(body), LIMIT);
        answer.map(drop).map_err(failed)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.give_up();
    }
}

/// The reason goes to the model, which then goes on without the call.
fn no(why: &str) -> Value {
    json!({ "decision": "reject", "message": why })
}

/// The name of the call's tool, or what `ask` is about if there is no call.
fn tool_name(call: Option<&Value>, ask: &Value) -> String {
    let name = call.and_then(|call| call["name"].as_str());
    let name = name.or(ask["action"].as_str());
    name.unwrap_or("unknown").to_string()
}

/// Whether a permission request is about the one file its call names. OpenCode
/// also asks to read a file with a similar name when that one is missing.
fn fits(folder: &Path, ask: &Value, path: &str) -> bool {
    let named = plain(&folder.join(path));
    let Some([Value::String(resource)]) = ask["resources"].as_array().map(Vec::as_slice) else {
        return false;
    };
    match ask["action"].as_str() {
        Some("read") => plain(&folder.join(resource)) == named,
        // A path outside the folder and its Git worktree is asked about twice,
        // first like this: all of the folder it names, or of the one it is in.
        Some("external_directory") => resource.strip_suffix("/*").is_some_and(|around| {
            let around = Path::new(around);
            around == named || Some(around) == named.parent()
        }),
        _ => false,
    }
}

/// Whether reading `path` would have OpenCode read a linked `AGENTS.md` too,
/// without asking. It takes one from each folder above the file, up to those
/// that hold the session's folder, and a link could lead to any file.
fn brings_linked_instructions(folder: &Path, path: &str) -> bool {
    let Ok(real) = folder.join(path).canonicalize() else {
        // Nothing to read, so OpenCode doesn't look for one.
        return false;
    };
    real.ancestors()
        .take_while(|above| !folder.starts_with(above))
        .filter_map(|above| above.join("AGENTS.md").symlink_metadata().ok())
        .any(|meta| meta.is_symlink() || meta.nlink() > 1)
}

fn lock(request: &Mutex<Request>) -> MutexGuard<'_, Request> {
    request.lock().unwrap_or_else(PoisonError::into_inner)
}

fn odd(why: &str) -> EngineError {
    EngineError::Failed(format!("OpenCode: {why}"))
}

fn failed(error: RuntimeError) -> EngineError {
    EngineError::Failed(error.to_string())
}

fn text(value: &Value) -> Result<&str, EngineError> {
    value
        .as_str()
        .ok_or_else(|| odd("its answer lacks something"))
}

fn list(value: &Value) -> Result<&Vec<Value>, EngineError> {
    value
        .as_array()
        .ok_or_else(|| odd("its answer lacks a list"))
}

#[cfg(test)]
mod tests;
