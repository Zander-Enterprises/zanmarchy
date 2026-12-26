//! Models that a system Ollama pulled are in its own store, which Rook's
//! Ollama doesn't see. This says so from what can be seen without rights:
//! nothing is started, and no model file is read.

use std::path::Path;

use super::children::Name;
use super::{Runtime, RuntimeError};
use crate::policy::Refusal;

/// Where an `ollama.service` can be, in systemd's order.
const UNITS: [&str; 3] = [
    "etc/systemd/system/ollama.service",
    "usr/local/lib/systemd/system/ollama.service",
    "usr/lib/systemd/system/ollama.service",
];
/// The home folders of a system Ollama: Arch's and the official installer's.
const STORES: [&str; 2] = ["var/lib/ollama", "usr/share/ollama"];

impl Runtime {
    /// `error` from the choice of a model, or what explains an empty list.
    pub(super) fn explain_no_model(&self, error: RuntimeError) -> RuntimeError {
        // An Ollama that Rook didn't start may be the service itself.
        let is_rooks = self.children.is_running(Name::Ollama);
        if !is_rooks || !matches!(self.ollama.has_no_model(), Ok(true)) {
            return error;
        }
        match hint(&self.config.machine.root) {
            Some(why) => RuntimeError::Refused(Refusal::new(why)),
            None => error,
        }
    }
}

/// What to do where this PC has a system Ollama under `root`.
fn hint(root: &Path) -> Option<String> {
    let unit = UNITS
        .iter()
        .map(|unit| root.join(unit))
        .find(|unit| unit.symlink_metadata().is_ok());
    // A masked unit is a link to /dev/null, which can't be started.
    if unit.is_some_and(|unit| unit.is_file()) {
        return Some(
            "Ollama lists no model. Rook runs its own Ollama as you, and this PC also has a \
             system ollama.service, which keeps the models it pulled in a store of its own. To \
             use those, close Rook, run `sudo systemctl start ollama.service` and open Rook \
             again. Or pull a model as yourself with `ollama pull <model>`, then send your \
             message again"
                .to_string(),
        );
    }
    let has_store = STORES.iter().any(|store| root.join(store).is_dir());
    has_store.then(|| {
        "Ollama lists no model. Rook runs its own Ollama as you, and this PC has the folder of a \
         system Ollama, whose models Rook's doesn't see. Pull a model as yourself with `ollama \
         pull <model>`, then send your message again"
            .to_string()
    })
}

#[cfg(test)]
mod tests;
