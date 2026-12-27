//! The owner's other machines, and what the Ollama of the chosen one has. See
//! "Your other machines" in docs/rook-runtime.md.

pub mod app;
mod link;
mod tailnet;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::RuntimeError;
use super::locality::Endpoint;
use super::ollama::{self, Ollama};
use link::{Dial, Link};
pub use tailnet::Machine;
use tailnet::Tailnet;

/// How long looking at a machine's models may take, but for the request it ends in.
const ASK_LIMIT: Duration = Duration::from_secs(60);

/// The machine the owner chose, as it is saved. The name is only for showing
/// it while Tailscale doesn't list it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChosenMachine {
    pub id: String,
    pub name: String,
}

/// What the Ollama of another machine said.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Answer {
    version: String,
    /// Those a chat could use. Cloud models are left out, as on this PC.
    models: Vec<String>,
}

pub struct Machines {
    tailnet: Arc<Tailnet>,
    dial: Dial,
    /// `ASK_LIMIT`, except in tests.
    ask_limit: Duration,
}

impl Machines {
    fn new(tailnet: Tailnet, dial: Dial) -> Machines {
        Machines {
            tailnet: Arc::new(tailnet),
            dial,
            ask_limit: ASK_LIMIT,
        }
    }

    /// The owner's other machines. This asks only the Tailscale on this PC.
    pub fn list(&self) -> Result<Vec<Machine>, String> {
        self.tailnet.machines()
    }

    /// The machine `id`, for saving it as the owner's choice.
    pub fn choose(&self, id: &str) -> Result<ChosenMachine, String> {
        let mut machines = self.list()?.into_iter();
        let machine = machines.find(|machine| machine.id == id);
        let machine = machine.ok_or(tailnet::NOT_YOURS)?;
        Ok(ChosenMachine {
            id: machine.id,
            name: machine.name,
        })
    }

    /// Asks the Ollama of the machine `id` for its version and its models.
    pub fn ask(&self, id: &str) -> Result<Answer, String> {
        // Asked here too, so that a refusal opens no port.
        self.tailnet.address(id)?;
        let link = Link::open(Arc::clone(&self.tailnet), id, Arc::clone(&self.dial))
            .map_err(|error| format!("Rook could not open a way to that machine: {error}"))?;
        let here = Endpoint::parse(&link.address().to_string(), ollama::DEFAULT_PORT);
        let answer = ask_ollama(&Ollama::new(here), Instant::now() + self.ask_limit);
        // The link knows better why something is missing.
        if let Some(why) = link.trouble() {
            return Err(why);
        }
        answer.map_err(|error| {
            // The port is this PC's, but what failed is not.
            let why = error.to_string();
            let why = why.replace(&link.address().to_string(), "that machine");
            format!("Rook could not look at the Ollama on that machine: {why}")
        })
    }
}

/// Asks until `deadline`. A model whose details can't be read is left out, as
/// it must not hide the others, unless there is no other.
fn ask_ollama(ollama: &Ollama, deadline: Instant) -> Result<Answer, RuntimeError> {
    let version = ollama.version()?;
    let mut models = Vec::new();
    let mut unreadable = None;
    for name in ollama.chat_candidates(&[])? {
        if Instant::now() >= deadline {
            let why = "it took too long to look at all of its models";
            return Err(RuntimeError::TimedOut(why.into()));
        }
        match ollama.serves_chat(&name) {
            Ok(true) => models.push(name),
            Ok(false) => {}
            Err(error @ RuntimeError::Protocol(_)) => unreadable = unreadable.or(Some(error)),
            Err(error) => return Err(error),
        }
    }
    match unreadable {
        Some(error) if models.is_empty() => Err(error),
        _ => Ok(Answer { version, models }),
    }
}
