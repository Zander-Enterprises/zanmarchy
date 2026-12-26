//! The desktop's notification when an answer is ready, has failed or waits for
//! the owner, and Rook's window isn't in front. See docs/rook-chat.md.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, State};

use crate::chat::Chats;
use crate::chat::folders::SessionView;
use crate::chat::view::{ChatEvent, State as Answer, What};
use crate::git::read::plain;
use crate::prefs::{self, Store};

/// The label of Rook's own web view and of its window.
pub const WINDOW: &str = "main";
/// The system's program that shows a notification.
const PROGRAM: &str = "notify-send";
/// How long it may take before Rook ends it.
const TIME_LIMIT: Duration = Duration::from_secs(5);
/// The most of a project's name that is shown, in characters.
const MAX_NAME: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Ready,
    Failed,
    Waits,
}

impl Notice {
    /// None for what the owner isn't told of, such as an answer that was
    /// stopped.
    fn of(what: &What) -> Option<Notice> {
        match what {
            What::Ask { .. } => Some(Notice::Waits),
            What::Ended { state, .. } if *state == Answer::Complete => Some(Notice::Ready),
            What::Ended { state, .. } if *state == Answer::Failed => Some(Notice::Failed),
            _ => None,
        }
    }

    fn words(self) -> &'static str {
        match self {
            Notice::Ready => "An answer is ready",
            Notice::Failed => "An answer failed",
            Notice::Waits => "Rook waits for your permission",
        }
    }
}

/// The name of the project `session` works in. Home has none.
fn project_of(sessions: &[SessionView], session: i64) -> Option<String> {
    let found = sessions.iter().find(|listed| listed.session == session)?;
    if found.folder.kind != "project" {
        return None;
    }
    let name = Path::new(&found.folder.path).file_name()?;
    Some(name.to_string_lossy().into_owned())
}

/// `name` as a notification can hold it: a desktop may read `<b>` and links in
/// the body.
fn body(name: &str) -> String {
    let short: String = name.chars().take(MAX_NAME).collect();
    let escaped = plain(&short, false)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!("Project: {escaped}")
}

/// The program's arguments. Nothing of the chat is in them: not its title,
/// which is the start of the question.
fn arguments(notice: Notice, project: Option<&str>, replaces: Option<u32>) -> Vec<String> {
    let mut list = vec!["--app-name=Rook".to_string(), "--print-id".to_string()];
    list.extend(replaces.map(|id| format!("--replace-id={id}")));
    list.push("--".to_string());
    list.push(notice.words().to_string());
    list.extend(project.map(body));
    list
}

/// What sending needs to know from the rest of Rook.
struct Around {
    /// Whether the owner wants to be told now.
    wanted: Box<dyn Fn() -> bool + Send>,
    project: Box<dyn Fn(i64) -> Option<String> + Send>,
    /// `PATH`, where the program is looked for.
    path: Option<OsString>,
    limit: Duration,
}

struct Teller {
    around: Around,
    /// The last notification of each chat, which the next one replaces.
    shown: HashMap<i64, u32>,
}

impl Teller {
    fn new(around: Around) -> Teller {
        let shown = HashMap::new();
        Teller { around, shown }
    }

    /// Shows `notice` of `session`, if the owner wants it and the program is
    /// there.
    fn tell(&mut self, session: i64, notice: Notice) -> Result<(), String> {
        if !(self.around.wanted)() {
            return Ok(());
        }
        let Some(program) = find_program(self.around.path.as_deref()) else {
            return Ok(());
        };
        let project = (self.around.project)(session);
        let replaces = self.shown.get(&session).copied();
        let arguments = arguments(notice, project.as_deref(), replaces);
        if let Some(id) = run(&program, &arguments, self.around.limit)? {
            self.shown.insert(session, id);
        }
        Ok(())
    }
}

/// The program in one of the absolute folders of `path`.
fn find_program(path: Option<&OsStr>) -> Option<PathBuf> {
    let runs = |file: &PathBuf| {
        let found = file.metadata();
        found.is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
    };
    std::env::split_paths(path?)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(PROGRAM))
        .find(runs)
}

/// Runs the program and returns the notification's ID, if it printed one.
fn run(program: &Path, arguments: &[String], limit: Duration) -> Result<Option<u32>, String> {
    let failed = |error: io::Error| format!("{PROGRAM}: {}", error.kind());
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    let status = wait(&mut child, limit).map_err(failed)?;
    if !status.success() {
        return Err(format!("{PROGRAM} ended with {status}"));
    }
    let mut printed = [0; 32];
    let out = child.stdout.as_mut();
    let length = out.map_or(Ok(0), |out| out.read(&mut printed));
    let printed = String::from_utf8_lossy(&printed[..length.map_err(failed)?]);
    Ok(printed.trim().parse().ok())
}

/// Waits for `child`, and ends it after `limit`.
fn wait(child: &mut Child, limit: Duration) -> io::Result<ExitStatus> {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        thread::sleep(Duration::from_millis(20));
    }
    // Its own child, not yet reaped, so the signal reaches no other process.
    child.kill()?;
    child.wait()?;
    Err(io::ErrorKind::TimedOut.into())
}

/// The way to the thread that sends, so that a slow program holds up nothing.
struct Notices(Sender<(i64, Notice)>);

fn start(around: Around) -> io::Result<Notices> {
    let (sender, waiting) = mpsc::channel();
    let mut teller = Teller::new(around);
    thread::Builder::new()
        .name("rook-notices".into())
        .spawn(move || {
            for (session, notice) in waiting {
                if let Err(why) = teller.tell(session, notice) {
                    eprintln!("Rook could not show a notification: {why}");
                }
            }
        })?;
    Ok(Notices(sender))
}

/// Takes each event of the chat, and returns at once.
pub fn tell<R: tauri::Runtime>(app: &AppHandle<R>, event: &ChatEvent) {
    if let Some(notice) = Notice::of(&event.what)
        && let Some(notices) = app.try_state::<Notices>()
    {
        // The thread is gone only as Rook ends.
        let _ = notices.0.send((event.session, notice));
    }
}

/// Whether to tell: switched on, and the window is known not to be in front.
fn is_wanted(switched_on: bool, focused: Option<bool>) -> bool {
    switched_on && focused == Some(false)
}

fn around<R: tauri::Runtime>(app: &AppHandle<R>) -> Around {
    let (for_focus, for_names) = (app.clone(), app.clone());
    Around {
        wanted: Box::new(move || {
            let switched_on = for_focus.state::<Arc<Store>>().now().notify;
            let window = for_focus.get_webview_window(WINDOW);
            let focused = window.and_then(|window| window.is_focused().ok());
            is_wanted(switched_on, focused)
        }),
        project: Box::new(move |session| {
            let chats = for_names.try_state::<Arc<Chats>>()?;
            project_of(&chats.sessions().ok()?, session)
        }),
        path: std::env::var_os("PATH"),
        limit: TIME_LIMIT,
    }
}

/// Needs `prefs::plugin`.
pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-notices")
        .setup(|app, _| {
            app.manage(start(around(app))?);
            Ok(())
        })
        .build()
}

/// Whether notifications are switched on.
#[tauri::command]
pub async fn notices_on(prefs: State<'_, Arc<Store>>) -> Result<bool, String> {
    prefs::off_main(prefs, |prefs| Ok(prefs.now().notify)).await
}

/// Switches notifications on or off.
#[tauri::command]
pub async fn notices_set(prefs: State<'_, Arc<Store>>, on: bool) -> Result<(), String> {
    prefs::off_main(prefs, move |prefs| {
        prefs.change(|prefs| prefs.notify = on).map(drop)
    })
    .await
}

#[cfg(test)]
mod tests;
