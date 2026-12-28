//! A stand-in engine for the chat: for each prompt it plays a list of steps.
//! It starts no process and opens no file. `engines::fake` is for the token
//! gate, and can't write an answer in pieces, hang in the middle or crash.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Value, json};

use crate::engines::chosen::Chosen;
use crate::engines::fake::TOOLS;
use crate::engines::{
    self, Discarder, Engine, EngineError, EngineSession, Event, RequestId, Start, Stopper,
};
use crate::memory::EngineKind;
use crate::policy::{Refusal, Tool};

/// The model a session gets that has none pinned.
pub const ASKED: &str = "asked-model";
/// The model of the cloud stand-in.
pub const CLOUD: &str = "cloud-model";
/// The longest message it takes.
pub const MAX_MESSAGE: usize = 2 * 1024;
/// What `Does::Make` writes.
pub const MADE: &str = "one\ntwo\n";

#[derive(Clone, Debug)]
pub enum Does {
    /// Says which model writes the answer.
    Model(&'static str),
    Say(&'static str),
    /// Begins or stops thinking.
    Think(bool),
    /// Says this many bytes at once.
    SayBytes(usize),
    /// Waits for `Stage::go`, or a stop.
    Wait,
    /// Waits for `Stage::go`. From here on it notices no stop, and does the
    /// rest of its steps after one too.
    WaitDeaf,
    /// Asks to read this file.
    Read(String),
    /// Asks to read `note.txt` from an offset of this many digits.
    ReadFrom(usize),
    /// Asks to write this many bytes to `note.txt`.
    Write(usize),
    /// Asks to write `MADE` to this file.
    Make(&'static str),
    /// Asks to write this text to this file.
    MakeWith(&'static str, &'static str),
    /// Asks to run a command, this many times.
    Commands(usize),
    /// From here on its model is slow.
    Slow,
    Crash,
    /// Ends the request with this error.
    Fail(EngineError),
    /// Loses a request, for this reason, and goes on as if nothing happened.
    Lose(&'static str),
    Panic,
    /// Completes the answer, by this model.
    Done(Option<&'static str>),
}

/// What the engine shall do, and what happened to it.
#[derive(Default)]
struct Script {
    plays: VecDeque<Vec<Does>>,
    /// The next start fails with this.
    broken: Option<EngineError>,
    /// Starting waits for `go`.
    slow_start: bool,
    /// Sending waits for `go`, as for the GPU's turn.
    slow_send: bool,
    /// The engine of a local chat says it runs in the cloud, as none does.
    is_cloud: bool,
    /// Its own words for why it got no answer.
    why: Option<&'static str>,
    /// The model is partly outside the graphics card.
    slow_model: bool,
    /// The longest first prompt it takes, if it holds it to any.
    longest: Option<usize>,
    /// The next prompt does not arrive.
    fails_send: bool,
    /// Getting ready for a yes waits for `go`, as for the GPU's turn.
    slow_yes: bool,
    /// The next looks at whether it is still there wait for `go`.
    slow_look: bool,
    /// What the engine finds wrong with a call once it gets a yes for it.
    yes_refused: Option<&'static str>,
    /// What the engine reads with a call besides what it names.
    brings: Vec<PathBuf>,
    /// Why it may not read what it would bring.
    brings_refused: Option<&'static str>,
    /// Every session that runs has ended, as when the engine was started again.
    lost: bool,
    /// Removing what the engine keeps of a chat waits for `go`.
    slow_discard: bool,
    /// Why the engine can't remove what it keeps of a chat.
    stays: Option<&'static str>,
    /// The prompts that were stopped, by number.
    stopped: Vec<usize>,
    go: usize,
    log: Log,
    panics_at_end: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Log {
    /// The folder of each start.
    pub starts: Vec<PathBuf>,
    /// The start each prompt went to, counted from 1, its model and its text.
    pub prompts: Vec<(usize, String, String)>,
    pub stops: usize,
    /// How often it waits or waited.
    pub waits: usize,
    /// One for each answered tool call: whether it was a yes.
    pub answers: Vec<bool>,
    /// How often it heard that Rook wrote the file.
    pub writes: usize,
    /// What it was told of each call it was refused.
    pub refused: Vec<String>,
    /// Sessions that were ended.
    pub ended: usize,
    /// The starts whose copy of a chat was to be removed, counted from 1.
    pub discarded: Vec<usize>,
    /// Every model a chat asked for, in order: the pin or choice, or None when
    /// it had neither.
    pub asked_models: Vec<Option<String>>,
    /// The starts of the cloud engine, counted from 1 among all starts.
    pub clouds: Vec<usize>,
}

/// Shared by the test and the engine.
#[derive(Clone, Default)]
pub struct Stage(Arc<(Mutex<Script>, Condvar)>);

impl Stage {
    fn lock(&self) -> MutexGuard<'_, Script> {
        self.0.0.lock().unwrap()
    }

    /// Adds what it does for the next prompt.
    pub fn plays(&self, steps: impl IntoIterator<Item = Does>) {
        self.lock().plays.push_back(steps.into_iter().collect());
    }

    pub fn breaks(&self, why: &'static str) {
        self.lock().broken = Some(EngineError::Failed(why.into()));
    }

    /// The next start is refused.
    pub fn refuses(&self, why: &str) {
        self.refuses_with(Refusal::new(why.into()));
    }

    pub fn refuses_with(&self, refusal: Refusal) {
        self.lock().broken = Some(EngineError::Refused(refusal));
    }

    pub fn starts_slowly(&self) {
        self.lock().slow_start = true;
    }

    pub fn sends_slowly(&self, slowly: bool) {
        self.lock().slow_send = slowly;
    }

    pub fn runs_in_the_cloud(&self) {
        self.lock().is_cloud = true;
    }

    pub fn knows_why(&self, why: &'static str) {
        self.lock().why = Some(why);
    }

    pub fn has_a_slow_model(&self) {
        self.lock().slow_model = true;
    }

    pub fn takes_first_prompts_of(&self, bytes: usize) {
        self.lock().longest = Some(bytes);
    }

    pub fn gets_ready_slowly(&self) {
        self.lock().slow_yes = true;
    }

    pub fn looks_slowly(&self) {
        self.lock().slow_look = true;
    }

    pub fn refuses_the_yes(&self, why: &'static str) {
        self.lock().yes_refused = Some(why);
    }

    pub fn brings(&self, files: impl IntoIterator<Item = PathBuf>) {
        self.lock().brings = files.into_iter().collect();
    }

    pub fn refuses_what_it_brings(&self, why: &'static str) {
        self.lock().brings_refused = Some(why);
    }

    pub fn loses_its_sessions(&self) {
        self.lock().lost = true;
    }

    pub fn fails_next_send(&self) {
        self.lock().fails_send = true;
    }

    /// The next session that is ended panics.
    pub fn panics_once_ended(&self) {
        self.lock().panics_at_end = true;
    }

    pub fn discards_slowly(&self) {
        self.lock().slow_discard = true;
    }

    pub fn keeps_its_copies(&self, why: &'static str) {
        self.lock().stays = Some(why);
    }

    /// Ends one wait.
    pub fn go(&self) {
        self.lock().go += 1;
        self.0.1.notify_all();
    }

    /// Forgets each `go` that ended no wait.
    pub fn clear_go(&self) {
        self.lock().go = 0;
    }

    pub fn log(&self) -> Log {
        self.lock().log.clone()
    }

    pub fn chosen(&self, pinned: Option<&str>) -> Chosen {
        self.lock()
            .log
            .asked_models
            .push(pinned.map(str::to_string));
        self.engine_for(pinned.unwrap_or(ASKED), false)
    }

    pub fn cloud_chosen(&self) -> Chosen {
        self.engine_for(CLOUD, true)
    }

    fn engine_for(&self, model: &str, is_cloud: bool) -> Chosen {
        Chosen {
            engine: Box::new(Actor(self.clone(), is_cloud)),
            model: model.to_string(),
            max_message: MAX_MESSAGE,
            measured: true,
        }
    }

    /// Waits for `go`, or until `stopped` holds. At most ten seconds, so that
    /// a broken stop fails the test.
    fn wait(&self, stopped: impl Fn(&Script) -> bool) {
        let mut script = self.lock();
        script.log.waits += 1;
        let limit = Duration::from_secs(10);
        let (mut script, late) = self
            .0
            .1
            .wait_timeout_while(script, limit, |s| s.go == 0 && !stopped(s))
            .unwrap();
        if late.timed_out() {
            drop(script);
            panic!("nothing ended the wait");
        }
        script.go = script.go.saturating_sub(1);
    }
}

/// The engine on the stage, and whether the cloud builder made it.
struct Actor(Stage, bool);

impl Engine for Actor {
    fn name(&self) -> &'static str {
        "stand-in"
    }

    fn tools(&self) -> &'static [Tool] {
        &TOOLS
    }

    fn kind(&self) -> EngineKind {
        match self.1 || self.0.lock().is_cloud {
            true => EngineKind::Cloud,
            false => EngineKind::Local,
        }
    }

    /// It never asks whether it is still wanted, as if it couldn't be ended.
    fn start(
        &mut self,
        start: &Start,
        _: &dyn Fn() -> bool,
    ) -> Result<Box<dyn EngineSession>, EngineError> {
        let folder = start.folder().to_path_buf();
        let (number, slow) = {
            let mut script = self.0.lock();
            if let Some(error) = script.broken.take() {
                return Err(error);
            }
            script.lost = false;
            script.log.starts.push(folder.clone());
            let number = script.log.starts.len();
            if self.1 {
                script.log.clouds.push(number);
            }
            (number, script.slow_start)
        };
        if slow {
            self.0.wait(|_| false);
        }
        Ok(Box::new(Acting {
            stage: self.0.clone(),
            number,
            folder,
            steps: VecDeque::new(),
            request: 0,
            deaf: false,
        }))
    }
}

struct Acting {
    stage: Stage,
    number: usize,
    folder: PathBuf,
    steps: VecDeque<Does>,
    /// The number of its last prompt.
    request: usize,
    deaf: bool,
}

impl EngineSession for Acting {
    fn folder(&mut self, _: &dyn Fn() -> bool) -> Result<PathBuf, EngineError> {
        Ok(self.folder.clone())
    }

    fn is_slow(&self) -> bool {
        self.stage.lock().slow_model
    }

    fn why_no_answer(&mut self) -> Option<String> {
        self.stage.lock().why.take().map(str::to_string)
    }

    fn longest_first_prompt(&self) -> Option<usize> {
        self.stage.lock().longest
    }

    fn discarder(&self) -> Discarder {
        let (stage, number) = (self.stage.clone(), self.number);
        Arc::new(move || {
            let slow = stage.lock().slow_discard;
            if slow {
                stage.wait(|_| false);
            }
            let mut script = stage.lock();
            script.log.discarded.push(number);
            match script.stays {
                Some(why) => Err(why.into()),
                None => Ok(()),
            }
        })
    }

    fn send(
        &mut self,
        model: &str,
        prompt: &str,
        ended: &dyn Fn() -> bool,
    ) -> Result<Stopper, EngineError> {
        let slow = self.stage.lock().slow_send;
        if slow {
            self.stage.wait(|_| false);
        }
        if ended() {
            return Err(EngineError::Stopped);
        }
        self.deaf = false;
        let mut script = self.stage.lock();
        if script.lost {
            return Err(EngineError::Failed("this session has ended".into()));
        }
        if std::mem::take(&mut script.fails_send) {
            return Err(EngineError::Failed("the prompt did not arrive".into()));
        }
        script
            .log
            .prompts
            .push((self.number, model.into(), prompt.into()));
        self.request = script.log.prompts.len();
        self.steps = script.plays.pop_front().unwrap_or_default().into();
        drop(script);
        let (stage, request) = (self.stage.clone(), self.request);
        Ok(Arc::new(move || {
            let mut script = stage.lock();
            script.log.stops += 1;
            script.stopped.push(request);
            stage.0.1.notify_all();
        }))
    }

    fn next_event(&mut self) -> Result<Event, EngineError> {
        let request = self.request;
        loop {
            let step = self.steps.pop_front();
            if let Some(Does::WaitDeaf) = step {
                self.stage.wait(|_| false);
                self.deaf = true;
                continue;
            }
            if !self.deaf && self.stage.lock().stopped.contains(&request) {
                return Err(EngineError::Stopped);
            }
            let tool = |name: &str, input: Value| Event::Tool {
                id: RequestId("1".into()),
                name: name.into(),
                input,
            };
            return Ok(match step {
                Some(Does::Model(name)) => Event::Model(name.into()),
                Some(Does::Say(text)) => Event::Text(text.into()),
                Some(Does::Think(on)) => Event::Thinking(on),
                Some(Does::SayBytes(count)) => Event::Text("x".repeat(count)),
                Some(Does::Wait) => {
                    self.stage.wait(|script| script.stopped.contains(&request));
                    continue;
                }
                Some(Does::Read(path)) => tool("read", json!({ "filePath": path })),
                Some(Does::ReadFrom(digits)) => tool(
                    "read",
                    json!({ "filePath": "note.txt", "offset": "1".repeat(digits) }),
                ),
                Some(Does::Write(count)) => tool(
                    "write",
                    json!({ "filePath": "note.txt", "content": "x".repeat(count) }),
                ),
                Some(Does::Make(path)) => {
                    tool("write", json!({ "filePath": path, "content": MADE }))
                }
                Some(Does::MakeWith(path, text)) => {
                    tool("write", json!({ "filePath": path, "content": text }))
                }
                Some(Does::Commands(count)) => {
                    if count > 1 {
                        self.steps.push_front(Does::Commands(count - 1));
                    }
                    tool("bash", json!({ "command": "true" }))
                }
                Some(Does::Slow) => {
                    self.stage.has_a_slow_model();
                    continue;
                }
                Some(Does::Fail(error)) => return Err(error),
                Some(Does::Lose(why)) => {
                    self.stage.lock().why = Some(why);
                    continue;
                }
                Some(Does::Panic) => panic!("the stand-in panics on purpose"),
                Some(Does::Done(model)) => Event::Done {
                    model: model.map(str::to_string),
                },
                Some(Does::Crash) | None => {
                    return Err(EngineError::Failed("the engine has crashed".into()));
                }
                Some(Does::WaitDeaf) => continue,
            });
        }
    }

    fn still_there(&mut self) -> Result<(), EngineError> {
        let slow = self.stage.lock().slow_look;
        if slow {
            self.stage.wait(|_| false);
        }
        if self.stage.lock().lost {
            return Err(EngineError::Failed("this session has ended".into()));
        }
        Ok(())
    }

    fn reads_also(&self) -> Result<Vec<PathBuf>, Refusal> {
        let script = self.stage.lock();
        match script.brings_refused {
            Some(why) => Err(Refusal::new(why.into())),
            None => Ok(script.brings.clone()),
        }
    }

    fn ready_for_yes(&mut self) -> Result<Result<(), Refusal>, EngineError> {
        let slow = self.stage.lock().slow_yes;
        if slow {
            self.stage.wait(|_| false);
        }
        match self.stage.lock().yes_refused.take() {
            Some(why) => Ok(Err(Refusal::new(why.into()))),
            None => Ok(Ok(())),
        }
    }

    fn answer(&mut self, _: &RequestId, answer: engines::Answer) -> Result<(), EngineError> {
        let mut script = self.stage.lock();
        if script.lost {
            return Err(EngineError::Failed("this session has ended".into()));
        }
        match answer {
            engines::Answer::Allow(_) => script.log.answers.push(true),
            engines::Answer::Refuse(why) => {
                script.log.answers.push(false);
                script.log.refused.push(why.to_string());
            }
            engines::Answer::Wrote(_) => script.log.writes += 1,
        }
        Ok(())
    }
}

impl Drop for Acting {
    fn drop(&mut self) {
        let mut script = self.stage.lock();
        script.log.ended += 1;
        let panics = std::mem::take(&mut script.panics_at_end);
        drop(script);
        assert!(!panics, "a session that panics as it ends");
    }
}
