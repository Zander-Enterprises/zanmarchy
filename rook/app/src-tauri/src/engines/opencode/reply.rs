//! The one answer Rook gives a permission request. A "yes" can only be made for
//! a read, and a "no" always has its reason. OpenCode's "always" is not here.

use serde_json::{Value, json};

use crate::policy::{Action, Pass};
use crate::writer::Written;

/// A permission request that is about reading. Only `Asked::of` makes one.
pub(super) struct ReadAsked(());

/// What a permission request is about, as far as a "yes" goes.
pub(super) enum Asked {
    Read(ReadAsked),
    /// A change, or a tool Rook doesn't know: nothing can say yes to it.
    Other,
}

impl Asked {
    pub(super) fn of(action: Action) -> Asked {
        match action {
            Action::Read => Asked::Read(ReadAsked(())),
            _ => Asked::Other,
        }
    }
}

/// The body of an answer.
pub(super) struct Reply(Value);

impl Reply {
    /// Yes to this one call.
    pub(super) fn once(_read: &ReadAsked, _pass: &Pass) -> Reply {
        Reply(json!({ "decision": "once" }))
    }

    /// No to a change that Rook has made itself to the file `name`. OpenCode
    /// refuses the other calls of the message with the same words, so they must
    /// hold for those too.
    pub(super) fn wrote(name: &str, _written: &Written) -> Reply {
        Reply::no(&format!(
            "Rook has written {name:?} for you, so that write is done: don't make it again. \
             Any other call refused with this same message was not run, and must be asked again."
        ))
    }

    /// No. The reason goes to the model, which then goes on without the call.
    /// Without one, OpenCode would end the whole answer.
    pub(super) fn no(why: &str) -> Reply {
        let why = match why {
            "" => "Rook refused it",
            why => why,
        };
        Reply(json!({ "decision": "reject", "message": why }))
    }

    pub(super) fn body(&self) -> &Value {
        &self.0
    }
}
