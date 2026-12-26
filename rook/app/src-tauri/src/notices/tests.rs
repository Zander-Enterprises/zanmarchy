//! When a notification comes, what it says and what becomes of the program. The
//! program is a stand-in, so nothing reaches a desktop.

use std::fs;
use std::sync::Mutex;

use tauri::test::{mock_builder, mock_context, noop_assets};

use super::*;
use crate::chat::folders::Doing;
use crate::chat::view::{FolderView, Private};
use crate::instance::tests::Scratch;
use crate::test_program;

/// A folder with a stand-in `notify-send`, which writes down each call and
/// prints the call's number plus 40.
struct Desktop {
    scratch: Scratch,
}

impl Desktop {
    fn new() -> Desktop {
        let desktop = Desktop {
            scratch: Scratch::new(),
        };
        let log = desktop.log().display().to_string();
        desktop.program(&format!(
            "printf '%s|' \"$@\" >> '{log}'\necho >> '{log}'\necho $((40 + $(wc -l < '{log}')))"
        ));
        desktop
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
        Around {
            wanted: Box::new(wanted),
            project: Box::new(|session| (session == 1).then(|| "app".to_string())),
            path: Some(self.scratch.root.clone().into()),
            limit: Duration::from_secs(10),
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
        },
        doing: Doing::Nothing,
        used_ms: 0,
    };
    let sessions = [
        listed(1, "project", "/home/sam/Documents/Projects/app"),
        listed(2, "home", "/home/sam"),
    ];
    assert_eq!(project_of(&sessions, 1).as_deref(), Some("app"));
    assert_eq!(project_of(&sessions, 2), None);
    assert_eq!(project_of(&sessions, 3), None);

    let said = arguments(Notice::Ready, project_of(&sessions, 1).as_deref(), None);
    assert_eq!(
        said,
        [
            "--app-name=Rook",
            "--print-id",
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
            "--app-name=Rook|--print-id|--|Rook waits for your permission|Project: app|",
            "--app-name=Rook|--print-id|--|An answer failed|",
            "--app-name=Rook|--print-id|--replace-id=41|--|An answer is ready|Project: app|",
        ]
    );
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
    teller.around.limit = Duration::from_millis(200);
    let began = Instant::now();
    let why = teller.tell(1, Notice::Ready).unwrap_err();
    assert!(why.contains("timed out"), "{why}");
    assert!(began.elapsed() < Duration::from_secs(30));

    desktop.program("exit 3");
    teller.around.limit = Duration::from_secs(10);
    let why = teller.tell(1, Notice::Ready).unwrap_err();
    assert!(why.contains("exit status: 3"), "{why}");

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
