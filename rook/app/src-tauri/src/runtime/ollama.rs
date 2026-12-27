//! Ollama, the local server that runs the chat models: its status, which
//! models are loaded, unloading them, and the locality check for a model.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::RuntimeError;
use super::http;
use super::locality::{self, Endpoint, Locality};
use crate::policy::Refusal;

pub const DEFAULT_PORT: u16 = 11434;
/// Loading a large model from a slow disk takes far longer than other requests.
const LOAD_LIMIT: Duration = Duration::from_secs(300);

/// Where a loaded model is, and with how much context.
pub(super) struct Placed {
    /// The bytes it takes, and how many of them are on the graphics card.
    pub(super) size: u64,
    pub(super) vram: u64,
    /// In tokens.
    pub(super) context: u32,
}

impl Placed {
    pub(super) fn is_whole(&self) -> bool {
        self.vram >= self.size
    }
}

pub struct Ollama {
    endpoint: Endpoint,
    limit: Duration,
}

impl Ollama {
    pub fn new(endpoint: Endpoint) -> Ollama {
        Ollama {
            endpoint,
            limit: Duration::from_secs(10),
        }
    }

    /// How long one request, or waiting for an unload, may take.
    #[cfg(test)]
    pub fn with_limit(mut self, limit: Duration) -> Ollama {
        self.limit = limit;
        self
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Ollama's version, which also shows that it answers.
    pub fn version(&self) -> Result<String, RuntimeError> {
        let answer = self.call("GET", "/api/version", None)?;
        Ok(answer["version"].as_str().unwrap_or_default().to_string())
    }

    /// The names of the models in memory now.
    pub fn loaded(&self) -> Result<Vec<String>, RuntimeError> {
        let models = self.models("/api/ps")?;
        Ok(models.into_iter().map(|(name, _)| name).collect())
    }

    /// The models `path` lists, each with its name. A list with an unnamed
    /// entry is an error: leaving the entry out would hide a model.
    fn models(&self, path: &str) -> Result<Vec<(String, Value)>, RuntimeError> {
        let answer = self.call("GET", path, None)?;
        let Some(models) = answer["models"].as_array() else {
            return Err(RuntimeError::Protocol(format!("{path} listed no models")));
        };
        models
            .iter()
            .map(|entry| Some((model_name(entry)?, entry.clone())))
            .collect::<Option<_>>()
            .ok_or_else(|| RuntimeError::Protocol(format!("{path} listed a model without a name")))
    }

    /// Whether `model` may be sent a private prompt. An error means Ollama
    /// could not be asked, so the model may not be used either.
    pub fn check(&self, model: &str) -> Result<Locality, RuntimeError> {
        if !self.endpoint.is_loopback() {
            return Ok(locality::check(&self.endpoint, model, &[]));
        }
        // Without its catalog entry and its own details a model can't be shown
        // to be local.
        let mut metadata: Vec<Value> = self
            .listed(model)?
            .into_iter()
            .map(|(_, entry)| entry)
            .collect();
        if metadata.is_empty() {
            let reason = format!("{model:?} is not in Ollama's catalog");
            return Ok(Locality::Refused { reason });
        }
        let details = self.show(&full_name(model))?;
        if !is_model_details(&details) {
            return Ok(locality::check(&self.endpoint, model, &[]));
        }
        metadata.push(details);
        Ok(locality::check(&self.endpoint, model, &metadata))
    }

    /// The catalog's entries for `model`, which Ollama names without regard to
    /// case.
    fn listed(&self, model: &str) -> Result<Vec<(String, Value)>, RuntimeError> {
        let mut models = self.models("/api/tags")?;
        models.retain(|(name, _)| same_name(name, model));
        Ok(models)
    }

    /// The installed models a chat may use, best first: Rook's own entries are
    /// left out, and the owner's `families` come before the rest, by name.
    pub(super) fn chat_candidates(&self, families: &[&str]) -> Result<Vec<String>, RuntimeError> {
        let mut names: Vec<String> = self
            .models("/api/tags")?
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        // Rook's own entries only repeat another model.
        names.retain(|name| !super::context::is_entry_name(name));
        names.sort_by_key(|name| (rank(name, families), name.to_ascii_lowercase()));
        Ok(names)
    }

    /// The installed model a chat uses when none is pinned: the first of
    /// `families`, in that order, else the first by name.
    pub fn choose(&self, families: &[&str]) -> Result<String, RuntimeError> {
        // One damaged model must not keep the others from being used.
        let mut unreadable = None;
        for name in self.chat_candidates(families)? {
            match self.serves_chat(&name) {
                Ok(true) => return Ok(name),
                Ok(false) => {}
                Err(error) => unreadable = unreadable.or(Some(error)),
            }
        }
        if let Some(error) = unreadable {
            return Err(error);
        }
        Err(RuntimeError::Refused(Refusal::new(
            "Ollama has no model on this PC that can chat and use tools, and Rook downloads none. \
             Get one in a terminal with `ollama pull <model>`, then send your message again"
                .to_string(),
        )))
    }

    /// Whether the list is empty but for Rook's own entries.
    pub(super) fn has_no_model(&self) -> Result<bool, RuntimeError> {
        let models = self.models("/api/tags")?;
        let mut names = models.iter().map(|(name, _)| name);
        Ok(names.all(|name| super::context::is_entry_name(name)))
    }

    /// Whether `model` is local, answers in words and takes tools, which every
    /// chat offers it. Only `locality::check` says whether it is local.
    pub(super) fn serves_chat(&self, model: &str) -> Result<bool, RuntimeError> {
        if self.check(model)? != Locality::Local {
            return Ok(false);
        }
        self.can_chat(model)
    }

    /// Whether Ollama says `model` writes text and takes tools. An older Ollama
    /// doesn't say; then it is tried.
    fn can_chat(&self, model: &str) -> Result<bool, RuntimeError> {
        let details = self.show(&full_name(model))?;
        let Some(able) = details["capabilities"].as_array() else {
            return Ok(true);
        };
        Ok(["completion", "tools"]
            .iter()
            .all(|need| able.contains(&json!(need))))
    }

    fn show(&self, model: &str) -> Result<Value, RuntimeError> {
        self.call("POST", "/api/show", Some(&json!({ "model": model })))
    }

    /// The catalog's entry for `model`. A model that has gone is refused.
    fn in_catalog(&self, model: &str) -> Result<(String, Value), RuntimeError> {
        self.listed(model)?.into_iter().next().ok_or_else(|| {
            RuntimeError::Refused(Refusal::new(format!(
                "{model} is no longer in Ollama, and Rook downloads no model. Download it again or \
                 use another one, then send your message again"
            )))
        })
    }

    /// The bytes of `model`'s files, if Ollama says.
    pub(super) fn size(&self, model: &str) -> Result<Option<u64>, RuntimeError> {
        let (_, entry) = self.in_catalog(model)?;
        Ok(entry["size"].as_u64().filter(|size| *size > 0))
    }

    /// The digest of `model`, which changes with its files, if Ollama says.
    pub(super) fn digest(&self, model: &str) -> Result<Option<String>, RuntimeError> {
        let (_, entry) = self.in_catalog(model)?;
        let digest = entry["digest"].as_str().filter(|digest| !digest.is_empty());
        Ok(digest.map(str::to_string))
    }

    /// The licences of `model`, or `None` when there is no such entry.
    pub(super) fn license(&self, model: &str) -> Result<Option<String>, RuntimeError> {
        let Some((name, _)) = self.listed(model)?.into_iter().next() else {
            return Ok(None);
        };
        let license = self.show(&name)?["license"].as_str().map(str::to_string);
        Ok(Some(license.unwrap_or_default()))
    }

    /// The most context `model` takes, as its own architecture says: a model
    /// with further parts has their lengths too.
    pub(super) fn max_context(&self, model: &str) -> Result<u32, RuntimeError> {
        let info = &self.show(model)?["model_info"];
        let architecture = info["general.architecture"].as_str().unwrap_or_default();
        let length = info[format!("{architecture}.context_length")].as_u64();
        length
            .and_then(|length| u32::try_from(length).ok())
            .ok_or_else(|| {
                RuntimeError::Protocol(format!("/api/show doesn't say how long {model} can read"))
            })
    }

    /// Makes `entry` from the local model `from`, with `context` tokens and one
    /// more licence. The files are shared.
    pub(super) fn create(
        &self,
        entry: &str,
        from: &str,
        license: &str,
        context: u32,
    ) -> Result<(), RuntimeError> {
        // Ollama downloads a `from` it doesn't have, so it is looked up each time
        // and named as the catalog spells it.
        let (from, _) = self.in_catalog(from)?;
        let body = json!({
            "model": entry,
            "from": from,
            "license": license,
            "parameters": { "num_ctx": context },
            "stream": false,
        });
        self.call("POST", "/api/create", Some(&body)).map(drop)
    }

    /// Loads `model` (a request without a prompt).
    pub(super) fn load(&self, model: &str) -> Result<(), RuntimeError> {
        // Long enough to look at it, also where models are unloaded at once.
        let body = json!({ "model": model, "keep_alive": "5m", "stream": false });
        let limit = self.limit.max(LOAD_LIMIT);
        self.call_within("POST", "/api/generate", Some(&body), limit)
            .map(drop)
    }

    /// Where `model` is, or `None` when it isn't loaded.
    pub(super) fn placed(&self, model: &str) -> Result<Option<Placed>, RuntimeError> {
        let mut loaded = self.models("/api/ps")?.into_iter();
        let Some((_, entry)) = loaded.find(|(name, _)| same_name(name, model)) else {
            return Ok(None);
        };
        let size = entry["size"].as_u64().filter(|size| *size > 0);
        let context = entry["context_length"].as_u64();
        let context = context.and_then(|context| u32::try_from(context).ok());
        let (Some(size), Some(context)) = (size, context) else {
            return Err(RuntimeError::Protocol(format!(
                "/api/ps doesn't say how large {model} is and how much context it has"
            )));
        };
        Ok(Some(Placed {
            size,
            // Left out, nothing counts as on the card.
            vram: entry["size_vram"].as_u64().unwrap_or(0),
            context,
        }))
    }

    /// Unloads every loaded model except those in `keep`, and waits until they
    /// are gone from memory.
    pub fn unload_others(&self, keep: &[&str]) -> Result<(), RuntimeError> {
        self.unload_where(&|name| !keep.iter().any(|keep| same_name(name, keep)))
    }

    /// Unloads `model`, where it is loaded, and waits until it is gone.
    pub(super) fn unload_if_loaded(&self, model: &str) -> Result<(), RuntimeError> {
        self.unload_where(&|name| same_name(name, model))
    }

    fn unload_where(&self, wanted: &dyn Fn(&str) -> bool) -> Result<(), RuntimeError> {
        let picked = |loaded: Vec<String>| -> Vec<String> {
            loaded.into_iter().filter(|name| wanted(name)).collect()
        };
        for name in picked(self.loaded()?) {
            self.unload(&name)?;
        }
        let asked = Instant::now();
        loop {
            let left = picked(self.loaded()?);
            if left.is_empty() {
                return Ok(());
            }
            if asked.elapsed() > self.limit {
                return Err(RuntimeError::StillLoaded(left));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Asks Ollama to unload one model now (`keep_alive` 0, no prompt).
    fn unload(&self, model: &str) -> Result<(), RuntimeError> {
        let body = json!({ "model": model, "keep_alive": 0, "stream": false });
        self.call("POST", "/api/generate", Some(&body)).map(drop)
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, RuntimeError> {
        self.call_within(method, path, body, self.limit)
    }

    fn call_within(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError> {
        let addr = self.endpoint.loopback().ok_or_else(|| {
            RuntimeError::NotLocal(format!("{} is not on this machine", self.endpoint))
        })?;
        http::json(addr, method, path, body, limit)
    }
}

/// Whether an `/api/show` answer is Ollama's: an object with the model's
/// `details` filled in. Empty ones say nothing about where the model runs.
fn is_model_details(answer: &Value) -> bool {
    answer["details"]
        .as_object()
        .is_some_and(|details| !details.is_empty())
}

fn model_name(entry: &Value) -> Option<String> {
    entry["name"]
        .as_str()
        .or_else(|| entry["model"].as_str())
        .map(str::to_string)
}

/// The place of `name`'s family in `families`, or the end.
fn rank(name: &str, families: &[&str]) -> usize {
    let family = name.split(':').next().unwrap_or(name);
    let place = families
        .iter()
        .position(|one| family.eq_ignore_ascii_case(one));
    place.unwrap_or(families.len())
}

fn same_name(one: &str, other: &str) -> bool {
    full_name(one).eq_ignore_ascii_case(&full_name(other))
}

/// A name with its tag; Ollama reads a name without one as `:latest`.
pub(super) fn full_name(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or(name);
    if last.contains(':') {
        name.to_string()
    } else {
        format!("{name}:latest")
    }
}
