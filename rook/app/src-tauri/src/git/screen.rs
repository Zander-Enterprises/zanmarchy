//! The Git screen's place in the app: the one `Git` and the one `Rule` Rook
//! holds, and the commands of the screen's frame. The commands run off the main
//! thread and take a repository by its ID, never by a path. See
//! docs/rook-git.md.

use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::plugin::TauriPlugin;
use tauri::{Manager, State};

use super::forgejo::{Failure, Trouble};
use super::read::{hex, plain};
use super::remember;
use super::repos;
use super::rule::{HostKind, Look, No, Outlook, Rule, Side, Why};
use super::run::{Deadline, Git, GitError, redact};
use super::shared_run::{NoResult, SharedRun};
use super::trash::Trash;
use super::worktrees::remove;
use crate::chat::folders::folder_label;
use crate::store::file::data_home;

/// How long looking at every repository may take. One it leaves no time for is
/// listed as unknown.
const LOOK_LIMIT: Duration = Duration::from_secs(30);

/// How many repositories are looked at side by side.
pub(super) const LOOK_AT_ONCE: usize = 8;

/// How long Forgejo may take to list its repositories.
const ASK_LIMIT: Duration = Duration::from_secs(60);

/// How long a command waits for the list of repositories, to find the one with
/// its ID.
const LIST_LIMIT: Duration = Duration::from_secs(10);

/// What a caller waits beyond those limits, which don't stop a read of a
/// folder that never answers.
const GRACE: Duration = Duration::from_secs(5);

const MISTAKE: &str = "Rook made a mistake; try it again";

/// What the Git screen's commands work with.
pub struct Tools {
    pub git: Arc<Git>,
    pub rule: Rule,
    home: PathBuf,
    data: PathBuf,
    /// However often a page asks, and however many pages.
    looks: SharedRun<Result<ScreenView, Problem>>,
    asks: SharedRun<Result<(), Problem>>,
    lists: SharedRun<Result<Vec<PathBuf>, Problem>>,
}

/// In Tauri's state. Nothing is opened before the screen asks, and a missing
/// `git` is looked for again each time.
pub struct Desk {
    open: Box<dyn Fn() -> Result<Tools, Problem> + Send + Sync>,
    tools: Mutex<Option<Arc<Tools>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// `git` is missing or too old.
    NoGit,
    /// The repository is not in the projects folder any more.
    NoRepository,
    /// The push rule said no.
    Refused,
    /// The owner has to answer the one-time "GitHub only" question first.
    ConfirmGithubOnly,
    /// What the owner confirmed no longer holds: ask again with the new facts.
    AskAgain,
    /// The server's branch is not at the commit here: push it first.
    NotPushed,
    /// Files with the owner's changes are in the way of a switch.
    LocalChanges,
    /// Files that Git ignores or does not track are.
    InTheWay,
    /// The owner stopped it.
    Stopped,
    Other,
}

/// Why a command failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub kind: ProblemKind,
    /// For the owner.
    pub message: String,
}

impl Problem {
    pub(super) fn new(kind: ProblemKind, message: impl Into<String>) -> Problem {
        let message = message.into();
        Problem { kind, message }
    }

    pub(super) fn other(message: impl ToString) -> Problem {
        Problem::new(ProblemKind::Other, message.to_string())
    }
}

impl From<GitError> for Problem {
    fn from(error: GitError) -> Problem {
        let kind = match error {
            GitError::Missing | GitError::TooOld(_) => ProblemKind::NoGit,
            GitError::Cancelled => ProblemKind::Stopped,
            GitError::Refused(_) => ProblemKind::AskAgain,
            _ => ProblemKind::Other,
        };
        Problem::new(kind, error.to_string())
    }
}

/// `HostKind` in the words of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KindView {
    ForgejoFirst,
    GithubOnly,
    ThisPc,
    /// Neither Forgejo nor GitHub, but a third host.
    Elsewhere,
    Unknown,
}

/// What a host's side can do with a repository, as the rule sees it now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Write,
    /// Writing starts with the one-time "GitHub only" question.
    AsksFirst,
    ReadOnly,
    /// No remote of the repository is on this host.
    NoNetwork,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SideView {
    /// Whether the repository is listed under this host.
    pub listed: bool,
    pub remote: Option<String>,
    pub access: Access,
    /// Why it isn't `Write`. None too while Forgejo was never reached: that is
    /// `ForgejoView::reached`, for all repositories at once.
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RepositoryView {
    /// The exact bytes of its path in hex, which the commands take.
    pub id: String,
    pub name: String,
    pub path: String,
    /// A chat's worktree, which the page offers to remove.
    pub is_worktree: bool,
    pub kind: KindView,
    pub forgejo: SideView,
    pub github: SideView,
    /// `origin` leads to GitHub: what to do.
    pub origin_warning: Option<String>,
    /// What the "GitHub only" question is about, to show in it and to send
    /// back with a yes: the addresses on GitHub, one per line.
    pub to_confirm: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ForgejoView {
    /// Whether Rook has ever reached it. Until then it refuses every push.
    pub reached: bool,
    /// Why there is no answer from it now.
    pub problem: Option<Failure>,
}

/// The host and the repository's ID the screen showed last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LastView {
    pub host: Option<Side>,
    pub repository: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ScreenView {
    pub repositories: Vec<RepositoryView>,
    pub forgejo: ForgejoView,
    pub last: LastView,
}

impl Desk {
    pub(super) fn new(open: impl Fn() -> Result<Tools, Problem> + Send + Sync + 'static) -> Desk {
        Desk {
            open: Box::new(open),
            tools: Mutex::new(None),
        }
    }

    /// The shared tools, opened by the first call that can.
    pub fn tools(&self) -> Result<Arc<Tools>, Problem> {
        let mut tools = self.tools.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tools) = &*tools {
            return Ok(Arc::clone(tools));
        }
        let opened = Arc::new((self.open)()?);
        *tools = Some(Arc::clone(&opened));
        Ok(opened)
    }
}

impl Tools {
    fn new(git: Arc<Git>, rule: Rule, home: PathBuf, data: PathBuf) -> Tools {
        Tools {
            git,
            rule,
            home,
            data,
            looks: SharedRun::new(LOOK_LIMIT + GRACE),
            asks: SharedRun::new(ASK_LIMIT + GRACE),
            lists: SharedRun::new(LIST_LIMIT),
        }
    }

    /// With the owner's own `git`, home folder and data folder.
    fn open_default() -> Result<Tools, Problem> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let home = home
            .filter(|home| home.is_absolute())
            .ok_or_else(|| Problem::other("HOME is not an absolute path"))?;
        let data = data_home(|name| std::env::var_os(name)).map_err(Problem::other)?;
        let rule = Rule::open(remember::path(&data));
        Ok(Tools::new(Arc::new(Git::find()?), rule, home, data))
    }

    pub(super) fn home(&self) -> &Path {
        &self.home
    }

    /// The owner's Trash, or the test's temporary one.
    pub(super) fn trash(&self) -> Trash {
        Trash::at(self.data.join("Trash"))
    }

    /// The repository with this ID, if the screen may still work in it.
    pub fn repository(&self, id: &str) -> Result<PathBuf, Problem> {
        let found = self
            .repositories()?
            .into_iter()
            .find(|repo| id_of(repo) == id);
        found.ok_or_else(|| {
            let message = "This repository is not in ~/Documents/Projects any more";
            Problem::new(ProblemKind::NoRepository, message)
        })
    }

    /// The repository in the project folder `at`, if Rook may work in it.
    pub fn repository_at(&self, at: &Path) -> Result<PathBuf, Problem> {
        let real = at.canonicalize().map_err(Problem::other)?;
        let found = self.repositories()?.into_iter().find(|repo| *repo == real);
        found.ok_or_else(|| {
            let message = "This project has no Git repository that Rook may work in";
            Problem::new(ProblemKind::NoRepository, message)
        })
    }

    /// Every repository the screen lists. Gives up on a projects folder that
    /// never answers.
    pub(super) fn repositories(&self) -> Result<Vec<PathBuf>, Problem> {
        let home = self.home.clone();
        let listed = self.lists.run(move || list(&home));
        listed.map_err(|no| {
            Problem::other(match no {
                NoResult::StillRunning => {
                    "The folder ~/Documents/Projects is not answering, so nothing was done. Try again in a while."
                }
                NoResult::Panicked => MISTAKE,
            })
        })?
    }

    /// Every repository, by what is known now. It contacts no server.
    fn look(self: &Arc<Self>) -> Result<ScreenView, Problem> {
        let tools = Arc::clone(self);
        let looked = self.looks.run(move || tools.look_now());
        looked.unwrap_or_else(|no| {
            Err(Problem::other(match no {
                NoResult::StillRunning => {
                    "Rook is still looking for repositories, and a folder may not be answering. Try again in a while."
                }
                NoResult::Panicked => MISTAKE,
            }))
        })
    }

    fn look_now(&self) -> Result<ScreenView, Problem> {
        let paths = list(&self.home)?;
        let within = &Deadline::new(LOOK_LIMIT, None);
        let mut repositories = Vec::with_capacity(paths.len());
        for some in paths.chunks(LOOK_AT_ONCE) {
            std::thread::scope(|scope| {
                let looks: Vec<_> = some
                    .iter()
                    .map(|repo| scope.spawn(move || self.rule.look(&self.git, repo, within)))
                    .collect();
                for (repo, look) in some.iter().zip(looks) {
                    let failed = |_| Err(GitError::Start("Rook made a mistake".into()));
                    let mut shown = view(repo, look.join().unwrap_or_else(failed));
                    shown.is_worktree = remove::tree_of(&self.home, repo).is_ok();
                    repositories.push(shown);
                }
            });
        }
        let (reached, problem) = self.rule.forgejo();
        let (host, last) = self.rule.store.last();
        let is_last =
            |repo: &&PathBuf| last.as_deref() == Some(Path::new(&*repo.to_string_lossy()));
        Ok(ScreenView {
            repositories,
            forgejo: ForgejoView { reached, problem },
            last: LastView {
                host,
                repository: paths.iter().find(is_last).map(|repo| id_of(repo)),
            },
        })
    }

    /// Asks Forgejo for its repositories. Why it gave no answer is in the next
    /// `look`, but for an address that could not be saved.
    fn ask_forgejo(self: &Arc<Self>) -> Result<(), Problem> {
        let tools = Arc::clone(self);
        let asked = self.asks.run(move || {
            let within = Deadline::new(ASK_LIMIT, None);
            match tools.rule.refresh(&tools.git, &within) {
                Err(failure) if failure.kind == Trouble::NotSaved => Err(Problem::other(failure)),
                _ => Ok(()),
            }
        });
        asked.unwrap_or_else(|no| {
            Err(Problem::other(match no {
                NoResult::StillRunning => "Rook is still asking Forgejo. Try again in a while.",
                NoResult::Panicked => MISTAKE,
            }))
        })
    }

    fn remember(&self, host: Side, repository: Option<&str>) -> Result<(), Problem> {
        let repo = repository.map(|id| self.repository(id)).transpose()?;
        let saved = self.rule.store.remember_last(host, repo.as_deref());
        saved.map_err(Problem::other)
    }

    /// `asked` is the `to_confirm` the owner was shown. Rook can't tell the
    /// owner's yes from a call by the page's own code: the stored yes is no
    /// proof of the owner. So `exchange.rs` and #113 must not take it for one,
    /// and the rule asks Forgejo again at every push.
    fn confirm_github_only(&self, repository: &str, asked: &str) -> Result<(), Problem> {
        let repo = self.repository(repository)?;
        let within = Deadline::new(ASK_LIMIT, None);
        let confirmed = self
            .rule
            .confirm_github_only(&self.git, &repo, asked, &within);
        confirmed.map_err(|no| Problem::new(ProblemKind::Refused, shown(&no)))
    }
}

fn list(home: &Path) -> Result<Vec<PathBuf>, Problem> {
    repos::list(home).map_err(|e| {
        Problem::other(format!(
            "Rook can't read the folder ~/Documents/Projects: {e}"
        ))
    })
}

pub(crate) fn id_of(repo: &Path) -> String {
    hex(repo.as_os_str().as_bytes())
}

/// What the window may show of a text that names a remote: the name can be an
/// address with a token in it.
pub(super) fn shown(text: impl ToString) -> String {
    redact(&text.to_string())
}

fn view(repo: &Path, look: Result<Look, GitError>) -> RepositoryView {
    let look = look.unwrap_or_else(|error| unreadable(&error));
    let kind = match look.kind {
        HostKind::ForgejoFirst => KindView::ForgejoFirst,
        HostKind::GitHubOnly => KindView::GithubOnly,
        HostKind::Neither if look.on_third_host => KindView::Elsewhere,
        HostKind::Neither => KindView::ThisPc,
        HostKind::Unknown(_) => KindView::Unknown,
    };
    RepositoryView {
        id: id_of(repo),
        name: plain(&folder_label(repo), false),
        path: plain(&repo.to_string_lossy(), false),
        is_worktree: false,
        kind,
        // Only this kind is known not to be on Forgejo. The others are listed
        // under both, where their sides say what is missing.
        forgejo: side(kind != KindView::GithubOnly, look.forgejo),
        github: side(true, look.github),
        origin_warning: look.origin_warning.map(shown),
        to_confirm: look.to_confirm,
    }
}

fn side(listed: bool, outlook: Outlook) -> SideView {
    let access = match (&outlook.push, &outlook.remote) {
        (Ok(()), _) => Access::Write,
        (Err(_), None) => Access::NoNetwork,
        (Err(No::NotConfirmed), _) => Access::AsksFirst,
        (Err(_), _) => Access::ReadOnly,
    };
    let reason = match outlook.push {
        Ok(()) | Err(No::Unknown(Why::NeverReached)) => None,
        Err(no) => Some(shown(no)),
    };
    SideView {
        listed,
        remote: outlook.remote.map(|name| shown(plain(&name, false))),
        access,
        reason,
    }
}

/// A repository Git would not show the remotes of.
fn unreadable(error: &GitError) -> Look {
    let side = || Outlook {
        remote: None,
        push: Err(No::CannotRead(error.to_string())),
    };
    Look {
        kind: HostKind::Unknown(Why::NoAnswer(error.to_string())),
        on_third_host: false,
        forgejo: side(),
        github: side(),
        origin_warning: None,
        to_confirm: None,
    }
}

/// Holds the desk in Tauri's state.
pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    plugin_with(Desk::new(Tools::open_default))
}

pub(super) fn plugin_with<R: tauri::Runtime>(desk: Desk) -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-git")
        .setup(|app, _| {
            app.manage(Arc::new(desk));
            Ok(())
        })
        .build()
}

/// Runs a command's work where it may wait. Later commands of the Git screen
/// use it too.
pub async fn off_main<T: Send + 'static>(
    desk: State<'_, Arc<Desk>>,
    work: impl FnOnce(&Arc<Tools>) -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    let desk = Arc::clone(&desk);
    let done = tauri::async_runtime::spawn_blocking(move || {
        let tools = desk.tools()?;
        work(&tools)
    });
    done.await.unwrap_or_else(|_| Err(Problem::other(MISTAKE)))
}

/// `Tools::look`.
#[tauri::command]
pub async fn git_look(desk: State<'_, Arc<Desk>>) -> Result<ScreenView, Problem> {
    off_main(desk, Tools::look).await
}

/// `Tools::ask_forgejo`.
#[tauri::command]
pub async fn git_ask_forgejo(desk: State<'_, Arc<Desk>>) -> Result<(), Problem> {
    off_main(desk, Tools::ask_forgejo).await
}

/// `Tools::remember`.
#[tauri::command]
pub async fn git_remember(
    desk: State<'_, Arc<Desk>>,
    host: Side,
    repository: Option<String>,
) -> Result<(), Problem> {
    off_main(desk, move |tools| {
        tools.remember(host, repository.as_deref())
    })
    .await
}

/// `Tools::confirm_github_only`.
#[tauri::command]
pub async fn git_confirm_github_only(
    desk: State<'_, Arc<Desk>>,
    repository: String,
    asked: String,
) -> Result<(), Problem> {
    off_main(desk, move |tools| {
        tools.confirm_github_only(&repository, &asked)
    })
    .await
}

#[cfg(test)]
pub(super) mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    use serde_json::{Value, json};
    use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
    use tauri::{App, WebviewWindow};

    use super::super::test_repo::{TestRepo, script};
    use super::*;
    use crate::tests::{call, main_window};

    const FORGE: &str = "ssh://git@forge.example.com:2222/o";

    /// The commands on a made-up home folder, with a stand-in `ssh` and
    /// `forgejo-api`.
    struct Room {
        window: WebviewWindow<MockRuntime>,
        _app: App<MockRuntime>,
        s: TestRepo,
    }

    impl Room {
        fn new(name: &str) -> Room {
            let mut s = TestRepo::new(name);
            let bin = s.stand_ins();
            script(&bin.join("ssh"), "echo 'hostname forge.example.com'");
            script(
                &bin.join("forgejo-api"),
                &format!(
                    r#"case "$2" in
*page=1) echo '{{"data":[{{"name":"mine","ssh_url":"{FORGE}/mine.git"}}]}}' ;;
*) echo '{{"data":[]}}' ;;
esac"#
                ),
            );
            fs::create_dir_all(s.root.join("home/Documents/Projects")).unwrap();
            let (window, _app) = Room::start(&s);
            Room { window, _app, s }
        }

        fn start(s: &TestRepo) -> (WebviewWindow<MockRuntime>, App<MockRuntime>) {
            let (root, git) = (s.root.clone(), Arc::clone(&s.git));
            let desk = Desk::new(move || Ok(tools(&root, &git)));
            let app = app_with(desk);
            (main_window(&app), app)
        }

        /// Rook closed and opened again.
        fn restart(&mut self) {
            (self.window, self._app) = Room::start(&self.s);
        }

        /// A repository with these remotes, and its ID.
        fn repository(&self, name: &str, config: &str) -> String {
            let folder = self.s.root.join("home/Documents/Projects").join(name);
            fs::create_dir_all(&folder).unwrap();
            self.s.try_git_in(&folder, &["init", "--quiet"]).unwrap();
            let file = folder.join(".git/config");
            let text = fs::read_to_string(&file).unwrap();
            fs::write(&file, text + config).unwrap();
            id_of(&folder.canonicalize().unwrap())
        }

        fn call(&self, command: &str, arguments: Value) -> Result<Value, Value> {
            call(&self.window, command, arguments)
        }

        fn look(&self) -> Value {
            self.call("git_look", json!({})).unwrap()
        }
    }

    pub(in crate::git) fn tools(root: &Path, git: &Arc<Git>) -> Tools {
        let rule = Rule::open(remember::path(&root.join("data")));
        Tools::new(Arc::clone(git), rule, root.join("home"), root.join("data"))
    }

    fn app_with(desk: Desk) -> App<MockRuntime> {
        mock_builder()
            .plugin(plugin_with(desk))
            .invoke_handler(tauri::generate_handler![
                crate::git::screen::git_look,
                crate::git::screen::git_ask_forgejo,
                crate::git::screen::git_remember,
                crate::git::screen::git_confirm_github_only,
            ])
            .build(mock_context(noop_assets()))
            .unwrap()
    }

    #[test]
    fn the_window_gets_every_repository_with_both_sides() {
        let room = Room::new("screen-look");
        let secret = "s3cret";
        let mine = room.repository(
            "mine",
            &format!(
                "[remote \"origin\"]\n\turl = {FORGE}/mine.git\n\
                 [remote \"github\"]\n\turl = https://me:{secret}@github.com/o/mine\n"
            ),
        );
        room.repository(
            "hub",
            "[remote \"origin\"]\n\turl = https://github.com/o/hub\n",
        );
        room.repository("alone", "");
        room.repository("odd", "[filter \"x\"]\n\tclean = x\n");
        // A remote whose name is an address, and whose own address is unclear.
        let named = format!("[remote \"https://me:{secret}@github.com/o/x\"]\n\turl = /srv/a%b\n");
        room.repository("named", &named);

        let before = room.look();
        assert_eq!(before["repositories"][2]["forgejo"]["reason"], Value::Null);
        assert_eq!(before["forgejo"]["reached"], false);
        assert_eq!(before["forgejo"]["problem"]["kind"], "not_asked");
        for repository in before["repositories"].as_array().unwrap() {
            assert_eq!(repository["kind"], "unknown", "{repository}");
        }

        assert_eq!(room.call("git_ask_forgejo", json!({})), Ok(Value::Null));
        let view = room.look();
        assert_eq!(view["forgejo"], json!({ "reached": true, "problem": null }));
        assert_eq!(view["last"], json!({ "host": null, "repository": null }));
        let seen: Vec<_> = view["repositories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let (forgejo, github) = (&r["forgejo"], &r["github"]);
                let forgejo = json!([forgejo["listed"], forgejo["access"]]);
                let github = json!([github["listed"], github["access"]]);
                json!([r["name"], r["kind"], forgejo, github])
            })
            .collect();
        let none = json!([true, "no_network"]);
        let hidden = json!([false, "no_network"]);
        let expected = [
            json!(["alone", "this_pc", none, none]),
            json!(["hub", "github_only", hidden, [true, "asks_first"]]),
            json!([
                "mine",
                "forgejo_first",
                [true, "write"],
                [true, "read_only"]
            ]),
            json!(["named", "unknown", none, none]),
            json!(["odd", "unknown", none, none]),
        ];
        assert_eq!(seen, expected);
        assert_eq!(view["repositories"][2]["id"], mine);
        assert_eq!(view["repositories"][2]["github"]["remote"], "github");
        let reason = view["repositories"][3]["forgejo"]["reason"].to_string();
        assert!(reason.contains("***@github.com/o/x"), "{reason}");
        assert!(!view.to_string().contains(secret), "{view}");
    }

    #[test]
    fn a_remotes_name_is_shown_without_its_token() {
        let secret = "s3cret";
        let name = format!("https://me:{secret}@example.com/x");
        let push = Err(No::NoSuchRemote(name.clone()));
        let remote = Some(name);
        let side = side(true, Outlook { remote, push });
        assert_eq!(side.remote.as_deref(), Some("https://***@example.com/x"));
        assert!(!side.reason.unwrap().contains(secret));
    }

    /// `SharedRun` has the test that they don't pile up.
    #[test]
    fn looks_and_questions_to_forgejo_go_one_at_a_time() {
        let room = Room::new("screen-shared");
        let tools = Arc::new(tools(&room.s.root, &room.s.git));
        tools.look().unwrap();
        tools.ask_forgejo().unwrap();
        assert_eq!((tools.looks.count(), tools.asks.count()), (1, 1));
    }

    #[test]
    fn a_look_that_hangs_is_said_to_be_still_going_on() {
        let room = Room::new("screen-hangs");
        let mut tools = tools(&room.s.root, &room.s.git);
        tools.looks = SharedRun::new(Duration::from_millis(100));
        let (go, wait) = mpsc::channel::<()>();
        let hangs = move || {
            let _ = wait.recv();
            Err(Problem::other("too late"))
        };
        assert_eq!(tools.looks.run(hangs), Err(NoResult::StillRunning));
        let problem = Arc::new(tools).look().unwrap_err();
        assert!(problem.message.contains("still looking"), "{problem:?}");
        go.send(()).unwrap();
    }

    /// Otherwise a saved choice or the "GitHub only" question waits forever.
    #[test]
    fn a_projects_folder_that_never_answers_holds_up_no_command() {
        let room = Room::new("screen-list-hangs");
        let id = room.repository("mine", "");
        let mut tools = tools(&room.s.root, &room.s.git);
        tools.lists = SharedRun::new(Duration::from_millis(100));
        let (go, wait) = mpsc::channel::<()>();
        let hangs = move || {
            let _ = wait.recv();
            Err(Problem::other("too late"))
        };
        assert_eq!(tools.lists.run(hangs), Err(NoResult::StillRunning));
        let refused = [
            tools.remember(Side::Forgejo, Some(&id)),
            tools.confirm_github_only(&id, ""),
        ];
        for problem in refused.map(Result::unwrap_err) {
            assert!(problem.message.contains("not answering"), "{problem:?}");
        }
        go.send(()).unwrap();
    }

    #[test]
    fn a_remembered_repository_whose_folder_is_gone_is_not_chosen() {
        let mut room = Room::new("screen-gone");
        let id = room.repository("mine", "");
        room.repository("other", "");
        let choice = json!({ "host": "github", "repository": id });
        room.call("git_remember", choice).unwrap();
        let folder = room.s.root.join("home/Documents/Projects/mine");
        fs::rename(folder, room.s.root.join("moved")).unwrap();
        room.restart();
        let view = room.look();
        assert_eq!(
            view["last"],
            json!({ "host": "github", "repository": null })
        );
        assert_eq!(view["repositories"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn the_last_choice_comes_back_after_a_restart() {
        let mut room = Room::new("screen-last");
        let id = room.repository("mine", "");
        let choice = json!({ "host": "github", "repository": id });
        assert_eq!(room.call("git_remember", choice.clone()), Ok(Value::Null));
        room.restart();
        assert_eq!(room.look()["last"], choice);
        let none = json!({ "host": "forgejo", "repository": null });
        room.call("git_remember", none.clone()).unwrap();
        room.restart();
        assert_eq!(room.look()["last"], none);
    }

    #[test]
    fn a_github_only_repository_is_confirmed_once() {
        let room = Room::new("screen-confirm");
        let secret = "s3cret";
        let config = format!("[remote \"origin\"]\n\turl = https://me:{secret}@github.com/o/hub\n");
        let hub = room.repository("hub", &config);
        let alone = room.repository("alone", "");
        let confirm = |id: &str, asked: &Value| {
            let arguments = json!({ "repository": id, "asked": asked });
            room.call("git_confirm_github_only", arguments)
        };
        room.call("git_ask_forgejo", json!({})).unwrap();
        let view = room.look();
        let asked = &view["repositories"][1]["to_confirm"];
        let first = asked.as_str().unwrap().lines().next();
        assert_eq!(first, Some("https://***@github.com/o/hub"));
        let another = json!("https://github.com/o/another");
        assert_eq!(confirm(&hub, &another).unwrap_err()["kind"], "refused");
        assert_eq!(
            room.look()["repositories"][1]["github"]["access"],
            "asks_first"
        );

        assert_eq!(confirm(&hub, asked), Ok(Value::Null));
        let view = room.look();
        assert_eq!(view["repositories"][1]["github"]["access"], "write");
        assert_eq!(view["repositories"][1]["to_confirm"], Value::Null);
        assert_eq!(confirm(&alone, asked).unwrap_err()["kind"], "refused");
    }

    #[test]
    fn only_a_chats_worktree_is_said_to_be_one() {
        let room = Room::new("screen-worktree");
        room.repository("app", "");
        let projects = room.s.root.join("home/Documents/Projects");
        let app = projects.join("app");
        let commit = ["commit", "--quiet", "--allow-empty", "--message=First"];
        room.s.try_git_in(&app, &commit).unwrap();
        fs::create_dir_all(projects.join(".rook-worktrees/app")).unwrap();
        let add = ["worktree", "add", "--quiet", "../.rook-worktrees/app/x"];
        room.s.try_git_in(&app, &add).unwrap();
        let view = room.look();
        let mut seen: Vec<_> = view["repositories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| (one["name"].as_str().unwrap(), one["is_worktree"] == true))
            .collect();
        seen.sort();
        assert_eq!(seen, [("app", false), ("app / x", true)]);
    }

    /// A page can't point a command at any folder it likes.
    #[test]
    fn only_a_listed_repository_is_taken() {
        let room = Room::new("screen-outside");
        let outside = id_of(&room.s.repo);
        // Each command passes over what it does not take.
        let arguments = json!({ "host": "github", "repository": outside, "asked": "" });
        for command in ["git_remember", "git_confirm_github_only"] {
            let error = room.call(command, arguments.clone()).unwrap_err();
            assert_eq!(error["kind"], "no_repository", "{command}");
        }
    }

    #[test]
    fn a_missing_git_is_said_and_looked_for_again() {
        let s = TestRepo::new("screen-missing");
        let is_there = Arc::new(AtomicBool::new(false));
        let (root, git, there) = (s.root.clone(), Arc::clone(&s.git), Arc::clone(&is_there));
        let app = app_with(Desk::new(move || {
            if !there.load(Ordering::SeqCst) {
                return Err(GitError::Missing.into());
            }
            Ok(tools(&root, &git))
        }));
        let window = main_window(&app);
        let error = call(&window, "git_look", json!({})).unwrap_err();
        assert_eq!(error["kind"], "no_git");
        assert!(error["message"].as_str().unwrap().contains("pacman"));
        is_there.store(true, Ordering::SeqCst);
        let view = call(&window, "git_look", json!({})).unwrap();
        assert_eq!(view["repositories"], json!([]));
    }
}
