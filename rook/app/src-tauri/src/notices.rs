//! The desktop's notification when an answer is ready, has failed or waits for
//! the owner, and Rook's window isn't in front. See docs/rook-chat.md.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::ask;
use crate::chat::Chats;
use crate::chat::folders::SessionView;
use crate::chat::view::{ChatEvent, State as Answer, What};
use crate::git::read::plain;
use crate::prefs::{self, Store};
use crate::runtime::proc::{Proc, own_session_ending_with_rook};

/// The label of Rook's own web view and of its window.
pub const WINDOW: &str = "main";
/// Sent to the window with the number of the chat whose notification was
/// clicked.
const OPEN_EVENT: &str = "rook://open-chat";
/// The system's program that shows a notification.
const PROGRAM: &str = "notify-send";
/// The action a desktop takes as a click on the notification itself.
const CLICK: &str = "default";
const ID_WAIT: Duration = Duration::from_secs(1);
/// How often the waiting programs are looked at.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// The most programs that wait for a click at once.
const MOST_WAITING: usize = 8;
/// The most of a program's output that is kept, in bytes.
const MOST_PRINTED: usize = 256;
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
/// which is the start of the question. An action makes the program wait, and
/// print the action's name if the notification is clicked. A desktop without
/// actions shows it and the program ends.
fn arguments(notice: Notice, project: Option<&str>, replaces: Option<u32>) -> Vec<String> {
    let mut list = vec!["--app-name=Rook".to_string(), "--print-id".to_string()];
    list.push(format!("--action={CLICK}=Open"));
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
    /// The owner clicked the notification of a chat.
    open: Box<dyn Fn(i64) + Send>,
    /// `PATH`, where the program is looked for.
    path: Option<OsString>,
    /// How long a new program is waited for to print the notification's ID.
    id_wait: Duration,
}

struct Teller {
    around: Around,
    /// The last notification of each chat, which the next one replaces.
    shown: HashMap<i64, u32>,
    /// Oldest first, at most one of a chat and `MOST_WAITING` altogether.
    waiting: Vec<Waiting>,
}

impl Teller {
    fn new(around: Around) -> Teller {
        Teller {
            around,
            shown: HashMap::new(),
            waiting: Vec::new(),
        }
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
        if let Some(at) = self.waiting.iter().position(|old| old.session == session) {
            report(self.finish(at));
        }
        let replaces = self.shown.get(&session).copied();
        let arguments = arguments(notice, project.as_deref(), replaces);
        let started = Waiting::start(&program, &arguments, session)
            .map_err(|error| format!("{PROGRAM}: {}", error.kind()))?;
        self.waiting.push(started);
        self.await_id()?;
        if self.waiting.len() > MOST_WAITING {
            report(self.finish(0));
        }
        Ok(())
    }

    /// Waits a moment for the newest program's ID, which a next notification of
    /// the chat needs. Reports a program that failed at once.
    fn await_id(&mut self) -> Result<(), String> {
        let Some(at) = self.waiting.len().checked_sub(1) else {
            return Ok(());
        };
        let until = Instant::now() + self.around.id_wait;
        loop {
            let has_ended = self.waiting[at].proc.has_ended();
            self.note(at);
            if has_ended {
                return self.finish(at);
            }
            if self.waiting[at].id().is_some() || Instant::now() >= until {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Reads what the program at `at` printed, and keeps the ID.
    fn note(&mut self, at: usize) {
        let waiting = &mut self.waiting[at];
        waiting.read();
        if let Some(id) = waiting.id() {
            self.shown.insert(waiting.session, id);
        }
    }

    /// Ends the program at `at`, and acts on a click that it reported.
    fn finish(&mut self, at: usize) -> Result<(), String> {
        // Asked before the last read, so that an ended one's words are all read.
        let has_ended = self.waiting[at].proc.has_ended();
        self.note(at);
        let mut waiting = self.waiting.remove(at);
        let status = waiting.proc.stop(Duration::ZERO);
        if waiting.clicked() {
            (self.around.open)(waiting.session);
            return Ok(());
        }
        match status {
            Some(status) if has_ended && !status.success() => {
                Err(format!("{PROGRAM} ended with {status}"))
            }
            _ => Ok(()),
        }
    }

    /// Finishes each program that has ended.
    fn look(&mut self) {
        let mut at = 0;
        while at < self.waiting.len() {
            if self.waiting[at].proc.has_ended() {
                report(self.finish(at));
            } else {
                self.note(at);
                at += 1;
            }
        }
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

/// A `notify-send` that waits for its notification to be clicked or closed.
/// Dropping it ends the program.
struct Waiting {
    session: i64,
    proc: Proc,
    output: UnixStream,
    printed: Vec<u8>,
}

impl Waiting {
    /// Starts the program. The kernel ends it with the calling thread, so only
    /// a thread that lives as long as Rook may call this.
    fn start(program: &Path, arguments: &[String], session: i64) -> io::Result<Waiting> {
        // A socket, not a pipe, so that reading it never blocks.
        let (output, theirs) = UnixStream::pair()?;
        output.set_nonblocking(true)?;
        let mut command = Command::new(program);
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::from(OwnedFd::from(theirs)))
            .stderr(Stdio::null());
        own_session_ending_with_rook(&mut command);
        Ok(Waiting {
            session,
            proc: Proc::new(command.spawn()?),
            output,
            printed: Vec::new(),
        })
    }

    /// Takes what the program has printed so far.
    fn read(&mut self) {
        let mut part = [0; 64];
        while self.printed.len() < MOST_PRINTED {
            // An error means nothing is there yet.
            match self.output.read(&mut part) {
                Ok(0) | Err(_) => break,
                Ok(length) => self.printed.extend_from_slice(&part[..length]),
            }
        }
    }

    fn lines(&self) -> impl Iterator<Item = &[u8]> {
        let whole = self.printed.split_inclusive(|&byte| byte == b'\n');
        whole.filter_map(|line| line.strip_suffix(b"\n"))
    }

    /// The notification's ID, which `--print-id` puts first.
    fn id(&self) -> Option<u32> {
        std::str::from_utf8(self.lines().next()?).ok()?.parse().ok()
    }

    /// Whether the program named the action of a click.
    fn clicked(&self) -> bool {
        self.lines().any(|line| line == CLICK.as_bytes())
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.proc.stop(Duration::ZERO);
    }
}

fn report(result: Result<(), String>) {
    if let Err(why) = result {
        eprintln!("Rook could not show a notification: {why}");
    }
}

/// The way to the thread that sends, so that a slow program holds up nothing.
struct Notices(Sender<(i64, Notice)>);

fn start(around: Around) -> io::Result<Notices> {
    let (sender, asked) = mpsc::channel();
    let mut teller = Teller::new(around);
    thread::Builder::new()
        .name("rook-notices".into())
        .spawn(move || serve(&mut teller, &asked))?;
    Ok(Notices(sender))
}

/// Sends what is asked for, and looks at the waiting programs in between.
fn serve(teller: &mut Teller, asked: &Receiver<(i64, Notice)>) {
    loop {
        let next = if teller.waiting.is_empty() {
            asked.recv().map_err(RecvTimeoutError::from)
        } else {
            asked.recv_timeout(LOOK_EVERY)
        };
        match next {
            Ok((session, notice)) => report(teller.tell(session, notice)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        teller.look();
    }
}

/// Brings Rook up on a clicked notification's chat, or only brings it up if the
/// chat is gone. The page does the opening, as for a click in its list.
fn show_chat<R: tauri::Runtime>(app: &AppHandle<R>, session: i64, is_there: bool) {
    let Some(window) = app.get_webview_window(WINDOW) else {
        return;
    };
    if is_there {
        // Fails only while the window closes.
        let _ = app.emit(OPEN_EVENT, session);
    }
    ask::bring_forward(&window);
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
    let (for_focus, for_names, for_clicks) = (app.clone(), app.clone(), app.clone());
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
        open: Box::new(move |session| {
            let chats = for_clicks.try_state::<Arc<Chats>>();
            let listed = chats.and_then(|chats| chats.sessions().ok());
            let is_there = listed.is_some_and(|all| all.iter().any(|one| one.session == session));
            show_chat(&for_clicks, session, is_there);
        }),
        path: std::env::var_os("PATH"),
        id_wait: ID_WAIT,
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
