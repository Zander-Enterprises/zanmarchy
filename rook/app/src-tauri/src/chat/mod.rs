//! The chat without a screen: it sends the owner's message to an engine, passes
//! the answer on while it is written, stops or repeats it, and saves it all in
//! the conversation store. It knows only the `Engine` trait. See
//! docs/rook-chat.md.
//!
//! One lock guards everything, so whoever takes it first decides how an answer
//! ends. Nothing slow happens under it but the store, and once, as the store
//! opens, settling what a crash left: no engine, no stopper and no listener is
//! ever called with it held.

pub mod app;
mod claim;
pub mod cloud;
mod delete;
pub mod folders;
mod forget;
mod ledger;
mod mode;
mod models;
mod notes;
mod prompt;
mod roles;
pub mod search;
#[cfg(test)]
pub(crate) mod tests;
mod turns;
pub mod undo;
pub mod view;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::OsString;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::change::Change;
use crate::confirm::Confirmations;
use crate::engines::chosen::{Chosen, MaySend};
use crate::engines::{Conversation, Decision, Discarder, EngineError, Step, Stopper};
use crate::git::run::Git;
use crate::memory::EngineKind;
use crate::policy::{Action, Mode, Policy, Refusal};
use crate::store::notes::{Note, NoteId};
use crate::store::{
    self, Answer, Folder, MessageId, Progress, Session, SessionId, Store, StoreError, now_ms,
};
use crate::team::Role;
use crate::writer::{self, sentences};
use ledger::Ledger;
pub use mode::NEW_CHAT_MODE;
use roles::first_prompt;
use view::{Card, ChatError, ChatEvent, ChatView, ErrorKind, Message, State, What};
use view::{Private, ReadFile, Refused, by_answer};

/// Does something to the cloud server, if it works in a folder that this says
/// yes to.
type StopCloud = dyn Fn(&dyn Fn(&Path) -> bool) + Send + Sync;

/// The longest answer. A longer one is ended there.
pub const MAX_ANSWER: usize = 1024 * 1024;
/// The most refused tool calls in one answer. An engine that goes on is ended.
const MAX_REFUSED: usize = 200;
/// The longest name or reason an engine can put in an event.
const MAX_NOTE: usize = 4 * 1024;
/// How often a growing answer is saved, for the case that Rook dies.
const SAVE_EVERY: Duration = Duration::from_secs(2);
/// How often an open card's engine is asked whether it is still there.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// Picks the engine for a session with this pinned model, or says why it can't.
type PickEngine = dyn Fn(Option<&str>) -> Result<Chosen, String> + Send + Sync;
/// Builds the engine of one cloud chat, whose relay asks before each request.
type PickCloud = dyn Fn(MaySend) -> Chosen + Send + Sync;
type ReadVar = dyn Fn(&str) -> Option<OsString> + Send + Sync;

/// What the chat needs from the rest of Rook.
pub struct Desk {
    /// Called when a conversation is first needed, and again if it failed.
    pub open_store: Box<dyn Fn() -> Result<Store, StoreError> + Send + Sync>,
    /// An engine for a model on this PC. It starts none, but may wait for the
    /// models.
    pub engine: Box<PickEngine>,
    /// The engine for the cloud model. Only a cloud chat's question uses it.
    pub cloud: Box<PickCloud>,
    /// Reads one variable of Rook's environment.
    pub var: Box<ReadVar>,
    /// Whether memory is on now.
    pub memory_on: Box<dyn Fn() -> bool + Send + Sync>,
    /// Git, for a chat's new worktree.
    pub git: Box<dyn Fn() -> Result<Arc<Git>, String> + Send + Sync>,
    /// Closes the relay of the cloud server, so that nothing more goes out. It
    /// waits for nothing.
    pub close_cloud: Box<StopCloud>,
    /// Ends the OpenCode of the cloud model, with its relay. May wait for it.
    pub stop_cloud: Box<StopCloud>,
    /// Gets every event, one at a time and in order. It may be slow.
    pub tell: Box<dyn Fn(&ChatEvent) + Send + Sync>,
    pub save_every: Duration,
}

/// All of Rook's chats. Its functions may take a while, `stop` up to 15
/// seconds, so call them off the main thread. Only `close` is quick.
pub struct Chats {
    inner: Arc<Inner>,
}

struct Inner {
    desk: Desk,
    now: Mutex<Now>,
    /// Told of every change that a waiting thread could wait for.
    changed: Arc<Condvar>,
    /// The questions about undoing a change, or about the cloud, that still
    /// wait for a yes.
    asked: Confirmations,
}

#[derive(Default)]
struct Now {
    store: Option<Store>,
    live: HashMap<SessionId, Live>,
    /// Events the listener hasn't had yet.
    events: VecDeque<ChatEvent>,
    /// `Inner::changed`, so that `tell` can wake the thread that hands them on.
    changed: Arc<Condvar>,
    kept: Option<Kept>,
    closing: bool,
    /// The number of the last card.
    cards: u64,
    /// How many chosen folders were forgotten since Rook started.
    forgotten: u64,
    /// Folders that are being removed, where no chat starts work (`claim`).
    claimed: Vec<PathBuf>,
}

/// What a session does now. The store has the rest.
#[derive(Default)]
struct Live {
    /// The number of its last event.
    seq: u64,
    /// The same when a view of it was last given out.
    seen: u64,
    writing: Option<Writing>,
    /// What its thread does next. While the thread still ends an answer that
    /// was stopped, the following one waits here.
    next: Option<Job>,
    has_thread: bool,
    /// The real folder of its last answer, also while the thread ends it.
    folder: PathBuf,
    /// A change of the chat is being undone, so no answer begins.
    is_undoing: bool,
    /// The mode the owner picked. It is not saved.
    mode: Option<Mode>,
    /// What was read without a card, by answer.
    unasked: BTreeMap<i64, Vec<ReadFile>>,
    /// Removes what the engine of its last new conversation keeps of the chat.
    discarder: Option<Discarder>,
}

/// The answer that is being written.
struct Writing {
    answer: MessageId,
    /// The real folder the engine works in.
    folder: PathBuf,
    /// The project of a cloud answer; none for a local one and for Home.
    cloud_project: Option<PathBuf>,
    engine: &'static str,
    /// The model that writes it, once the engine has said so.
    model: Option<String>,
    text: String,
    refused: Vec<Refused>,
    /// The open card. It is gone once it has its answer.
    card: Option<Card>,
    /// The call of the last card writes a file, and isn't done with.
    is_changing: bool,
    /// What the owner is told of files, under the answer: one entry a write.
    owed: Vec<String>,
    /// The owner was told that its model is slow.
    slow: bool,
    /// What the owner is told where the model doesn't get the project's rules.
    rules_note: Option<String>,
    /// Its engine got the chat again, and not all of it.
    cut: bool,
    /// Its question went to the cloud without what was said on this PC.
    left_out: bool,
    /// Since when its model has been thinking, while it does.
    thinking_since_ms: Option<i64>,
    /// The owner's answer, until the thread takes it.
    decision: Option<Decision>,
    /// None until the engine has the prompt.
    stopper: Option<Stopper>,
    saved: Instant,
}

impl Writing {
    /// What stands under the answer however it ends, as one text: that not all
    /// of the chat was repeated or sent, that its model is slow or didn't get the
    /// rules, and what is owed of files.
    fn owed_words(&self) -> Option<String> {
        let cut = self.cut.then(|| view::CUT_HISTORY.to_string());
        let left = self.left_out.then(|| view::LEFT_LOCAL.to_string());
        let slow = self.slow.then(|| view::SLOW_WARNING.to_string());
        let files = (!self.owed.is_empty()).then(|| self.owed.join(" "));
        let about_model = sentences(slow, self.rules_note.clone());
        sentences(sentences(cut, left), sentences(about_model, files))
    }
}

struct Job {
    answer: MessageId,
    chosen: Chosen,
    /// The chat's, as it was when the owner asked.
    mode: Mode,
    /// As the session has it.
    folder: PathBuf,
    /// Where that led when the owner asked. The engine works only there.
    real_folder: PathBuf,
    /// The chat's project folder, whose notes it gets; none for Home.
    project: Option<PathBuf>,
    /// The note this question's words just made.
    own_note: Option<NoteId>,
    /// The message before the question, which an engine that is asked for more
    /// must have written. None for a retry, which always starts afresh.
    after: Option<MessageId>,
    question: String,
    /// What was said before the question, for an engine that wasn't there.
    said: Vec<store::Message>,
    /// Some of it was said on this PC, so it was taken out for the cloud.
    left_out: bool,
    /// The words for this chat's role.
    words: String,
}

/// The conversation that gave the last complete answer. The engine remembers
/// it, so the next question needs no history. There is one for all sessions.
struct Kept {
    session: SessionId,
    answer: MessageId,
    engine: &'static str,
    /// It holds what was said, so it goes on only for an engine of this kind.
    kind: EngineKind,
    model: String,
    real_folder: PathBuf,
    /// The words for its role that it began with.
    words: String,
    conversation: Conversation,
    /// The notes it was given when it began.
    notes: notes::Given,
}

/// How an answer ends.
struct Ending {
    state: Progress,
    /// None for the one that was reported before, if any.
    model: Option<String>,
    problem: Option<String>,
}

impl Ending {
    fn stopped(problem: Option<&str>) -> Ending {
        Ending {
            state: Progress::Stopped,
            model: None,
            problem: problem.map(str::to_string),
        }
    }

    fn failed(problem: String) -> Ending {
        Ending {
            state: Progress::Failed,
            model: None,
            problem: Some(problem),
        }
    }
}

/// An answer that just ended.
struct Ended {
    stopper: Option<Stopper>,
    saved: bool,
}

impl Chats {
    pub fn new(desk: Desk) -> io::Result<Chats> {
        let now = Now::default();
        let inner = Arc::new(Inner {
            desk,
            changed: Arc::clone(&now.changed),
            now: Mutex::new(now),
            asked: Confirmations::new(),
        });
        let teller = Arc::clone(&inner);
        thread::Builder::new()
            .name("rook-chat-events".into())
            .spawn(move || teller.tell_events())?;
        Ok(Chats { inner })
    }

    /// A session as it is now. Without an ID it is the one used last, or a new
    /// one in the home folder if there is none.
    pub fn open(&self, id: Option<i64>) -> Result<ChatView, ChatError> {
        self.inner.open(id.map(SessionId))
    }

    /// Sends the owner's message and returns the ID of the answer.
    pub fn send(&self, id: i64, text: String) -> Result<i64, ChatError> {
        if text.trim().is_empty() {
            return Err(ChatError::new(ErrorKind::Empty, "there is nothing to send"));
        }
        Inner::ask(&self.inner, SessionId(id), Some(text))
    }

    /// Asks the last question again, if its answer isn't complete. The old
    /// answer stays in the history.
    pub fn retry(&self, id: i64) -> Result<i64, ChatError> {
        Inner::ask(&self.inner, SessionId(id), None)
    }

    /// Ends `answer` and tells the engine. False if it has ended already: then
    /// nothing changes, and no other answer is stopped.
    pub fn stop(&self, id: i64, answer: i64) -> bool {
        let ending = Ending::stopped(None);
        let ended = self.inner.end(SessionId(id), MessageId(answer), ending);
        let Some(ended) = ended else { return false };
        if let Some(stopper) = ended.stopper {
            stopper();
        }
        true
    }

    /// Passes the owner's answer to the card `number` of `answer`. A card takes
    /// one answer. False if that card isn't open here, or can't be allowed:
    /// then nothing happens.
    pub fn decide(&self, id: i64, answer: i64, number: u64, decision: Decision) -> bool {
        let (id, answer) = (SessionId(id), MessageId(answer));
        let mut now = self.inner.lock();
        let Ok(writing) = now.writing(id, answer) else {
            return false;
        };
        let open = writing.card.as_ref().filter(|card| card.number == number);
        if !open.is_some_and(|card| decision == Decision::Deny || card.can_allow) {
            return false;
        }
        writing.card = None;
        writing.decision = Some(decision);
        // A "no" changes nothing, so a page that loads now ends no answer.
        writing.is_changing &= decision != Decision::Deny;
        let answer = answer.0;
        now.tell(id, What::Answered { answer, number });
        drop(now);
        self.inner.changed.notify_all();
        true
    }

    /// The window loads a page. Nobody can answer a card of the page before, so
    /// its answer ends, which is a "no". So does one whose yes to a change
    /// isn't done with. A write that hasn't had its last look then writes
    /// nothing; one that is past it still happens, and is recorded.
    pub fn page_lost(&self) {
        self.end_all(
            self.inner.lock(),
            |writing| writing.card.is_some(),
            "the window was reloaded while it waited for your permission",
        );
        self.end_all(
            self.inner.lock(),
            |writing| writing.is_changing,
            "the window was reloaded while Rook changed a file",
        );
    }

    /// Ends every answer as stopped, with "no" for an open card, and takes no
    /// more. It doesn't wait for the engines, which end with Rook.
    pub fn close(&self) {
        let mut now = self.inner.lock();
        now.closing = true;
        self.end_all(now, |_| true, "Rook was closed");
    }

    /// Ends the answers that `which` picks, as stopped, because of `why`.
    fn end_all(&self, mut now: MutexGuard<'_, Now>, which: impl Fn(&Writing) -> bool, why: &str) {
        let writing: Vec<_> = now
            .live
            .iter()
            .filter_map(|(id, live)| {
                let writing = live.writing.as_ref().filter(|writing| which(writing))?;
                Some((*id, writing.answer))
            })
            .collect();
        let mut stoppers = Vec::new();
        for (id, answer) in writing {
            let ended = now.end(id, answer, Ending::stopped(Some(why)));
            stoppers.extend(ended.and_then(|ended| ended.stopper));
        }
        drop(now);
        self.inner.changed.notify_all();
        if !stoppers.is_empty() {
            // Each may take 15 seconds. If the thread can't start, the engines
            // still end with Rook.
            let _ = thread::Builder::new().spawn(move || stoppers.iter().for_each(|stop| stop()));
        }
    }
}

impl Drop for Chats {
    fn drop(&mut self) {
        self.close();
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, now: MutexGuard<'a, Now>) -> MutexGuard<'a, Now> {
        let woken = self.changed.wait(now);
        woken.unwrap_or_else(PoisonError::into_inner)
    }

    /// Hands the events to the listener until Rook closes. A slow one holds up
    /// nothing else, and the text that waits for it is joined (`Now::tell`).
    fn tell_events(&self) {
        let mut now = self.lock();
        loop {
            if let Some(event) = now.events.pop_front() {
                drop(now);
                (self.desk.tell)(&event);
                now = self.lock();
            } else if now.closing {
                return;
            } else {
                now = self.wait(now);
            }
        }
    }

    fn open(&self, id: Option<SessionId>) -> Result<ChatView, ChatError> {
        let memory_on = (self.desk.memory_on)();
        let mut now = self.lock();
        let store = now.store(&self.desk)?;
        let id = match id {
            Some(id) => id,
            None => match store.sessions()?.first() {
                Some(last) => last.id,
                None => store.create_session(&self.home()?, "")?,
            },
        };
        let session = store.session(id)?.ok_or(ChatError::no_session(id))?;
        let mut messages: Vec<Message> =
            store.messages(id)?.into_iter().map(Message::from).collect();
        let chosen_model = store.chosen_model()?;
        let changed = Private(by_answer(store.listed_changes(id)?));
        let live = now.live.entry(id).or_default();
        live.seen = live.seq;
        let seq = live.seq;
        let (mut card, mut refused) = (None, Vec::new());
        if let Some(writing) = &live.writing {
            let answer = messages.iter_mut().find(|m| m.id == writing.answer.0);
            if let Some(answer) = answer {
                answer.state = State::Running;
                answer.text = Private(writing.text.clone());
                answer.engine = Some(writing.engine.to_string());
                answer.model = writing.model.clone();
                answer.thinking_since_ms = writing.thinking_since_ms;
            }
            card = writing.card.clone();
            refused = writing.refused.clone();
        }
        let unasked = Private(live.unasked.clone());
        let mode = now.mode(id);
        // The folder is looked at below, which may be slow.
        drop(now);
        let real_folder = session.folder.path().canonicalize();
        Ok(ChatView {
            session: id.0,
            seq,
            folder: self.folder_view(&session.folder),
            messages,
            card,
            refused,
            // A cloud chat always asks, whatever was picked before it was one.
            mode: if session.cloud { Mode::AskAlways } else { mode },
            can_read_unasked: !session.cloud
                && real_folder.is_ok_and(|folder| self.offers_reading(&folder)),
            unasked,
            changed,
            pinned_model: session.pinned_model,
            chosen_model,
            memory_on,
            memory_off: session.memory_off,
            cloud: session.cloud,
        })
    }

    fn home(&self) -> Result<Folder, ChatError> {
        let home = (self.desk.var)("HOME").map(PathBuf::from);
        let home = home.ok_or(ChatError::from(StoreError::NoDataFolder))?;
        Ok(Folder::Home(home))
    }

    /// Begins an answer: to `text`, or to the last question again. Nothing is
    /// saved unless it begins.
    fn ask(inner: &Arc<Inner>, id: SessionId, text: Option<String>) -> Result<i64, ChatError> {
        let (session, chosen_model, forgotten) = {
            let mut now = inner.lock();
            let session = now.may_ask(&inner.desk, id)?;
            // The owner's choice for all chats, unless this chat has a pin.
            let chosen_model = now.store(&inner.desk)?.chosen_model()?;
            (session, chosen_model, now.forgotten)
        };
        let is_memory_on = (inner.desk.memory_on)();
        // Looking at the folder may be slow, so without the lock.
        let real_folder = inner.usable(&session.folder)?;
        let chosen = Inner::engine_for(inner, id, &session, chosen_model.as_deref())?;
        let kind = chosen.engine.kind();

        // Held until the message is saved, so that the chat can't be switched
        // between this PC and the cloud, or its yes withdrawn, in between.
        let mut now = inner.lock();
        // Another request, a relink, a delete or the end of Rook may have been quicker.
        // As it is now: the chat's memory switch may have been turned meanwhile.
        let session = now.may_ask_again(&inner.desk, id, &session)?;
        // The folder was looked at without the lock: it may have been this one.
        if now.forgotten != forgotten {
            let why = "a folder was forgotten just now, so nothing was sent. Try again";
            return Err(ChatError::new(ErrorKind::Refused, why));
        }
        if session.cloud {
            now.may_go_to_cloud(&inner.desk, &session)?;
        }
        // Under the lock that opens cards and begins answers.
        now.may_ask_beside(id)?;
        now.may_work_in(&real_folder)?;
        let store = now.store(&inner.desk)?;
        let mut said = store.messages(id)?;
        let words = roles::words(store, Role::Chat)?;
        let is_retry = text.is_none();
        let question = match text {
            Some(text) => text,
            None => {
                let asked = prompt::take_unanswered(&mut said).ok_or(ChatError::new(
                    ErrorKind::NothingToRetry,
                    "the last answer is complete, so there is nothing to retry",
                ))?;
                if !prompt::may_go(&asked, kind) {
                    return Err(ChatError::new(
                        ErrorKind::Refused,
                        "this question was asked on this PC or before this chat was relinked, \
                         so Rook did not send it to the cloud. To ask the cloud, send it again",
                    ));
                }
                asked.content
            }
        };
        // Of a retry too: the model may be another one now.
        if question.len() > chosen.max_message {
            return Err(ChatError::new(ErrorKind::TooLong, chosen.too_long()));
        }
        let new = (!is_retry).then_some(question.as_str());
        let (mut asked, answer) = store.begin_answer(id, new)?;
        let answer_id = answer.id;
        // Whose notes it gets and saves: a worktree shares its project's.
        let project = folders::project_of_chat(&session.folder);
        let cloud_project = project.clone().filter(|_| answer.cloud);
        let after = said.last().map(|last| last.id).filter(|_| !is_retry);
        // All that goes before the question is from here on only what may go.
        let before = said.len();
        said.retain(|message| prompt::may_go(message, kind));
        let left_out = said.len() < before;
        // Only of the owner's new words: a retry has none.
        let own_note = asked.as_mut().and_then(|question| {
            let off = notes::switched_off(is_memory_on, &session);
            notes::remember(store, question, project.as_deref(), off)
        });
        let job = Job {
            answer: answer_id,
            folder: session.folder.path().to_path_buf(),
            real_folder,
            project,
            own_note,
            after,
            said,
            left_out,
            words,
            question,
            chosen,
            mode: now.mode(id),
        };
        let engine = job.chosen.engine.name();
        let live = now.live.entry(id).or_default();
        live.folder = job.real_folder.clone();
        live.writing = Some(Writing {
            answer: answer_id,
            folder: job.real_folder.clone(),
            cloud_project,
            engine,
            model: None,
            text: String::new(),
            refused: Vec::new(),
            card: None,
            is_changing: false,
            owed: Vec::new(),
            slow: false,
            rules_note: None,
            cut: false,
            left_out: false,
            thinking_since_ms: None,
            decision: None,
            stopper: None,
            saved: Instant::now(),
        });
        live.next = Some(job);
        let needs_thread = !std::mem::replace(&mut live.has_thread, true);
        let mut answer = Message::from(answer);
        answer.state = State::Running;
        answer.engine = Some(engine.to_string());
        let question = asked.map(|asked| Box::new(Message::from(asked)));
        now.tell(id, What::Started { question, answer });
        if needs_thread {
            let worker = Arc::clone(inner);
            let thread = thread::Builder::new().name("rook-chat".into());
            if let Err(error) = thread.spawn(move || worker.work(id)) {
                now.live.entry(id).or_default().has_thread = false;
                let problem = format!("Rook could not start a thread: {error}");
                now.end(id, answer_id, Ending::failed(problem));
            }
        }
        Ok(answer_id.0)
    }

    /// The engine for chat `id`: the cloud model for a cloud chat, else a model
    /// of this PC. Neither ever stands in for the other.
    fn engine_for(
        inner: &Arc<Inner>,
        id: SessionId,
        session: &Session,
        chosen_model: Option<&str>,
    ) -> Result<Chosen, ChatError> {
        if session.cloud {
            // Weak, as the relay that asks outlives no chat.
            let theirs = Arc::downgrade(inner);
            let may_send = move || {
                let inner = theirs.upgrade();
                inner.is_some_and(|inner| inner.may_send_to_cloud(id).is_some())
            };
            return Ok((inner.desk.cloud)(Arc::new(may_send)));
        }
        let wanted = session.pinned_model.as_deref().or(chosen_model);
        (inner.desk.engine)(wanted).map_err(|why| ChatError::new(ErrorKind::NoModel, why))
    }

    /// The real path of a session's folder. If it is missing, the session can't
    /// be used: no other folder ever takes its place, least of all Home.
    fn usable(&self, folder: &Folder) -> Result<PathBuf, ChatError> {
        let path = folder.path();
        if !path.is_dir() {
            return Err(ChatError::new(ErrorKind::FolderMissing, missing(path)));
        }
        let real = Policy::new(&self.desk.var)
            .and_then(|policy| policy.session_folder(path))
            .map_err(|why| ChatError::new(ErrorKind::Refused, why.for_owner()))?;
        self.check_place(folder, &real)?;
        Ok(real)
    }

    /// Whether the engine may still get the question of `answer`: nothing has
    /// ended it, and `folder` leads where it did when the owner asked.
    fn may_send(
        &self,
        id: SessionId,
        answer: MessageId,
        folder: &Path,
        real_folder: &Path,
    ) -> Result<(), EngineError> {
        self.lock().writing(id, answer)?;
        let why = match folder.canonicalize() {
            Ok(now) if now == real_folder && now.is_dir() => return Ok(()),
            Ok(_) => {
                "this conversation's folder leads somewhere else now, so nothing was sent".into()
            }
            Err(_) => missing(folder),
        };
        Err(EngineError::Refused(Refusal::new(why)))
    }

    /// A session's thread: it writes one answer after another, and ends when
    /// none is wanted. So a retry never runs beside the answer it replaces.
    fn work(&self, id: SessionId) {
        while let Some(job) = self.next_job(id) {
            let answer = job.answer;
            let talked = catch_unwind(AssertUnwindSafe(|| self.talk(id, job)));
            let ending = match talked {
                Ok(Ok(())) => continue,
                Ok(Err(EngineError::Stopped)) => Ending::stopped(None),
                // A refusal says what is wrong and what to do, as it is.
                Ok(Err(EngineError::Refused(why))) => Ending::failed(why.for_owner()),
                Ok(Err(EngineError::AtLongest)) => Ending::failed(view::AT_LONGEST.into()),
                Ok(Err(error)) => Ending::failed(error.to_string()),
                Err(_) => {
                    let problem = "Rook made a mistake while it talked to the engine";
                    Ending::failed(problem.into())
                }
            };
            // Does nothing if the owner's stop came first.
            self.end(id, answer, ending);
        }
    }

    fn next_job(&self, id: SessionId) -> Option<Job> {
        let mut now = self.lock();
        let live = now.live.entry(id).or_default();
        let job = live.next.take();
        live.has_thread = job.is_some();
        job
    }

    /// Has the engine write one answer, until it is complete. Any error, a stop
    /// included, drops the conversation, which ends the request at the engine
    /// and means "no" for a tool call that waits.
    fn talk(&self, id: SessionId, mut job: Job) -> Result<(), EngineError> {
        self.wait_for_other_chats(id, job.answer)?;
        let (mut conversation, notes) = self.ask_engine(id, &mut job)?;
        let answer = job.answer;
        // The model is loaded by now, and has written nothing yet.
        self.say_if_slow(id, answer, &conversation)?;
        let has_ended = || self.lock().writing(id, answer).is_err();
        // The owner's answer to the card that was shown last.
        let mut decided = None;
        let ledger = Ledger {
            inner: self,
            session: id,
            answer,
        };
        let model = loop {
            let step = match decided.take() {
                Some(decision) => {
                    let step = conversation.decide_recording(decision, &has_ended, &ledger);
                    if let Ok(writing) = self.lock().writing(id, answer) {
                        writing.is_changing = false;
                    }
                    step
                }
                None => conversation.step(),
            };
            if let Some(model) = conversation.model() {
                self.lock().writing(id, job.answer)?.model = Some(model.to_string());
            }
            // A model may be loaded again during an answer.
            self.say_if_slow(id, answer, &conversation)?;
            // The cloud relay's refusal, in place of what OpenCode makes of it.
            match step.map_err(|error| conversation.explain(error))? {
                Step::Text(text) => self.add_text(id, job.answer, &text)?,
                Step::Thinking(is_thinking) => self.say_thinking(id, answer, is_thinking)?,
                Step::Refused { tool, why, .. } => {
                    self.add_refused(id, job.answer, &tool, &why.for_owner())?;
                }
                Step::Ask => {
                    let asked = conversation.card().ok_or(EngineError::NothingToAnswer)?;
                    let by_mode = asked.by_mode();
                    let change = conversation.change();
                    let room = self.room_for_copies(change)?;
                    let card = Card::of(asked, change, room)
                        .map_err(|why| EngineError::Failed(why.into()))?;
                    decided = Some(if by_mode {
                        self.add_unasked(id, answer, card)?;
                        Decision::Approve
                    } else {
                        self.wait_for_the_owner(id, answer, card, &mut conversation)?
                    });
                }
                // The engine has the yes and goes on.
                Step::Allowed { .. } => {}
                // Done, but perhaps cut off: the engine may not know.
                Step::Done { model } => match conversation.lost() {
                    Some(why) => return Err(why),
                    None => break model,
                },
            }
        };
        let ending = Ending {
            state: Progress::Complete,
            model,
            problem: None,
        };
        if self.end(id, job.answer, ending).is_some_and(|e| e.saved) {
            let kept = Kept {
                session: id,
                answer: job.answer,
                engine: job.chosen.engine.name(),
                kind: job.chosen.engine.kind(),
                model: job.chosen.model,
                real_folder: job.real_folder,
                words: job.words,
                conversation,
                notes,
            };
            let old = self.lock().kept.replace(kept);
            // Ending a conversation may take a while, so not under the lock.
            drop(old);
        }
        Ok(())
    }

    /// Tells the owner, once for an answer, that its model is slow, and saves
    /// that under it.
    fn say_if_slow(
        &self,
        id: SessionId,
        answer: MessageId,
        conversation: &Conversation,
    ) -> Result<(), EngineError> {
        if !conversation.is_slow() {
            return Ok(());
        }
        let mut now = self.lock();
        let writing = now.writing(id, answer)?;
        if std::mem::replace(&mut writing.slow, true) {
            return Ok(());
        }
        now.save_part(id);
        let warning = view::SLOW_WARNING;
        let answer = answer.0;
        now.tell(id, What::Slow { answer, warning });
        Ok(())
    }

    /// Tells the owner that the model began or stopped thinking.
    fn say_thinking(
        &self,
        id: SessionId,
        answer: MessageId,
        is_thinking: bool,
    ) -> Result<(), EngineError> {
        let mut now = self.lock();
        let since_ms = is_thinking.then(now_ms);
        now.writing(id, answer)?.thinking_since_ms = since_ms;
        let answer = answer.0;
        now.tell(id, What::Thinking { answer, since_ms });
        Ok(())
    }

    /// Sends the question: in the conversation the engine still knows, or in a
    /// new one, together with what was said before and the notes of its place.
    /// Returns it with the notes it has.
    fn ask_engine(
        &self,
        id: SessionId,
        job: &mut Job,
    ) -> Result<(Conversation, notes::Given), EngineError> {
        let kind = job.chosen.engine.kind();
        let notes = self.notes_for(id, job.project.as_deref(), kind)?;
        let (notes, own) = notes::set_apart(notes, job.own_note);
        let kept = self.take_kept(id, job, &notes);
        let answer = job.answer;
        let (folder, real_folder) = (&job.folder, &job.real_folder);
        let project = job.project.as_deref();
        // The notes the engine has, or is about to get.
        let held: RefCell<Vec<Note>> = RefCell::default();
        // The engine asks this while it waits, and right before it gets the
        // prompt. `why` keeps the reason.
        let why = RefCell::new(None);
        let ended = || {
            let fault = self
                .may_send(id, answer, folder, real_folder)
                .and_then(|()| self.notes_stand(id, &held.borrow(), project, kind))
                .err();
            let has_ended = fault.is_some();
            if has_ended {
                *why.borrow_mut() = fault;
            }
            has_ended
        };
        let because = |error: EngineError| why.take().unwrap_or(error);

        let model = &job.chosen.model;
        if let Some((mut conversation, mut given)) = kept {
            conversation.set_mode(job.mode);
            *held.borrow_mut() = given.sent();
            match conversation.send_unless(model, &job.question, &ended) {
                Ok(stopper) => {
                    self.note_answer(id, answer, &given.used)?;
                    self.can_stop(id, answer, stopper)?;
                    given.eligible.extend(own);
                    return Ok((conversation, given));
                }
                // Most often its engine has ended since. A new one may do,
                // unless nothing may be sent any more, which is seen next.
                // It is the same message, so it takes nothing from a later one.
                Err(_) => {
                    if let Some(request) = conversation.latest_request() {
                        job.chosen.engine.keep_request(request);
                    }
                    drop(conversation);
                }
            }
            // A new conversation gets the notes afresh.
            held.borrow_mut().clear();
            why.take();
        }
        if ended() {
            return Err(because(EngineError::Stopped));
        }
        let policy = Arc::new(Policy::new(&self.desk.var).map_err(EngineError::Refused)?);
        let mut conversation = Conversation::start_unless(
            &mut *job.chosen.engine,
            Arc::clone(&policy),
            &Folder::Project(real_folder.clone()),
            job.mode,
            &self.desk.var,
            &ended,
        )
        .map_err(because)?;
        // Before the engine gets a word of the chat.
        self.lock().live.entry(id).or_default().discarder = Some(conversation.discarder());
        // Starting can take long.
        if ended() {
            return Err(because(EngineError::Stopped));
        }
        // Read again, as the owner may have changed them while it started.
        let (notes, own) = notes::set_apart(self.notes_for(id, project, kind)?, job.own_note);
        // Built now, as only a started engine knows how much it takes.
        let (repeated, rules_note) = first_prompt(job, &notes, &policy, &conversation);
        let mut given = notes::Given {
            eligible: notes,
            used: repeated.notes,
        };
        *held.borrow_mut() = given.sent();
        let stopper = conversation
            .send_unless(model, &repeated.prompt, &ended)
            .map_err(because)?;
        self.note_answer(id, answer, &given.used)?;
        self.can_stop(id, answer, stopper)?;
        self.lock().writing(id, answer)?.rules_note = rules_note;
        self.say_what_was_not_sent(id, answer, repeated.cut, job.left_out)?;
        given.eligible.extend(own);
        Ok((conversation, given))
    }

    /// Notes under the answer that its engine didn't get all of the chat: `cut`
    /// to size, or `left_out` as said on this PC. It saves that at once, and the
    /// window hears it when the answer ends.
    fn say_what_was_not_sent(
        &self,
        id: SessionId,
        answer: MessageId,
        cut: bool,
        left_out: bool,
    ) -> Result<(), EngineError> {
        if !cut && !left_out {
            return Ok(());
        }
        let mut now = self.lock();
        let writing = now.writing(id, answer)?;
        (writing.cut, writing.left_out) = (cut, left_out);
        now.save_part(id);
        Ok(())
    }

    /// The kept conversation and its notes, if it is about exactly what was said
    /// before and the place's notes are still `notes`.
    fn take_kept(
        &self,
        id: SessionId,
        job: &Job,
        notes: &[Note],
    ) -> Option<(Conversation, notes::Given)> {
        let mut now = self.lock();
        let kept = now.kept.take_if(|kept| kept.session == id)?;
        drop(now);
        let fits = job.after == Some(kept.answer)
            && job.chosen.engine.name() == kept.engine
            && job.chosen.engine.kind() == kept.kind
            && job.chosen.model == kept.model
            && job.real_folder == kept.real_folder
            && job.words == kept.words
            && notes::are_the_same(&kept.notes.eligible, notes);
        fits.then_some((kept.conversation, kept.notes))
    }

    /// Lets the owner's stop reach the engine. One that came before this is
    /// passed on here.
    fn can_stop(
        &self,
        id: SessionId,
        answer: MessageId,
        stopper: Stopper,
    ) -> Result<(), EngineError> {
        let mut now = self.lock();
        if let Ok(writing) = now.writing(id, answer) {
            writing.stopper = Some(stopper);
            return Ok(());
        }
        drop(now);
        stopper();
        Err(EngineError::Stopped)
    }

    fn add_text(&self, id: SessionId, answer: MessageId, text: &str) -> Result<(), EngineError> {
        let mut now = self.lock();
        let writing = now.writing(id, answer)?;
        let room = MAX_ANSWER - writing.text.len();
        let fits = clip(text, room);
        writing.text.push_str(fits);
        if writing.saved.elapsed() >= self.desk.save_every {
            writing.saved = Instant::now();
            now.save_part(id);
        }
        if !fits.is_empty() {
            now.tell(id, What::text(answer, fits));
        }
        drop(now);
        if fits.len() < text.len() {
            let limit = MAX_ANSWER / 1024;
            return Err(EngineError::Failed(format!(
                "its answer is longer than {limit} KiB, so Rook ended it there"
            )));
        }
        Ok(())
    }

    fn add_refused(
        &self,
        id: SessionId,
        answer: MessageId,
        tool: &str,
        why: &str,
    ) -> Result<(), EngineError> {
        let mut now = self.lock();
        let writing = now.writing(id, answer)?;
        if writing.refused.len() == MAX_REFUSED {
            return Err(EngineError::Failed(format!(
                "it went on after {MAX_REFUSED} refused tool calls"
            )));
        }
        let call = Refused {
            tool: Private(clip(tool, MAX_NOTE).to_string()),
            why: Private(clip(why, MAX_NOTE).to_string()),
        };
        writing.refused.push(call.clone());
        let answer = answer.0;
        now.tell(id, What::Refused { answer, call });
        Ok(())
    }

    /// How large an old version the card of `change` may promise to keep. The
    /// store is asked only if one would be kept, so that its failing ends no
    /// other answer.
    fn room_for_copies(&self, change: Option<&Change>) -> Result<u64, EngineError> {
        if change.and_then(view::old_size).is_none() {
            return Ok(u64::MAX);
        }
        let mut now = self.lock();
        let room = now.store(&self.desk).and_then(|s| Ok(s.room_for_copies()?));
        room.map_err(|error| EngineError::Failed(error.message))
    }

    /// Shows the card and waits for the owner's answer. Without one it ends with
    /// the answer itself, by a stop, a lost page, as Rook closes or with the
    /// engine, and always as a "no".
    fn wait_for_the_owner(
        &self,
        id: SessionId,
        answer: MessageId,
        mut card: Card,
        conversation: &mut Conversation,
    ) -> Result<Decision, EngineError> {
        let mut now = self.lock();
        now.cards += 1;
        card.number = now.cards;
        let writing = now.writing(id, answer)?;
        writing.is_changing = card.action == Action::Write;
        writing.card = Some(card.clone());
        let can_allow = card.can_allow;
        let ask = What::Ask {
            answer: answer.0,
            card,
        };
        now.tell(id, ask);
        loop {
            if let Some(decision) = now.writing(id, answer)?.decision.take() {
                // A card that can't be allowed takes no yes, here on the thread that acts too.
                // The model hears what it hears of any no, so it can't tell which card there was.
                return Ok(if can_allow { decision } else { Decision::Deny });
            }
            let woken = self.changed.wait_timeout(now, LOOK_EVERY);
            drop(woken.unwrap_or_else(PoisonError::into_inner));
            // Not under the lock, which no engine is ever called with.
            conversation.still_there()?;
            now = self.lock();
        }
    }

    fn end(&self, id: SessionId, answer: MessageId, ending: Ending) -> Option<Ended> {
        let ended = self.lock().end(id, answer, ending);
        self.changed.notify_all();
        ended
    }
}

impl Now {
    fn store(&mut self, desk: &Desk) -> Result<&mut Store, ChatError> {
        if self.store.is_none() {
            let mut store = (desk.open_store)()?;
            // Before anything here can write or delete. One Rook runs at a
            // time, so no change is under way.
            // It passes no error on: the chats must open.
            writer::recover(&mut store);
            self.store = Some(store);
        }
        self.store
            .as_mut()
            .ok_or(ChatError::new(ErrorKind::Internal, "the store is not open"))
    }

    /// The session, if a new answer may begin in it.
    fn may_ask(&mut self, desk: &Desk, id: SessionId) -> Result<Session, ChatError> {
        if self.closing {
            return Err(ChatError::new(ErrorKind::Closing, "Rook is closing"));
        }
        let live = self.live.get(&id);
        if live.is_some_and(|live| live.writing.is_some()) {
            return Err(ChatError::new(
                ErrorKind::Busy,
                "an answer is still being written here; stop it or wait",
            ));
        }
        if live.is_some_and(|live| live.is_undoing) {
            return Err(ChatError::new(
                ErrorKind::Busy,
                "Rook is undoing a change here; try again in a moment",
            ));
        }
        let session = self.store(desk)?.session(id)?;
        session.ok_or(ChatError::no_session(id))
    }

    /// Asks again, and refuses if the session has another folder than `session`
    /// or was switched between this PC and the cloud. Returns it as it is now.
    fn may_ask_again(
        &mut self,
        desk: &Desk,
        id: SessionId,
        session: &Session,
    ) -> Result<Session, ChatError> {
        let current = self.may_ask(desk, id)?;
        let why = if current.folder != session.folder {
            "this conversation has another folder now, so nothing was done. Try again"
        } else if current.cloud != session.cloud {
            "this conversation was switched between this PC and the cloud, so nothing was done. \
             Try again"
        } else {
            return Ok(current);
        };
        Err(ChatError::new(ErrorKind::Refused, why))
    }

    /// `answer`, if it is still being written. If not, the owner or the end of
    /// Rook has stopped it.
    fn writing(&mut self, id: SessionId, answer: MessageId) -> Result<&mut Writing, EngineError> {
        let live = self.live.get_mut(&id);
        live.and_then(|live| live.writing.as_mut())
            .filter(|writing| writing.answer == answer)
            .ok_or(EngineError::Stopped)
    }

    /// Queues an event and wakes the thread that hands it on. Text is added to
    /// text that still waits, so a listener that is slow or stuck costs no more
    /// memory than the answer itself. But not to text that a view already holds,
    /// or it would be missed there.
    fn tell(&mut self, id: SessionId, what: What) {
        let live = self.live.entry(id).or_default();
        if let What::Text { text: more, .. } = &what {
            let mut waiting = self.events.iter_mut().rev();
            if let Some(ChatEvent {
                seq,
                what: What::Text { text, .. },
                ..
            }) = waiting.find(|event| event.session == id.0)
                && *seq > live.seen
            {
                text.0.push_str(&more.0);
                return;
            }
        }
        live.seq += 1;
        self.events.push_back(ChatEvent {
            session: id.0,
            seq: live.seq,
            what,
        });
        self.changed.notify_all();
    }

    /// Saves the text so far. If that fails, the end of the answer says so.
    fn save_part(&mut self, id: SessionId) {
        let writing = self.live.get(&id).and_then(|live| live.writing.as_ref());
        if let (Some(writing), Some(store)) = (writing, self.store.as_mut()) {
            // The words are saved with each part, or this would blank them.
            let owed = writing.owed_words();
            let part = Answer {
                content: &writing.text,
                state: Progress::Unfinished,
                engine: Some(writing.engine),
                model: writing.model.as_deref(),
                problem: owed.as_deref(),
            };
            let _ = store.save_answer(writing.answer, &part);
        }
    }

    /// The one place where an answer ends: it is saved, and the window is told.
    /// None if it has ended before, so the first one to come here decides.
    fn end(&mut self, id: SessionId, answer: MessageId, mut ending: Ending) -> Option<Ended> {
        self.writing(id, answer).ok()?;
        let live = self.live.get_mut(&id)?;
        let writing = live.writing.take()?;
        // If its thread hasn't begun it, it never will.
        live.next = None;
        if let Some(problem) = &mut ending.problem {
            problem.truncate(problem.floor_char_boundary(MAX_NOTE));
        }
        // What stands under it whatever happens goes after it, whole.
        let owed = writing.owed_words();
        ending.problem = sentences(ending.problem.take(), owed.clone());
        let engine = Some(writing.engine);
        ending.model = ending.model.or(writing.model);
        let whole = Answer {
            content: &writing.text,
            state: ending.state,
            engine,
            model: ending.model.as_deref(),
            problem: ending.problem.as_deref(),
        };
        let saved = match self.store.as_mut() {
            Some(store) => store.save_answer(answer, &whole).map_err(|e| e.to_string()),
            None => Ok(false),
        };
        let lost = match saved {
            Ok(true) => None,
            Ok(false) => Some("this conversation was deleted".to_string()),
            Err(error) => Some(error),
        };
        let saved = lost.is_none();
        if let Some(why) = lost {
            ending.state = Progress::Failed;
            let why = format!("the answer could not be saved: {why}");
            ending.problem = sentences(Some(why), owed);
        }
        self.tell(
            id,
            What::Ended {
                answer: answer.0,
                state: ending.state.into(),
                engine: engine.map(str::to_string),
                model: ending.model,
                problem: ending.problem.map(Private),
            },
        );
        Some(Ended {
            stopper: writing.stopper,
            saved,
        })
    }
}

fn missing(folder: &Path) -> String {
    format!(
        "this conversation's folder is missing: {}. Bring it back to go on here.",
        folder.display()
    )
}

/// The start of `text`, at most `limit` bytes.
fn clip(text: &str, limit: usize) -> &str {
    &text[..text.floor_char_boundary(limit)]
}
