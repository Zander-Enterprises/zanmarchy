//! What the chat tells the window: the events, the whole view of a session, and
//! the errors. The window's side of this is in docs/rook-chat.md, and a test
//! holds the JSON to it.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use serde::{Serialize, Serializer};
use serde_json::Value;

use super::folders::Worktree;
use crate::change::{Change, Form, Kept, Proposal, Unshown};
use crate::git::patch::Hunk;
use crate::policy::{Action, Approval, Mode, Target};
use crate::store::changes::{ChangeState, Listed, NO_ROOM};
use crate::store::notes::{NotesUsed, Remembered};
use crate::store::{self, Folder, MessageId, Progress, Role, SessionId, StoreError};

/// The most of a tool call's input a card can show.
const MAX_CARD: usize = 64 * 1024;

/// Said before a slow answer, and kept under it. See "Context" in
/// docs/rook-runtime.md.
pub const SLOW_WARNING: &str = "This model doesn't fit on the graphics card, so its answer is \
    slow. For fast answers, close programs that use the card, or choose a smaller model. Without \
    a graphics card that Rook's models can use, every answer is slow.";

/// Kept under an answer whose engine got the chat again, and not all of it.
pub const CUT_HISTORY: &str = "The model didn't get all of the earlier messages: this chat is too \
    long to repeat in full.";

/// Kept under a cloud answer whose question went without what was said here.
pub const LEFT_LOCAL: &str = "Earlier messages written on this PC, or before this chat was \
                              relinked, were not sent to the cloud.";

/// Under an answer whose model kept stopping at its longest length.
pub const AT_LONGEST: &str = "The answer reached the longest length allowed and was stopped there, \
    so it may be incomplete. You can ask it to go on.";

/// Words of a conversation. `Debug` doesn't show them, so they can't reach a
/// log or a panic message by accident.
#[derive(Clone, PartialEq, Eq, Default, Serialize)]
#[serde(transparent)]
pub struct Private<T>(pub T);

impl<T> fmt::Debug for Private<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("(private)")
    }
}

/// How far a message is, for the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Being written now.
    Running,
    Complete,
    Stopped,
    Failed,
    /// Rook ended while it was being written, so it is only a part.
    Interrupted,
}

impl From<Progress> for State {
    /// For a message that no engine writes now.
    fn from(progress: Progress) -> State {
        match progress {
            Progress::Unfinished => State::Interrupted,
            Progress::Complete => State::Complete,
            Progress::Stopped => State::Stopped,
            Progress::Failed => State::Failed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Message {
    pub id: i64,
    /// "user" or "assistant".
    pub role: &'static str,
    pub text: Private<String>,
    pub state: State,
    /// The engine that wrote it.
    pub engine: Option<String>,
    /// The model that wrote it, as the engine reported it.
    pub model: Option<String>,
    /// Why it ended early.
    pub problem: Option<Private<String>>,
    /// The notes an answer got, by number. Left out without any.
    #[serde(skip_serializing_if = "NotesUsed::is_empty")]
    pub notes: NotesUsed,
    /// What became of the owner's asking to have something remembered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remembered: Option<Remembered>,
    /// Asked in the cloud, or answered there. Left out otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cloud: bool,
    /// Milliseconds since 1970.
    pub created_ms: i64,
    /// Since when the model has been thinking, while it does. It is not saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_since_ms: Option<i64>,
}

impl From<store::Message> for Message {
    fn from(message: store::Message) -> Message {
        Message {
            id: message.id.0,
            role: match message.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            },
            text: Private(message.content),
            state: message.state.into(),
            engine: message.engine,
            model: message.model,
            problem: message.problem.map(Private),
            notes: message.notes,
            remembered: message.remembered,
            cloud: message.cloud,
            created_ms: message.created_ms,
            thinking_since_ms: None,
        }
    }
}

/// A tool call that waits for the owner. No engine adds anything of its own to
/// it, so the window shows every engine's call the same way.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Card {
    /// Counts up while Rook runs. An answer names it, so that it can't reach
    /// another card.
    pub number: u64,
    pub tool: Private<String>,
    /// What the tool does with the files.
    pub action: Action,
    /// The whole input, as the engine sent it. Null for a change, which
    /// `change` shows instead.
    pub input: Private<Value>,
    /// The files and folders it names.
    pub files: Private<Vec<CardFile>>,
    /// Files the engine reads with the call, which it doesn't name.
    pub also: Private<Vec<String>>,
    /// What a change would do, from Rook's own read and diff.
    pub change: Option<Private<CardChange>>,
    /// Whether the window may offer a yes, and `Chats::decide` takes one.
    pub can_allow: bool,
}

/// What a card shows of a change: its lines, or why it shows none. See
/// `change::Change`.
#[derive(Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum CardChange {
    Lines(CardLines),
    Unshown(Unshown),
}

impl CardChange {
    /// What a card shows of `change`, where `room` bytes of old versions still
    /// fit: a file that is larger can't be changed, and its card says so.
    fn of(change: &Change, room: u64) -> CardChange {
        match change {
            _ if old_size(change).is_some_and(|size| size > room) => CardChange::Unshown(Unshown {
                why_unshown: NO_ROOM.to_string(),
                is_impossible: true,
            }),
            Change::Shown(proposal) => CardChange::Lines(proposal.as_ref().into()),
            Change::Unshown(unshown) => CardChange::Unshown(unshown.clone()),
        }
    }
}

/// The size of the old version `change` would keep: none unless it shows the
/// replacing of a file.
pub(super) fn old_size(change: &Change) -> Option<u64> {
    match change {
        Change::Shown(proposal) => proposal.before.as_ref().map(|before| before.size),
        Change::Unshown(_) => None,
    }
}

/// The lines of a change, and what they don't show. See `change::Proposal`.
#[derive(Clone, PartialEq, Serialize)]
pub struct CardLines {
    pub added: usize,
    pub removed: usize,
    /// None if the file would be created.
    pub before: Option<Form>,
    pub after: Form,
    /// What of the file's style Rook put back.
    pub kept: Kept,
    pub starts_programs: bool,
    #[serde(serialize_with = "as_written")]
    pub hunks: Vec<Hunk>,
}

/// The text as the file has it, not escaped like a Git page's: the window marks
/// what can't be seen, so it can't pass for text that only reads like that.
fn as_written<S: Serializer>(hunks: &[Hunk], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(hunks.iter().map(|hunk| hunk.shown(str::to_string)))
}

impl From<&Proposal> for CardLines {
    fn from(proposal: &Proposal) -> CardLines {
        CardLines {
            added: proposal.diff.added,
            removed: proposal.diff.removed,
            before: proposal.before.as_ref().map(|before| before.form),
            after: proposal.form,
            kept: proposal.kept,
            starts_programs: proposal.starts_programs,
            hunks: proposal.diff.hunks.clone(),
        }
    }
}

/// One file or folder of a card, or of a read that needed none.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct CardFile {
    /// Where the named path leads, with every link followed.
    pub path: String,
    /// "file", "folder", or "missing" if nothing is there.
    pub kind: &'static str,
}

impl CardFile {
    /// None if the real path isn't text, so it couldn't be shown as it is.
    fn of(target: &Target) -> Option<CardFile> {
        let kind = match target.is_folder() {
            Some(true) => "folder",
            Some(false) => "file",
            None => "missing",
        };
        Some(CardFile {
            path: shown(&target.path)?,
            kind,
        })
    }
}

/// A file or folder that was read without a card.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct ReadFile {
    #[serde(flatten)]
    pub file: CardFile,
    /// What the tool did with it.
    pub action: Action,
}

/// A real path as the card shows it, or None if it isn't text.
fn shown(path: &Path) -> Option<String> {
    path.to_str().map(str::to_string)
}

impl Card {
    /// The card for `approval`, still without a number, with what it would
    /// change, where `room` bytes of old versions still fit. An error says why
    /// the call can't be shown whole: then nobody could judge it.
    pub(super) fn of(
        approval: &Approval,
        change: Option<&Change>,
        room: u64,
    ) -> Result<Card, &'static str> {
        // A change is shown by its diff, which has limits of its own, or by why
        // there is none.
        let input = match change {
            Some(_) => Value::Null,
            None => approval.call.input.clone(),
        };
        if input.to_string().len() > MAX_CARD {
            return Err("its tool call is too large to show");
        }
        let files = approval.targets.iter().map(CardFile::of);
        let files = files.collect::<Option<_>>();
        let files = files.ok_or("its tool call names a file whose real name isn't text")?;
        let also = approval.also().iter().map(|path| shown(path));
        let also = also.collect::<Option<_>>();
        let also = also.ok_or("it would also read a file whose real name isn't text")?;
        let change = change.map(|change| CardChange::of(change, room));
        Ok(Card {
            number: 0,
            tool: Private(approval.call.tool.clone()),
            action: approval.call.action,
            input: Private(input),
            files: Private(files),
            also: Private(also),
            can_allow: can_allow(approval.call.action, change.as_ref()),
            change: change.map(Private),
        })
    }

    /// Everything the call reads: what it names, and what comes with it, which
    /// the engine only reads.
    pub(super) fn into_reads(self) -> Vec<ReadFile> {
        let action = self.action;
        let named = self.files.0.into_iter();
        let named = named.map(|file| ReadFile { file, action });
        let also = self.also.0.into_iter().map(|path| ReadFile {
            file: CardFile { path, kind: "file" },
            action: Action::Read,
        });
        named.chain(also).collect()
    }
}

/// A yes is for a read, and for a write whose lines the card shows and that
/// makes a file or changes one. No card shows what a command would do.
pub(super) fn can_allow(action: Action, change: Option<&CardChange>) -> bool {
    match (action, change) {
        (Action::Read, _) => true,
        (Action::Write, Some(CardChange::Lines(lines))) => {
            lines.before.is_none() || lines.added + lines.removed > 0
        }
        _ => false,
    }
}

/// A file a chat asked to write and got a yes for, and how that went.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct ChangedFile {
    /// So that a later word of the same change takes this one's place.
    pub id: i64,
    pub path: String,
    pub added: usize,
    pub removed: usize,
    /// "written", "not_written", or "unknown" where Rook can't tell; "undone",
    /// or "undo_unknown" where Rook can't tell that.
    pub state: &'static str,
    /// What the owner was told of it.
    pub note: Option<String>,
    /// Why a written change can't be undone. Left out where it may be, and
    /// where `state` says why itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_undo: Option<&'static str>,
}

/// Said of a write from before Rook noted which file it wrote.
const NOT_NOTED: &str = "Rook didn't note which file it wrote, so it can't undo this.";

impl From<Listed> for ChangedFile {
    fn from(change: Listed) -> ChangedFile {
        ChangedFile {
            id: change.id.0,
            path: change.file.display().to_string(),
            added: change.added,
            removed: change.removed,
            state: match change.state {
                // One still under way is one Rook can't tell of yet.
                ChangeState::Planned => ChangeState::Unknown,
                ChangeState::Undoing => ChangeState::UndoUnknown,
                state => state,
            }
            .as_str(),
            note: change.note,
            no_undo: (change.state == ChangeState::Written && !change.has_file)
                .then_some(NOT_NOTED),
        }
    }
}

/// The changed files of a chat, by answer.
pub(super) fn by_answer(changes: Vec<Listed>) -> BTreeMap<i64, Vec<ChangedFile>> {
    let mut files = BTreeMap::<i64, Vec<ChangedFile>>::new();
    for change in changes {
        files
            .entry(change.answer.0)
            .or_default()
            .push(change.into());
    }
    files
}

/// A tool call that was refused without a card. The model picks the tool's
/// name, so that can be any text too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Refused {
    pub tool: Private<String>,
    pub why: Private<String>,
}

/// One event. `seq` counts up by one within a session.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChatEvent {
    pub session: i64,
    pub seq: u64,
    #[serde(flatten)]
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum What {
    /// An answer began. `question` is new too, unless this is a retry.
    Started {
        question: Option<Box<Message>>,
        answer: Message,
    },
    /// More text at the end of the answer.
    Text {
        answer: i64,
        text: Private<String>,
    },
    Refused {
        answer: i64,
        call: Refused,
    },
    /// The chat's mode lets the engine read these, without a card.
    Unasked {
        answer: i64,
        files: Private<Vec<ReadFile>>,
    },
    /// The answer waits for the owner.
    Ask {
        answer: i64,
        card: Card,
    },
    /// Which notes the answer's engine has. It can follow `Ended`, after a stop.
    Notes {
        answer: i64,
        notes: NotesUsed,
    },
    /// The answer's model is slow. `Ended` has the same words in `problem`.
    Slow {
        answer: i64,
        warning: &'static str,
    },
    /// The model began to think, at `since_ms`, or stopped, with None.
    Thinking {
        answer: i64,
        since_ms: Option<i64>,
    },
    /// The owner answered the card with this number, so it is gone.
    Answered {
        answer: i64,
        number: u64,
    },
    /// The answer has ended, with the text sent so far. Only `Changed` and
    /// `Told` can follow about it. An open card is gone and counts as a "no".
    Ended {
        answer: i64,
        state: State,
        engine: Option<String>,
        model: Option<String>,
        problem: Option<Private<String>>,
    },
    /// How a write went. It takes the place of what the list has of that one.
    Changed {
        answer: i64,
        file: Private<ChangedFile>,
    },
    /// Words were added under an answer that had ended: all of them now.
    Told {
        answer: i64,
        problem: Private<String>,
    },
}

/// A session as it is now. Events up to `seq` are already in it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChatView {
    pub session: i64,
    pub seq: u64,
    pub folder: FolderView,
    /// The oldest first. The one being written holds its text so far.
    pub messages: Vec<Message>,
    /// The open card of the answer being written.
    pub card: Option<Card>,
    /// What was refused during the answer being written.
    pub refused: Vec<Refused>,
    /// Which calls of the next answers need a card, or of the one being written.
    pub mode: Mode,
    /// Whether this chat can be set to read without asking.
    pub can_read_unasked: bool,
    /// What was read without a card, by answer, since Rook started.
    pub unasked: Private<BTreeMap<i64, Vec<ReadFile>>>,
    /// The files written or tried after a yes, by answer, from the store.
    pub changed: Private<BTreeMap<i64, Vec<ChangedFile>>>,
    /// The model pinned to this chat (#60).
    pub pinned_model: Option<String>,
    /// The model chosen for every chat (#60).
    pub chosen_model: Option<String>,
    /// Whether memory is on for all chats (#211).
    pub memory_on: bool,
    /// Whether the owner turned it off for this one.
    pub memory_off: bool,
    /// What is sent next goes to the cloud model. Left out otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cloud: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FolderView {
    /// "home" or "project".
    pub kind: &'static str,
    pub path: String,
    /// The folder isn't there, or is no project folder any more, so nothing can
    /// be sent.
    pub missing: bool,
    /// Why a folder that is there can't be used. Left out for any other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// The number of the chosen project it is, to start another session there.
    /// Left out for Home and for a folder in the projects folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picked: Option<i64>,
    /// Only for a chat in a worktree.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
}

impl FolderView {
    /// `problem` is why a folder that is there can't be used.
    pub(super) fn of(folder: &Folder, problem: Option<String>) -> FolderView {
        FolderView {
            kind: match folder {
                Folder::Home(_) => "home",
                Folder::Project(_) => "project",
            },
            path: folder.path().display().to_string(),
            missing: problem.is_some() || !folder.path().is_dir(),
            problem,
            picked: None,
            worktree: None,
        }
    }
}

/// Why a command did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// An answer is still being written in this session.
    Busy,
    /// There is nothing to send.
    Empty,
    TooLong,
    NoSession,
    FolderMissing,
    /// Rook's rules don't allow this session's folder, or it has another one now.
    Refused,
    /// The last answer is complete, or there is none.
    NothingToRetry,
    /// Another chat's answer stands in the way; `ChatError::chat` names it.
    OtherChat,
    /// No model can be asked.
    NoModel,
    /// What the owner said yes to is no longer what is there.
    Changed,
    /// The conversations can't be read or saved.
    Store,
    /// Rook is closing.
    Closing,
    /// A fault in Rook.
    Internal,
}

/// Nothing was saved or sent if a command returns this. It never holds words
/// of the conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChatError {
    pub kind: ErrorKind,
    /// For the owner.
    pub message: String,
    /// The session that stands in the way, for `OtherChat`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat: Option<i64>,
}

impl ChatError {
    pub(super) fn new(kind: ErrorKind, message: impl Into<String>) -> ChatError {
        ChatError {
            kind,
            message: message.into(),
            chat: None,
        }
    }

    pub(super) fn no_session(id: SessionId) -> ChatError {
        let message = StoreError::NoSuchSession(id).to_string();
        ChatError::new(ErrorKind::NoSession, message)
    }
}

impl fmt::Display for ChatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ChatError {}

impl From<StoreError> for ChatError {
    fn from(error: StoreError) -> ChatError {
        match error {
            StoreError::NoSuchSession(id) => ChatError::no_session(id),
            error => ChatError::new(ErrorKind::Store, error.to_string()),
        }
    }
}

impl What {
    pub(super) fn text(answer: MessageId, text: &str) -> What {
        What::Text {
            answer: answer.0,
            text: Private(text.to_string()),
        }
    }
}
