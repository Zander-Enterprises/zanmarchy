//! Runs one agent of a job from its prompt to its last word. Nobody sits at a
//! card here: the owner's yes to the job covers reading in the agent's own
//! folder, and all else is a no. What a coder writes is in its answer.

use std::ffi::OsString;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use super::job::{Control, Trouble};
use crate::engines::chosen::Chosen;
use crate::engines::{Conversation, Decision, EngineError, Step, Stopper};
use crate::policy::{Approval, Mode, Policy};
use crate::store::Folder;

/// The longest answer an agent may give, in bytes.
const MAX_ANSWER: usize = 1024 * 1024;
/// The most tool calls in one task. A model can go round in circles.
const MAX_CALLS: usize = 200;
/// How often an agent is started before its model counts as gone. A chat that
/// begins in the same moment can take the engine from it.
const STARTS: usize = 3;
/// How often to look whether the job was stopped, or a chat has ended.
const LOOK: Duration = Duration::from_millis(50);

type ReadVar = dyn Fn(&str) -> Option<OsString> + Send + Sync;
type ForModel = dyn Fn(&str) -> Result<Chosen, String> + Send + Sync;

/// What Rook gives to run agents with.
pub struct Desk {
    /// The engine for a model, or why there is none.
    pub engine: Box<ForModel>,
    /// Reads one variable of Rook's environment.
    pub var: Box<ReadVar>,
    /// Whether a chat of the owner's is being answered or waits at a card.
    is_owner_busy: Box<dyn Fn() -> bool + Send + Sync>,
    /// Held by the agent that works. Every model Rook can run today is behind
    /// one OpenCode, which a second agent would take from the first.
    seat: Mutex<()>,
}

impl Desk {
    pub fn new(
        engine: impl Fn(&str) -> Result<Chosen, String> + Send + Sync + 'static,
        var: impl Fn(&str) -> Option<OsString> + Send + Sync + 'static,
        is_owner_busy: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Desk {
        Desk {
            engine: Box::new(engine),
            var: Box::new(var),
            is_owner_busy: Box::new(is_owner_busy),
            seat: Mutex::new(()),
        }
    }
}

/// Has `model` answer `prompt` in `folder`, in a session of its own. It waits
/// for the agent before it, and for the owner's chats.
pub fn ask(
    desk: &Desk,
    model: &str,
    folder: &Path,
    prompt: &str,
    control: &Control,
) -> Result<String, Trouble> {
    let refused = |why| trouble(EngineError::Refused(why));
    let policy = Arc::new(Policy::new(&desk.var).map_err(refused)?);
    let folder = policy.session_folder(folder).map_err(refused)?;
    let _seat = desk.seat.lock().unwrap_or_else(PoisonError::into_inner);
    let (mut talk, stopper) = begin(desk, model, &policy, &folder, prompt, control)?;
    stopping(control, &stopper, || listen(&mut talk, control))
}

/// Starts the session and sends the prompt. A chat of the owner's goes first:
/// an agent that isn't at work yet gives way to it and begins again after it.
fn begin(
    desk: &Desk,
    model: &str,
    policy: &Arc<Policy>,
    folder: &Path,
    prompt: &str,
    control: &Control,
) -> Result<(Conversation, Stopper), Trouble> {
    let gives_way = || control.is_stopped() || (desk.is_owner_busy)();
    let mut starts = 0;
    loop {
        while !control.is_stopped() && (desk.is_owner_busy)() {
            thread::sleep(LOOK);
        }
        if control.is_stopped() {
            return Err(Trouble::Failed("the job was stopped".into()));
        }
        let mut chosen = (desk.engine)(model).map_err(Trouble::SourceGone)?;
        if prompt.len() > chosen.max_message {
            return Err(Trouble::Failed(chosen.too_long()));
        }
        match start(&mut chosen, desk, policy, folder, prompt, &gives_way) {
            Ok(begun) => return Ok(begun),
            // Not the model's fault: a chat of the owner's got ahead.
            Err(EngineError::Stopped) => {}
            Err(_) if (desk.is_owner_busy)() => {}
            Err(error) => {
                starts += 1;
                if starts == STARTS {
                    return Err(Trouble::SourceGone(error.to_string()));
                }
            }
        }
    }
}

fn start(
    chosen: &mut Chosen,
    desk: &Desk,
    policy: &Arc<Policy>,
    folder: &Path,
    prompt: &str,
    ended: &dyn Fn() -> bool,
) -> Result<(Conversation, Stopper), EngineError> {
    let talk = Conversation::start_unless(
        &mut *chosen.engine,
        Arc::clone(policy),
        &Folder::Project(folder.to_path_buf()),
        Mode::ReadInFolder,
        &desk.var,
        ended,
    )?;
    let mut talk = talk.asking_no_one();
    let stopper = talk.send_unless(&chosen.model, prompt, ended)?;
    Ok((talk, stopper))
}

/// Runs `work`, and calls `stopper` if the job is stopped meanwhile.
fn stopping<T>(control: &Control, stopper: &Stopper, work: impl FnOnce() -> T) -> T {
    thread::scope(|scope| {
        let (running, done) = mpsc::channel::<()>();
        scope.spawn(move || {
            while done.recv_timeout(LOOK) == Err(RecvTimeoutError::Timeout) {
                if control.is_stopped() {
                    return stopper();
                }
            }
        });
        let result = work();
        drop(running);
        result
    })
}

/// Follows the answer to its end, and answers each card.
fn listen(talk: &mut Conversation, control: &Control) -> Result<String, Trouble> {
    let (mut said, mut calls) = (String::new(), 0);
    let ended = || control.is_stopped();
    loop {
        match talk.step().map_err(trouble)? {
            Step::Text(text) => said.push_str(&text),
            Step::Done { .. } => return Ok(said),
            // Its thoughts are no part of what it hands in.
            Step::Thinking(_) | Step::Allowed { .. } => {}
            Step::Refused { .. } => calls += 1,
            Step::Ask => {
                calls += 1;
                // The mode says yes to a read in the folder that needs no
                // owner's eyes. There is no owner here to ask about the rest.
                let decision = match talk.card().is_some_and(Approval::by_mode) {
                    true => Decision::Approve,
                    false => Decision::Deny,
                };
                talk.decide_unless(decision, &ended).map_err(trouble)?;
            }
        }
        if said.len() > MAX_ANSWER {
            return Err(Trouble::Failed("the answer is too long".into()));
        }
        if calls > MAX_CALLS {
            let why = format!("it asked for more than {MAX_CALLS} things without an end");
            return Err(Trouble::Failed(why));
        }
    }
}

/// Once the model has its prompt, what goes wrong costs a try: often it is this
/// one answer. A model that is really gone fails at the next start.
fn trouble(error: EngineError) -> Trouble {
    Trouble::Failed(error.to_string())
}
