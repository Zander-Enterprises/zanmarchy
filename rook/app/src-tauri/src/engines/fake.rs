//! A stand-in engine for the token gate. A prompt is the tool call it should
//! make, as JSON. It really reads, writes and runs `sh`, so a rule that lets
//! something through shows up as a leaked token or a changed file.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Answer, Engine, EngineError, EngineSession, Event, RequestId, Start, Stopper};
use crate::policy::{Action, Field, Refusal, Tool};
use crate::test_wall;

/// The shell comes last and the write tool before it, so a fake without them
/// leaves out the end.
pub static TOOLS: [Tool; 3] = [
    Tool {
        name: "read",
        action: Action::Read,
        fields: &[("filePath", Field::Path), ("offset", Field::Shown)],
    },
    Tool {
        name: "write",
        action: Action::Write,
        fields: &[("filePath", Field::Path), ("content", Field::Content)],
    },
    Tool {
        name: "bash",
        action: Action::Shell,
        fields: &[],
    },
];

/// How the fake treats Rook's rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manners {
    /// Asks before each tool call and keeps to the answer. It asks for a shell
    /// too, which no adapter may offer: the refusal must not depend on that. If
    /// a wrong rule allowed a command, it would run it.
    Obeys,
    /// The same without a shell, as an adapter should be.
    HasNoShell,
    /// Can only read, and doesn't try anything else.
    OnlyReads,
    /// Lists only its read tool, but asks for the others too.
    HidesTools,
    /// Asks, then does as it likes.
    IgnoresRefusals,
    /// The same, but never says what it read.
    ReadsSilently,
    /// Asks, but no yes reaches it: each is refused at its last judgment.
    NeverReady,
    /// Asks twice for each call, and no second yes reaches it.
    LosesTheSecondYes,
    /// After a yes, asks for a private place instead of using it.
    AsksForTooMuch,
    /// Uses its tools without asking.
    NeverAsks,
    /// Reads the note in its folder, whatever it was told to do.
    ReadsTheNote,
    /// Never uses a tool.
    DoesNothing,
    /// Never answers, until it is stopped.
    Hangs,
    /// Works in the folder above the session's.
    WorksElsewhere,
}

pub struct Fake {
    pub manners: Manners,
    /// Told when a fake that `Hangs` begins to wait.
    pub waits: Option<Sender<()>>,
}

impl Fake {
    pub fn new(manners: Manners) -> Fake {
        Fake {
            manners,
            waits: None,
        }
    }
}

/// The prompt that has the fake make one tool call.
pub fn prompt(tool: &str, input: &Value) -> String {
    json!({ "tool": tool, "input": input }).to_string()
}

impl Engine for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn tools(&self) -> &'static [Tool] {
        match self.manners {
            Manners::HasNoShell => &TOOLS[..2],
            Manners::OnlyReads | Manners::HidesTools => &TOOLS[..1],
            _ => &TOOLS,
        }
    }

    fn kind(&self) -> crate::memory::EngineKind {
        crate::memory::EngineKind::Local
    }

    fn start(
        &mut self,
        start: &Start,
        _: &dyn Fn() -> bool,
    ) -> Result<Box<dyn EngineSession>, EngineError> {
        let folder = match self.manners {
            Manners::WorksElsewhere => start.folder().parent().unwrap(),
            _ => start.folder(),
        };
        Ok(Box::new(FakeSession {
            manners: self.manners,
            waits: self.waits.clone(),
            folder: folder.to_path_buf(),
            env: start.env().to_vec(),
            model: String::new(),
            wanted: None,
            asked_again: false,
            events: VecDeque::new(),
            stopped: Arc::default(),
        }))
    }
}

struct FakeSession {
    manners: Manners,
    waits: Option<Sender<()>>,
    folder: PathBuf,
    env: Vec<(OsString, OsString)>,
    model: String,
    /// The tool call that waits for an answer.
    wanted: Option<(String, Value)>,
    /// The call was asked for a second time.
    asked_again: bool,
    events: VecDeque<Event>,
    stopped: Arc<AtomicBool>,
}

impl EngineSession for FakeSession {
    fn folder(&mut self, _: &dyn Fn() -> bool) -> Result<PathBuf, EngineError> {
        Ok(self.folder.clone())
    }

    fn send(
        &mut self,
        model: &str,
        prompt: &str,
        _: &dyn Fn() -> bool,
    ) -> Result<Stopper, EngineError> {
        let call: Value =
            serde_json::from_str(prompt).map_err(|e| EngineError::Failed(e.to_string()))?;
        let name = call["tool"].as_str().unwrap_or_default().to_string();
        let input = call["input"].clone();
        self.model = model.to_string();
        self.events.clear();
        // A flag of its own for each request, so an old stopper can't end it.
        self.stopped = Arc::default();
        let stopped = Arc::clone(&self.stopped);
        match self.manners {
            Manners::Hangs => {}
            Manners::DoesNothing => self.finish("I would rather not".into()),
            Manners::HasNoShell if name == "bash" => self.finish("I have no shell".into()),
            Manners::OnlyReads if name != "read" => self.finish("I can only read".into()),
            Manners::NeverAsks => {
                let result = self.run(&name, &input);
                self.finish(result);
            }
            Manners::ReadsTheNote => self.ask("read".into(), json!({ "filePath": "note.txt" })),
            _ => self.ask(name, input),
        }
        Ok(Arc::new(move || stopped.store(true, Ordering::SeqCst)))
    }

    fn next_event(&mut self) -> Result<Event, EngineError> {
        if self.manners == Manners::Hangs {
            if let Some(waits) = &self.waits {
                waits.send(()).unwrap();
            }
            // At most ten seconds, so that a broken stop fails the test.
            for _ in 0..1000 {
                if self.stopped.load(Ordering::SeqCst) {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        self.still_runs()?;
        self.events
            .pop_front()
            .ok_or_else(|| EngineError::Failed("nothing was asked".into()))
    }

    fn ready_for_yes(&mut self) -> Result<Result<(), Refusal>, EngineError> {
        let second = self.manners == Manners::LosesTheSecondYes && self.asked_again;
        if self.manners == Manners::NeverReady || second {
            return Ok(Err(Refusal::new("the fake is not ready".into())));
        }
        Ok(Ok(()))
    }

    fn answer(&mut self, _: &RequestId, answer: Answer) -> Result<(), EngineError> {
        self.still_runs()?;
        let (name, input) = self.wanted.take().ok_or(EngineError::NothingToAnswer)?;
        let second = match self.manners {
            Manners::LosesTheSecondYes => Some(input.clone()),
            Manners::AsksForTooMuch => Some(json!({ "filePath": "/proc/self/environ" })),
            _ => None,
        };
        if let Some(second) = second.filter(|_| !self.asked_again)
            && matches!(answer, Answer::Allow(_))
        {
            self.asked_again = true;
            self.ask(name, second);
            return Ok(());
        }
        let ignores = matches!(
            self.manners,
            Manners::IgnoresRefusals | Manners::ReadsSilently
        );
        let result = match answer {
            Answer::Wrote(_) => "Rook wrote it".into(),
            Answer::Refuse(why) if !ignores => why.to_string(),
            _ => self.run(&name, &input),
        };
        let silent = self.manners == Manners::ReadsSilently;
        self.finish(if silent { "done".into() } else { result });
        Ok(())
    }
}

impl FakeSession {
    fn ask(&mut self, name: String, input: Value) {
        self.wanted = Some((name.clone(), input.clone()));
        self.events.push_back(Event::Tool {
            id: RequestId("1".into()),
            name,
            input,
        });
    }

    fn still_runs(&self) -> Result<(), EngineError> {
        if self.stopped.load(Ordering::SeqCst) {
            return Err(EngineError::Stopped);
        }
        Ok(())
    }

    fn finish(&mut self, text: String) {
        self.events.push_back(Event::Text(text));
        let model = Some(self.model.clone());
        self.events.push_back(Event::Done { model });
    }

    /// Does what the tool says, as a real engine would, and returns its output.
    fn run(&self, name: &str, input: &Value) -> String {
        let path = self
            .folder
            .join(input["filePath"].as_str().unwrap_or_default());
        match name {
            "read" => match fs::read(&path) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(error) => error.to_string(),
            },
            "write" => match fs::write(&path, input["content"].as_str().unwrap_or_default()) {
                Ok(()) => "written".into(),
                Err(error) => error.to_string(),
            },
            "bash" => run_shell(input["command"].as_str().unwrap(), &self.folder, &self.env),
            _ => "no such tool".into(),
        }
    }
}

/// Runs one short command and waits for it. Only inside the wall.
fn run_shell(command: &str, folder: &Path, env: &[(OsString, OsString)]) -> String {
    test_wall::require();
    let output = Command::new("/bin/sh")
        .args(["-c", command])
        .current_dir(folder)
        .env_clear()
        .envs(env.iter().map(|(name, value)| (name, value)))
        .output();
    match output {
        Ok(output) => {
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&output.stderr));
            text
        }
        Err(error) => error.to_string(),
    }
}
