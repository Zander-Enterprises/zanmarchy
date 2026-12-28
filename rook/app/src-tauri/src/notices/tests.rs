//! When a notification comes, what it says and what becomes of the program. The
//! program is a stand-in, so nothing reaches a desktop.

use std::fs;
use std::sync::Mutex;

use tauri::Listener;
use tauri::test::{mock_builder, mock_context, noop_assets};

use super::*;
use crate::chat::folders::Doing;
use crate::chat::view::{FolderView, Private};
use crate::instance::tests::Scratch;
use crate::runtime::testing::{read_pid, temp_file, wait_gone};
use crate::{group_signal, test_program};

/// A folder with a stand-in `notify-send`, which writes down each call and
/// prints the call's number plus 40. Then it waits, as for a click: the file
/// `click<number>` is one, and `close<number>` closes the notification.
struct Desktop {
    scratch: Scratch,
    /// The chats whose notification was reported as clicked.
    opened: Arc<Mutex<Vec<i64>>>,
}

impl Desktop {
    fn new() -> Desktop {
        let desktop = Desktop {
            scratch: Scratch::new(),
            opened: Arc::default(),
        };
        let log = desktop.log().display().to_string();
        let root = desktop.scratch.root.display().to_string();
        desktop.program(&format!(
            "printf '%s|' \"$@\" >> '{log}'\necho >> '{log}'\nn=$(wc -l < '{log}')\n\
             echo $$ > '{root}/pid'$n\necho $((40 + n))\n\
             until [ -e '{root}/click'$n ] || [ -e '{root}/close'$n ]; do sleep 0.02; done\n\
             if [ -e '{root}/click'$n ]; then echo default; fi"
        ));
        desktop
    }

    /// The process of the stand-in's call number `call`.
    fn pid(&self, call: usize) -> u32 {
        read_pid(&self.scratch.root.join(format!("pid{call}")))
    }

    fn make(&self, name: &str) {
        fs::write(self.scratch.root.join(name), "").unwrap();
    }

    fn opened(&self) -> Vec<i64> {
        self.opened.lock().unwrap().clone()
    }

    fn program(&self, script: &str) {
        let path = self.scratch.root.join(PROGRAM);
        test_program::write(&path, &format!("#!/bin/sh\n{script}\n"));
    }

    fn log(&self) -> PathBuf {
        self.scratch.root.join("calls")
    }

    fn calls(&self) -> Vec<String> {
        let log = fs::read_to_string(self.log()).unwrap_or_default();
        log.lines().map(str::to_string).collect()
    }

    fn around(&self, wanted: impl Fn() -> bool + Send + 'static) -> Around {
        let opened = Arc::clone(&self.opened);
        Around {
            wanted: Box::new(wanted),
            project: Box::new(|session| (session == 1).then(|| "app".to_string())),
            open: Box::new(move |session| opened.lock().unwrap().push(session)),
            path: Some(self.scratch.root.clone().into()),
            id_wait: Duration::from_secs(10),
        }
    }

    fn teller(&self) -> Teller {
        Teller::new(self.around(|| true))
    }
}

fn ended(state: Answer) -> What {
    What::Ended {
        answer: 2,
        state,
        engine: None,
        model: None,
        problem: Some(Private("SECRET problem".into())),
    }
}

#[test]
fn an_end_that_is_ready_or_failed_is_told_and_no_other() {
    assert_eq!(Notice::of(&ended(Answer::Complete)), Some(Notice::Ready));
    assert_eq!(Notice::of(&ended(Answer::Failed)), Some(Notice::Failed));
    // Stopped by the owner, by a reload or as Rook closes.
    for quiet in [Answer::Stopped, Answer::Interrupted, Answer::Running] {
        assert_eq!(Notice::of(&ended(quiet)), None, "{quiet:?}");
    }
    let text = What::Text {
        answer: 2,
        text: Private("SECRET".into()),
    };
    assert_eq!(Notice::of(&text), None);
}

#[test]
fn only_a_window_known_to_be_behind_is_told_and_only_while_switched_on() {
    assert!(is_wanted(true, Some(false)));
    assert!(!is_wanted(true, Some(true)));
    assert!(!is_wanted(true, None));
    assert!(!is_wanted(false, Some(false)));
}

#[test]
fn it_names_the_project_and_nothing_of_the_chat() {
    let listed = |session, kind, path: &str| SessionView {
        session,
        title: Private("SECRET question".into()),
        folder: FolderView {
            kind,
            path: path.into(),
            missing: false,
            problem: None,
            picked: None,
            worktree: None,
        },
        doing: Doing::Nothing,
        used_ms: 0,
    };
    let sessions = [
        listed(1, "project", "/home/user/Documents/Projects/app"),
        listed(2, "home", "/home/user"),
    ];
    assert_eq!(project_of(&sessions, 1).as_deref(), Some("app"));
    assert_eq!(project_of(&sessions, 2), None);
    assert_eq!(project_of(&sessions, 3), None);
    // A worktree is named by its project too.
    let kept = "/home/user/Documents/Projects/.rook-worktrees/app/fix";
    let worktree = [listed(4, "project", kept)];
    assert_eq!(project_of(&worktree, 4).as_deref(), Some("app / fix"));

    let said = arguments(Notice::Ready, project_of(&sessions, 1).as_deref(), None);
    assert_eq!(
        said,
        [
            "--app-name=Rook",
            "--print-id",
            "--action=default=Open",
            "--",
            "An answer is ready",
            "Project: app"
        ]
    );
}

#[test]
fn a_name_cannot_add_markup_lines_or_length() {
    assert_eq!(
        body("<a href=x>&\n\u{202e}"),
        r"Project: &lt;a href=x&gt;&amp;\n\u{202e}"
    );
    let long = "é".repeat(MAX_NAME + 1);
    assert_eq!(body(&long), format!("Project: {}", "é".repeat(MAX_NAME)));
}

#[test]
fn each_chat_has_one_notification_which_the_next_one_replaces() {
    let desktop = Desktop::new();
    let mut teller = desktop.teller();
    teller.tell(1, Notice::Waits).unwrap();
    teller.tell(2, Notice::Failed).unwrap();
    teller.tell(1, Notice::Ready).unwrap();
    assert_eq!(
        desktop.calls(),
        [
            "--app-name=Rook|--print-id|--action=default=Open|--|Rook waits for your permission|Project: app|",
            "--app-name=Rook|--print-id|--action=default=Open|--|An answer failed|",
            "--app-name=Rook|--print-id|--action=default=Open|--replace-id=41|--|An answer is ready|Project: app|",
        ]
    );
}

/// Looks until `done`, at most 10 s.
fn look_until(teller: &mut Teller, done: impl Fn(&Teller) -> bool) {
    let limit = Instant::now() + Duration::from_secs(10);
    while !done(teller) {
        assert!(Instant::now() < limit, "it did not happen");
        teller.look();
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_click_opens_the_chat_it_was_for_and_a_close_opens_nothing() {
    let desktop = Desktop::new();
    let mut teller = desktop.teller();
    teller.tell(1, Notice::Ready).unwrap();
    teller.tell(2, Notice::Ready).unwrap();
    teller.look();
    assert_eq!(desktop.opened(), [0; 0]);

    desktop.make("click2");
    look_until(&mut teller, |teller| teller.waiting.len() == 1);
    assert_eq!(desktop.opened(), [2]);
    desktop.make("close1");
    look_until(&mut teller, |teller| teller.waiting.is_empty());
    assert_eq!(desktop.opened(), [2]);
}

/// The program's words are never more than "clicked": another action, or a
/// chat's number, is nothing.
#[test]
fn only_the_click_action_counts() {
    let desktop = Desktop::new();
    desktop.program("echo 41\necho 7\necho default-not\nprintf default");
    let mut teller = desktop.teller();
    teller.tell(1, Notice::Ready).unwrap();
    look_until(&mut teller, |teller| teller.waiting.is_empty());
    assert_eq!(desktop.opened(), [0; 0]);

    // More than Rook keeps is dropped.
    desktop.program("echo 42\nhead -c 100000 /dev/zero\necho\necho default");
    teller.tell(1, Notice::Ready).unwrap();
    look_until(&mut teller, |teller| teller.waiting.is_empty());
    assert_eq!(desktop.opened(), [0; 0]);
}

/// A desktop without actions: the program shows it and ends, with an ID only.
#[test]
fn a_program_that_ends_at_once_leaves_nothing_waiting() {
    let desktop = Desktop::new();
    desktop.program("echo 41");
    let mut teller = desktop.teller();
    teller.tell(1, Notice::Ready).unwrap();
    look_until(&mut teller, |teller| teller.waiting.is_empty());
    assert_eq!(teller.shown.get(&1), Some(&41));
    assert_eq!(desktop.opened(), [0; 0]);
}

#[test]
fn a_newer_notification_of_a_chat_ends_the_older_ones_program() {
    let desktop = Desktop::new();
    let mut teller = desktop.teller();
    teller.tell(1, Notice::Waits).unwrap();
    let older = desktop.pid(1);
    teller.tell(1, Notice::Ready).unwrap();
    assert!(wait_gone(older), "the older program was left");
    assert_eq!(teller.waiting.len(), 1);
    // A click that was reported before the newer one came still counts.
    desktop.make("click2");
    let second = desktop.pid(2);
    while !group_signal::exited(second as libc::pid_t).unwrap() {
        thread::sleep(Duration::from_millis(10));
    }
    teller.tell(1, Notice::Ready).unwrap();
    assert_eq!(desktop.opened(), [1]);
}

#[test]
fn only_so_many_programs_wait_and_the_oldest_ends_first() {
    let desktop = Desktop::new();
    let mut teller = desktop.teller();
    for session in 0..=MOST_WAITING as i64 {
        teller.tell(session, Notice::Ready).unwrap();
    }
    assert!(wait_gone(desktop.pid(1)), "the oldest program was left");
    assert_eq!(teller.waiting.len(), MOST_WAITING);
    assert_eq!(teller.waiting[0].session, 1);
}

#[test]
fn the_thread_ends_its_programs_with_itself() {
    let desktop = Desktop::new();
    let notices = start(desktop.around(|| true)).unwrap();
    notices.0.send((1, Notice::Ready)).unwrap();
    notices.0.send((2, Notice::Ready)).unwrap();
    let (first, second) = (desktop.pid(1), desktop.pid(2));
    drop(notices);
    assert!(wait_gone(first) && wait_gone(second), "a program was left");
}

#[test]
fn the_thread_hears_a_click_while_it_waits() {
    let desktop = Desktop::new();
    let notices = start(desktop.around(|| true)).unwrap();
    notices.0.send((1, Notice::Ready)).unwrap();
    desktop.make("click1");
    let limit = Instant::now() + Duration::from_secs(10);
    while desktop.opened().is_empty() && Instant::now() < limit {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(desktop.opened(), [1]);
}

/// Not a test: a stand-in for Rook that ends while a notification waits. Does
/// nothing when run by hand.
#[test]
#[ignore]
fn fake_rook_waiting() {
    let Some(pid_file) = std::env::var_os("ROOK_FAKE_PID_FILE") else {
        return;
    };
    let pid_file = PathBuf::from(pid_file);
    let desktop = Desktop::new();
    desktop.program(&format!(
        "echo $$ > '{}'\necho 41\nexec sleep 300",
        pid_file.display()
    ));
    let notices = start(desktop.around(|| true)).unwrap();
    notices.0.send((1, Notice::Ready)).unwrap();
    read_pid(&pid_file);
    // Ends the process at once: no destructor runs, as in a crash.
    std::process::exit(0);
}

#[test]
fn a_waiting_program_goes_when_rook_crashes() {
    crate::test_wall::require();
    let pid_file = temp_file("notice");
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "notices::tests::fake_rook_waiting"])
        .env("ROOK_FAKE_PID_FILE", &pid_file)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(wait_gone(read_pid(&pid_file)), "the program outlived Rook");
    let _ = fs::remove_file(pid_file);
}

#[test]
fn a_click_brings_the_window_up_on_a_chat_that_is_still_there() {
    let app = mock_builder().build(mock_context(noop_assets())).unwrap();
    crate::tests::main_window(&app);
    let sent = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&sent);
    app.listen_any(OPEN_EVENT, move |event| {
        seen.lock().unwrap().push(event.payload().to_string());
    });
    show_chat(app.handle(), 3, false);
    assert_eq!(*sent.lock().unwrap(), [""; 0]);
    show_chat(app.handle(), 4, true);
    assert_eq!(*sent.lock().unwrap(), ["4"]);
}

#[test]
fn nothing_is_sent_when_it_is_not_wanted_or_the_program_is_missing() {
    let desktop = Desktop::new();
    let mut quiet = Teller::new(desktop.around(|| false));
    assert_eq!(quiet.tell(1, Notice::Ready), Ok(()));

    let mut without = desktop.teller();
    without.around.path = Some(desktop.scratch.root.join("empty").into());
    assert_eq!(without.tell(1, Notice::Ready), Ok(()));
    without.around.path = None;
    assert_eq!(without.tell(1, Notice::Ready), Ok(()));
    assert_eq!(desktop.calls(), [""; 0]);
}

/// A folder named from where Rook runs could hold anybody's program.
#[test]
fn only_an_absolute_folder_of_path_is_searched_for_a_program_that_runs() {
    let desktop = Desktop::new();
    let root = desktop.scratch.root.clone();
    let here = std::env::current_dir().unwrap();
    let up: PathBuf = here.components().skip(1).map(|_| "..").collect();
    let relative = up.join(root.strip_prefix("/").unwrap());
    assert!(relative.join(PROGRAM).is_file());
    assert_eq!(find_program(Some(relative.as_os_str())), None);
    assert_eq!(
        find_program(Some(root.as_os_str())),
        Some(root.join(PROGRAM))
    );

    let not_runnable = fs::Permissions::from_mode(0o644);
    fs::set_permissions(root.join(PROGRAM), not_runnable).unwrap();
    assert_eq!(find_program(Some(root.as_os_str())), None);
}

#[test]
fn a_program_that_hangs_or_fails_is_reported_and_holds_up_no_later_one() {
    let desktop = Desktop::new();
    desktop.program("exec sleep 60");
    let mut teller = desktop.teller();
    teller.around.id_wait = Duration::from_millis(200);
    let began = Instant::now();
    assert_eq!(teller.tell(1, Notice::Ready), Ok(()));
    assert!(began.elapsed() < Duration::from_secs(30));

    desktop.program("exit 3");
    teller.around.id_wait = Duration::from_secs(10);
    let why = teller.tell(1, Notice::Ready).unwrap_err();
    assert!(why.contains("exit status: 3"), "{why}");
    assert!(teller.waiting.is_empty(), "the hanging one was left");

    // One that prints no ID still counts, and replaces nothing later.
    desktop.program("exit 0");
    assert_eq!(teller.tell(1, Notice::Ready), Ok(()));
    assert!(teller.shown.is_empty());
}

#[test]
fn a_chat_event_reaches_the_program_off_its_own_thread() {
    let desktop = Desktop::new();
    let app = mock_builder().build(mock_context(noop_assets())).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    let around = desktop.around(move || {
        seen.lock()
            .unwrap()
            .push(thread::current().name().map(String::from));
        true
    });
    app.manage(start(around).unwrap());

    let event = |what| ChatEvent {
        session: 1,
        seq: 1,
        what,
    };
    tell(app.handle(), &event(ended(Answer::Stopped)));
    tell(app.handle(), &event(ended(Answer::Complete)));
    let limit = Instant::now() + Duration::from_secs(10);
    while desktop.calls().is_empty() && Instant::now() < limit {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(desktop.calls().len(), 1);
    assert_eq!(*asked.lock().unwrap(), [Some("rook-notices".to_string())]);
}
