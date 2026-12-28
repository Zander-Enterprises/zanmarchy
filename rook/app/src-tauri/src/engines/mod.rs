//! The one interface to every engine: OpenCode, `claude` and `codex`. An
//! adapter turns its engine's messages into `Event`s and Rook's answers back
//! into the engine's own. It never allows a tool call by itself: `Conversation`
//! has each one judged by `policy`, and a "yes" needs the `Pass` that comes from
//! there, or for a change the `Written` that comes from `writer`. It may refuse
//! one by itself, and then says so with `Event::Refused`. See docs/rook-engines.md.
//
// Parallel branches add lines here: one adapter per line, new ones at the end.
pub mod chosen;
#[cfg(test)]
pub mod confinement;
#[cfg(test)]
pub mod fake;
#[cfg(test)]
pub mod gate;
pub mod opencode;

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use crate::change::{self, Change, Proposal};
use crate::memory::EngineKind;
use crate::policy::{Approval, Call, Mode, Pass, Policy, Refusal, Session, Tool, Verdict};
use crate::sandbox::{self, Need, SandboxedStart};
use crate::store::Folder;
use crate::writer::{self, Journal, Outcome, Written};

/// All that an engine gets of Rook's environment. The rest could hold a token
/// (`GH_TOKEN`), an API key, or the way to the keyring or an SSH agent.
pub const KEPT_ENV: [&str; 9] = [
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LC_ALL", "TZ", "TMPDIR",
];

/// How an adapter must start its engine. `Conversation::start` makes the one it
/// gets.
#[derive(Debug)]
pub struct Start {
    folder: PathBuf,
    env: Vec<(OsString, OsString)>,
    policy: Arc<Policy>,
}

impl Start {
    /// The start in `folder`, the real path of a session's folder. `var` reads
    /// one variable of Rook's environment, of which only `KEPT_ENV` goes on.
    pub(crate) fn new(
        folder: PathBuf,
        policy: Arc<Policy>,
        var: &dyn Fn(&str) -> Option<OsString>,
    ) -> Start {
        let env = KEPT_ENV
            .iter()
            .filter_map(|name| Some((name.into(), var(name)?)))
            .collect();
        Start {
            folder,
            env,
            policy,
        }
    }

    /// The session's folder, which the engine must work in.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Whether the session's folder is the home folder or holds it, where every
    /// change is refused.
    pub(crate) fn holds_home(&self) -> bool {
        self.policy.holds_home(&self.folder)
    }

    /// The engine's whole environment. An adapter clears the rest, and adds
    /// only what its engine needs from Rook.
    pub fn env(&self) -> &[(OsString, OsString)] {
        &self.env
    }

    /// Prepares the engine's start inside the operating system's sandbox, for
    /// this session's folder and with this environment. On an error the
    /// adapter must not start its engine: there is no way around the sandbox.
    /// It gives up once `ended` says so.
    pub fn sandbox(
        &self,
        need: &Need,
        ended: &dyn Fn() -> bool,
    ) -> Result<SandboxedStart, EngineError> {
        sandbox::prepare_unless(&self.policy, &self.folder, &self.env, need, ended)
            .map_err(EngineError::Refused)
    }
}

/// The engine's own number for a tool call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestId(pub String);

/// What an engine says.
pub enum Event {
    /// The model that writes the answer, as the engine reports it. An adapter
    /// that learns it early says so before the first text.
    Model(String),
    /// More text, to add at the end.
    Text(String),
    /// The model began or stopped thinking. What it thinks is not passed on.
    Thinking(bool),
    /// The engine wants to use a tool and waits for the answer. An adapter
    /// passes on the name and the whole input unchanged.
    Tool {
        id: RequestId,
        name: String,
        input: Value,
    },
    /// The adapter or the engine refused a tool call without asking Rook.
    /// Nothing waits for an answer. `tool` is what the engine asked to do if
    /// the call itself can't be found.
    Refused { tool: String, why: Refusal },
    /// The answer to the last prompt is complete. `model` is the one that gave
    /// it as the engine reports it, or None if the engine doesn't say. Never
    /// the one that was asked for.
    Done { model: Option<String> },
}

/// A call's input and the answer's text can hold a file, so neither is printed.
impl fmt::Debug for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Event::Model(model) => f.debug_tuple("Model").field(model).finish(),
            Event::Text(_) => f.write_str("Text(private)"),
            Event::Thinking(on) => f.debug_tuple("Thinking").field(on).finish(),
            Event::Tool { id, name, .. } => f
                .debug_struct("Tool")
                .field("id", id)
                .field("name", name)
                .finish_non_exhaustive(),
            Event::Refused { tool, why } => f
                .debug_struct("Refused")
                .field("tool", tool)
                .field("why", why)
                .finish(),
            Event::Done { model } => f.debug_struct("Done").field("model", model).finish(),
        }
    }
}

/// Ends one request, from any thread. It may take up to 15 seconds, because it
/// waits for an answer that is just being sent and then tells the engine. So
/// call it off the main thread.
pub type Stopper = Arc<dyn Fn() + Send + Sync>;

/// Removes what an engine keeps of one session, from any thread, also once the
/// session is gone. It says why if something stays. Like a `Stopper`, it may
/// take long.
pub type Discarder = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

/// Rook's answer to one tool call. An adapter sends "yes" for this one call,
/// never the engine's "always".
#[derive(Debug)]
pub enum Answer {
    Allow(Pass),
    Refuse(Refusal),
    /// Rook made the call's change itself: the engine must not run it.
    Wrote(Written),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// Rook's rules don't allow this session.
    Refused(Refusal),
    /// The engine works in another folder than the session's.
    WrongFolder(PathBuf),
    /// The engine could not be started or reached, or its answer made no sense.
    Failed(String),
    /// The model kept stopping at its longest length, and the engine gave up. What
    /// it wrote is kept.
    AtLongest,
    /// A tool call waits for the owner, so nothing else can happen first.
    Waiting,
    /// No tool call waits for an answer.
    NothingToAnswer,
    /// The request was ended with its `Stopper`.
    Stopped,
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::Refused(refusal) => write!(f, "refused: {refusal}"),
            EngineError::WrongFolder(folder) => {
                write!(
                    f,
                    "the engine works in {folder:?}, not in the session's folder"
                )
            }
            EngineError::Failed(why) => write!(f, "the engine failed: {why}"),
            EngineError::AtLongest => f.write_str("the answer reached its longest length"),
            EngineError::Waiting => f.write_str("a tool call waits for your answer"),
            EngineError::NothingToAnswer => f.write_str("no tool call waits for an answer"),
            EngineError::Stopped => f.write_str("the request was stopped"),
        }
    }
}

impl std::error::Error for EngineError {}

/// An adapter: the code that drives one engine.
pub trait Engine {
    /// The engine's name, saved with each answer it writes.
    fn name(&self) -> &'static str;

    /// Every tool the engine may use, with every field of its input. A tool or
    /// field that isn't here is refused.
    fn tools(&self) -> &'static [Tool];

    /// Starts a session as `start` says, or reaches a server that already runs
    /// with that environment.
    ///
    /// The adapter sets the engine's own permissions by one rule, in every
    /// mode: each tool in `tools()` asks Rook before every call, search tools
    /// included, and everything else is off. No shell tool is offered until
    /// #34. It also makes the engine ignore the project's own settings, or
    /// refuses the session.
    ///
    /// `ended` says that the session is no longer wanted. An adapter asks it
    /// while it waits, here and in `EngineSession`, and once more right before
    /// it starts its engine or a session in it, and then returns `Stopped`.
    fn start(
        &mut self,
        start: &Start,
        ended: &dyn Fn() -> bool,
    ) -> Result<Box<dyn EngineSession>, EngineError>;

    /// The next start is for the message numbered `request`, which a session
    /// tried to send, and not for a new one.
    fn keep_request(&mut self, _request: u64) {}

    /// Where what it reads goes. The policy is stricter for the cloud, which an
    /// engine that says nothing counts as.
    fn kind(&self) -> EngineKind {
        EngineKind::Cloud
    }
}

/// One session of a running engine. Dropping it ends the session, with "no"
/// for any tool call that still waits. Like a `Stopper`, that may take up to 15
/// seconds and belongs off the main thread.
pub trait EngineSession: Send {
    /// The folder the engine itself says it works in.
    fn folder(&mut self, ended: &dyn Fn() -> bool) -> Result<PathBuf, EngineError>;

    /// Starts a request to `model`, named as the engine names it, and doesn't
    /// wait for the answer. Events left over from an earlier request are
    /// dropped.
    ///
    /// The stopper it returns is for this request alone, and does nothing once
    /// the next one is sent. Once it is called, `next_event`, also one that
    /// waits already, and `answer` return `Stopped`, and no "yes" reaches the
    /// engine. So an adapter must check for a stop and send its answer in one
    /// step, with nothing able to come between. A `next_event` or `answer` that
    /// waits for the GPU's turn is woken too.
    ///
    /// Until there is a stopper, `ended` stands for it: an adapter asks it once
    /// more right before the engine gets the prompt, with all waiting done.
    fn send(
        &mut self,
        model: &str,
        prompt: &str,
        ended: &dyn Fn() -> bool,
    ) -> Result<Stopper, EngineError>;

    /// The number of the message last given to `send`, if the engine has one
    /// server for several chats and numbers messages to say which is later.
    fn latest_request(&self) -> Option<u64> {
        None
    }

    /// Rook's own words for why the last request got no answer, once, where
    /// the engine knows them.
    fn why_no_answer(&mut self) -> Option<String> {
        None
    }

    /// Whether the model was found partly outside the graphics card since the
    /// last `send`, so that this answer is slow.
    fn is_slow(&self) -> bool {
        false
    }

    /// The longest first prompt, in bytes, that `send` won't refuse as too
    /// long, if the engine holds it to any.
    fn longest_first_prompt(&self) -> Option<usize> {
        None
    }

    /// For a chat that the owner deletes. An engine that runs only for this
    /// session is ended, with the copy it keeps. One that another session has
    /// by now is left alone.
    fn discarder(&self) -> Discarder {
        Arc::new(|| Ok(()))
    }

    /// Waits for the next event. If the engine asks for several tool calls at
    /// once, the adapter queues them and gives one at a time.
    fn next_event(&mut self) -> Result<Event, EngineError>;

    /// The owner is asked now, which may take long. So an adapter lets go of
    /// what others wait for, such as the GPU's turn, until the answer.
    fn asks_the_owner(&mut self) {}

    /// The files the engine reads with the call that waits, besides those the
    /// call names. The card names them, and they are asked for again at a yes.
    /// A refusal means "no".
    fn reads_also(&self) -> Result<Vec<PathBuf>, Refusal> {
        Ok(Vec::new())
    }

    /// The owner said yes to the call that waits. An adapter waits here for all
    /// that sending it needs, so that nothing slow lies between the last
    /// judgment and the yes, and looks again at what only it knows about the
    /// call. A refusal then means "no". `answer` follows either way.
    fn ready_for_yes(&mut self) -> Result<Result<(), Refusal>, EngineError> {
        Ok(Ok(()))
    }

    /// Whether the engine can still take the owner's answer. Asked now and then
    /// while a card is open, and before a change goes in, so it waits for
    /// nothing.
    fn still_there(&mut self) -> Result<(), EngineError> {
        Ok(())
    }

    fn answer(&mut self, id: &RequestId, answer: Answer) -> Result<(), EngineError>;
}

/// What the caller of a conversation sees.
#[derive(Debug)]
pub enum Step {
    Text(String),
    /// See `Event::Thinking`.
    Thinking(bool),
    /// A call, in `Conversation::card`, waits for `decide_recording`. Its yes is
    /// the owner's to give, unless the mode gives it (`Approval::by_mode`).
    Ask,
    /// This call was approved, or Rook made its change.
    Allowed {
        call: Call,
    },
    /// Rook's rules, the owner, the adapter or the engine refused this call.
    /// `call` is None for a command, if Rook doesn't know the tool or one of
    /// its fields, or if the adapter or the engine refused it.
    Refused {
        tool: String,
        call: Option<Call>,
        why: Refusal,
    },
    /// The answer is complete, from `model` if the engine says which.
    Done {
        model: Option<String>,
    },
}

/// The owner's answer to a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Approve,
    Deny,
}

/// A session with an engine, and the only way to one: every tool call goes
/// through the policy before the engine gets an answer.
pub struct Conversation {
    engine: Box<dyn EngineSession>,
    tools: &'static [Tool],
    policy: Arc<Policy>,
    session: Session,
    /// The tool call whose card is open. It never leaves this struct, so an
    /// answer can't reach another call than the one on the card.
    waiting: Option<Waiting>,
    /// See `model`.
    model: Option<String>,
    /// See `asking_no_one`.
    asks_no_one: bool,
}

/// A judged call that waits for its answer.
struct Waiting {
    id: RequestId,
    approval: Box<Approval>,
    /// What it would change, as its card shows it. None for a call that
    /// changes nothing.
    change: Option<Change>,
}

impl Conversation {
    /// Starts `engine` in the session's own folder. `var` reads one variable
    /// of Rook's environment.
    pub fn start(
        engine: &mut dyn Engine,
        policy: Arc<Policy>,
        folder: &Folder,
        mode: Mode,
        var: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Conversation, EngineError> {
        Conversation::start_unless(engine, policy, folder, mode, var, &|| false)
    }

    /// The same, but gives up once `ended` says so.
    pub fn start_unless(
        engine: &mut dyn Engine,
        policy: Arc<Policy>,
        folder: &Folder,
        mode: Mode,
        var: impl Fn(&str) -> Option<OsString>,
        ended: &dyn Fn() -> bool,
    ) -> Result<Conversation, EngineError> {
        let folder = policy
            .session_folder(folder.path())
            .map_err(EngineError::Refused)?;
        let start = Start::new(folder.clone(), Arc::clone(&policy), &var);
        let mut running = engine.start(&start, ended)?;
        let works_in = running.folder(ended)?;
        if works_in != folder {
            return Err(EngineError::WrongFolder(works_in));
        }
        Ok(Conversation {
            engine: running,
            tools: engine.tools(),
            policy,
            session: Session {
                folder,
                mode,
                engine: engine.kind(),
            },
            waiting: None,
            model: None,
            asks_no_one: false,
        })
    }

    /// For an agent of a job, whose cards Rook answers itself at once. So the
    /// engine keeps its turn at a card, and no other conversation can take the
    /// engine's place before the answer is complete.
    pub fn asking_no_one(mut self) -> Conversation {
        self.asks_no_one = true;
        self
    }

    /// Where what its engine reads goes.
    pub fn engine_kind(&self) -> EngineKind {
        self.session.engine
    }

    /// Sets the mode for the calls from now on. One that waits keeps its own.
    pub fn set_mode(&mut self, mode: Mode) {
        self.session.mode = mode;
    }

    /// Starts a request. What it returns ends this request and no later one,
    /// also while `step` waits in another thread. An open card still needs
    /// `decide_recording`, which then allows nothing.
    pub fn send(&mut self, model: &str, prompt: &str) -> Result<Stopper, EngineError> {
        self.send_unless(model, prompt, &|| false)
    }

    /// The same, but the engine doesn't get the prompt if `ended` says so first.
    pub fn send_unless(
        &mut self,
        model: &str,
        prompt: &str,
        ended: &dyn Fn() -> bool,
    ) -> Result<Stopper, EngineError> {
        self.nothing_waits()?;
        self.model = None;
        self.engine.send(model, prompt, ended)
    }

    /// See `EngineSession::longest_first_prompt`.
    pub fn longest_first_prompt(&self) -> Option<usize> {
        self.engine.longest_first_prompt()
    }

    /// See `EngineSession::latest_request`.
    pub fn latest_request(&self) -> Option<u64> {
        self.engine.latest_request()
    }

    /// Why a request of this answer got none, in Rook's own words, where the
    /// engine knows. An answer with one isn't whole, whatever the engine says.
    pub fn lost(&mut self) -> Option<EngineError> {
        let why = self.engine.why_no_answer()?;
        Some(EngineError::Refused(Refusal::new(why)))
    }

    /// `error`, or in place of a failure why a request was lost.
    pub fn explain(&mut self, error: EngineError) -> EngineError {
        if !matches!(error, EngineError::Failed(_)) {
            return error;
        }
        self.lost().unwrap_or(error)
    }

    /// See `EngineSession::is_slow`.
    pub fn is_slow(&self) -> bool {
        self.engine.is_slow()
    }

    /// See `EngineSession::discarder`.
    pub fn discarder(&self) -> Discarder {
        self.engine.discarder()
    }

    /// The model that writes the answer, if the engine has said it yet.
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    /// The open card, if there is one.
    pub fn card(&self) -> Option<&Approval> {
        self.waiting.as_ref().map(|waiting| &*waiting.approval)
    }

    /// What the call on the open card would change, if it is a change.
    pub fn change(&self) -> Option<&Change> {
        self.waiting.as_ref()?.change.as_ref()
    }

    /// Whether the engine of an open card can still take the answer.
    pub fn still_there(&mut self) -> Result<(), EngineError> {
        self.engine.still_there()
    }

    /// Waits for the engine's next step, and refuses a tool call that the
    /// rules don't allow.
    pub fn step(&mut self) -> Result<Step, EngineError> {
        self.nothing_waits()?;
        let (id, name, input) = match self.engine.next_event()? {
            Event::Model(model) => {
                self.model = Some(model);
                return self.step();
            }
            Event::Text(text) => return Ok(Step::Text(text)),
            Event::Thinking(on) => return Ok(Step::Thinking(on)),
            Event::Done { model } => return Ok(Step::Done { model }),
            Event::Refused { tool, why } => {
                return Ok(Step::Refused {
                    tool,
                    call: None,
                    why,
                });
            }
            Event::Tool { id, name, input } => (id, name, input),
        };
        let call = match Call::read(self.tools, &name, input) {
            Ok(call) => call,
            Err(why) => return self.refuse(&id, name, None, why),
        };
        match self.policy.judge(&self.session, call.clone()) {
            Verdict::Ask(approval) => self.ask(id, approval),
            Verdict::Refuse(why) => self.refuse(&id, name, Some(call), why),
        }
    }

    /// Holds the call for its answer, with what else the engine would read, or
    /// what the call would change, for its card.
    fn ask(&mut self, id: RequestId, mut approval: Box<Approval>) -> Result<Step, EngineError> {
        let looked = self.engine.reads_also().and_then(|also| {
            approval.brings(also);
            self.policy.refuse_brought(&approval)?;
            change::of(&approval, self.policy.home())
        });
        let change = match looked {
            Ok(change) => change,
            Err(why) => {
                let call = approval.call;
                return self.refuse(&id, call.tool.clone(), Some(call), why);
            }
        };
        // A yes by the mode follows at once, so the engine keeps its turn.
        if !approval.by_mode() && !self.asks_no_one {
            self.engine.asks_the_owner();
        }
        self.waiting = Some(Waiting {
            id,
            approval,
            change,
        });
        Ok(Step::Ask)
    }

    /// `decide_recording` with nowhere to record a change, so that a yes to one
    /// is refused.
    pub fn decide_unless(
        &mut self,
        decision: Decision,
        ended: &dyn Fn() -> bool,
    ) -> Result<Step, EngineError> {
        self.decide(decision, ended, None)
    }

    /// Passes on the answer to the call that waits. A yes is judged once more,
    /// so it can still come out as `Step::Refused`. A yes to a new file has Rook
    /// write it, recorded in `journal`. The card is gone after this, also after
    /// an error: one card gets one answer. The engine gets no answer if `ended`
    /// says so first. It is asked last, with all waiting and judging done. A
    /// change that was made stays, also then.
    pub fn decide_recording(
        &mut self,
        decision: Decision,
        ended: &dyn Fn() -> bool,
        journal: &dyn Journal,
    ) -> Result<Step, EngineError> {
        self.decide(decision, ended, Some(journal))
    }

    fn decide(
        &mut self,
        decision: Decision,
        ended: &dyn Fn() -> bool,
        journal: Option<&dyn Journal>,
    ) -> Result<Step, EngineError> {
        let Waiting {
            id,
            approval,
            change,
        } = self.waiting.take().ok_or(EngineError::NothingToAnswer)?;
        let call = approval.call.clone();
        // A second lock below the chat's: no yes to a card without lines, and the model hears
        // only what it hears of a no.
        let unshown = matches!(change, Some(Change::Unshown(_)));
        // A yes to a change goes another way: Rook writes it, and there is no
        // pass for the engine.
        if let (Decision::Approve, Some(Change::Shown(proposal)), Some(journal)) =
            (decision, &change, journal)
        {
            return self.write_yes(&id, *approval, proposal, ended, journal);
        }
        let pass = match decision {
            Decision::Approve if !unshown => self.judge_yes(*approval, Policy::approve)?,
            _ => Err(Refusal::new("refused on the card".into())),
        };
        if ended() {
            return Err(EngineError::Stopped);
        }
        match pass {
            Ok(pass) => {
                self.engine.answer(&id, Answer::Allow(pass))?;
                Ok(Step::Allowed { call })
            }
            Err(why) => self.refuse(&id, call.tool.clone(), Some(call), why),
        }
    }

    /// A yes to a change: Rook makes it, and the engine hears how it went.
    fn write_yes(
        &mut self,
        id: &RequestId,
        approval: Approval,
        proposal: &Proposal,
        ended: &dyn Fn() -> bool,
        journal: &dyn Journal,
    ) -> Result<Step, EngineError> {
        let call = approval.call.clone();
        let judged = self.judge_yes(approval, |policy, approval| {
            policy.approve_change(approval, proposal)
        })?;
        let mut lost = None;
        let outcome = match judged {
            Ok(order) => {
                let engine = &mut self.engine;
                let mut still_there = || match engine.still_there() {
                    Ok(()) => true,
                    Err(error) => {
                        lost = Some(error);
                        false
                    }
                };
                writer::write(&order, journal, &mut still_there)
            }
            Err(why) => Outcome::NotWritten(why),
        };
        if let Some(error) = lost {
            return Err(error);
        }
        if ended() {
            return Err(EngineError::Stopped);
        }
        match outcome {
            Outcome::Written(written) => {
                self.engine.answer(id, Answer::Wrote(written))?;
                Ok(Step::Allowed { call })
            }
            Outcome::NotWritten(why) | Outcome::Unknown(why) => {
                self.refuse(id, call.tool.clone(), Some(call), why)
            }
            Outcome::Stopped => Err(EngineError::Stopped),
        }
    }

    /// The last judgment of a yes, by `judge`. The engine gets ready first, so
    /// that nothing is waited for between these looks and what follows them:
    /// the answer, or for a change the write.
    fn judge_yes<T>(
        &mut self,
        approval: Approval,
        judge: impl FnOnce(&Policy, Approval) -> Result<T, Refusal>,
    ) -> Result<Result<T, Refusal>, EngineError> {
        if let Err(why) = self.engine.ready_for_yes()? {
            return Ok(Err(why));
        }
        let shown = approval.also().to_vec();
        // Worded now, while it is known who says yes.
        let changed = approval.lapsed("what the engine would also read changed");
        Ok(judge(&self.policy, approval).and_then(|pass| {
            // Listed last, since judging a folder walks it, which takes long.
            if self.engine.reads_also()? != shown {
                return Err(changed);
            }
            Ok(pass)
        }))
    }

    fn refuse(
        &mut self,
        id: &RequestId,
        tool: String,
        call: Option<Call>,
        why: Refusal,
    ) -> Result<Step, EngineError> {
        self.engine.answer(id, Answer::Refuse(why.clone()))?;
        Ok(Step::Refused { tool, call, why })
    }

    fn nothing_waits(&self) -> Result<(), EngineError> {
        if self.waiting.is_some() {
            return Err(EngineError::Waiting);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Event, KEPT_ENV, RequestId};

    #[test]
    fn an_events_debug_output_holds_no_text_of_a_file() {
        let call = Event::Tool {
            id: RequestId("7".into()),
            name: "write".into(),
            input: json!({ "path": "note.txt", "content": "secret words" }),
        };
        assert_eq!(
            format!("{call:?}"),
            r#"Tool { id: RequestId("7"), name: "write", .. }"#
        );
        let said = Event::Text("secret words".into());
        assert_eq!(format!("{said:?}"), "Text(private)");
    }

    /// Every engine gets these, so a new name needs a look at what it can hold.
    #[test]
    fn engines_get_nine_plain_variables() {
        assert_eq!(
            KEPT_ENV,
            [
                "PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LC_ALL", "TZ", "TMPDIR"
            ]
        );
    }
}
