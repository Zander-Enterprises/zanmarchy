//! The sandbox the stand-in OpenCode is started in: what it reaches from
//! inside, one server for each conversation, and the starts that fail.

use std::cell::Cell;

use super::*;

/// What the "probe" stand-in can do from inside its sandbox, each by name.
pub(super) fn tries(env: &BTreeMap<String, String>) -> Value {
    let home = Path::new(&env["HOME"]);
    let own = Path::new(&env["XDG_CONFIG_HOME"]).parent().unwrap();
    let config = own.join(CONFIG_DIR).join(CONFIG_FILE);
    json!({
        "read the chat's folder": fs::read(home.join("project/note.txt")).is_ok(),
        "write its own folder": fs::write(own.join("data/made"), "").is_ok(),
        "write the chat's folder": fs::write(home.join("project/made"), "").is_ok(),
        "read a key": fs::read(home.join(".ssh/id_ed25519")).is_ok(),
        "read Rook's chats": fs::read(home.join(".local/share/rook/chat.db")).is_ok(),
        // Outside a sandbox a file's owner can make it writable again.
        "change its config": fs::set_permissions(&config, Permissions::from_mode(0o600)).is_ok(),
        "remove the mark": fs::remove_file(own.join("rook-launch")).is_ok(),
        "reach another port": TcpStream::connect(&env["ROOK_FAKE_OTHER"]).is_ok(),
        "listen on another port": TcpListener::bind("127.66.255.1:4097").is_ok(),
    })
}

#[test]
fn opencode_reaches_its_chats_folder_and_nothing_else_of_the_owners() {
    crate::test_wall::require();
    // Only a program that is not held to Ollama's port reaches this one.
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = OsString::from(other.local_addr().unwrap().to_string());
    let bench = Bench::with("probe", |config| {
        let env = &mut config.opencode.env;
        env.push(("ROOK_FAKE_OTHER".into(), addr));
    });
    for file in [
        "project/note.txt",
        ".ssh/id_ed25519",
        ".local/share/rook/chat.db",
    ] {
        let file = bench.home.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "made up").unwrap();
    }
    fs::set_permissions(&bench.data, Permissions::from_mode(0o700)).unwrap();

    assert!(bench.opencode(CHAT, CONTEXT).is_ok());
    assert_eq!(
        bench.launches()[0]["could"],
        json!({
            "read the chat's folder": true,
            "write its own folder": true,
            "write the chat's folder": false,
            "read a key": false,
            "read Rook's chats": false,
            "change its config": false,
            "remove the mark": false,
            "reach another port": false,
            "listen on another port": false,
        })
    );
}

#[test]
fn a_folder_the_sandbox_refuses_gets_no_opencode() {
    crate::test_wall::require();
    let bench = Bench::new("");
    // More entries beside a private file than `bwrap` takes arguments for.
    let folder = bench.home.join("project/many");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join(".netrc"), "").unwrap();
    for n in 0..3000 {
        fs::write(folder.join(n.to_string()), "").unwrap();
    }
    // Asked twice: there is no second way to start it.
    for _ in 0..2 {
        let error = bench.error(CHAT);
        // The reason as it is, with nothing stacked before it.
        assert!(
            matches!(&error, RuntimeError::Refused(m)
                if m.to_string().starts_with("a sandbox for")
                    && m.to_string().contains("8900 arguments")),
            "{error:?}"
        );
        assert!(!bench.is_running());
    }
    assert!(bench.launches().is_empty());
    // No launch folder is left of them.
    assert!(names_in(&bench.data.join("opencode")).is_empty());
}

#[test]
fn the_look_through_a_folder_holds_no_turn() {
    crate::test_wall::require();
    let bench = Bench::new("");
    fs::write(bench.home.join("project/note.txt"), "").unwrap();
    let start = bench.chat_in("project");
    let folders = bench.data.join("opencode");
    let free_then = Cell::new(None);
    let ended = || {
        // A launch folder is there once the start is being prepared. Only the
        // first question after that counts: the turn is free later anyway, as
        // Rook waits to take it again.
        if free_then.get().is_none()
            && folders
                .read_dir()
                .is_ok_and(|mut found| found.next().is_some())
        {
            free_then.set(Some(bench.runtime.free_turn().is_some()));
        }
        false
    };
    let answer = bench.runtime.opencode_unless(CHAT, CONTEXT, &start, &ended);
    assert!(answer.is_ok());
    assert_eq!(
        free_then.get(),
        Some(true),
        "others waited for the GPU meanwhile"
    );
}

#[test]
fn a_start_stopped_while_it_is_prepared_leaves_all_as_it_was() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let first = bench.opencode(CHAT, CONTEXT).ok().unwrap().launch().clone();
    fs::create_dir(bench.home.join("other")).unwrap();
    let other = bench.chat_in("other");
    let folders = bench.data.join("opencode");
    // Stopped as soon as the second launch folder is there.
    let ended = || names_in(&folders).len() > 1;
    let answer = bench
        .runtime
        .opencode_unless(CHAT, CONTEXT, &other, &ended)
        .map(drop);
    assert_eq!(answer, Err(RuntimeError::TurnNotWanted));
    // No folder of it is left, and the other chat's OpenCode runs on.
    assert_eq!(names_in(&folders).len(), 1);
    assert_eq!(bench.launches().len(), 1);
    assert!(bench.runtime.opencode_runs(&first).is_ok());
}

#[test]
fn a_start_that_never_answers_ends_after_a_limit() {
    crate::test_wall::require();
    let bench = Bench::with("hangs", |config| {
        config.opencode.ready_within = Duration::from_secs(2);
    });
    let error = bench.error(CHAT);
    assert!(
        matches!(&error, RuntimeError::Start(m) if m.contains("did not answer in time")),
        "{error:?}"
    );
    assert_eq!(bench.launches().len(), 1);
    assert!(!bench.is_running());
}

#[test]
fn a_sandbox_that_refuses_from_inside_says_what_to_do() {
    crate::test_wall::require();
    let bench = Bench::new("refuses");
    let error = bench.error(CHAT);
    let RuntimeError::Refused(said) = &error else {
        panic!("{error:?}");
    };
    let said = said.to_string();
    for wanted in ["Send the message again", "report this line", "x is there"] {
        assert!(said.contains(wanted), "{said}");
    }
    // Moving a private folder would take it out of the deny list.
    assert!(!said.contains("move"), "{said}");
    assert!(!bench.is_running());
}

#[test]
fn a_stop_reaches_the_look_through_the_folder() {
    crate::test_wall::require();
    let bench = Bench::new("");
    fs::write(bench.home.join("project/note.txt"), "").unwrap();
    let start = bench.chat_in("project");
    let asked = Cell::new(0);
    // Says "stop" once, at the first question after the launch folder is
    // there, which the look inside the sandbox asks.
    let ended = || {
        if bench.launch_folders() == 0 {
            return false;
        }
        asked.set(asked.get() + 1);
        asked.get() == 1
    };
    let answer = bench.runtime.opencode_unless(CHAT, CONTEXT, &start, &ended);
    let answer = answer.map(drop);
    assert!(
        matches!(&answer, Err(RuntimeError::Refused(m)) if m.to_string().contains("was stopped")),
        "{answer:?}"
    );
    assert!(bench.launches().is_empty());
}

/// Starts a chat in `folder` while the one in the project, which asked first,
/// is being prepared. Returns how the first one ends.
fn two_at_once(bench: &Bench, folder: &str) -> Result<(), RuntimeError> {
    let first = bench.chat_in("project");
    let later = bench.chat_in(folder);
    let started = Cell::new(false);
    let ended = || {
        if !started.get() && bench.launch_folders() > 0 {
            started.set(true);
            assert!(bench.runtime.opencode(CHAT, CONTEXT, &later).is_ok());
        }
        false
    };
    let answer = bench.runtime.opencode_unless(CHAT, CONTEXT, &first, &ended);
    assert!(started.get());
    answer.map(drop)
}

#[test]
fn an_older_slower_start_never_replaces_a_later_chats_opencode() {
    crate::test_wall::require();
    // In the same folder too: neither conversation gets the other's server.
    for folder in ["project", "other"] {
        let bench = Bench::new("");
        fs::create_dir(bench.home.join("other")).unwrap();
        let older = two_at_once(&bench, folder);
        assert!(
            matches!(&older, Err(RuntimeError::Refused(m)) if m.to_string().contains("asked later")),
            "{folder}: {older:?}"
        );
        assert!(bench.is_running(), "{folder}");
        assert_eq!(bench.launches().len(), 1, "{folder}");
        assert_eq!(bench.launch_folders(), 1, "{folder}");
    }
}

/// Starts the chat in the project for `request`, and says whether it made a
/// launch folder to look through its folder.
fn started_as(bench: &Bench, request: u64) -> (Result<(), RuntimeError>, bool) {
    let start = bench.chat_in("project");
    let folders = bench.launch_folders();
    let looked = Cell::new(false);
    let ended = || {
        looked.set(looked.get() || bench.launch_folders() > folders);
        false
    };
    let runtime = &bench.runtime;
    let answer = runtime.opencode_for(request, CHAT, CONTEXT, &start, &ended);
    (answer.map(drop), looked.get())
}

#[test]
fn an_overtaken_request_looks_through_no_folder() {
    crate::test_wall::require();
    let bench = Bench::new("");
    fs::create_dir(bench.home.join("other")).unwrap();
    let older = bench.runtime.next_request();
    let later = bench.chat_in("other");
    assert!(bench.runtime.opencode(CHAT, CONTEXT, &later).is_ok());
    let (answer, looked) = started_as(&bench, older);
    assert!(
        matches!(&answer, Err(RuntimeError::Refused(m)) if m.to_string().contains("asked later")),
        "{answer:?}"
    );
    assert!(!looked);
}

#[test]
fn after_the_later_server_has_crashed_the_older_request_starts() {
    crate::test_wall::require();
    let bench = Bench::new("");
    fs::create_dir(bench.home.join("other")).unwrap();
    let older = bench.runtime.next_request();
    let other = bench.chat_in("other");
    let later = bench.runtime.opencode(CHAT, CONTEXT, &other).ok().unwrap();
    let pid = bench.runtime.children.pid(Name::OpenCode).unwrap();
    let launch = later.launch().clone();
    let crash = bench
        .runtime
        .send_to_server(&launch, "GET", "/crash", None, CHECK_LIMIT);
    assert!(crash.is_err());
    assert!(wait_gone(pid));
    drop(later);
    assert_eq!(started_as(&bench, older), (Ok(()), true));
    assert_eq!(bench.launches().len(), 2);
}

#[test]
fn a_follow_up_keeps_its_server_from_an_older_start() {
    crate::test_wall::require();
    let bench = Bench::new("");
    fs::create_dir(bench.home.join("other")).unwrap();
    let first = bench.opencode(CHAT, CONTEXT).ok().unwrap().launch().clone();
    let other = bench.chat_in("other");
    let asked = Cell::new(false);
    // While the other folder's start is being prepared, the conversation in the
    // server that runs sends a later message.
    let ended = || {
        if !asked.get() && bench.launch_folders() > 1 {
            asked.set(true);
            bench.runtime.opencode_asked_again(&first);
        }
        false
    };
    let older = bench.runtime.opencode_unless(CHAT, CONTEXT, &other, &ended);
    let older = older.map(drop);
    assert!(asked.get());
    assert!(
        matches!(&older, Err(RuntimeError::Refused(m)) if m.to_string().contains("asked later")),
        "{older:?}"
    );
    assert_eq!(bench.launches().len(), 1);
}

#[test]
fn another_folder_put_at_the_same_path_gets_an_opencode_of_its_own() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let first = bench.opencode(CHAT, CONTEXT).ok().unwrap();
    let launch = first.launch().clone();
    drop(first);
    let project = bench.home.join("project");
    fs::rename(&project, bench.home.join("moved")).unwrap();
    fs::create_dir(&project).unwrap();
    // The server still shows the folder that was there.
    let again = bench.runtime.opencode_again(&launch).map(drop);
    assert!(
        matches!(&again, Err(RuntimeError::Refused(m)) if m.to_string().contains("another folder")),
        "{again:?}"
    );
    assert!(bench.opencode(CHAT, CONTEXT).is_ok());
    assert_eq!(bench.launches().len(), 2);
}

#[test]
fn nothing_of_a_replaced_opencode_reaches_the_newer_one() {
    crate::test_wall::require();
    let bench = Bench::new("");
    fs::create_dir(bench.home.join("other")).unwrap();
    let first = bench.opencode(CHAT, CONTEXT).ok().unwrap();
    let older = first.launch().clone();
    drop(first);
    let other = bench.chat_in("other");
    assert!(bench.runtime.opencode(CHAT, CONTEXT, &other).is_ok());

    let interrupted = bench.runtime.interrupt_opencode(&older, "ses_made");
    assert!(
        matches!(&interrupted, Err(RuntimeError::Refused(m)) if m.to_string().contains("another chat")),
        "{interrupted:?}"
    );
    // Nothing arrived there, not even to be turned away.
    assert!(bench.reports("unauthorized").is_empty());
    assert!(bench.posted("/interrupt").is_empty());
}

#[test]
fn what_opencode_prints_reaches_the_owner_without_the_password() {
    crate::test_wall::require();
    let bench = Bench::new("tells");
    let error = bench.error(CHAT).to_string();
    let launches = bench.launches();
    let password = launches[0]["env"]["OPENCODE_PASSWORD"].as_str().unwrap();
    assert!(
        !error.contains(password),
        "the password is in the error message"
    );
    assert!(error.contains("<password>"), "{error}");
}

#[test]
fn each_new_conversation_gets_an_opencode_of_its_own() {
    crate::test_wall::require();
    let next = [
        ("the same folder and model", "project", CHAT, CONTEXT),
        ("another folder", "other", CHAT, CONTEXT),
        ("another model", "project", OTHER, CONTEXT),
        ("another context", "project", CHAT, CONTEXT / 2),
    ];
    for (what, folder, model, context) in next {
        let bench = Bench::new("");
        fs::create_dir(bench.home.join("other")).unwrap();
        let first = bench.opencode(CHAT, CONTEXT).ok().unwrap();
        let launch = first.launch().clone();
        drop(first);
        let pid = bench.runtime.children.pid(Name::OpenCode).unwrap();

        let start = bench.chat_in(folder);
        let second = bench.runtime.opencode(model, context, &start).ok().unwrap();
        assert_eq!(second.model()["id"], entry_name(model), "{what}");
        drop(second);
        assert!(wait_gone(pid), "{what}");
        let launches = bench.launches();
        assert_eq!(launches.len(), 2, "{what}");
        let password = |launch: &Value| launch["env"]["OPENCODE_PASSWORD"].clone();
        assert_ne!(password(&launches[0]), password(&launches[1]), "{what}");
        assert_eq!(bench.launch_folders(), 1, "{what}");
        // The older chat is told why it can't go on there.
        let again = bench.runtime.opencode_again(&launch).map(drop);
        for gone in [bench.runtime.opencode_runs(&launch), again] {
            assert!(
                matches!(&gone, Err(RuntimeError::Refused(m)) if m.to_string().contains("another chat")),
                "{what}: {gone:?}"
            );
        }
    }
}

#[test]
fn a_new_conversation_that_cant_be_prepared_leaves_the_server_that_runs() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let first = bench.opencode(CHAT, CONTEXT).ok().unwrap().launch().clone();
    let pid = bench.runtime.children.pid(Name::OpenCode).unwrap();
    // More entries beside a private file than `bwrap` takes arguments for.
    let folder = bench.home.join("many");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join(".netrc"), "").unwrap();
    for n in 0..3000 {
        fs::write(folder.join(n.to_string()), "").unwrap();
    }
    let start = bench.chat_in("many");
    let answer = bench.runtime.opencode(CHAT, CONTEXT, &start).map(drop);
    assert!(
        matches!(&answer, Err(RuntimeError::Refused(m)) if m.to_string().starts_with("a sandbox for")),
        "{answer:?}"
    );
    assert_eq!(bench.runtime.children.pid(Name::OpenCode), Some(pid));
    assert!(bench.runtime.opencode_runs(&first).is_ok());
    assert_eq!(bench.launches().len(), 1);
    assert_eq!(bench.launch_folders(), 1);
}

#[test]
fn a_new_conversation_whose_server_fails_to_start_leaves_none_running() {
    crate::test_wall::require();
    // The stand-in gives up in a sandbox that shows `other`.
    let bench = Bench::new("dies in other");
    let first = bench.opencode(CHAT, CONTEXT).ok().unwrap().launch().clone();
    let pid = bench.runtime.children.pid(Name::OpenCode).unwrap();
    fs::create_dir(bench.home.join("other")).unwrap();
    fs::write(bench.home.join("other/here"), "").unwrap();
    let start = bench.chat_in("other");
    let answer = bench.runtime.opencode(CHAT, CONTEXT, &start).map(drop);
    assert!(matches!(&answer, Err(RuntimeError::Start(_))), "{answer:?}");
    assert!(wait_gone(pid));
    assert!(!bench.is_running());
    assert_eq!(bench.launches().len(), 2);
    assert_eq!(bench.launch_folders(), 0);
    assert!(bench.runtime.opencode_runs(&first).is_err());
}

#[test]
fn an_opencode_that_ignores_sigterm_ends_with_its_sandbox() {
    crate::test_wall::require();
    let bench = Bench::new("stubborn");
    assert!(bench.opencode(CHAT, CONTEXT).is_ok());
    let sandbox = bench.runtime.children.pid(Name::OpenCode).unwrap();
    let processes = with_descendants(sandbox);
    assert!(processes.len() > 1, "nothing runs inside: {processes:?}");
    assert!(bench.runtime.children.stop(Name::OpenCode));
    assert!(processes.into_iter().all(wait_gone));
}

#[test]
fn the_program_is_found_on_its_own_path_by_its_real_file() {
    let folder = testing::temp_file("path");
    let (plain, linked) = (folder.join("plain"), folder.join("linked"));
    for dir in [&plain, &linked] {
        fs::create_dir_all(dir).unwrap();
    }
    // The first of that name can't be run, so it is passed over.
    fs::write(plain.join("opencode"), "").unwrap();
    let real = folder.join("real");
    fs::write(&real, "").unwrap();
    fs::set_permissions(&real, Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink(&real, linked.join("opencode")).unwrap();
    let path = format!("not/full:{}:{}", plain.display(), linked.display());
    let mut program = program(|name| (name == "PATH").then(|| path.clone().into()));
    let found = find_program(&program);
    assert_eq!(found, Ok(real.canonicalize().unwrap()));

    program.env.clear();
    let found = find_program(&program);
    assert!(
        matches!(&found, Err(RuntimeError::Start(m)) if m.contains("no program")),
        "{found:?}"
    );
}
