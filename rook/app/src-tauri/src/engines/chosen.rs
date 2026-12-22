//! Which engine and model the app's chat uses. The chat itself knows only the
//! `Engine` trait, so another engine is added here (#70, #81), and the owner's
//! choice of a model too (#60).

use std::sync::Arc;

use super::Engine;
use super::opencode::Adapter;
use crate::runtime::Runtime;

/// The model for a session that has none pinned: the one #8 tests.
const MODEL: &str = "qwen3.5:4b-q4_K_M";

/// The smallest context #8 accepts. The length it measures replaces this.
const CONTEXT: u32 = 16_384;

/// The longest message, in bytes: one for each token of the context. English
/// takes about a quarter of the tokens for that, and a script with three bytes
/// a letter about a third. The rest is for the history, the engine's own words
/// and the answer.
const MAX_MESSAGE: usize = CONTEXT as usize;

/// An engine that isn't started yet, and the model to ask.
pub struct Chosen {
    pub engine: Box<dyn Engine + Send>,
    /// As the engine names it.
    pub model: String,
    /// The longest message it can take, in bytes.
    pub max_message: usize,
}

/// The engine for a chat whose session has `pinned` as its model. It starts
/// nothing yet. Starting it fails unless the runtime knows a recorded pass of
/// the token gate for the engine's version.
pub fn for_chat(runtime: &Arc<Runtime>, pinned: Option<&str>) -> Chosen {
    let model = pinned.unwrap_or(MODEL);
    Chosen {
        engine: Box::new(Adapter::new(Arc::clone(runtime), model, CONTEXT)),
        model: model.to_string(),
        max_message: MAX_MESSAGE,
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
}
