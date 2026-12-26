//! Which engine and model the app's chat uses. The chat itself knows only the
//! `Engine` trait, so another engine is added here (#70, #81), and the owner's
//! choice of a model too (#60).

use std::sync::Arc;
use std::thread;

use super::Engine;
use super::opencode::Adapter;
use crate::runtime::{Runtime, RuntimeError};

/// The model families for a session that has none pinned, best first: the
/// owner's order. Any other installed model comes after them.
const FAMILIES: [&str; 5] = ["qwen3-coder", "qwen4", "qwen3.8", "gpt-oss", "qwen3.5"];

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

/// Starts Ollama and loads the model of a chat without a pin, all off this
/// thread. Only the real app calls it.
pub(crate) fn start_models(runtime: &Arc<Runtime>) {
    runtime.start_ollama_in_background();
    let runtime = Arc::clone(runtime);
    // Whatever fails here fails again, with its reason, when a message is sent.
    let load = move || drop(runtime.warm_up(&FAMILIES, LEAST_CONTEXT));
    drop(
        thread::Builder::new()
            .name("rook-warm-up".into())
            .spawn(load),
    );
}

/// The engine for a chat whose session has `pinned` as its model, or else the
/// best one installed. It starts no engine yet, but waits for Ollama's start. Starting it fails unless the runtime knows a recorded pass of
/// the token gate for the engine's version.
pub fn for_chat(runtime: &Arc<Runtime>, pinned: Option<&str>) -> Result<Chosen, RuntimeError> {
    let model = match pinned {
        Some(model) => model.to_string(),
        None => runtime.choose_model(&FAMILIES)?,
    };
    // What Rook last measured for this model, and until then the least.
    let measured = runtime.context_of(&model);
    let context = measured.unwrap_or(LEAST_CONTEXT);
    Ok(Chosen {
        engine: Box::new(Adapter::new(Arc::clone(runtime), &model, context)),
        model,
        // A byte of message for each token: English takes about a quarter of
        // the tokens for that, and a script with three bytes a letter about a
        // third. The rest is for the history, the engine's own words and the
        // answer.
        max_message: context as usize,
        measured: measured.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Config;

    // It starts nothing: a runtime that was only made runs no process.
    #[test]
    fn a_pinned_model_is_the_one_that_is_asked() {
        let runtime = Arc::new(Runtime::new(Config::from_env()));
        let pinned = for_chat(&runtime, Some("other:latest")).unwrap();
        assert_eq!(pinned.model, "other:latest");
        assert_eq!(pinned.engine.name(), "opencode");
    }

    #[test]
    fn a_limit_nothing_was_measured_for_is_said_to_be_for_now() {
        let runtime = Arc::new(Runtime::new(Config::from_env()));
        let chosen = for_chat(&runtime, Some("other:latest")).unwrap();
        assert_eq!(
            chosen.too_long(),
            "this message is too long for other:latest, which can take 16 KiB while Rook has no \
             size measured for it"
        );
    }
}
