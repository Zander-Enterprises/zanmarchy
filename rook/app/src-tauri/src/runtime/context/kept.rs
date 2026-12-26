//! The sizes Rook keeps between starts, in `context.json` in its data folder,
//! each tied to what can change it. Model names, numbers and a hash: no text.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::{Found, Measured, Took};
use crate::runtime::children::Name;
use crate::runtime::{Runtime, proc};
use crate::store::file;

pub(super) const FILE_NAME: &str = "context.json";
/// Raise it when an entry changes shape: older files then count as none.
const FORMAT: u64 = 1;
/// The variables that change what a model takes on the card.
const SETTINGS: [&str; 12] = [
    "OLLAMA_FLASH_ATTENTION",
    "OLLAMA_KV_CACHE_TYPE",
    "OLLAMA_NUM_PARALLEL",
    "OLLAMA_GPU_OVERHEAD",
    "OLLAMA_NEW_ENGINE",
    "OLLAMA_LLM_LIBRARY",
    "OLLAMA_SCHED_SPREAD",
    "OLLAMA_VULKAN",
    "CUDA_VISIBLE_DEVICES",
    "ROCR_VISIBLE_DEVICES",
    "HIP_VISIBLE_DEVICES",
    "HSA_OVERRIDE_GFX_VERSION",
];
const NVIDIA: &str = "0x10de";
const CARD_LIMIT: Duration = Duration::from_secs(5);

/// What Rook reads about this PC.
pub(crate) struct Machine {
    /// `/`, under which the system's folders are looked at.
    pub(crate) root: PathBuf,
    /// Asks an NVIDIA card its memory, which `/sys` doesn't say.
    pub(crate) nvidia_smi: Vec<OsString>,
    /// The `SETTINGS` that are set, which Rook's own Ollama inherits.
    pub(crate) settings: Vec<(String, String)>,
    /// The graphics cards, read once.
    cards: OnceLock<Vec<String>>,
}

impl Machine {
    pub(crate) fn new(
        root: PathBuf,
        nvidia_smi: Vec<OsString>,
        var: impl Fn(&str) -> Option<OsString>,
    ) -> Machine {
        let set = |name: &str| Some((name.to_string(), var(name)?.to_string_lossy().into_owned()));
        Machine {
            root,
            nvidia_smi,
            settings: SETTINGS.into_iter().filter_map(set).collect(),
            cards: OnceLock::new(),
        }
    }

    pub(crate) fn from_env() -> Machine {
        let query = [
            "nvidia-smi",
            "--query-gpu=name,memory.total",
            "--format=csv,noheader",
        ];
        Machine::new("/".into(), query.map(OsString::from).into(), |name| {
            std::env::var_os(name)
        })
    }

    /// Each graphics card's PCI numbers and total memory, as far as they are told.
    fn cards(&self) -> &[String] {
        self.cards.get_or_init(|| {
            let mut cards = pci_cards(&self.root.join("sys/class/drm"));
            if cards.iter().any(|card| card.starts_with(NVIDIA)) {
                cards.push(self.ask_nvidia());
            }
            // Their numbers may swap between boots.
            cards.sort();
            cards
        })
    }

    fn ask_nvidia(&self) -> String {
        let Some((program, args)) = self.nvidia_smi.split_first() else {
            return String::new();
        };
        let mut command = Command::new(program);
        command.args(args);
        match proc::run_with_limit(command, CARD_LIMIT) {
            Ok(Some((status, said))) if status.success() => {
                String::from_utf8_lossy(&said).into_owned()
            }
            // Without an answer the PCI numbers alone tell the card.
            _ => String::new(),
        }
    }
}

/// `vendor device memory` of each card under `drm`; connectors are left out.
fn pci_cards(drm: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(drm) else {
        return Vec::new();
    };
    let read = |file: PathBuf| fs::read_to_string(file).map(|text| text.trim().to_string());
    entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let number = name.to_str().and_then(|name| name.strip_prefix("card"));
            number.is_some_and(|number| number.bytes().all(|b| b.is_ascii_digit()))
        })
        .filter_map(|entry| {
            let device = entry.path().join("device");
            let vendor = read(device.join("vendor")).ok()?;
            let model = read(device.join("device")).unwrap_or_default();
            // Only some drivers say this.
            let memory = read(device.join("mem_info_vram_total")).unwrap_or_default();
            Some(format!("{vendor} {model} {memory}"))
        })
        .collect()
}

impl Runtime {
    fn sizes_file(&self) -> Option<PathBuf> {
        Some(self.config.data.as_ref()?.join(FILE_NAME))
    }

    /// A hash of all that can change what fits of `model`. None where Ollama
    /// doesn't say, so that nothing is kept or trusted.
    fn made_for(&self, model: &str) -> Option<String> {
        let digest = self.ollama.digest(model).ok()??;
        let version = self.ollama.version().ok()?;
        let machine = &self.config.machine;
        // An Ollama that Rook didn't start may have other settings.
        let is_rooks = self.children.is_running(Name::Ollama);
        let made_for = json!([digest, version, machine.cards(), machine.settings, is_rooks]);
        let hash = Sha256::digest(made_for.to_string().as_bytes());
        Some(hash.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// What was kept for `model`, if it was made for what is here now.
    pub(super) fn recall(&self, model: &str) -> Option<(Found, Measured)> {
        let entry = read(&self.sizes_file()?).remove(model)?;
        // A chat may be sent while Ollama still starts.
        self.wait_for_ollama(&|| false).ok()?;
        if entry["made_for"].as_str()? != self.made_for(model)? {
            return None;
        }
        parse(&entry)
    }

    /// Keeps what was found for `model`. A slow size, or one without its
    /// measurement, is not kept, and takes what was there with it.
    pub(super) fn keep(&self, model: &str, found: Option<Found>) {
        let Some(file) = self.sizes_file() else {
            return;
        };
        let measured = crate::runtime::children::lock(&self.measured)
            .get(model)
            .copied();
        let entry = found
            .filter(|found| !found.slow)
            .zip(measured)
            .and_then(|(found, measured)| Some(written(found, measured, &self.made_for(model)?)));
        let mut models = read(&file);
        let changed = match entry {
            Some(entry) => {
                models.insert(model.to_string(), entry);
                true
            }
            None => models.remove(model).is_some(),
        };
        if !changed {
            return;
        }
        let text = json!({ "format": FORMAT, "models": models }).to_string();
        let saved = file::prepare(&file).and_then(|real| file::replace(&real, text.as_bytes()));
        if let Err(error) = saved {
            eprintln!("Rook could not keep the size it measured: {error}");
        }
    }
}

/// The entries of the file. A missing, damaged or older one, or a link, has none.
fn read(file: &Path) -> Map<String, Value> {
    let plain = fs::symlink_metadata(file).is_ok_and(|m| m.is_file());
    let value: Option<Value> = plain
        .then(|| fs::read_to_string(file).ok())
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok());
    match value {
        Some(mut value) if value["format"] == FORMAT => match value["models"].take() {
            Value::Object(models) => models,
            _ => Map::new(),
        },
        _ => Map::new(),
    }
}

fn written(found: Found, measured: Measured, made_for: &str) -> Value {
    let took = |took: Took| json!([took.context, took.files, took.beyond]);
    json!({
        "made_for": made_for,
        "context": found.context,
        "by_room": found.by_room,
        "last": took(measured.last),
        "smallest": took(measured.smallest),
    })
}

fn parse(entry: &Value) -> Option<(Found, Measured)> {
    let tokens = |value: &Value| u32::try_from(value.as_u64()?).ok();
    let took = |value: &Value| {
        Some(Took {
            context: tokens(&value[0])?,
            files: value[1].as_u64()?,
            beyond: value[2].as_u64()?,
        })
    };
    let found = Found {
        context: tokens(&entry["context"])?,
        by_room: entry["by_room"].as_bool()?,
        slow: false,
        // As just looked at: the first load after a start is then the only one.
        at: Instant::now(),
    };
    let measured = Measured {
        last: took(&entry["last"])?,
        smallest: took(&entry["smallest"])?,
    };
    Some((found, measured))
}
