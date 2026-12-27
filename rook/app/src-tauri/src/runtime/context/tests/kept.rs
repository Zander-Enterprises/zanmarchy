//! What Rook keeps of a measured size between starts. A "start" is a new
//! runtime with the same data folder and the same stand-in Ollama.

use std::fs;
use std::path::PathBuf;

use super::*;
use crate::runtime::context::kept::{FILE_NAME, Machine};

/// One PC that Rook is started on again and again.
struct Pc {
    data: PathBuf,
    root: PathBuf,
    meminfo: PathBuf,
    /// The variables set for Rook.
    env: Vec<(&'static str, &'static str)>,
    nvidia_says: &'static str,
    /// The owner's second model.
    second: Option<&'static str>,
    stand: FakeOllama,
}

impl Pc {
    fn new() -> Pc {
        let catalog = BTreeMap::from([(CHAT.into(), model(MOST))]);
        let pc = Pc {
            data: testing::temp_file("data"),
            root: testing::temp_file("root"),
            meminfo: testing::meminfo(64 * GIB),
            env: Vec::new(),
            nvidia_says: "",
            second: None,
            stand: testing::ollama(catalog, &[], false),
        };
        pc.card("0x1002", "0x73bf", 8 * GIB);
        pc
    }

    fn card(&self, vendor: &str, device: &str, memory: u64) {
        let card = self.root.join("sys/class/drm/card1/device");
        fs::create_dir_all(&card).unwrap();
        fs::write(card.join("vendor"), format!("{vendor}\n")).unwrap();
        fs::write(card.join("device"), format!("{device}\n")).unwrap();
        fs::write(card.join("mem_info_vram_total"), format!("{memory}\n")).unwrap();
    }

    /// Rook as it is after a start, with nothing loaded in Ollama.
    fn start(&self) -> Arc<Runtime> {
        unload_all(&self.stand);
        let mut config = Config::from_env();
        let addr = self.stand.fake.addr.to_string();
        config.ollama = Endpoint::parse(&addr, ollama::DEFAULT_PORT);
        config.comfyui.addr = Loopback::port(1);
        config.meminfo = self.meminfo.clone();
        config.data = Some(self.data.clone());
        config.second_model = self.second.map(Into::into);
        let smi = ["/bin/sh", "-c", "printf %s \"$0\"", self.nvidia_says];
        config.machine = Machine::new(self.root.clone(), smi.map(Into::into).into(), |name| {
            let set = self.env.iter().find(|(set, _)| *set == name);
            set.map(|(_, value)| value.into())
        });
        Arc::new(Runtime::new(config))
    }

    fn file(&self) -> PathBuf {
        self.data.join(FILE_NAME)
    }

    /// How many loads `run` makes.
    fn loads_of<T>(&self, run: impl FnOnce() -> T) -> (T, usize) {
        let before = loads(&self.stand);
        let done = run();
        (done, loads(&self.stand) - before)
    }

    /// A first start that measures the model.
    fn measured(fits: u32) -> (Pc, u32) {
        let pc = Pc::new();
        set_card(&pc.stand, fits);
        let found = fit(&pc.start()).unwrap();
        (pc, found)
    }

    /// The next start doesn't trust the size, and finds it anew.
    fn is_measured_again(&self) {
        let runtime = self.start();
        assert_eq!(runtime.context_of(CHAT), None);
        let (found, loaded) = self.loads_of(|| fit(&runtime));
        assert!(found.is_ok() && loaded > 1, "{found:?} after {loaded}");
        // And what it found is kept again.
        assert_eq!(self.start().context_of(CHAT), found.ok());
    }
}

#[test]
fn a_second_start_knows_the_size_and_loads_once() {
    let (pc, found) = Pc::measured(50_000);
    assert_eq!(found, 49_152);
    let runtime = pc.start();

    // Before any load: a long message is not refused.
    let chosen = chosen::for_chat(&runtime, Some(CHAT)).unwrap();
    assert!(chosen.measured);
    assert_eq!(chosen.max_message, 49_152);
    let (again, loaded) = pc.loads_of(|| fit(&runtime));
    assert_eq!((again, loaded), (Ok(49_152), 1));

    // And the warm-up of a start that nobody asked anything does the same.
    let (warmed, loaded) = pc.loads_of(|| pc.start().warm_up(&[], None, LEAST));
    assert_eq!((warmed, loaded), (Ok(()), 1));
}

#[test]
fn only_names_numbers_and_a_hash_are_kept_in_a_private_file() {
    use std::os::unix::fs::PermissionsExt;
    let (pc, _) = Pc::measured(u32::MAX);
    let mode = fs::metadata(pc.file()).unwrap().permissions().mode();
    assert_eq!(mode & 0o7777, 0o600);
    let kept: Value = serde_json::from_str(&fs::read_to_string(pc.file()).unwrap()).unwrap();
    let entry = kept["models"][CHAT].as_object().unwrap();
    let fields: Vec<&str> = entry.keys().map(String::as_str).collect();
    let numbers = ["by_room", "context", "last"];
    assert_eq!(fields, [&numbers[..], &["made_for", "smallest"]].concat());
    assert_eq!(entry["made_for"].as_str().unwrap().len(), 64);
}

#[test]
fn a_model_pulled_again_is_measured_again() {
    let (pc, _) = Pc::measured(u32::MAX);
    pc.stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] =
        json!({"digest": "sha256:newer"});
    pc.is_measured_again();
}

#[test]
fn an_ollama_that_names_no_digest_is_trusted_with_nothing() {
    let pc = Pc::new();
    pc.stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"digest": ""});
    fit(&pc.start()).unwrap();
    assert_eq!(pc.start().context_of(CHAT), None);
}

#[test]
fn another_card_or_card_memory_is_measured_again() {
    for (device, memory) in [("0x744c", 8 * GIB), ("0x73bf", 16 * GIB)] {
        let (pc, _) = Pc::measured(u32::MAX);
        pc.card("0x1002", device, memory);
        pc.is_measured_again();
    }
}

#[test]
fn an_nvidia_card_with_other_memory_is_measured_again() {
    let mut pc = Pc::new();
    pc.card("0x10de", "0x2803", 0);
    pc.nvidia_says = "RTX 4060 Ti, 8188 MiB";
    let found = fit(&pc.start()).unwrap();
    assert_eq!(pc.start().context_of(CHAT), Some(found));
    pc.nvidia_says = "RTX 4060 Ti, 16380 MiB";
    pc.is_measured_again();
}

#[test]
fn another_ollama_version_is_measured_again() {
    let (pc, _) = Pc::measured(u32::MAX);
    pc.stand.card.lock().unwrap().version = Some("0.41.0");
    pc.is_measured_again();
}

#[test]
fn another_setting_is_measured_again() {
    let (mut pc, _) = Pc::measured(u32::MAX);
    pc.env = vec![("OLLAMA_KV_CACHE_TYPE", "q8_0")];
    pc.is_measured_again();
    // One that changes nothing on the card is not looked at.
    pc.env.push(("OLLAMA_KEEP_ALIVE", "1h"));
    assert!(pc.start().context_of(CHAT).is_some());
}

#[test]
fn a_kept_size_that_lands_partly_off_the_card_is_measured_again() {
    let (pc, _) = Pc::measured(u32::MAX);
    set_card(&pc.stand, 40_000);
    let runtime = pc.start();

    assert_eq!(fit(&runtime), Ok(36_864));

    assert_eq!(pc.start().context_of(CHAT), Some(36_864));
}

#[test]
fn a_kept_size_that_fails_to_load_is_measured_again_or_forgotten() {
    let (pc, _) = Pc::measured(u32::MAX);
    pc.stand.card.lock().unwrap().loads = 40_000;
    assert_eq!(fit(&pc.start()), Ok(36_864));
    assert_eq!(pc.start().context_of(CHAT), Some(36_864));

    pc.stand.card.lock().unwrap().loads = 8_000;
    refusal(fit(&pc.start()));
    assert_eq!(pc.start().context_of(CHAT), None);
}

#[test]
fn a_size_that_turns_slow_is_no_longer_kept() {
    let (pc, _) = Pc::measured(u32::MAX);
    set_card(&pc.stand, 8_000);
    assert_eq!(fit(&pc.start()), Ok(LEAST));
    assert_eq!(pc.start().context_of(CHAT), None);
}

#[test]
fn a_kept_size_is_checked_against_the_free_memory_as_one_of_this_run() {
    // 131,072 tokens took 4 GiB beside the files: now there is less than that.
    let (pc, _) = Pc::measured(u32::MAX);
    testing::set_free_memory(&pc.meminfo, 10 * GIB);
    let runtime = pc.start();

    let found = fit(&runtime).unwrap();

    assert!(found < MOST, "{found}");
    assert!(!asked(&pc.stand)[4..].contains(&u64::from(MOST)));
    // Too little for the least by what it took then, though the files would fit.
    testing::set_free_memory(&pc.meminfo, 8 * GIB);
    refusal(fit(&pc.start()));
    // A memory refusal says nothing about the size.
    assert_eq!(pc.start().context_of(CHAT), Some(found));
}

#[test]
fn a_kept_size_the_card_set_is_looked_at_only_after_an_hour_of_the_run() {
    let (pc, _) = Pc::measured(50_000);
    set_card(&pc.stand, u32::MAX);
    // However long ago it was kept, a start loads it once and looks no further.
    let runtime = pc.start();
    let (found, loaded) = pc.loads_of(|| fit(&runtime));
    assert_eq!((found, loaded), (Ok(49_152), 1));

    later(&runtime, AN_HOUR);
    unload_all(&pc.stand);

    assert_eq!(fit(&runtime), Ok(MOST));
}

#[test]
fn a_broken_or_older_file_counts_as_none() {
    let (pc, _) = Pc::measured(u32::MAX);
    let good = fs::read_to_string(pc.file()).unwrap();
    let mut older: Value = serde_json::from_str(&good).unwrap();
    older["format"] = json!(0);
    let mut cut: Value = serde_json::from_str(&good).unwrap();
    cut["models"][CHAT].as_object_mut().unwrap().remove("last");
    for broken in ["", "not json", "[]", &older.to_string(), &cut.to_string()] {
        fs::write(pc.file(), broken).unwrap();
        assert_eq!(pc.start().context_of(CHAT), None, "{broken}");
    }
    pc.is_measured_again();
}

#[test]
fn a_link_in_the_files_place_is_neither_read_nor_written_through() {
    let (pc, _) = Pc::measured(u32::MAX);
    let elsewhere = testing::temp_file("elsewhere");
    fs::rename(pc.file(), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, pc.file()).unwrap();
    let before = fs::read_to_string(&elsewhere).unwrap();
    set_card(&pc.stand, 40_000);
    let runtime = pc.start();
    assert_eq!(runtime.context_of(CHAT), None);
    // The chat goes on although nothing can be kept.
    assert_eq!(fit(&runtime), Ok(36_864));
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), before);
}

/// A PC that measured the model alone, and then gets a second one.
fn paired(shared: u32) -> (Pc, u32) {
    let (mut pc, alone) = Pc::measured(shared);
    pc.stand
        .catalog
        .lock()
        .unwrap()
        .insert(OTHER.into(), model(MOST));
    pc.stand.card.lock().unwrap().shared = shared;
    pc.second = Some(OTHER);
    (pc, alone)
}

#[test]
fn the_size_beside_a_second_model_never_replaces_the_one_kept() {
    let (mut pc, alone) = paired(80_000);
    let before = fs::read(pc.file()).unwrap();
    let runtime = pc.start();
    let beside = fit(&runtime).unwrap();
    assert!(beside < alone, "{beside} of {alone}");
    // This run goes by what the model has now, and the file by what it has alone.
    assert_eq!(runtime.context_of(CHAT), Some(beside));
    assert_eq!(fs::read(pc.file()).unwrap(), before);
    pc.second = None;
    let runtime = pc.start();
    assert_eq!(runtime.context_of(CHAT), Some(alone));
    assert_eq!(pc.loads_of(|| fit(&runtime)), (Ok(alone), 1));
}

#[test]
fn a_pair_is_checked_against_the_free_memory_by_what_was_measured_before() {
    let (pc, _) = paired(80_000);
    let loads_of_chat = || {
        let generated = posted(&pc.stand, "/api/generate").into_iter();
        let loads = generated.filter(|body| body["keep_alive"] == "5m");
        loads
            .filter(|body| body["model"] == entry_name(CHAT))
            .count()
    };
    let before = loads_of_chat();
    // The files would fit, but not what the least took beyond them.
    testing::set_free_memory(&pc.meminfo, 8 * GIB);
    refusal(fit(&pc.start()));
    assert_eq!(loads_of_chat(), before);
}
