//! Which engine and model the app's chat uses. The chat itself knows only the
//! `Engine` trait, so another engine is added here (#70, #81), and the owner's
//! choice of a model too (#60).

use std::sync::Arc;
use std::thread;

use super::Engine;
use super::opencode::Adapter;
use super::opencode::cloud::{Adapter as CloudAdapter, NewUpstream};
use crate::cloud::client::MODEL;
use crate::policy::Refusal;
use crate::runtime::opencode::CLOUD_CONTEXT;
use crate::runtime::{ModelEntry, Runtime, RuntimeError};

/// Whether the relay of one cloud chat may send now.
pub type MaySend = Arc<dyn Fn() -> bool + Send + Sync>;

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
/// thread: the one `chosen` names, or else the best one. Only the real app calls
/// it.
pub(crate) fn start_models(
    runtime: &Arc<Runtime>,
    chosen: impl FnOnce() -> Option<String> + Send + 'static,
) {
    runtime.start_ollama_in_background();
    let runtime = Arc::clone(runtime);
    // Whatever fails here fails again, with its reason, when a message is sent.
    let load = move || drop(runtime.warm_up(&FAMILIES, chosen().as_deref(), LEAST_CONTEXT));
    drop(
        thread::Builder::new()
            .name("rook-warm-up".into())
            .spawn(load),
    );
}

/// The models the owner may choose now, in the order a chat without a choice
/// would take them.
pub fn models(runtime: &Runtime) -> Result<Vec<ModelEntry>, RuntimeError> {
    runtime.models(&FAMILIES)
}

/// Loads the model the owner chose, freeing the card from any other one first.
pub fn load_model(runtime: &Runtime, model: &str) -> Result<(), RuntimeError> {
    runtime.load_chat_model(model, LEAST_CONTEXT)
}

/// The engine for a chat whose session has `pinned` as its model, or else the
/// best one installed. It starts no engine yet, but waits for Ollama's start. Starting it fails unless the runtime knows a recorded pass of
/// the token gate for the engine's version.
pub fn for_chat(runtime: &Arc<Runtime>, pinned: Option<&str>) -> Result<Chosen, RuntimeError> {
    let model = match pinned {
        Some(model) => {
            // A pinned or chosen model is never quietly replaced: if it is
            // gone, the message fails and the owner chooses another.
            if !runtime.can_use_chat_model(model)? {
                return Err(RuntimeError::Refused(Refusal::new(format!(
                    "{model} is missing from Ollama on this PC, or can't chat here, so your \
                     message was not sent. Choose another model, then send it again"
                ))));
            }
            model.to_string()
        }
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

/// The engine for a cloud chat. It starts nothing yet, and no model of this PC
/// is asked for, loaded or freed.
pub fn for_cloud(runtime: &Arc<Runtime>, upstream: NewUpstream) -> Chosen {
    Chosen {
        engine: Box::new(CloudAdapter::new(Arc::clone(runtime), upstream)),
        model: MODEL.to_string(),
        // As for a local model: a byte of message for each token.
        max_message: CLOUD_CONTEXT as usize,
        measured: true,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::{Value, json};

    use super::*;
    use crate::memory::EngineKind;
    use crate::runtime::locality::Endpoint;
    use crate::runtime::testing;
    use crate::runtime::{Config, ollama};

    /// A runtime whose Ollama holds `models`, and which starts nothing.
    fn runtime_with(models: &[(&str, Value)]) -> Arc<Runtime> {
        let catalog = models
            .iter()
            .map(|(name, entry)| (name.to_string(), entry.clone()))
            .collect::<BTreeMap<_, _>>();
        let fake = testing::ollama(catalog, &[], false);
        let mut config = Config::from_env();
        config.ollama =
            Endpoint::parse(&format!("http://{}", fake.fake.addr), ollama::DEFAULT_PORT);
        config.comfyui.addr = testing::free_port();
        Arc::new(Runtime::new(config))
    }

    #[test]
    fn a_pinned_model_is_the_one_that_is_asked() {
        let runtime = runtime_with(&[("other:latest", json!({}))]);
        let pinned = for_chat(&runtime, Some("other:latest")).unwrap();
        assert_eq!(pinned.model, "other:latest");
        assert_eq!(pinned.engine.name(), "opencode");
        // Also what the Git page and team jobs get.
        assert_eq!(pinned.engine.kind(), EngineKind::Local);
    }

    #[test]
    fn a_cloud_engine_starts_and_asks_nothing_of_the_models() {
        let fake = testing::ollama(BTreeMap::new(), &[], false);
        let mut config = Config::from_env();
        config.ollama =
            Endpoint::parse(&format!("http://{}", fake.fake.addr), ollama::DEFAULT_PORT);
        let runtime = Arc::new(Runtime::new(config));
        let chosen = for_cloud(&runtime, Box::new(|| panic!("nothing starts yet")));
        assert_eq!(chosen.engine.kind(), EngineKind::Cloud);
        assert_eq!(chosen.engine.name(), "opencode");
        assert_eq!(chosen.model, MODEL);
        assert_eq!((chosen.max_message, chosen.measured), (128_000, true));
        assert!(fake.fake.requests.lock().unwrap().is_empty());
    }

    #[test]
    fn a_pinned_model_that_is_gone_is_refused_and_no_other_taken() {
        let runtime = runtime_with(&[("present:latest", json!({}))]);
        let Err(error) = for_chat(&runtime, Some("gone:latest")) else {
            panic!("a model that is gone was taken");
        };
        assert!(error.to_string().contains("gone:latest"), "{error}");
        // The installed model is not quietly taken instead.
        assert!(!error.to_string().contains("present:latest"), "{error}");
        let chosen = for_chat(&runtime, Some("present:latest")).unwrap();
        assert_eq!(chosen.model, "present:latest");
    }

    #[test]
    fn a_limit_nothing_was_measured_for_is_said_to_be_for_now() {
        let runtime = runtime_with(&[("other:latest", json!({}))]);
        let chosen = for_chat(&runtime, Some("other:latest")).unwrap();
        assert_eq!(
            chosen.too_long(),
            "this message is too long for other:latest, which can take 16 KiB while Rook has no \
             size measured for it"
        );
    }
}
