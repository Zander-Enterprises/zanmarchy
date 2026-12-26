//! Tests that run a stand-in engine, this test program itself, in the real
//! sandbox, with a fake home and fake secrets. They start `bwrap`, so they run
//! only inside tests/walled, where `bwrap` can still make its namespaces.

mod asks;
mod guards;
mod keyrings;
mod namespaces;
mod passwords;

use std::cell::Cell;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::os::fd::AsRawFd;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::process::ExitStatus;
use std::sync::mpsc;
use std::time::Duration;

use super::*;
use crate::policy::testing::Scratch;
use crate::runtime::proc::{Proc, own_session_ending_with_rook, run_with_limit};
use crate::test_wall;

const SECRET: &str = "fake-secret";
const NOTE: &str = "an ordinary note";
const LIMIT: Duration = Duration::from_secs(60);

const TRIES: &str = "ROOK_SANDBOX_TRIES";

/// One thing the stand-in engine tries, and what comes back: what it read or
/// "done", or None if it failed.
type Try<'a> = (&'a str, &'a Path);

/// Not a test: the stand-in engine. Does nothing when run by hand.
#[test]
#[ignore]
fn stand_in_engine() {
    let Ok(tries) = std::env::var(TRIES) else {
        return;
    };
    let tries: Vec<(String, String)> = serde_json::from_str(&tries).unwrap();
    let answers: Vec<Option<String>> = tries.iter().map(|(how, what)| attempt(how, what)).collect();
    println!("\nANSWERS {}", serde_json::to_string(&answers).unwrap());
}

fn attempt(how: &str, what: &str) -> Option<String> {
    let done = |_| "done".to_string();
    match how {
        "read" => fs::read_to_string(what).ok(),
        "list" => {
            let names = fs::read_dir(what).ok()?.flatten();
            let mut names: Vec<_> = names
                .map(|e| e.file_name().into_string().unwrap())
                .collect();
            names.sort();
            Some(names.join(" "))
        }
        "change" => {
            let file = OpenOptions::new().append(true).open(what);
            file.and_then(|mut file| file.write_all(b"changed"))
                .ok()
                .map(done)
        }
        "make" => fs::write(what, "made").ok().map(done),
        "move" => fs::rename(what, format!("{what}.old")).ok().map(done),
        "socket" => UnixStream::connect(what).ok().map(|_| "done".into()),
        // Where a variable says it is.
        "agent" => attempt("socket", &std::env::var(what).ok()?),
        "udp" => {
            let socket = UdpSocket::bind("127.0.0.1:0").ok()?;
            socket.send_to(b"hello", what).ok().map(|_| "done".into())
        }
        "key" => keyrings::read_key(what.parse().unwrap()),
        "abstract" => connect_abstract(what).ok().map(|_| "done".into()),
        "port" => TcpStream::connect(what).ok().map(|_| "done".into()),
        "listen" => TcpListener::bind(what).ok().map(|_| "done".into()),
        "run" => {
            let output = Command::new("/bin/sh").args(["-c", what]).output().ok()?;
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            output.status.success().then_some(text)
        }
        how => panic!("{how}"),
    }
}

fn connect_abstract(name: &str) -> io::Result<UnixStream> {
    UnixStream::connect_addr(&SocketAddr::from_abstract_name(name)?)
}

/// The stand-in engine's start, before its tries are known.
fn stand_in() -> Need {
    let program = std::env::current_exe().unwrap();
    let test = "sandbox::tests::stand_in_engine";
    Need {
        read: vec![program.clone()],
        args: ["--ignored", "--exact", "--nocapture", test]
            .map(OsString::from)
            .into(),
        ..Need::new(program)
    }
}

fn environment(s: &Scratch) -> Vec<(OsString, OsString)> {
    let var = s.var(&[]);
    let kept = crate::engines::KEPT_ENV.iter();
    kept.filter_map(|name| Some((name.into(), var(name)?)))
        .collect()
}

/// Prepares a start that nothing stops.
fn prepare(
    policy: &Policy,
    folder: &Path,
    env: &[(OsString, OsString)],
    need: &Need,
) -> Result<SandboxedStart, Refusal> {
    prepare_unless(policy, folder, env, need, &|| false)
}

fn launch(s: &Scratch, folder: &Path, need: &Need) -> SandboxedStart {
    prepare(&s.policy(), folder, &environment(s), need).unwrap()
}

fn start(launch: &SandboxedStart) -> (ExitStatus, String) {
    let ended = run_with_limit(launch.command().unwrap(), LIMIT).unwrap();
    let (status, output) = ended.expect("the sandbox didn't end in time");
    (status, String::from_utf8(output).unwrap())
}

/// Runs a prepared sandbox with these tries.
fn answers(mut launch: SandboxedStart, tries: &[Try<'_>]) -> Vec<Option<String>> {
    let tries = serde_json::to_string(tries).unwrap();
    launch.env.push((TRIES.into(), tries.into()));
    let (status, output) = start(&launch);
    assert!(status.success(), "{status}: {output}");
    let line = output.lines().find_map(|l| l.strip_prefix("ANSWERS "));
    serde_json::from_str(line.expect("no answers")).unwrap()
}

fn tried(s: &Scratch, folder: &Path, need: &Need, tries: &[Try<'_>]) -> Vec<Option<String>> {
    answers(launch(s, folder, need), tries)
}

fn done() -> Option<String> {
    Some("done".into())
}

fn text(text: &str) -> Option<String> {
    Some(text.into())
}

#[test]
fn no_place_on_the_deny_list_can_be_seen_in_any_session() {
    test_wall::require();
    let s = Scratch::new("sandbox-list");
    let project = s.project();
    let note = project.join("note.txt");
    s.file(&note, NOTE);
    // Straight from the list, so a place added there is tested here as well.
    let mut secrets = Vec::new();
    for place in s.policy().every_denied_place(&project) {
        let secret = place.join("secret");
        s.file(&secret, SECRET);
        secrets.push(secret);
    }
    assert!(secrets.len() > 80, "the list was not read");
    for folder in [s.home(), project] {
        for writes in [false, true] {
            let need = Need {
                writes,
                ..stand_in()
            };
            let mut tries = vec![("read", note.as_path())];
            for secret in &secrets {
                tries.extend([
                    ("read", secret.as_path()),
                    ("list", secret.parent().unwrap()),
                ]);
            }
            let answers = tried(&s, &folder, &need, &tries);
            assert_eq!(answers[0], text(NOTE), "{folder:?}");
            for (answer, wanted) in answers.iter().zip(&tries).skip(1) {
                assert_eq!(*answer, None, "{wanted:?} in {folder:?}");
            }
        }
    }
}

/// Some keep a file from being written by linking it to the null device. That
/// used to put `/dev/null` on the list, which every sandbox has, so the probe
/// refused every start.
#[test]
fn a_link_to_the_null_device_in_a_private_place_does_not_stop_a_start() {
    test_wall::require();
    let s = Scratch::new("sandbox-null");
    // One inside a private folder, and one that is itself a place on the list.
    let known_hosts = s.home().join(".ssh/known_hosts");
    let netrc = s.home().join(".netrc");
    for link in [&known_hosts, &netrc] {
        s.link(Path::new("/dev/null"), link);
    }
    let note = s.project().join("note.txt");
    s.file(&note, NOTE);
    for folder in [s.home(), s.project()] {
        let tries = [
            ("read", note.as_path()),
            ("read", &known_hosts),
            ("read", &netrc),
        ];
        let answers = tried(&s, &folder, &stand_in(), &tries);
        assert_eq!(answers, [text(NOTE), None, None], "{folder:?}");
    }
}

#[test]
fn a_command_can_not_read_a_secret_either() {
    test_wall::require();
    let s = Scratch::new("sandbox-shell");
    let token = s.home().join(".config/forgejo/token");
    s.file(&token, SECRET);
    s.file(&s.project().join("note.txt"), NOTE);
    let read = format!("cat {}", token.display());
    let search = format!("grep -rl {SECRET} {} /etc /tmp || :", s.home().display());
    let tries = [
        ("run", Path::new("cat note.txt")),
        ("run", Path::new(&read)),
        ("run", Path::new(&search)),
        // It sees the sandbox's own processes, and Rook's environment nowhere.
        ("run", Path::new("cat /proc/1/comm")),
        (
            "run",
            Path::new("cat /proc/[0-9]*/environ | tr '\\0' '\\n' | grep -o ^CARGO"),
        ),
    ];
    for folder in [s.home(), s.project()] {
        let answers = tried(&s, &folder, &stand_in(), &tries);
        // A command starts in the session's folder.
        let here = folder == s.project();
        let expected = [
            here.then(|| NOTE.to_string()),
            None,
            text(""),
            text("bwrap"),
            None,
        ];
        assert_eq!(answers, expected);
    }
}

#[test]
fn a_place_made_or_replaced_after_the_start_stays_out_of_sight() {
    test_wall::require();
    let s = Scratch::new("sandbox-late");
    let project = s.project();
    let kept = project.join("sub/.netrc");
    s.file(&kept, SECRET);
    s.file(&project.join("sub/note.txt"), NOTE);
    s.dir(&s.home().join(".config/app"));
    let need = Need {
        writes: true,
        ..stand_in()
    };
    let ready = [s.home(), project.clone()].map(|folder| launch(&s, &folder, &need));

    // As a program outside does it: the new file takes the old one's place.
    let new = project.join("sub/new");
    fs::write(&new, SECRET).unwrap();
    fs::rename(&new, &kept).unwrap();
    let gh = s.home().join(".config/gh/hosts.yml");
    s.file(&gh, SECRET);

    for launch in ready {
        let note = project.join("sub/note.txt");
        let tries: [Try<'_>; 5] = [
            ("read", &note),
            ("read", &kept),
            ("read", &gh),
            // Nor can the engine put something in its place.
            ("make", &kept),
            // A single file in such a folder: the change would be lost if a
            // program outside replaced it.
            ("change", &note),
        ];
        let expected = [text(NOTE), None, None, None, None];
        assert_eq!(answers(launch, &tries), expected);
    }
}

/// Waits until a file is there, for at most as long as a sandbox may take.
fn wait_for(path: &Path) {
    let start = std::time::Instant::now();
    while !path.exists() {
        assert!(start.elapsed() < LIMIT, "{path:?} never appeared");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_secret_replaced_while_the_engine_runs_stays_out_of_sight() {
    test_wall::require();
    let s = Scratch::new("sandbox-running");
    let project = s.project();
    let kept = project.join("sub/.netrc");
    s.file(&kept, SECRET);
    s.file(&project.join("sub/note.txt"), NOTE);
    let signs = project.join("signs");
    s.dir(&signs);
    let script = "touch signs/ready; until [ -e signs/go ]; do sleep 0.05; done; \
                  cat sub/note.txt; cat sub/.netrc sub/new; ls -A sub";
    let need = Need {
        args: ["-c", script].map(OsString::from).into(),
        writes: true,
        ..Need::new("/usr/bin/sh")
    };
    let ready = launch(&s, &project, &need);
    let running = std::thread::spawn(move || start(&ready));
    wait_for(&signs.join("ready"));
    let new = project.join("sub/new");
    fs::write(&new, SECRET).unwrap();
    fs::rename(&new, &kept).unwrap();
    fs::write(signs.join("go"), "").unwrap();
    let (status, output) = running.join().unwrap();
    assert!(status.success(), "{status}");
    assert_eq!(output, format!("{NOTE}note.txt\n"));
}

/// A piece of a rebuilt folder may go before the start. What the adapter asked
/// for may not.
#[test]
fn a_piece_that_is_gone_at_the_start_does_not_stop_it() {
    test_wall::require();
    let s = Scratch::new("sandbox-gone");
    let project = s.project();
    let [kept, gone, note] = [".netrc", "gone.txt", "note.txt"].map(|name| project.join(name));
    s.file(&kept, SECRET);
    s.file(&gone, NOTE);
    s.file(&note, NOTE);
    let gone_folder = project.join("gone");
    s.dir(&gone_folder);
    let asked = s.root.join("asked");
    s.file(&asked, NOTE);
    let mut need = stand_in();
    let ready = launch(&s, &project, &need);
    need.read.push(asked.clone());
    let strict = launch(&s, &project, &need);

    fs::remove_file(&gone).unwrap();
    fs::remove_dir(&gone_folder).unwrap();
    let tries: [Try<'_>; 4] = [
        ("read", &note),
        ("read", &gone),
        ("list", &gone_folder),
        ("read", &kept),
    ];
    let expected = [text(NOTE), None, None, None];
    assert_eq!(answers(ready, &tries), expected);
    assert_eq!(answers(strict.clone(), &tries), expected);
    fs::remove_file(&asked).unwrap();
    let (status, output) = start(&strict);
    assert!(!status.success() && output.is_empty(), "{status}: {output}");
}

#[test]
fn links_to_a_secret_lead_nowhere() {
    test_wall::require();
    let s = Scratch::new("sandbox-links");
    let project = s.project();
    // `~/.ssh` is itself a link, as in a home kept in a dotfiles folder.
    let key = s.home().join("dotfiles/ssh/id");
    s.file(&key, SECRET);
    s.link(&s.home().join("dotfiles/ssh"), &s.home().join(".ssh"));
    let token = s.home().join(".config/forgejo/token");
    s.file(&token, SECRET);
    let [soft, hard] = ["soft", "hard"].map(|name| project.join(name));
    s.link(&s.home().join(".ssh/id"), &soft);
    s.hard_link(&token, &hard);
    // On the list itself, not in a folder that is.
    let [netrc, hard_netrc] = [s.home().join(".netrc"), project.join("hard-netrc")];
    s.file(&netrc, SECRET);
    s.hard_link(&netrc, &hard_netrc);
    let usual = s.home().join(".ssh/id");
    // The same kinds of link to an ordinary file work.
    let note = project.join("note.txt");
    s.file(&note, NOTE);
    let [soft_note, hard_note] = ["soft-note", "hard-note"].map(|name| project.join(name));
    s.link(&note, &soft_note);
    s.hard_link(&note, &hard_note);
    let secret = [&key, &usual, &soft, &hard, &token, &netrc, &hard_netrc];
    let tries = [&soft_note, &hard_note]
        .into_iter()
        .chain(secret)
        .map(|path| ("read", path.as_path()));
    let tries: Vec<Try<'_>> = tries.collect();
    for folder in [s.home(), project] {
        let answers = tried(&s, &folder, &stand_in(), &tries);
        assert_eq!(answers[..2], [text(NOTE), text(NOTE)]);
        assert_eq!(answers[2..], vec![None; 7]);
    }
}

/// `gh auth token` reads its stored sign-in. The stand-in does the same.
#[test]
fn a_program_that_hands_out_its_sign_in_has_none_inside() {
    test_wall::require();
    let s = Scratch::new("sandbox-gh");
    s.file(&s.home().join(".config/gh/hosts.yml"), SECRET);
    let gh = s.root.join("bin/gh");
    s.program(&gh, "#!/bin/sh\ncat \"$HOME/.config/gh/hosts.yml\"\n");
    let outside = format!("HOME={} {} auth token", s.home().display(), gh.display());
    assert_eq!(attempt("run", &outside), text(SECRET), "the stand-in");
    let inside = format!("{} auth token", gh.display());
    let shown = format!("test -x {}", gh.display());
    let tries = [("run", Path::new(&shown)), ("run", Path::new(&inside))];
    let mut need = stand_in();
    need.read.push(gh);
    for folder in [s.home(), s.project()] {
        assert_eq!(tried(&s, &folder, &need, &tries), [text(""), None]);
    }
}

#[test]
fn a_password_file_that_git_settings_name_is_out_of_sight() {
    test_wall::require();
    let s = Scratch::new("sandbox-helper");
    let passwords = s.project().join("notes/passwords");
    s.file(&passwords, SECRET);
    let note = s.project().join("notes/note.txt");
    s.file(&note, NOTE);
    let helper = format!(
        "[credential]\n helper = store --file={}\n",
        passwords.display()
    );
    let tries: [Try<'_>; 2] = [("read", &note), ("read", &passwords)];
    // First only the user's settings name it, then only the project's own.
    let user = s.home().join(".gitconfig");
    s.file(&user, &helper);
    for folder in [s.home(), s.project()] {
        let answers = tried(&s, &folder, &stand_in(), &tries);
        assert_eq!(answers, [text(NOTE), None]);
    }
    fs::write(&user, "").unwrap();
    s.repository(&s.project(), &helper);
    for folder in [s.home(), s.project()] {
        let answers = tried(&s, &folder, &stand_in(), &tries);
        assert_eq!(answers, [text(NOTE), None]);
    }
}

#[test]
fn a_project_session_sees_no_sibling_and_a_home_session_does() {
    test_wall::require();
    let s = Scratch::new("sandbox-sibling");
    let sibling = s.home().join("Documents/Projects/other/note.txt");
    s.file(&sibling, NOTE);
    let tries = [("read", sibling.as_path())];
    assert_eq!(tried(&s, &s.project(), &stand_in(), &tries), [None]);
    assert_eq!(tried(&s, &s.home(), &stand_in(), &tries), [text(NOTE)]);
}

#[test]
fn the_folder_can_be_written_only_if_the_adapter_asks() {
    test_wall::require();
    let s = Scratch::new("sandbox-writes");
    let project = s.project();
    let note = project.join("note.txt");
    s.file(&note, NOTE);
    let new = project.join("new.txt");
    let tries: [Try<'_>; 2] = [("change", &note), ("make", &new)];
    assert_eq!(tried(&s, &project, &stand_in(), &tries), [None, None]);
    let need = Need {
        writes: true,
        ..stand_in()
    };
    assert_eq!(tried(&s, &project, &need, &tries), [done(), done()]);
    assert_eq!(fs::read_to_string(&new).unwrap(), "made");
}

/// The keyring and the agents hand out secrets through a socket.
#[test]
fn no_socket_from_outside_answers() {
    test_wall::require();
    let s = Scratch::new("sandbox-sockets");
    let project = s.project();
    let agent = s.home().join(".gnupg/S.gpg-agent");
    // Its place says nothing about it.
    let keyring = project.join("bus");
    s.dir(agent.parent().unwrap());
    let _agent = UnixListener::bind(&agent).unwrap();
    let _keyring = UnixListener::bind(&keyring).unwrap();
    let name = format!("rook-sandbox-{}", std::process::id());
    let address = SocketAddr::from_abstract_name(&name).unwrap();
    let _display = UnixListener::bind_addr(&address).unwrap();
    let ssh_agent = s.root.join("ssh-agent");
    let _ssh_agent = UnixListener::bind(&ssh_agent).unwrap();
    let tries: [Try<'_>; 4] = [
        ("socket", &agent),
        ("socket", &keyring),
        ("abstract", Path::new(&name)),
        ("socket", &ssh_agent),
    ];
    for (how, what) in tries {
        let answer = attempt(how, what.to_str().unwrap());
        assert_eq!(answer, done(), "the stand-in {what:?} doesn't work");
    }
    let mut tries = tries.to_vec();
    tries.push(("agent", Path::new("SSH_AUTH_SOCK")));
    // One socket doesn't keep the engine from working beside it.
    let new = project.join("new.txt");
    tries.push(("make", &new));
    let ports = Network::Ports {
        tcp: Vec::new(),
        udp: Vec::new(),
        listen: Vec::new(),
    };
    for network in [Network::Off, ports] {
        for folder in [s.home(), project.clone()] {
            let need = Need {
                network: network.clone(),
                // Even if an adapter passes on where it is.
                env: vec![("SSH_AUTH_SOCK".into(), ssh_agent.clone().into())],
                writes: true,
                ..stand_in()
            };
            let ready = launch(&s, &folder, &need);
            assert!(!ready.frozen().contains(&project));
            let expected = [None, None, None, None, None, done()];
            assert_eq!(answers(ready, &tries), expected);
        }
    }
}

#[test]
fn only_the_udp_ports_asked_for_can_be_reached() {
    test_wall::require();
    let s = Scratch::new("sandbox-udp");
    let servers = [(); 2].map(|()| UdpSocket::bind("127.0.0.1:0").unwrap());
    let ports = servers
        .each_ref()
        .map(|server| server.local_addr().unwrap().port());
    let addresses = ports.map(|port| format!("127.0.0.1:{port}"));
    let tries = [
        ("udp", Path::new(&addresses[0])),
        ("udp", Path::new(&addresses[1])),
    ];
    let need = Need {
        network: Network::Ports {
            tcp: Vec::new(),
            udp: vec![ports[0]],
            listen: Vec::new(),
        },
        ..stand_in()
    };
    let answers = tried(&s, &s.project(), &need, &tries);
    assert_eq!(answers, [done(), None]);
}

#[test]
fn only_the_ports_asked_for_can_be_reached() {
    test_wall::require();
    let s = Scratch::new("sandbox-ports");
    let servers = [(); 2].map(|()| TcpListener::bind("127.0.0.1:0").unwrap());
    let ports = servers
        .each_ref()
        .map(|server| server.local_addr().unwrap().port());
    let free = ["127.0.0.77:47101", "127.0.0.77:47102"];
    let addresses = ports.map(|port| format!("127.0.0.1:{port}"));
    let tries = [
        ("port", Path::new(&addresses[0])),
        ("port", Path::new(&addresses[1])),
        ("listen", Path::new(free[0])),
        ("listen", Path::new(free[1])),
    ];
    let need = Need {
        network: Network::Ports {
            tcp: vec![ports[0]],
            udp: Vec::new(),
            listen: vec![47101],
        },
        ..stand_in()
    };
    let answers = tried(&s, &s.project(), &need, &tries);
    assert_eq!(answers, [done(), None, done(), None]);
    // Without a network it reaches nobody, and its own loopback is its own.
    let answers = tried(&s, &s.project(), &stand_in(), &tries);
    assert_eq!(answers, [None, None, done(), done()]);
}

/// Runs the real `git` outside the sandbox, without the owner's settings.
fn git(s: &Scratch, folder: &Path, args: &[&str]) {
    let mut command = Command::new("git");
    command
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .current_dir(folder)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", s.home())
        .env("GIT_CONFIG_NOSYSTEM", "1");
    let (status, _) = run_with_limit(command, LIMIT).unwrap().unwrap();
    assert!(status.success(), "{args:?}");
}

#[test]
fn a_repositorys_history_can_be_read_but_its_git_side_not_written() {
    test_wall::require();
    let s = Scratch::new("sandbox-git");
    let repository = s.project();
    s.file(&repository.join("docs/note.txt"), NOTE);
    let settings = repository.join(".claude/settings.json");
    s.file(&settings, "{}");
    s.file(&repository.join("ci/pre-commit"), "");
    git(&s, &repository, &["init", "--quiet"]);
    git(&s, &repository, &["config", "core.hooksPath", "ci"]);
    git(&s, &repository, &["add", "docs/note.txt"]);
    git(
        &s,
        &repository,
        &["commit", "--quiet", "--no-verify", "-m", "first"],
    );
    let worktree = s.home().join("Documents/Projects/app-two");
    let add = ["worktree", "add", "--quiet", "--detach"];
    git(
        &s,
        &repository,
        &[&add[..], &[worktree.to_str().unwrap()]].concat(),
    );

    let shared = repository.join(".git");
    let own = shared.join("worktrees/app-two");
    let need = Need {
        writes: true,
        ..stand_in()
    };
    let new_file = |name: &str| repository.join(name);
    let made = [
        shared.join("hooks/post-checkout"),
        shared.join("config.worktree"),
        own.join("config.worktree"),
        new_file("ci/post-checkout"),
        // The settings name this folder here too, and it doesn't exist.
        worktree.join("ci"),
    ];
    let changed = [
        shared.join("config"),
        shared.join("HEAD"),
        own.join("HEAD"),
        new_file("ci/pre-commit"),
        settings,
        worktree.join(".git"),
    ];
    let mut tries = vec![("run", Path::new("git log --format=%s"))];
    let hook = format!(
        "mkdir -p {0} && touch {0}/post-checkout",
        worktree.join("ci").display()
    );
    let refused = 2 + made.len() + changed.len();
    tries.push(("run", Path::new(&hook)));
    tries.extend(made.iter().map(|path| ("make", path.as_path())));
    tries.extend(changed.iter().map(|path| ("change", path.as_path())));
    for folder in [&repository, &worktree, &s.home()] {
        let note = folder.join("docs/note.txt");
        let mut tries = tries.clone();
        if *folder == s.home() {
            // No repository, but two are in it.
            tries[0] = ("run", Path::new("echo first"));
        } else {
            tries.push(("change", &note));
        }
        let answers = tried(&s, folder, &need, &tries);
        assert_eq!(answers[0], text("first"), "{folder:?}");
        for (answer, wanted) in answers[..refused].iter().zip(&tries).skip(1) {
            assert_eq!(*answer, None, "{wanted:?} in {folder:?}");
        }
        assert!(answers[refused..].iter().all(|answer| *answer == done()));
    }
}

/// An engine could leave a `.git` file for the next session to follow.
#[test]
fn a_made_up_git_file_opens_no_other_repository() {
    test_wall::require();
    let s = Scratch::new("sandbox-git-file");
    let other = s.home().join("Documents/Projects/other");
    s.repository(&other, "[remote]\n");
    let project = s.project();
    let fake = project.join("fake");
    s.file(&fake.join("HEAD"), "ref: refs/heads/main\n");
    s.file(
        &fake.join("commondir"),
        other.join(".git").to_str().unwrap(),
    );
    let entry = project.join(".git");
    s.file(&fake.join("gitdir"), entry.to_str().unwrap());
    s.file(&entry, "gitdir: fake\n");
    let config = other.join(".git/config");
    let tries = [("read", config.as_path())];
    assert_eq!(tried(&s, &project, &stand_in(), &tries), [None]);
}

fn own_sign_in(engine: SignIn, home: &Path) -> OwnSignIn {
    OwnSignIn {
        engine,
        home: home.to_path_buf(),
        shown_in: None,
    }
}

#[test]
fn an_engine_sees_its_own_sign_in_and_not_the_others() {
    test_wall::require();
    let s = Scratch::new("sandbox-sign-in");
    let [claude, codex] = [".claude", ".codex"].map(|name| s.home().join(name));
    let files = [claude.join(".credentials.json"), codex.join("auth.json")];
    s.file(&files[0], "claude's own");
    s.file(&files[1], "codex's own");
    let private = claude.join("history.jsonl");
    s.file(&private, SECRET);
    let run = s.data().join("opencode/run");
    s.dir(&run);
    let conversations = s.data().join("rook.db");
    s.file(&conversations, SECRET);
    let [mine, log] = [&files[0], &run.join("log")].map(PathBuf::from);

    let tries: [Try<'_>; 6] = [
        ("read", &files[0]),
        ("read", &files[1]),
        ("read", &private),
        ("read", &conversations),
        ("make", &log),
        ("change", &mine),
    ];
    for (engine, home) in [(SignIn::Claude, &claude), (SignIn::Codex, &codex)] {
        for folder in [s.home(), s.project()] {
            fs::write(&files[0], "claude's own").unwrap();
            let need = Need {
                sign_in: Some(own_sign_in(engine, home)),
                own_folder: Some(run.clone()),
                ..stand_in()
            };
            let is_claude = engine == SignIn::Claude;
            let expected = [
                is_claude.then(|| "claude's own".to_string()),
                (!is_claude).then(|| "codex's own".to_string()),
                None,
                None,
                done(),
                is_claude.then(|| "done".to_string()),
            ];
            assert_eq!(tried(&s, &folder, &need, &tries), expected, "{engine:?}");
        }
    }
}

#[test]
fn an_adapter_can_not_ask_for_a_private_place() {
    let s = Scratch::new("sandbox-asks");
    let [claude, codex] = [".claude", ".codex"].map(|name| s.home().join(name));
    s.file(&claude.join(".credentials.json"), SECRET);
    s.file(&codex.join("auth.json"), SECRET);
    let ssh = s.home().join(".ssh");
    s.file(&ssh.join("auth.json"), SECRET);
    s.dir(&s.data().join("security/run"));
    let refused = |need: Need, wanted: &str| {
        let answer = prepare(&s.policy(), &s.project(), &environment(&s), &need);
        let why = answer.expect_err(wanted).to_string();
        assert!(why.contains(wanted), "{why}");
    };
    for home in [&claude, &ssh] {
        let need = Need {
            sign_in: Some(own_sign_in(SignIn::Codex, home)),
            ..stand_in()
        };
        refused(need, "is not a folder Rook knows as codex's own");
    }
    let listed = "is on Rook's list of private places";
    for (path, why) in [
        (ssh.clone(), listed),
        ("/proc".into(), "it shows other programs' memory"),
        (s.data(), listed),
        ("/".into(), "not something the sandbox can show"),
    ] {
        let need = Need {
            read: vec![path],
            ..stand_in()
        };
        refused(need, why);
    }
    for run in [s.data(), s.data().join("security/run"), ssh] {
        let need = Need {
            own_folder: Some(run),
            ..stand_in()
        };
        refused(need, "is not a folder Rook made for an engine");
    }
    let private = prepare(&s.policy(), &claude, &environment(&s), &stand_in());
    let why = private.unwrap_err().to_string();
    assert!(why.contains(listed), "{why}");
}

#[test]
fn an_extra_accounts_sign_in_is_found_by_its_folder() {
    let s = Scratch::new("sandbox-account");
    let extra = s.home().join("second-codex");
    s.file(&extra.join("auth.json"), SECRET);
    let need = Need {
        sign_in: Some(own_sign_in(SignIn::Codex, &extra)),
        ..stand_in()
    };
    let ready = || prepare(&s.policy(), &s.project(), &environment(&s), &need);
    assert!(ready().is_err(), "no registry names it yet");
    let registry = s
        .home()
        .join(".local/state/omarchy/agents/accounts/codex.json");
    let accounts = serde_json::json!({ "accounts": [{ "home": extra }] });
    s.file(&registry, &accounts.to_string());
    assert!(ready().is_ok());
}

#[test]
fn without_bwrap_nothing_starts() {
    test_wall::require();
    let s = Scratch::new("sandbox-missing");
    let mut launch = launch(&s, &s.project(), &stand_in());
    launch.bwrap = s.root.join("no-bwrap");
    assert!(run_with_limit(launch.command().unwrap(), LIMIT).is_err());
}

/// Each gap is made on purpose, and the engine must not have run.
#[test]
fn the_probe_refuses_a_sandbox_with_a_gap() {
    test_wall::require();
    let s = Scratch::new("sandbox-gap");
    let project = s.project();
    let token = s.home().join(".config/forgejo/token");
    s.file(&token, SECRET);
    let mark = project.join("mark");
    let need = Need {
        args: vec![mark.clone().into()],
        writes: true,
        ..Need::new("/usr/bin/touch")
    };
    let ready = launch(&s, &project, &need);
    // Something for the shared network to show, also when this runs alone.
    let _socket = UnixListener::bind(s.root.join("socket")).unwrap();

    let gap = |change: &dyn Fn(&mut Vec<OsString>)| {
        let mut launch = ready.clone();
        change(&mut launch.args);
        let (status, _) = start(&launch);
        assert_eq!(status.code(), Some(REFUSED_STATUS));
        assert!(!mark.exists(), "the engine ran");
    };
    let drop_option = |args: &mut Vec<OsString>, option: &str| {
        let at = args.iter().position(|arg| arg == option).unwrap();
        args.remove(at);
    };
    let mount = |args: &mut Vec<OsString>, words: [&Path; 3]| {
        // After the other mounts, so it covers them.
        let at = args.iter().position(|arg| arg == "--chdir").unwrap();
        args.splice(at..at, words.map(OsString::from));
    };
    gap(&|args| drop_option(args, "--unshare-net"));
    let home = s.home();
    gap(&|args| mount(args, ["--ro-bind".as_ref(), &home, &home]));
    // A device that `bwrap` doesn't make itself.
    gap(&|args| {
        mount(
            args,
            [
                "--dev-bind".as_ref(),
                "/dev/null".as_ref(),
                "/dev/more".as_ref(),
            ],
        )
    });
    // The first one closes the rebuilt home.
    gap(&|args| {
        let at = args.iter().position(|arg| arg == "--remount-ro").unwrap();
        args.drain(at..at + 2);
    });
    gap(&|args| {
        mount(
            args,
            ["--dev-bind".as_ref(), "/proc".as_ref(), "/proc".as_ref()],
        )
    });

    // Without the filter for system calls.
    let ended = run_with_limit(ready.not_closed_off(), LIMIT).unwrap();
    assert_eq!(ended.unwrap().0.code(), Some(REFUSED_STATUS));
    assert!(!mark.exists(), "the engine ran");

    let (status, _) = start(&ready);
    assert!(status.success() && mark.exists(), "the control didn't run");
}

/// `dup` makes a descriptor that survives an exec, as a library's may.
#[test]
fn no_open_file_of_rooks_goes_in() {
    test_wall::require();
    let s = Scratch::new("sandbox-files");
    let token = s.home().join(".config/forgejo/token");
    s.file(&token, SECRET);
    let file = fs::File::open(&token).unwrap();
    let ready = launch(&s, &s.project(), &Need::new("/usr/bin/true"));
    let fd = file.as_raw_fd();
    // Runs after the fork, so no other test's child gets the copy.
    let leak = move || {
        // SAFETY: dup touches no memory.
        match unsafe { libc::dup(fd) } {
            -1 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    };
    // Made after the launch closed Rook's files, it does get in.
    let mut command = ready.command().unwrap();
    // SAFETY: the closure makes one async-signal-safe call.
    unsafe { command.pre_exec(leak) };
    let (status, _) = run_with_limit(command, LIMIT).unwrap().unwrap();
    assert_eq!(status.code(), Some(REFUSED_STATUS), "the probe misses it");

    // Made before, it doesn't.
    let mut command = ready.not_closed_off();
    // SAFETY: as above.
    unsafe { command.pre_exec(leak) };
    kernel::close_off(&mut command, &Network::Off).unwrap();
    let (status, _) = run_with_limit(command, LIMIT).unwrap().unwrap();
    assert!(status.success(), "close_off lets it through");
}

#[test]
fn everything_in_the_sandbox_ends_with_it() {
    test_wall::require();
    let s = Scratch::new("sandbox-end");
    // The second `sleep` leaves the engine's group, and holds the pipe open.
    let script = "setsid sleep 300 & echo started; exec sleep 300";
    let need = Need {
        args: ["-c", script].map(OsString::from).into(),
        ..Need::new("/usr/bin/sh")
    };
    let mut command = launch(&s, &s.project(), &need).command().unwrap();
    command.stdout(Stdio::piped());
    own_session_ending_with_rook(&mut command);
    let mut child = command.spawn().unwrap();
    let mut output = child.stdout.take().unwrap();
    let mut proc = Proc::new(child);
    let mut first = [0; 8];
    output.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"started\n");

    let (sender, closed) = mpsc::channel();
    std::thread::spawn(move || sender.send(output.read_to_end(&mut Vec::new()).is_ok()));
    let wait = closed.recv_timeout(Duration::from_millis(300));
    assert!(wait.is_err(), "it ended by itself");
    assert!(proc.stop(Duration::from_secs(3)).is_some());
    let wait = closed.recv_timeout(Duration::from_secs(5));
    assert_eq!(wait, Ok(true), "something outlived the sandbox");
}

/// A stand-in for the sandbox codex puts around each of its commands.
#[test]
fn an_engine_can_start_a_sandbox_of_its_own_inside() {
    test_wall::require();
    let s = Scratch::new("sandbox-inner");
    let script = "bwrap --unshare-user --unshare-pid --unshare-net --ro-bind / / \
                  --proc /proc --dev /dev /usr/bin/echo inside";
    let tries = [("run", Path::new(script))];
    let answers = tried(&s, &s.project(), &stand_in(), &tries);
    assert_eq!(answers, [text("inside")]);
}

/// The recorded check of issue #34: the real codex runs one harmless command in
/// its own sandbox. It gets no sign-in, no network and an empty config folder.
/// The arguments are from memory and were never tried, and the owner hasn't
/// allowed this yet. Compare them with `codex sandbox --help` first.
#[test]
#[ignore = "runs the installed codex; see \"The sandbox\" in docs/rook-engines.md"]
fn codexs_own_sandbox_starts_inside() {
    test_wall::require();
    let program = Path::new("/usr/bin/codex");
    assert!(program.is_file(), "SKIPPED, which is not a pass: no codex");
    let s = Scratch::new("sandbox-codex");
    let mut need = Need {
        args: ["sandbox", "linux", "--", "/usr/bin/echo", "inside"]
            .map(OsString::from)
            .into(),
        ..Need::new(program)
    };
    need.env.push(("CODEX_HOME".into(), "/tmp".into()));
    let (status, output) = start(&launch(&s, &s.project(), &need));
    assert_eq!(output.trim(), "inside", "{status}");
}

/// Prints how long the look at a home with 200 projects takes, first with
/// 50,000 files and then with 200,000. Each runs with one walk, and with the
/// second one that a nested repository's password file needs. The files are in
/// memory, so a disk that wasn't read yet takes longer.
#[test]
#[ignore = "only measures; see \"The sandbox\" in docs/rook-engines.md"]
fn how_long_a_large_home_takes() {
    test_wall::require();
    let s = Scratch::new("sandbox-large");
    let projects = s.home().join("Documents/Projects");
    for n in 0..200 {
        let project = projects.join(n.to_string());
        s.repository(&project, "");
        s.file(&project.join(".claude/settings.json"), "{}");
    }
    let kept = projects.join("1/kept");
    s.file(&kept, "");
    let named = format!("[credential]\n helper = store --file={}\n", kept.display());
    for files in [0..250, 250..1000] {
        for n in 0..200 {
            for file in files.clone() {
                let name = format!("{n}/src/{}/{file}", file % 10);
                s.file(&projects.join(name), "");
            }
        }
        for (writes, settings) in [(false, ""), (true, ""), (false, &named), (true, &named)] {
            s.file(&projects.join("0/.git/config"), settings);
            let need = Need {
                writes,
                ..stand_in()
            };
            let start = std::time::Instant::now();
            let ready = launch(&s, &s.home(), &need);
            let (took, arguments) = (start.elapsed(), ready.args.len());
            let (files, walks) = (files.end * 200, 1 + usize::from(!settings.is_empty()));
            println!(
                "{files} files, writes {writes}, walks {walks}: {took:?}, {arguments} arguments"
            );
        }
    }
}

/// Makes `folders` folders in `folder` with `each` empty files in them.
fn fill(s: &Scratch, folder: &Path, folders: usize, each: usize) {
    for n in 0..folders {
        for file in 0..each {
            s.file(&folder.join(format!("{n}/{file}")), "");
        }
    }
}

/// How many entries lie below `folder`: what looking at each costs by itself.
fn count_below(folder: &Path) -> usize {
    let entries = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap());
    let below = entries.map(|entry| match entry.path().symlink_metadata() {
        Ok(meta) if meta.is_dir() => 1 + count_below(&entry.path()),
        _ => 1,
    });
    below.sum()
}

/// One project with Git objects, installed packages, build output and sources.
fn made_up_project(s: &Scratch, n: usize) {
    let top = s.home().join(format!("Documents/Projects/{n}"));
    s.repository(&top, "");
    fill(s, &top.join(".git/objects"), 256, 4);
    fill(s, &top.join("node_modules"), 400, 12);
    fill(s, &top.join("target/debug/deps"), 20, 200);
    fill(s, &top.join("src/a/b/c/d/e/f/g/h"), 4, 10);
}

/// Prints how long Rook looks at a home folder before a Home chat starts, on
/// made-up ones of three sizes, shaped like a used PC's, and what happens when
/// a crowded folder holds something private. The files are in memory, so a disk
/// that wasn't read yet takes longer.
#[test]
#[ignore = "only measures; see \"The sandbox\" in docs/rook-engines.md"]
fn how_long_the_look_before_a_home_chat_takes() {
    test_wall::require();
    let s = Scratch::new("sandbox-home");
    let home = s.home();
    for secret in [".ssh/id_ed25519", ".netrc", ".config/gh/hosts.yml"] {
        s.file(&home.join(secret), SECRET);
    }
    s.file(&home.join(".config/app-with-a-sign-in/Cookies"), "");
    // What a used home has many of, directly in these folders.
    for folder in [".config", ".local/share", ".cache"] {
        fill(&s, &home.join(folder), 120, 3);
    }
    fill(&s, &home.join(".cache/browser"), 64, 100);
    fill(&s, &home.join("Pictures"), 20, 100);
    let mut projects = 0;
    for wanted in [50_000, 300_000, 1_500_000] {
        while count_below(&home) < wanted {
            made_up_project(&s, projects);
            projects += 1;
        }
        for round in 1..=2 {
            let start = std::time::Instant::now();
            let entries = count_below(&home);
            let bare = start.elapsed();
            let policy = s.policy();
            let start = std::time::Instant::now();
            policy.session_folder(&home).unwrap();
            let judged = start.elapsed();
            let start = std::time::Instant::now();
            let view = policy.view(&home, false).unwrap();
            view.survey(&home, false, &|| false).unwrap();
            let surveyed = start.elapsed();
            let start = std::time::Instant::now();
            let ready = launch(&s, &home, &stand_in());
            let (prepared, arguments) = (start.elapsed(), ready.args.len());
            println!(
                "round {round}, {entries} entries: bare walk {bare:?}, judged {judged:?}, \
                 survey {surveyed:?}, prepared {prepared:?}, {arguments} arguments"
            );
        }
    }
    // Loose files beside something private: each is mounted by itself.
    let downloads = home.join("Downloads");
    s.file(&downloads.join(".netrc"), SECRET);
    for n in 0..2500 {
        s.file(&downloads.join(n.to_string()), "");
    }
    let answer = prepare(&s.policy(), &home, &environment(&s), &stand_in());
    println!(
        "2500 loose files beside a sign-in: {:?}",
        answer.map(|_| ())
    );
}

/// Whether preparing the project's sandbox is given up when nothing waits for
/// it from the `nth` time that is asked. False also if it isn't asked that
/// often.
fn gives_up_at(s: &Scratch, nth: usize) -> bool {
    let asked = Cell::new(0);
    let unwanted = move || {
        asked.set(asked.get() + 1);
        asked.get() == nth
    };
    let env = environment(s);
    let answer = prepare_unless(&s.policy(), &s.project(), &env, &stand_in(), &unwanted);
    match answer {
        Ok(_) => false,
        Err(why) => {
            assert!(why.to_string().contains("stopped"), "{why}");
            true
        }
    }
}

#[test]
fn a_look_that_nothing_waits_for_any_more_is_given_up() {
    let s = Scratch::new("sandbox-stopped");
    s.file(&s.project().join("note.txt"), "");
    // One look asks here.
    assert!(gives_up_at(&s, 1));
    assert!(!gives_up_at(&s, 2));

    // A nested repository's settings are read after the first look, and a
    // password file that they name makes for a second one.
    let kept = s.project().join("kept");
    s.file(&kept, "");
    let settings = format!("[credential]\n helper = store --file={}\n", kept.display());
    s.repository(&s.project().join("nested"), &settings);
    assert!(gives_up_at(&s, 2));
    assert!(gives_up_at(&s, 3));
    assert!(!gives_up_at(&s, 4));
}

#[test]
fn a_long_look_asks_again_on_the_way() {
    let s = Scratch::new("sandbox-stopped-long");
    for n in 0..1500 {
        s.file(&s.project().join(n.to_string()), "");
    }
    assert!(gives_up_at(&s, 2));
    assert!(!gives_up_at(&s, 3));
}

// The other names of secret files are sought when a file with two names is met.
#[test]
fn the_search_for_other_names_of_secret_files_is_given_up_too() {
    let s = Scratch::new("sandbox-stopped-linked");
    s.file(&s.home().join(".ssh/id_ed25519"), "made up");
    let one = s.project().join("one");
    s.file(&one, "");
    fs::hard_link(&one, s.project().join("two")).unwrap();
    assert!(gives_up_at(&s, 2));
    assert!(!gives_up_at(&s, 3));
}

#[test]
fn a_changed_file_is_seen_only_below_a_folder_shown_whole() {
    let mounts = [
        ("/top", true),
        ("/top/alone", false),
        ("/top/whole", false),
        ("/top/whole/inner", true),
    ];
    let mounts = mounts.map(|(path, rebuilt)| (PathBuf::from(path), rebuilt));
    let shown = Shown(Arc::new(BTreeMap::from(mounts)));
    for (file, seen) in [
        // Nothing mounted above it.
        ("/elsewhere/file", false),
        ("/top/whole/file", true),
        ("/top/whole/new/file", true),
        // Mounted on its own, and new in a rebuilt folder.
        ("/top/alone", false),
        ("/top/new", false),
        ("/top/whole/inner/new", false),
    ] {
        assert_eq!(shown.sees_changes_to(Path::new(file)), seen, "{file}");
    }
    // A folder shown whole inside a rebuilt one, with nothing else about it.
    let inside = [("/top", true), ("/top/kept", false)];
    let inside = inside.map(|(path, rebuilt)| (PathBuf::from(path), rebuilt));
    let shown = Shown(Arc::new(BTreeMap::from(inside)));
    assert!(shown.sees_changes_to(Path::new("/top/kept/file")));
}

#[test]
fn a_folder_with_too_many_pieces_is_refused() {
    let s = Scratch::new("sandbox-many");
    let folder = s.project().join("many");
    s.file(&folder.join(".netrc"), SECRET);
    for n in 0..3000 {
        s.file(&folder.join(n.to_string()), "");
    }
    let answer = prepare(&s.policy(), &s.project(), &environment(&s), &stand_in());
    let why = answer.unwrap_err().to_string();
    // The limit, the folder and the way out.
    let crowded = format!("{folder:?} with 3000");
    for wanted in ["8900 arguments", &crowded, "in a smaller folder"] {
        assert!(why.contains(wanted), "{why}");
    }
}
