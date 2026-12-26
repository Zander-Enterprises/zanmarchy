//! Stand-in programs only, apart from the checkout's own command, which runs
//! against a made-up HOME.

use std::fs;
use std::time::Instant;

use serde_json::{Value, json};

use super::*;
use crate::instance::tests::Scratch;
use crate::test_program;

/// An executable named `zanmarchy` with this Bash body.
fn program(scratch: &Scratch, body: &str) -> PathBuf {
    let file = scratch.root.join("zanmarchy");
    test_program::write(&file, &format!("#!/bin/bash\n{body}\n"));
    file
}

fn answer<Data: Report + Serialize>(body: &str) -> Value {
    let scratch = Scratch::new();
    let file = program(&scratch, body);
    serde_json::to_value(ask::<Data>(Some(&file), LIMIT)).unwrap()
}

/// The reason of an answer that must be a failure.
fn why(body: &str) -> String {
    let answer = answer::<Models>(body);
    assert_eq!(answer["kind"], "failed", "{answer}");
    answer["why"].as_str().unwrap().to_string()
}

fn prints(envelope: &Value) -> String {
    format!("cat <<'END'\n{envelope}\nEND")
}

/// The checkout's command with nothing of the owner's: every place it reads is
/// in `scratch`, and `pacman` and `systemctl` are stand-ins.
fn real_command(scratch: &Scratch) -> PathBuf {
    let home = scratch.root.join("home");
    let tools = home.join("bin");
    fs::create_dir_all(&tools).unwrap();
    test_program::write(&tools.join("pacman"), "#!/bin/bash\necho firefox\n");
    test_program::write(&tools.join("systemctl"), "#!/bin/bash\nexit 1\n");
    test_program::write(&tools.join("nvidia-smi"), "#!/bin/bash\nexit 1\n");
    fs::write(home.join("memory"), "MemTotal: 31457280 kB\n").unwrap();
    // Without it the profile would follow the PC the tests run on.
    fs::create_dir_all(home.join(".config/zanmarchy")).unwrap();
    fs::write(home.join(".config/zanmarchy/profile"), "laptop\n").unwrap();
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let (home, checkout) = (home.display(), checkout.display());
    program(
        scratch,
        &format!(
            "exec env -i HOME='{home}' PATH='{home}/bin:/usr/bin' ZANMARCHY_REPO='{checkout}' \
             OLLAMA_MODELS='{home}/ollama' COMFYUI_MODELS='{home}/images' \
             ZANMARCHY_SYSFS='{home}/sys' ZANMARCHY_MEMINFO='{home}/memory' \
             ZANMARCHY_GPU_MIB=6144 '{checkout}/bin/zanmarchy' \"$@\""
        ),
    )
}

#[test]
fn the_model_report_of_the_real_command_is_read() {
    let scratch = Scratch::new();
    let file = real_command(&scratch);
    let answer = serde_json::to_value(ask::<Models>(Some(&file), LIMIT)).unwrap();
    assert_eq!(answer["kind"], "report", "{answer}");
    assert_eq!(answer["problems"], json!([]));
    let first = &answer["data"]["models"][0];
    assert_eq!(first["name"], "Qwen3.5 4B");
    assert_eq!(first["runner"], "ollama");
    assert_eq!(first["state"], "missing");
    assert_eq!(first["fit"], "fits");
}

#[test]
fn only_the_status_report_is_ever_asked_for() {
    let scratch = Scratch::new();
    let said = scratch.root.join("said");
    let file = program(&scratch, &format!("echo \"$@\" >>'{}'", said.display()));
    ask::<Models>(Some(&file), LIMIT);
    assert_eq!(fs::read_to_string(said).unwrap(), "models status --json\n");
}

#[test]
fn the_app_plan_of_the_real_command_is_read() {
    let scratch = Scratch::new();
    let file = real_command(&scratch);
    let answer = serde_json::to_value(ask::<Apps>(Some(&file), LIMIT)).unwrap();
    assert_eq!(answer["kind"], "report", "{answer}");
    assert_eq!(answer["data"]["profile"], "laptop");
    let apps = answer["data"]["apps"].as_array().unwrap();
    let row = |package: &str| apps.iter().find(|app| app["package"] == package).unwrap();
    assert_eq!(
        *row("firefox"),
        json!({ "package": "firefox", "class": "user", "status": "present", "reason": null })
    );
    assert_eq!(row("git")["class"], "system");
    assert_eq!(row("git")["status"], "missing");
    assert_eq!(row("notion")["status"], "excluded");
    assert_eq!(row("notion")["reason"], "Optional by owner choice");
}

#[test]
fn only_the_plan_is_ever_asked_for_the_apps() {
    let scratch = Scratch::new();
    let said = scratch.root.join("said");
    let file = program(&scratch, &format!("echo \"$@\" >>'{}'", said.display()));
    ask::<Apps>(Some(&file), LIMIT);
    assert_eq!(fs::read_to_string(said).unwrap(), "apps plan --json\n");
}

#[test]
fn an_app_the_page_could_not_place_is_not_dropped_silently() {
    let row = |class: &str, status: &str| {
        prints(&json!({
            "schema_version": 1, "command": "apps", "ok": true, "errors": [],
            "data": { "profile": "laptop", "apps": [
                { "package": "one", "class": class, "status": status, "reason": null },
            ] },
        }))
    };
    assert_eq!(answer::<Apps>(&row("user", "present"))["kind"], "report");
    assert_eq!(answer::<Apps>(&row("other", "present"))["kind"], "failed");
    assert_eq!(answer::<Apps>(&row("user", "broken"))["kind"], "failed");
}

#[test]
fn a_failed_check_keeps_the_rows_and_says_what_failed() {
    let envelope = json!({
        "schema_version": 1, "command": "models", "ok": false,
        "data": { "models": [{
            "name": "Small", "purpose": "chat", "runner": "ollama",
            "download_gib": 2, "memory_gib": 4, "fit": "fits", "state": "damaged",
        }] },
        "errors": [{ "id": "models", "message": "model check failed" }],
    });
    let answer = answer::<Models>(&format!("{}\nexit 1", prints(&envelope)));
    assert_eq!(answer["kind"], "report", "{answer}");
    assert_eq!(answer["data"]["models"][0]["state"], "damaged");
    assert_eq!(answer["problems"][0]["message"], "model check failed");
}

#[test]
fn another_schema_version_is_named_and_its_data_is_not_used() {
    let envelope = json!({ "schema_version": 2, "rows": 3 });
    let answer = answer::<Models>(&prints(&envelope));
    assert_eq!(answer, json!({ "kind": "unknown_schema", "version": 2 }));
}

#[test]
fn output_that_is_not_the_asked_report_is_a_failure() {
    let good = json!({
        "schema_version": 1, "command": "models", "ok": true,
        "data": { "models": [] }, "errors": [],
    });
    assert_eq!(answer::<Models>(&prints(&good))["kind"], "report");

    let changed = |key: &str, value: Value| {
        let mut envelope = good.clone();
        envelope[key] = value;
        prints(&envelope)
    };
    for body in [
        "echo 'not json'".to_string(),
        "echo '{\"schema_version\":1'".to_string(),
        "echo '{}'".to_string(),
        "true".to_string(),
        changed("schema_version", json!("1")),
        changed("command", json!("apps")),
        changed("data", json!({ "models": [{ "name": "half" }] })),
        changed("data", json!(null)),
    ] {
        assert_eq!(
            why(&body),
            "zanmarchy gave no report Rook can read",
            "{body}"
        );
    }
    // It says all is well and ends badly.
    let lied = why(&format!("{}\nexit 1", prints(&good)));
    assert!(lied.starts_with("zanmarchy gave no report"), "{lied}");
}

#[test]
fn a_failing_command_says_why() {
    let envelope = json!({
        "schema_version": 1, "command": "models", "ok": false, "data": null,
        "errors": [{ "id": "models", "message": "no checkout found" }],
    });
    let said = why(&format!("{}\nexit 1", prints(&envelope)));
    assert_eq!(said, "no checkout found (exit status: 1)");

    let silent = why("echo boom >&2\nexit 3");
    assert_eq!(
        silent,
        "zanmarchy gave no report Rook can read (exit status: 3)"
    );
}

#[test]
fn too_much_output_is_refused() {
    let said = why("head -c 3000000 /dev/zero");
    assert_eq!(said, "zanmarchy wrote more than Rook reads");
}

#[test]
fn a_command_that_hangs_is_stopped() {
    let scratch = Scratch::new();
    let file = program(&scratch, "sleep 60");
    let started = Instant::now();
    let answer = ask::<Models>(Some(&file), Duration::from_secs(1));
    assert!(started.elapsed() < Duration::from_secs(10));
    let Answer::Failed { why } = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(why, "zanmarchy did not answer within 1 seconds");
}

#[test]
fn no_command_is_its_own_answer() {
    let answer = ask::<Models>(None, LIMIT);
    assert!(matches!(answer, Answer::Missing), "{answer:?}");
}

#[test]
fn zanmarchy_is_found_on_path_and_else_where_it_is_installed() {
    let scratch = Scratch::new();
    let folder = |name: &str| {
        let folder = scratch.root.join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    };
    let (empty, listed, plain) = (folder("empty"), folder("listed"), folder("plain"));
    let installed = folder("home/.local/bin");
    let home = Some(scratch.root.join("home").into_os_string());
    let path = |folders: &[&Path]| Some(std::env::join_paths(folders).unwrap());

    assert_eq!(find(path(&[&empty]), home.clone()), None);
    test_program::write(&installed.join("zanmarchy"), "#!/bin/sh\n");
    fs::write(plain.join("zanmarchy"), "not executable").unwrap();
    assert_eq!(
        find(path(&[&empty, &plain]), home.clone()),
        Some(installed.join("zanmarchy"))
    );
    test_program::write(&listed.join("zanmarchy"), "#!/bin/sh\n");
    assert_eq!(
        find(path(&[&empty, &listed]), home.clone()),
        Some(listed.join("zanmarchy"))
    );
    assert_eq!(find(None, None), None);
    // Cargo runs tests in the crate's folder, which has `src`.
    assert_eq!(find(Some("".into()), Some(".".into())), None);
}
