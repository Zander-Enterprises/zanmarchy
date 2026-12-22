//! Ollama, the system service that runs the chat models: its status, which
//! models are loaded, unloading them, and the locality check for a model.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::RuntimeError;
use super::http;
use super::locality::{self, Endpoint, Locality};

pub const DEFAULT_PORT: u16 = 11434;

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
        let wanted = full_name(model);
        let mut metadata: Vec<Value> = self
            .models("/api/tags")?
            .into_iter()
            .filter(|(name, _)| full_name(name) == wanted)
            .map(|(_, entry)| entry)
            .collect();
        if metadata.is_empty() {
            let reason = format!("{model:?} is not in Ollama's catalog");
            return Ok(Locality::Refused { reason });
        }
        let details = self.call("POST", "/api/show", Some(&json!({ "model": wanted })))?;
        if !is_model_details(&details) {
            return Ok(locality::check(&self.endpoint, model, &[]));
        }
        metadata.push(details);
        Ok(locality::check(&self.endpoint, model, &metadata))
    }

    /// Unloads every loaded model except `keep`, and waits until they are
    /// gone from memory.
    pub fn unload_others(&self, keep: Option<&str>) -> Result<(), RuntimeError> {
        let keep = keep.map(full_name);
        let others = |loaded: Vec<String>| -> Vec<String> {
            loaded
                .into_iter()
                .filter(|name| Some(full_name(name)) != keep)
                .collect()
        };
        for name in others(self.loaded()?) {
            self.unload(&name)?;
        }
        let asked = Instant::now();
        loop {
            let left = others(self.loaded()?);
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
        let addr = self.endpoint.loopback().ok_or_else(|| {
            RuntimeError::NotLocal(format!("{} is not on this machine", self.endpoint))
        })?;
        http::json(addr, method, path, body, self.limit)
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

/// A name with its tag; Ollama reads a name without one as `:latest`.
pub(super) fn full_name(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or(name);
    if last.contains(':') {
        name.to_string()
    } else {
        format!("{name}:latest")
    }
}
