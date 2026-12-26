//! The empty list of models, with Rook's own `ollama serve` as a stand-in
//! child and a made-up system under a temporary root.

use std::fs;
use std::os::unix::fs::symlink;

use super::*;
use crate::runtime::Config;
use crate::runtime::locality::Endpoint;
use crate::runtime::ollama::DEFAULT_PORT;
use crate::runtime::testing::{self, fake_program, free_port};

/// What a chat without a pin is told where Rook's Ollama lists no model and
/// `system` has these files and folders.
fn told(files: &[&str], folders: &[&str]) -> String {
    let root = testing::temp_file("root");
    fs::create_dir_all(&root).unwrap();
    for file in files {
        fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        fs::write(root.join(file), "").unwrap();
    }
    for folder in folders {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    told_under(root)
}

fn told_under(root: std::path::PathBuf) -> String {
    crate::test_wall::require();
    let addr = free_port();
    let mut program = fake_program(addr, None, false);
    program.env.push(("ROOK_FAKE_OLLAMA".into(), "1".into()));
    let mut config = Config::from_env();
    config.ollama = Endpoint::parse(&addr.to_string(), DEFAULT_PORT);
    config.ollama_program = program;
    config.data = None;
    config.machine = testing::machine();
    config.machine.root = root;
    let runtime = Runtime::new(config);
    runtime.start_ollama().unwrap();
    let told = runtime.choose_model(&[]).unwrap_err().to_string();
    runtime.stop_all();
    told
}

#[test]
fn a_system_service_is_named_with_the_command_that_starts_it() {
    for unit in UNITS {
        let told = told(&[unit], &["var/lib/ollama"]);
        assert!(
            told.contains("`sudo systemctl start ollama.service`")
                && told.contains("`ollama pull <model>`"),
            "{unit}: {told}"
        );
    }
}

#[test]
fn a_store_without_its_service_offers_no_command_to_start_one() {
    for store in STORES {
        let told = told(&[], &[store]);
        assert!(told.contains("folder of a system Ollama"), "{told}");
        assert!(!told.contains("systemctl"), "{told}");
    }
}

#[test]
fn without_a_system_ollama_only_a_pull_is_offered() {
    let told = told(&[], &[]);
    assert!(told.contains("`ollama pull <model>`"), "{told}");
    assert!(!told.contains("system"), "{told}");
}

#[test]
fn a_masked_service_is_not_one_to_start() {
    let root = testing::temp_file("root");
    let etc = root.join(UNITS[0]);
    fs::create_dir_all(etc.parent().unwrap()).unwrap();
    symlink("/dev/null", etc).unwrap();
    let below = root.join(UNITS[2]);
    fs::create_dir_all(below.parent().unwrap()).unwrap();
    fs::write(below, "").unwrap();
    let told = told_under(root);
    assert!(!told.contains("systemctl"), "{told}");
}

#[test]
fn an_ollama_that_rook_did_not_start_keeps_the_plain_answer() {
    let stand = testing::ollama(Default::default(), &[], false);
    let root = testing::temp_file("root");
    fs::create_dir_all(root.join(STORES[0])).unwrap();
    let mut config = Config::from_env();
    config.ollama = Endpoint::parse(&stand.fake.addr.to_string(), DEFAULT_PORT);
    config.data = None;
    config.machine = testing::machine();
    config.machine.root = root;
    let told = Runtime::new(config).choose_model(&[]).unwrap_err();
    assert!(!told.to_string().contains("system"), "{told}");
}

/// Models that are there but can't chat are not hidden in another store.
#[test]
fn a_list_with_a_model_in_it_is_not_called_empty() {
    let embed = serde_json::json!({
        "show": {"details": {"format": "gguf"}, "capabilities": ["embedding"]},
    });
    let catalog = [("embed:1".to_string(), embed)].into();
    let stand = testing::ollama(catalog, &[], false);
    let mut config = Config::from_env();
    config.ollama = Endpoint::parse(&stand.fake.addr.to_string(), DEFAULT_PORT);
    let runtime = Runtime::new(config);
    assert_eq!(runtime.ollama.has_no_model(), Ok(false));
}

#[test]
fn rooks_own_ollama_keeps_the_owners_model_folder() {
    let config = Config::from_env();
    let child = config.ollama_child().unwrap();
    // It gets Rook's environment, with `OLLAMA_MODELS` where the owner set it.
    assert!(!child.clear_env);
    let names = child.env.iter().map(|(name, _)| name.to_str().unwrap());
    assert_eq!(names.collect::<Vec<_>>(), ["OLLAMA_HOST"]);
}
