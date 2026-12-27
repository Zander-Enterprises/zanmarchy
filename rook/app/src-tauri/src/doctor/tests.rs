//! The Doctor backend: one line per program, each check on its own, and never
//! the words a program printed.

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::*;
use crate::git::run::Git;
use crate::git::run::Version;

/// A private folder for one test.
fn scratch(name: &str) -> PathBuf {
    let root = crate::runtime::testing::temp_file(name);
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// A `git` with a made-up HOME, so these tests never read the owner's.
fn git_with(home: &Path) -> Git {
    let env: Vec<(OsString, OsString)> = vec![
        ("HOME".into(), home.as_os_str().to_os_string()),
        (
            "XDG_CONFIG_HOME".into(),
            home.join(".config").into_os_string(),
        ),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
    ];
    Git::with_env("git", env).unwrap()
}

fn serialized(program: Program, state: CheckState) -> String {
    serde_json::to_string(&Check { program, state }).unwrap()
}

/// The page looks each program up by this name, and breaks on one it lacks.
#[test]
fn every_program_is_sent_under_a_name_the_page_knows() {
    let page = include_str!("../../../src/lib/doctor/protocol.ts");
    for program in [
        Program::Ollama,
        Program::OpenCode,
        Program::ComfyUi,
        Program::Git,
        Program::Gh,
        Program::ForgejoApi,
        Program::Claude,
        Program::Codex,
        Program::ClamAv,
    ] {
        let name = serde_json::to_string(&program).unwrap();
        assert!(page.contains(&format!("| {name}")), "{name}");
    }
}

/// Every check is spawned before the first one is waited for.
#[test]
fn all_checks_start_at_the_same_time() {
    let started = Arc::new(AtomicUsize::new(0));
    let waited = |program: Program| {
        let seen = Arc::clone(&started);
        one(program, Duration::from_millis(500), move || {
            seen.fetch_add(1, Ordering::SeqCst);
            let until = Instant::now() + Duration::from_millis(200);
            while seen.load(Ordering::SeqCst) < 2 && Instant::now() < until {
                std::thread::yield_now();
            }
            if seen.load(Ordering::SeqCst) >= 2 {
                CheckState::Installed
            } else {
                CheckState::Failed
            }
        })
    };
    let states: Vec<CheckState> = run_jobs(vec![waited(Program::Claude), waited(Program::Codex)])
        .into_iter()
        .map(|check| check.state)
        .collect();
    assert_eq!(states, [CheckState::Installed, CheckState::Installed]);
}

/// A check that hangs becomes its own line and holds up the others no longer
/// than its own limit.
#[test]
fn a_hanging_check_holds_up_nothing() {
    let began = Instant::now();
    let states: Vec<CheckState> = run_jobs(vec![
        one(Program::Claude, Duration::from_millis(50), || {
            std::thread::sleep(Duration::from_secs(1));
            CheckState::Installed
        }),
        one(Program::Codex, Duration::from_millis(500), || {
            CheckState::Installed
        }),
        group(
            vec![Program::ClamAv],
            Duration::from_millis(500),
            || Err(()),
        ),
    ])
    .into_iter()
    .map(|check| check.state)
    .collect();
    assert!(
        began.elapsed() < Duration::from_millis(500),
        "the hanging check held the others up"
    );
    assert_eq!(
        states,
        [
            CheckState::TimedOut,
            CheckState::Installed,
            CheckState::Failed
        ]
    );
}

/// Git's identity state is only set or not set, and never the values.
#[test]
fn git_identity_is_only_set_or_not_set() {
    let root = scratch("doctor-identity");
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let folder = root.join("folder");
    std::fs::create_dir_all(&folder).unwrap();
    let config = home.join(".gitconfig");

    std::fs::write(
        &config,
        "[user]\n\tname = Secret Name\n\temail = secret@example.invalid\n",
    )
    .unwrap();
    let git = git_with(&home);
    assert!(matches!(
        installed_state(&git, &folder),
        CheckState::GitInstalled {
            name_set: true,
            email_set: true,
            ..
        }
    ));

    std::fs::write(&config, "[user]\n\tname = Secret Name\n").unwrap();
    let state = installed_state(&git, &folder);
    assert!(matches!(
        &state,
        CheckState::GitInstalled {
            name_set: true,
            email_set: false,
            ..
        }
    ));
    assert!(!serialized(Program::Git, state).contains("Secret Name"));

    std::fs::write(&config, "[init]\n\tdefaultBranch = main\n").unwrap();
    assert!(matches!(
        installed_state(&git, &folder),
        CheckState::GitInstalled {
            name_set: false,
            email_set: false,
            ..
        }
    ));
}

/// A program on the search path is only looked at, never run.
#[test]
fn a_program_is_found_without_running_it() {
    let root = scratch("doctor-path");
    let marker = root.join("ran");
    crate::test_program::write(
        &root.join("claude"),
        &format!("#!/bin/sh\necho ran > {}\n", marker.display()),
    );
    assert!(executable_on_path("claude", root.as_os_str()));
    assert!(!marker.exists(), "the program was run");

    let codex = root.join("codex");
    std::fs::write(&codex, "not executable").unwrap();
    std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!executable_on_path("codex", root.as_os_str()));
}

/// Every state the Git part works out has a Doctor state of its own.
#[test]
fn every_git_trouble_has_its_own_state() {
    let table = [
        (Trouble::NotAsked, CheckState::NotAsked),
        (Trouble::NotInstalled, CheckState::NotInstalled),
        (Trouble::NotSetUp, CheckState::NotSetUp),
        (Trouble::NotSignedIn, CheckState::NotSignedIn),
        (Trouble::NoAnswer, CheckState::NoAnswer),
        (Trouble::BadAnswer, CheckState::BadAnswer),
        (Trouble::Stopped, CheckState::Stopped),
        (Trouble::NotSaved, CheckState::NotSaved),
    ];
    for (trouble, expected) in table {
        assert_eq!(trouble_state(trouble), expected, "{trouble:?}");
    }
}

/// The host lines are what the Git part knows; before it has asked, nothing.
#[test]
fn host_states_come_from_what_the_git_part_knows() {
    let root = scratch("doctor-host");
    let rule = Rule::open(root.join("data/git.json"));
    assert_eq!(rule_state(&rule), CheckState::NotAsked);

    assert_eq!(github_state(None), CheckState::NotAsked);
    assert_eq!(github_state(Some(Ok(()))), CheckState::Ready);
    assert_eq!(
        github_state(Some(Err(Trouble::NotSignedIn))),
        CheckState::NotSignedIn
    );
}

/// What a program printed or an endpoint held stays out of every line.
#[test]
fn program_words_never_reach_a_line() {
    let error = Check {
        program: Program::Ollama,
        state: runtime_state(Service::Error {
            message: "SECRET-TOKEN".into(),
        }),
    };
    assert_eq!(error.state, CheckState::RuntimeError);
    assert!(
        !serde_json::to_string(&error)
            .unwrap()
            .contains("SECRET-TOKEN")
    );

    let elsewhere = Check {
        program: Program::ComfyUi,
        state: runtime_state(Service::LeavesMachine {
            endpoint: "secret.example.invalid".into(),
        }),
    };
    assert!(
        !serde_json::to_string(&elsewhere)
            .unwrap()
            .contains("secret.example.invalid")
    );

    let failed = Check {
        program: Program::Git,
        state: git_error_state(&GitError::Failed {
            code: Some(1),
            message: "SECRET-TOKEN".into(),
        }),
    };
    assert_eq!(failed.state, CheckState::Failed);
    assert!(
        !serde_json::to_string(&failed)
            .unwrap()
            .contains("SECRET-TOKEN")
    );

    let root = scratch("doctor-loud");
    let loud = root.join("loud");
    crate::test_program::write(&loud, "#!/bin/sh\necho SECRET-TOKEN >&2; exit 1\n");
    let error = Git::with_env(loud, Vec::new()).unwrap_err();
    let state = git_error_state(&error);
    assert_eq!(state, CheckState::Failed);
    assert!(!serialized(Program::Git, state).contains("SECRET-TOKEN"));
}

/// Git's own errors become the states the page knows.
#[test]
fn a_missing_or_old_git_is_named() {
    assert_eq!(git_error_state(&GitError::Missing), CheckState::GitMissing);
    assert_eq!(
        git_error_state(&GitError::TooOld(Version(2, 0, 0))),
        CheckState::GitTooOld {
            version: "2.0.0".into()
        }
    );
    assert_eq!(
        git_error_state(&GitError::Failed {
            code: None,
            message: "why".into()
        }),
        CheckState::Failed
    );
}
