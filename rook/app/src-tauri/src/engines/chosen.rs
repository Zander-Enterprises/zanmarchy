//! Which engine and model the app's chat uses. The chat itself knows only the
//! `Engine` trait, so another engine is added here (#70, #81), and the owner's
//! choice of a model too (#60).

use std::sync::Arc;

use super::Engine;
use super::opencode::Adapter;
use crate::runtime::Runtime;

/// The model for a session that has none pinned: the one #8 tests.
const MODEL: &str = "qwen3.5:4b-q4_K_M";

/// The smallest context a chat starts with (#8). A model gets the most that
/// fits on the graphics card: see `runtime/context.rs`.
pub(super) const LEAST_CONTEXT: u32 = 16_384;

/// An engine that isn't started yet, and the model to ask.
pub struct Chosen {
    pub engine: Box<dyn Engine + Send>,
    /// As the engine names it.
    pub model: String,
    /// The longest message it can take, in bytes.
    pub max_message: usize,
    /// Whether that limit comes from a measured size, not from the least one.
    pub measured: bool,
}

impl Chosen {
    /// Why a message longer than `max_message` is refused.
    pub fn too_long(&self) -> String {
        let until = match self.measured {
            true => "",
            // Also after a refusal made Rook forget the size it had.
            false => " while Rook has no size measured for it",
        };
        format!(
            "this message is too long for {}, which can take {} KiB{until}",
            self.model,
            self.max_message / 1024
        )
    }
}

/// The engine for a chat whose session has `pinned` as its model. It starts
/// nothing yet. Starting it fails unless the runtime knows a recorded pass of
/// the token gate for the engine's version.
pub fn for_chat(runtime: &Arc<Runtime>, pinned: Option<&str>) -> Chosen {
    let model = pinned.unwrap_or(MODEL);
    // What Rook last measured for this model, and until then the least.
    let measured = runtime.context_of(model);
    let context = measured.unwrap_or(LEAST_CONTEXT);
    Chosen {
        engine: Box::new(Adapter::new(Arc::clone(runtime), model, context)),
        model: model.to_string(),
        // A byte of message for each token: English takes about a quarter of
        // the tokens for that, and a script with three bytes a letter about a
        // third. The rest is for the history, the engine's own words and the
        // answer.
        max_message: context as usize,
        measured: measured.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Config;

    // It starts nothing: a runtime that was only made runs no process.
    #[test]
    fn a_pinned_model_is_the_one_that_is_asked() {
        let runtime = Arc::new(Runtime::new(Config::from_env()));
        let pinned = for_chat(&runtime, Some("other:latest"));
        assert_eq!(pinned.model, "other:latest");
        assert_eq!(pinned.engine.name(), "opencode");
        assert_eq!(for_chat(&runtime, None).model, MODEL);
    }

    #[test]
    fn a_limit_nothing_was_measured_for_is_said_to_be_for_now() {
        let runtime = Arc::new(Runtime::new(Config::from_env()));
        let chosen = for_chat(&runtime, Some("other:latest"));
        assert_eq!(
            chosen.too_long(),
            "this message is too long for other:latest, which can take 16 KiB while Rook has no \
             size measured for it"
        );
    }
}
