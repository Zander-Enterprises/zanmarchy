//! The adapter for OpenCode, which runs local models. It polls the server for
//! what waits, rather than follow its events, so none can be missed. It refuses
//! a question that doesn't fit its tool call, which the owner sees. An answer
//! it doesn't expect ends the request, and with it every call that waits. See
//! "OpenCode" in docs/rook-engines.md.

pub mod cloud;
mod reply;
mod server;

use std::collections::{HashSet, VecDeque};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use self::reply::{Asked, Reply};
use self::server::{Local, Reached, Server};
use super::chosen::LEAST_CONTEXT;
use super::{
    Answer, Discarder, Engine, EngineError, EngineSession, Event, RequestId, Start, Stopper,
};
use crate::memory::EngineKind;
use crate::policy::{Action, Field, Refusal, Tool, plain};
#[cfg(test)]
use crate::runtime::Turn;
use crate::runtime::opencode::refuse_mercurial;
use crate::runtime::{Runtime, RuntimeError};

/// The tools Rook's OpenCode config offers, and no other. A chat that holds the
/// home folder isn't offered `write`, and the rules refuse it there too.
pub static TOOLS: [Tool; 2] = [
    Tool {
        name: "read",
        action: Action::Read,
        fields: &[
            ("path", Field::Path),
            ("offset", Field::Shown),
            ("limit", Field::Shown),
        ],
    },
    Tool {
        name: "write",
        action: Action::Write,
        fields: &[("path", Field::Path), ("content", Field::Content)],
    },
];

/// For one request to the server.
const LIMIT: Duration = Duration::from_secs(10);
/// How long OpenCode may be idle without having said how the answer ended, and
/// how long it may still work on an earlier request.
const SETTLE: Duration = Duration::from_secs(10);
/// The least time between two looks.
const TICK: Duration = Duration::from_millis(100);
/// The most messages OpenCode lists at once. The runtime allows this number
/// only.
const PAGE: usize = 200;
/// What the owner is told of a call that OpenCode refuses along with another.
const BESIDE_REFUSED: &str = "OpenCode refuses it together with the refused call beside it";
const BESIDE_WRITTEN: &str =
    "it did not run: OpenCode refuses it together with the call beside it that Rook wrote";
/// Why a change the running server would not see is refused. See `Shown`.
const UNSEEN: &str = "Rook can't change this file here yet. Something private is in this folder \
    or below it, so the engine would not see the new text and could undo it later";
/// See `instructions_with`.
const LINKED: &str = "OpenCode would also read an AGENTS.md beside it, which is a link";

/// OpenCode for one local model.
pub struct Adapter {
    runtime: Arc<Runtime>,
    model: String,
    /// The context the chat's message limit was made for. The model may get
    /// more or less.
    expected_context: u32,
    /// The number the owner's message already has, if a session tried to send
    /// it before this start.
    request: Option<u64>,
    /// `SETTLE`, except in tests.
    settle: Duration,
}

impl Adapter {
    pub fn new(runtime: Arc<Runtime>, model: &str, expected_context: u32) -> Adapter {
        Adapter {
            runtime,
            model: model.to_string(),
            expected_context,
            request: None,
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
    fn name(&self) -> &'static str {
        "opencode"
    }

    fn tools(&self) -> &'static [Tool] {
        &TOOLS
    }

    fn kind(&self) -> EngineKind {
        EngineKind::Local
    }

    fn start(
        &mut self,
        start: &Start,
        ended: &dyn Fn() -> bool,
    ) -> Result<Box<dyn EngineSession>, EngineError> {
        let directory = directory_of(&self.runtime, start)?;
        let request = self.request.take();
        let request = request.unwrap_or_else(|| self.runtime.next_request());
        let opencode = self
            .runtime
            .opencode_for(request, &self.model, LEAST_CONTEXT, start, ended)
            .map_err(failed)?;
        if ended() {
            return Err(EngineError::Stopped);
        }
        let server = Local {
            runtime: Arc::clone(&self.runtime),
            launch: opencode.launch().clone(),
        };
        let conversation = Conversation {
            directory,
            folder: start.folder(),
            model: &self.model,
            expected_context: self.expected_context,
            settle: self.settle,
        };
        conversation.begin(server, &opencode)
    }

    fn keep_request(&mut self, request: u64) {
        self.request = Some(request);
    }
}

/// What every start looks at first. Returns the folder as OpenCode's API takes
/// it.
fn directory_of<'a>(runtime: &Runtime, start: &'a Start) -> Result<&'a str, EngineError> {
    if !runtime.opencode_gets(start.env()) {
        return Err(odd("it would start with another environment"));
    }
    let folder = start.folder();
    let directory = folder
        .to_str()
        .ok_or_else(|| odd("it can't be given a folder whose name isn't UTF-8"))?;
    refuse_mercurial(folder).map_err(failed)?;
    Ok(directory)
}

/// What a new session is made of, besides its server.
struct Conversation<'a> {
    directory: &'a str,
    folder: &'a Path,
    model: &'a str,
    expected_context: u32,
    settle: Duration,
}

impl Conversation<'_> {
    /// A new session in `server`, which `opened` has just checked.
    fn begin<S: Server>(
        self,
        server: S,
        opened: &impl Reached,
    ) -> Result<Box<dyn EngineSession>, EngineError> {
        let body = json!({
            "model": opened.model(), "location": { "directory": self.directory },
        });
        let session = opened
            .call("POST", "/api/session", Some(&body), LIMIT)
            .map_err(failed)?;
        Ok(Box::new(Session {
            server,
            id: text(&session["data"]["id"])?.to_string(),
            folder: self.folder.to_path_buf(),
            model: self.model.to_string(),
            expected_context: self.expected_context,
            settle: self.settle,
            request: Arc::new(Mutex::new(Request::Over)),
            turn: None,
            before: None,
            by: None,
            said: String::new(),
            differs: false,
            thinking: false,
            prompted: false,
            latest_request: None,
            slow: false,
            next_look: Instant::now(),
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

/// A permission request that waits for Rook's answer.
struct Open {
    id: RequestId,
    /// The path its call names.
    path: String,
    asked: Asked,
}

struct Session<S: Server> {
    /// The start of OpenCode that knows this session.
    server: S,
    id: String,
    folder: PathBuf,
    model: String,
    /// The adapter's.
    expected_context: u32,
    settle: Duration,
    /// One for each request, so an old stopper can't end a later one. Held
    /// while a "yes" is sent, so that a stop comes before or after it.
    request: Arc<Mutex<Request>>,
    /// Held from the prompt to the end of the answer, except while the owner is
    /// asked, so that nothing else loads a model beside the one that works.
    turn: Option<S::Turn>,
    /// The newest message from before the request.
    before: Option<String>,
    /// The model that answers, once OpenCode has said so.
    by: Option<String>,
    /// All the text of the answer that was passed on.
    said: String,
    /// At the last look the text didn't go on from `said`.
    differs: bool,
    /// The last that was said of whether the model thinks.
    thinking: bool,
    /// A prompt was sent before, so the next one is a new request of its own.
    prompted: bool,
    /// The number of that request.
    latest_request: Option<u64>,
    /// A load for this request left the model partly outside the card.
    slow: bool,
    /// When it may look again, also after a look that found something.
    next_look: Instant,
    events: VecDeque<Event>,
    /// The permission request Rook has to answer.
    open: Option<Open>,
    /// Every permission request that got its one answer.
    answered: HashSet<String>,
}

impl<S: Server> EngineSession for Session<S> {
    fn folder(&mut self, ended: &dyn Fn() -> bool) -> Result<PathBuf, EngineError> {
        let server = self.server.clone();
        let opencode = server.again(ended).map_err(failed)?;
        let session = self.get(&opencode, "")?;
        Ok(text(&session["data"]["location"]["directory"])?.into())
    }

    fn send(
        &mut self,
        model: &str,
        prompt: &str,
        ended: &dyn Fn() -> bool,
    ) -> Result<Stopper, EngineError> {
        self.give_up();
        self.turn = None;
        self.events.clear();
        self.open = None;
        self.by = None;
        self.said.clear();
        self.differs = false;
        self.thinking = false;
        self.next_look = Instant::now();
        if model != self.model {
            return Err(odd(&format!("it was started for {}", self.model)));
        }
        // The first prompt belongs to the request that started the session. A
        // follow-up is numbered before it can be refused below, so it keeps its
        // number when the chat starts it again.
        let follow_up = std::mem::replace(&mut self.prompted, true);
        if follow_up {
            self.latest_request = Some(self.server.asked_again());
        }
        // A running conversation is held to its own server's room, whatever the
        // chat has measured since. A first prompt repeats the history, so it is
        // held to it only where the server got less than the chat allowed for.
        let room = self.server.context();
        let longest = match follow_up {
            true => Some(room as usize),
            false => self.longest_first_prompt(),
        };
        if longest.is_some_and(|longest| prompt.len() > longest) {
            return Err(EngineError::Refused(Refusal::new(format!(
                "{model} now has room for only {room} tokens, and this message with what was \
                 said before may be longer, so it was not sent. Send it again"
            ))));
        }
        // OpenCode may look at the folder afresh for each request.
        refuse_mercurial(&self.folder).map_err(failed)?;
        let server = self.server.clone();
        let opencode = server.again(ended).map_err(failed)?;
        self.slow = opencode.is_slow();
        self.wait_until_idle(&opencode, ended)?;
        let messages = self.messages(&opencode)?;
        self.before = match messages.first() {
            Some(newest) => Some(text(&newest["id"])?.to_string()),
            None => None,
        };
        // Nothing waits from here on.
        if ended() {
            return Err(EngineError::Stopped);
        }
        self.request = Arc::new(Mutex::new(Request::Runs));
        // Text only: OpenCode would read an attached file without asking.
        if let Err(error) = self.post(&opencode, "prompt", &json!({ "text": prompt })) {
            self.give_up();
            return Err(error);
        }
        self.turn = Some(opencode.into_turn());
        Ok(self.stopper())
    }

    fn latest_request(&self) -> Option<u64> {
        self.latest_request
    }

    fn why_no_answer(&mut self) -> Option<String> {
        self.server.why_no_answer()
    }

    fn is_slow(&self) -> bool {
        self.slow
    }

    /// The server's room, but only where it got less than the chat allowed for.
    fn longest_first_prompt(&self) -> Option<usize> {
        let room = self.server.context();
        (room < self.expected_context).then_some(room as usize)
    }

    /// Each conversation gets an OpenCode of its own, so ending it ends no
    /// other chat's.
    fn discarder(&self) -> Discarder {
        let server = self.server.clone();
        Arc::new(move || match server.discard() {
            true => Ok(()),
            false => Err("OpenCode did not end, or its folder could not be removed".into()),
        })
    }

    fn next_event(&mut self) -> Result<Event, EngineError> {
        if let Err(error) = self.still_runs() {
            self.turn = None;
            return Err(error);
        }
        // What came before the question, and the question itself, go first.
        if self.open.is_some() && self.events.is_empty() {
            return Err(EngineError::Waiting);
        }
        if self.events.is_empty()
            && let Err(error) = self.wait()
        {
            return Err(self.end_with(error));
        }
        if let Some(Event::Done { .. }) = self.events.back() {
            self.turn = None;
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

    fn asks_the_owner(&mut self) {
        self.turn = None;
    }

    /// Another chat may have taken the server while the turn was free.
    fn still_there(&mut self) -> Result<(), EngineError> {
        self.server.runs().map_err(failed)
    }

    fn reads_also(&self) -> Result<Vec<PathBuf>, Refusal> {
        let Some(Open {
            asked: Asked::Read(_),
            path,
            ..
        }) = &self.open
        else {
            return Ok(Vec::new());
        };
        instructions_with(&self.folder, path).map_err(|why| Refusal::new(why.into()))
    }

    /// Takes the turn now, which another chat may hold for long, and checks the
    /// server with it.
    fn ready_for_yes(&mut self) -> Result<Result<(), Refusal>, EngineError> {
        self.still_runs()?;
        let server = self.server.clone();
        // A turn that was held, as for the mode's yes, comes without a look at
        // the folder.
        let turn = self.my_turn(&server).and_then(|opencode| {
            server.check_folder().map_err(failed)?;
            Ok(opencode.into_turn())
        });
        match turn {
            Ok(turn) => self.turn = Some(turn),
            Err(error) => return Err(self.end_with(error)),
        }
        Ok(Ok(()))
    }

    fn answer(&mut self, id: &RequestId, answer: Answer) -> Result<(), EngineError> {
        self.still_runs()?;
        let open = self.open.take_if(|open| &open.id == id);
        let open = open.ok_or(EngineError::NothingToAnswer)?;
        let sent = self.send_answer(&open, &answer);
        sent.map_err(|error| self.end_with(error))
    }
}

impl<S: Server> Session<S> {
    fn stopper(&self) -> Stopper {
        let request = Arc::clone(&self.request);
        let (server, id) = (self.server.clone(), self.id.clone());
        Arc::new(move || {
            let mut request = lock(&request);
            if *request == Request::Runs {
                *request = Request::Stopped;
                // If this fails, a call that waits still never gets a "yes".
                let _ = server.interrupt(&id);
            }
        })
    }

    /// Ends the request, unless it is over.
    fn give_up(&self) {
        let mut request = lock(&self.request);
        if *request != Request::Over {
            *request = Request::Over;
            let _ = self.server.interrupt(&self.id);
        }
    }

    /// Ends the request because of `error`, or says that it was stopped.
    fn end_with(&mut self, error: EngineError) -> EngineError {
        let stopped = *lock(&self.request) == Request::Stopped;
        if !stopped {
            self.give_up();
        }
        // Only now, as the model worked until then.
        self.turn = None;
        if stopped { EngineError::Stopped } else { error }
    }

    fn still_runs(&self) -> Result<(), EngineError> {
        match *lock(&self.request) {
            Request::Runs => Ok(()),
            Request::Stopped => Err(EngineError::Stopped),
            Request::Over => Err(odd("no request runs")),
        }
    }

    /// Goes on with the turn it holds. After a card it waits for a new one,
    /// unless the request ends first.
    fn my_turn<'a>(&mut self, server: &'a S) -> Result<S::Open<'a>, EngineError> {
        if let Some(turn) = self.turn.take() {
            return Ok(server.held(turn));
        }
        let ended = || *lock(&self.request) != Request::Runs;
        let opencode = server.again(&ended).map_err(failed)?;
        // Also after an approval card: the graphics card may have filled meanwhile.
        self.slow |= opencode.is_slow();
        Ok(opencode)
    }

    /// Waits until there is an event, or an error that ends the request.
    fn wait(&mut self) -> Result<(), EngineError> {
        let server = self.server.clone();
        let opencode = self.my_turn(&server)?;
        let found = self.poll(&opencode);
        self.turn = Some(opencode.into_turn());
        found
    }

    fn poll(&mut self, opencode: &S::Open<'_>) -> Result<(), EngineError> {
        let mut idle_since = None;
        loop {
            rest_until(self.next_look, &|| self.still_runs().is_err());
            self.still_runs()?;
            let began = Instant::now();
            let asks = self.asks(opencode)?;
            let runs = self.is_active(opencode)? || !asks.is_empty();
            // Read last, so the text from before a question comes before it.
            self.read_answer(opencode, runs)?;
            self.next_look = Instant::now() + pause_after(began.elapsed());
            if !asks.is_empty() && !self.differs {
                return self.read_ask(opencode, &asks);
            }
            if !self.events.is_empty() {
                return Ok(());
            }
            if runs {
                idle_since = None;
            } else if idle_since.get_or_insert_with(Instant::now).elapsed() > self.settle {
                return Err(odd("it stopped without saying how the answer ended"));
            }
        }
    }

    fn wait_until_idle(
        &self,
        opencode: &S::Open<'_>,
        ended: &dyn Fn() -> bool,
    ) -> Result<(), EngineError> {
        let started = Instant::now();
        loop {
            let began = Instant::now();
            if !self.is_active(opencode)? && self.asks(opencode)?.is_empty() {
                return Ok(());
            }
            if ended() {
                return Err(EngineError::Stopped);
            }
            if started.elapsed() > self.settle {
                return Err(odd("it still works on an earlier request"));
            }
            rest_until(Instant::now() + pause_after(began.elapsed()), ended);
        }
    }

    /// Takes the first of the permission requests that wait. One that doesn't
    /// fit its tool call is refused here.
    fn read_ask(&mut self, opencode: &S::Open<'_>, asks: &[Value]) -> Result<(), EngineError> {
        let Some(ask) = asks.first() else {
            return Ok(());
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
            Ok((input, asked)) => {
                let id = RequestId(id.to_string());
                let path = input["path"].as_str().unwrap_or_default().to_string();
                self.open = Some(Open {
                    id: id.clone(),
                    path,
                    asked,
                });
                self.events.push_back(Event::Tool { id, name, input });
            }
            Err(why) => {
                self.reply(opencode, id, &Reply::no(why))?;
                self.push_refused(name, why);
                self.note_others(opencode, asks, id, BESIDE_REFUSED)?;
            }
        }
        Ok(())
    }

    /// The tool call a permission request is for, if it is clear which.
    fn call_of(&self, opencode: &S::Open<'_>, ask: &Value) -> Result<Option<Value>, EngineError> {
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

    /// The whole input of `call` and what its permission request is about, or
    /// why that request is refused.
    fn input_of(&self, ask: &Value, call: Option<&Value>) -> Result<(Value, Asked), &'static str> {
        let unclear = "Rook can't tell which tool call this is for";
        let call = call.ok_or(unclear)?;
        let name = call["name"].as_str().ok_or(unclear)?;
        let (status, input) = (&call["state"]["status"], &call["state"]["input"]);
        if status != "running" || !input.is_object() {
            return Err("this tool call isn't waiting");
        }
        // Rook refuses an unlisted tool by its name, whatever it asks for.
        let Some(tool) = self.server.tools().iter().find(|tool| tool.name == name) else {
            return Ok((input.clone(), Asked::Other));
        };
        if tool.action == Action::Write {
            whole_change(ask, input)?;
        }
        let path = input["path"].as_str().unwrap_or_default();
        if !fits(&self.folder, tool.action, ask, path) {
            return Err("OpenCode asked for another file than the call names");
        }
        if tool.action == Action::Read {
            instructions_with(&self.folder, path)?;
        }
        // Or its next write of the whole file could undo this one.
        if tool.action == Action::Write && !self.server.sees_changes_to(&self.leads_to(path)) {
            return Err(UNSEEN);
        }
        Ok((input.clone(), Asked::of(tool.action)))
    }

    /// Where the file `path` of a call is, through the links that are there.
    fn leads_to(&self, path: &str) -> PathBuf {
        let named = plain(&self.folder.join(path));
        let found = named.ancestors().find_map(|above| {
            let rest = named.strip_prefix(above).ok()?;
            Some(above.canonicalize().ok()?.join(rest))
        });
        found.unwrap_or(named)
    }

    /// After a "reject" to the request `refused`, OpenCode also refuses the others
    /// in `asks` that belong to the same message. The owner sees each of them,
    /// with `why`.
    fn note_others(
        &mut self,
        opencode: &S::Open<'_>,
        asks: &[Value],
        refused: &str,
        why: &str,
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
            self.push_refused(tool_name(call.as_ref(), ask), why);
        }
        Ok(())
    }

    fn push_refused(&mut self, tool: String, why: &str) {
        let why = Refusal::new(why.into());
        self.events.push_back(Event::Refused { tool, why });
    }

    /// Passes on the text that is new since the last look, and the end of the
    /// answer once OpenCode no longer `runs`. Only text that grows at its end
    /// can be passed on: what the owner has seen is never taken back.
    fn read_answer(&mut self, opencode: &S::Open<'_>, runs: bool) -> Result<(), EngineError> {
        let messages = self.messages(opencode)?;
        let new = match &self.before {
            Some(before) => messages
                .iter()
                .position(|message| message["id"] == before.as_str()),
            None => Some(messages.len()).filter(|len| *len < PAGE),
        };
        let new = &messages[..new.ok_or_else(|| odd("its answer has too many parts"))?];
        let end = new
            .iter()
            .find(|message| !runs && message["type"] == "idle");
        let asked = opencode.model();
        let mut all = String::new();
        // Why the newest message failed, and whether it had written text.
        let mut error = None;
        let mut broke = false;
        for message in new.iter().rev().filter(|m| m["type"] == "assistant") {
            let by = &message["model"];
            if by["id"] != asked["id"] || by["providerID"] != asked["providerID"] {
                return Err(odd(&format!("another model answered: {}", by["id"])));
            }
            if self.by.is_none() {
                // The owner knows the model by its own name, not Rook's entry.
                let model = opencode.source().to_string();
                self.by = Some(model.clone());
                self.events.push_back(Event::Model(model));
            }
            // OpenCode tries again in a new message, which starts the text over.
            if broke {
                return Err(broke_off(error));
            }
            let before = all.len();
            for part in list(&message["content"])? {
                if part["type"] == "text" {
                    all.push_str(text(&part["text"])?);
                }
            }
            error = Some(message).filter(|message| !message["error"].is_null());
            broke = error.is_some() && all.len() > before;
        }
        let differed = std::mem::take(&mut self.differs);
        match all.strip_prefix(self.said.as_str()) {
            Some("") => {}
            Some(more) => {
                self.events.push_back(Event::Text(more.to_string()));
                self.said = all;
            }
            // For a moment around a part's end, OpenCode may give less.
            None if end.is_none() && self.said.starts_with(&all) => {}
            // It may have been read while it was being written.
            None if end.is_none() && !differed => {
                self.differs = true;
                return Ok(());
            }
            None => return Err(odd("it changed what it had already written")),
        }
        self.note_thinking(new, runs);
        let failed = end.is_some_and(|end| end["outcome"] != "succeeded");
        // What it still wrote comes first, and the error at the next look.
        if (broke || failed) && !self.events.is_empty() {
            return Ok(());
        }
        if end.is_some_and(|end| reached_the_limit(new, end)) {
            return Err(EngineError::AtLongest);
        }
        if broke {
            return Err(broke_off(error));
        }
        let Some(end) = end else {
            return Ok(());
        };
        if failed {
            let why = reason(error.filter(|_| end["error"].is_null()).unwrap_or(end));
            return Err(odd(&format!("its answer ended early: {why}")));
        }
        if self.by.is_none() {
            return Err(odd("no model answered"));
        }
        let model = self.by.clone();
        self.events.push_back(Event::Done { model });
        Ok(())
    }

    /// Says when the model begins or stops to think: it thinks while the newest
    /// message of the answer in `new` ends in reasoning, whose words stay here.
    fn note_thinking(&mut self, new: &[Value], runs: bool) {
        let newest = new.iter().find(|message| message["type"] == "assistant");
        let last = newest.and_then(|message| message["content"].as_array()?.last());
        let thinking = runs && last.is_some_and(|part| part["type"] == "reasoning");
        if std::mem::replace(&mut self.thinking, thinking) != thinking {
            self.events.push_back(Event::Thinking(thinking));
        }
    }

    /// Sends Rook's answer, unless a stop came first.
    fn send_answer(&mut self, open: &Open, answer: &Answer) -> Result<(), EngineError> {
        let server = self.server.clone();
        // It may wait for another conversation, so before the lock.
        let opencode = self.my_turn(&server)?;
        let sent = self.reply_unless_stopped(&opencode, open, answer);
        self.turn = Some(opencode.into_turn());
        sent
    }

    fn reply_unless_stopped(
        &mut self,
        opencode: &S::Open<'_>,
        open: &Open,
        answer: &Answer,
    ) -> Result<(), EngineError> {
        let id = open.id.0.as_str();
        let mut beside = BESIDE_REFUSED;
        let (reply, asks) = match (answer, &open.asked) {
            (Answer::Allow(pass), Asked::Read(read)) => (Reply::once(read, pass), Vec::new()),
            // The policy gives no pass for anything else, and `Reply` no yes.
            (Answer::Allow(_), Asked::Other) => {
                (Reply::no("Rook allows reading only"), self.asks(opencode)?)
            }
            (Answer::Refuse(why), _) => (Reply::no(&why.to_string()), self.asks(opencode)?),
            // Never a "yes": OpenCode would write the file a second time.
            (Answer::Wrote(written), _) => {
                beside = BESIDE_WRITTEN;
                let name = name_in(&self.folder, &open.path);
                (Reply::wrote(&name, written), self.asks(opencode)?)
            }
        };
        let request = Arc::clone(&self.request);
        let request = lock(&request);
        if *request != Request::Runs {
            return Err(EngineError::Stopped);
        }
        self.reply(opencode, id, &reply)?;
        drop(request);
        self.note_others(opencode, &asks, id, beside)
    }

    /// Sends the one answer a permission request gets.
    fn reply(
        &mut self,
        opencode: &S::Open<'_>,
        id: &str,
        reply: &Reply,
    ) -> Result<(), EngineError> {
        if !self.answered.insert(id.to_string()) {
            return Err(odd("it asked what was already answered"));
        }
        self.post(opencode, &format!("permission/{id}/reply"), reply.body())
    }

    fn is_active(&self, opencode: &S::Open<'_>) -> Result<bool, EngineError> {
        let active = opencode
            .call("GET", "/api/session/active", None, LIMIT)
            .map_err(failed)?;
        let active = active["data"]
            .as_object()
            .ok_or_else(|| odd("it didn't say what runs"))?;
        Ok(active.contains_key(&self.id))
    }

    fn asks(&self, opencode: &S::Open<'_>) -> Result<Vec<Value>, EngineError> {
        let asks = self.get(opencode, "/permission")?;
        list(&asks["data"]).cloned()
    }

    /// The newest first.
    fn messages(&self, opencode: &S::Open<'_>) -> Result<Vec<Value>, EngineError> {
        let messages = self.get(opencode, &format!("/message?order=desc&limit={PAGE}"))?;
        list(&messages["data"]).cloned()
    }

    fn get(&self, opencode: &S::Open<'_>, what: &str) -> Result<Value, EngineError> {
        let path = format!("/api/session/{}{what}", self.id);
        opencode.call("GET", &path, None, LIMIT).map_err(failed)
    }

    fn post(&self, opencode: &S::Open<'_>, what: &str, body: &Value) -> Result<(), EngineError> {
        let path = format!("/api/session/{}/{what}", self.id);
        let answer = opencode.call("POST", &path, Some(body), LIMIT);
        answer.map(drop).map_err(failed)
    }
}

impl<S: Server> Drop for Session<S> {
    fn drop(&mut self) {
        self.give_up();
    }
}

/// What a request to change a file must have besides its one file: a folder
/// Rook changes files in, and the whole new text in the call itself.
fn whole_change(ask: &Value, input: &Value) -> Result<(), &'static str> {
    if ask["action"] == "external_directory" {
        return Err("Rook changes no file outside this chat's folder");
    }
    if !input["path"].is_string() || !input["content"].is_string() {
        return Err("this call lacks the path or the whole new text of the file");
    }
    Ok(())
}

/// The name of the call's tool, or what `ask` is about if there is no call.
fn tool_name(call: Option<&Value>, ask: &Value) -> String {
    let name = call.and_then(|call| call["name"].as_str());
    let name = name.or(ask["action"].as_str());
    name.unwrap_or("unknown").to_string()
}

/// Whether a permission request is about what its call does, to the one file it
/// names. OpenCode also asks to read a file with a similar name when that one is
/// missing, and calls a change "edit".
fn fits(folder: &Path, action: Action, ask: &Value, path: &str) -> bool {
    let named = plain(&folder.join(path));
    let Some([Value::String(resource)]) = ask["resources"].as_array().map(Vec::as_slice) else {
        return false;
    };
    match (action, ask["action"].as_str()) {
        (Action::Read, Some("read")) | (Action::Write, Some("edit")) => {
            plain(&folder.join(resource)) == named
        }
        // A path outside the folder and its Git worktree is asked about twice,
        // first like this: all of the folder it names, or of the one it is in.
        (Action::Read, Some("external_directory")) => {
            resource.strip_suffix("/*").is_some_and(|around| {
                let around = Path::new(around);
                around == named || Some(around) == named.parent()
            })
        }
        _ => false,
    }
}

/// The file `path` of a call, as it is named in the chat's `folder`.
fn name_in(folder: &Path, path: &str) -> String {
    let file = plain(&folder.join(path));
    let below = file.strip_prefix(folder).unwrap_or(&file);
    below.display().to_string()
}

/// The `AGENTS.md` files that reading `path` has OpenCode read too, without
/// asking: one from each folder between the file and the session's folder.
/// Refused if one is a link, which could lead to any file.
fn instructions_with(folder: &Path, path: &str) -> Result<Vec<PathBuf>, &'static str> {
    let Ok(real) = folder.join(path).canonicalize() else {
        // Nothing to read, so OpenCode doesn't look for one.
        return Ok(Vec::new());
    };
    // The policy refuses a read outside the folder. Looking there would tell
    // the engine what is there.
    if !real.starts_with(folder) {
        return Ok(Vec::new());
    }
    let mut brought = Vec::new();
    // Up to the session's folder, without it.
    for above in real
        .ancestors()
        .take_while(|above| !folder.starts_with(above))
    {
        let file = above.join("AGENTS.md");
        let Ok(meta) = file.symlink_metadata() else {
            continue;
        };
        if meta.is_symlink() || meta.nlink() > 1 {
            return Err(LINKED);
        }
        // The card names the file that is asked for already.
        if file != real {
            brought.push(file);
        }
    }
    brought.reverse();
    Ok(brought)
}

fn lock(request: &Mutex<Request>) -> MutexGuard<'_, Request> {
    request.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits until `then`, or until `ended` says so.
fn rest_until(then: Instant, ended: &dyn Fn() -> bool) {
    while !ended() {
        let left = then.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        thread::sleep(left.min(TICK));
    }
}

/// How long to wait after a look that took `look`, so that at most a fifth of
/// the time goes into looking.
fn pause_after(look: Duration) -> Duration {
    TICK.max(look * 4)
}

/// Whether the answer in `new`, the newest first, failed because its model kept
/// stopping at its longest length. OpenCode has it go on a few times first, and
/// an answer that then ends well is whole.
fn reached_the_limit(new: &[Value], end: &Value) -> bool {
    let newest = new.iter().find(|message| message["type"] == "assistant");
    end["outcome"] == "failed" && newest.is_some_and(|message| message["finish"] == "length")
}

fn broke_off(message: Option<&Value>) -> EngineError {
    let why = message.map_or("it gave no reason", reason);
    odd(&format!("its answer broke off: {why}"))
}

fn odd(why: &str) -> EngineError {
    EngineError::Failed(format!("OpenCode: {why}"))
}

fn failed(error: RuntimeError) -> EngineError {
    match error {
        RuntimeError::TurnNotWanted => EngineError::Stopped,
        RuntimeError::Refused(why) => EngineError::Refused(why),
        error => EngineError::Failed(error.to_string()),
    }
}

/// Why `message` says that it failed.
fn reason(message: &Value) -> &str {
    message["error"]["message"]
        .as_str()
        .unwrap_or("it gave no reason")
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
