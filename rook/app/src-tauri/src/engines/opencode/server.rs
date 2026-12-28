//! What a session needs of the OpenCode it runs in, so that one session serves
//! every kind of model.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::TOOLS;
use crate::policy::Tool;
use crate::runtime::opencode::{Launch, OpenCode};
use crate::runtime::{Runtime, RuntimeError, Turn};

/// The start of OpenCode that knows a session.
pub(super) trait Server: Clone + Send + Sync + 'static {
    /// What is held while the model works, to keep others from the PC's room.
    type Turn: Send;
    /// The server once it may be asked.
    type Open<'a>: Reached<Turn = Self::Turn>
    where
        Self: 'a;

    /// The tools its config offers.
    fn tools(&self) -> &'static [Tool];
    /// Checks it again. It never starts one.
    fn again(&self, ended: &dyn Fn() -> bool) -> Result<Self::Open<'_>, RuntimeError>;
    /// The same without a check, for a request that goes on with `turn`.
    fn held(&self, turn: Self::Turn) -> Self::Open<'_>;
    /// Numbers a follow-up in this conversation.
    fn asked_again(&self) -> u64;
    /// The model's context, in tokens.
    fn context(&self) -> u32;
    /// Refused once another folder stands at the path of the session's.
    fn check_folder(&self) -> Result<(), RuntimeError>;
    fn runs(&self) -> Result<(), RuntimeError>;
    fn interrupt(&self, session: &str) -> Result<(), RuntimeError>;
    /// Ends it, unless another start took its place. False if something stays.
    fn discard(&self) -> bool;
    /// Rook's own words for why it got no answer, once, where Rook knows.
    fn why_no_answer(&self) -> Option<String> {
        None
    }
    /// Whether it will see a new text put in `file`'s place.
    fn sees_changes_to(&self, file: &Path) -> bool;
}

/// A server that may be asked now.
pub(super) trait Reached {
    type Turn;

    /// Sends one request.
    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError>;
    /// The model as OpenCode's API names it.
    fn model(&self) -> Value;
    /// The model's own name, which the owner knows.
    fn source(&self) -> &str;
    /// Whether this answer will be slow.
    fn is_slow(&self) -> bool;
    fn into_turn(self) -> Self::Turn;
}

/// The server for a model on this PC.
#[derive(Clone)]
pub(super) struct Local {
    pub(super) runtime: Arc<Runtime>,
    pub(super) launch: Launch,
}

impl Server for Local {
    type Turn = Turn;
    type Open<'a> = OpenCode<'a>;

    fn tools(&self) -> &'static [Tool] {
        &TOOLS
    }

    fn again(&self, ended: &dyn Fn() -> bool) -> Result<OpenCode<'_>, RuntimeError> {
        self.runtime.opencode_again_unless(&self.launch, ended)
    }

    fn held(&self, turn: Turn) -> OpenCode<'_> {
        self.runtime.opencode_held(&self.launch, turn)
    }

    fn asked_again(&self) -> u64 {
        self.runtime.opencode_asked_again(&self.launch)
    }

    fn context(&self) -> u32 {
        self.launch.context()
    }

    fn check_folder(&self) -> Result<(), RuntimeError> {
        self.launch.check_folder()
    }

    fn runs(&self) -> Result<(), RuntimeError> {
        self.runtime.opencode_runs(&self.launch)
    }

    fn interrupt(&self, session: &str) -> Result<(), RuntimeError> {
        self.runtime.interrupt_opencode(&self.launch, session)
    }

    fn discard(&self) -> bool {
        self.runtime.discard_opencode(&self.launch)
    }

    fn sees_changes_to(&self, file: &Path) -> bool {
        self.launch.sees_changes_to(file)
    }
}

impl Reached for OpenCode<'_> {
    type Turn = Turn;

    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError> {
        OpenCode::call(self, method, path, body, limit)
    }

    fn model(&self) -> Value {
        OpenCode::model(self)
    }

    fn source(&self) -> &str {
        OpenCode::source(self)
    }

    fn is_slow(&self) -> bool {
        OpenCode::is_slow(self)
    }

    fn into_turn(self) -> Turn {
        OpenCode::into_turn(self)
    }
}
