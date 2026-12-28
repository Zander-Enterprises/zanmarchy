//! Rook's rules for what an engine may do on this PC. Every tool call of every
//! engine is judged here, and only this module can make the `Pass` an adapter
//! needs to allow one. When it can't tell what a call would do, it refuses.
//! See docs/rook-engines.md, also for what only the sandbox (#34) can stop.

pub mod call;
mod changes;
mod editor;
mod git_side;
mod login;
mod paths;
mod secrets;
mod sign_ins;
#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod tests;
mod view;
mod write;

use std::collections::HashSet;
use std::ffi::OsString;
use std::fmt;
use std::fs::File;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::memory::EngineKind;

pub use call::{Action, Call, Field, Tool};
pub(crate) use changes::{START_MARK, starts_programs};
pub(crate) use editor::{DenyList, EditorFolder, EditorTarget, EditorVerdict, identity_of};
pub(crate) use paths::{ASK_AGAIN, is_unseen, open_real_folder, plain, vet};
pub use secrets::SignIn;
pub(crate) use view::{Look, Survey, View, is_in, shown_of_owner};
pub(crate) use write::{FileOrder, WriteOrder, not_written, said_by_system, with_system_words};

use changes::Changes;
use git_side::GitSide;
pub(crate) use git_side::shared_by_worktree;
use paths::{Budget, Found, Id, Lost, Node};
use secrets::{EngineSettings, Places, Secrets};
use sign_ins::{is_password_list, needs_card_by_name};

/// Why something is refused, for the owner and the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    why: String,
    /// What only the owner reads: file names and setting values a model mustn't
    /// learn of.
    detail: Option<String>,
}

impl Refusal {
    pub(crate) fn new(why: String) -> Refusal {
        Refusal { why, detail: None }
    }

    pub(crate) fn with_detail(why: String, detail: String) -> Refusal {
        Refusal {
            why,
            detail: Some(detail),
        }
    }

    /// All of it, for the owner alone. An engine is told `to_string`.
    pub fn for_owner(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{} {detail}", self.why),
            None => self.why.clone(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.why)
    }
}

impl std::error::Error for Refusal {}

/// How much of a session's work needs a card. No mode changes what is refused,
/// and none counts where the engine is the cloud's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Every tool call asks.
    AskAlways,
    /// Reading and searching in the session's folder doesn't ask. It still
    /// does for what may hold a sign-in or personal data, for a file with a
    /// second name, and in a folder that holds Home.
    ReadInFolder,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::AskAlways, Mode::ReadInFolder];
}

/// The session a tool call comes from.
#[derive(Clone, Debug)]
pub struct Session {
    /// The real path of the folder it is bound to.
    pub folder: PathBuf,
    pub mode: Mode,
    /// Where what its engine reads goes.
    pub engine: EngineKind,
}

impl Session {
    /// Only an engine known to run on this PC gets the local rules.
    fn is_local(&self) -> bool {
        self.engine == EngineKind::Local
    }

    /// Whether the mode lets a read go without a card.
    fn reads_unasked(&self) -> bool {
        self.is_local() && self.mode == Mode::ReadInFolder
    }
}

/// The right to run one judged tool call. Only this module can make one.
#[derive(Debug)]
pub struct Pass(());

/// A file or folder a tool call names, as it was when it was judged.
#[derive(Debug)]
pub struct Target {
    /// Its real path, with every link followed.
    pub path: PathBuf,
    node: Option<Node>,
}

impl Target {
    /// Whether something was there when it was judged, and whether that was a
    /// folder.
    pub(crate) fn is_folder(&self) -> Option<bool> {
        self.node.as_ref().map(|node| node.is_dir)
    }

    fn is_same(&self, other: &Target) -> bool {
        let id = |target: &Target| target.node.as_ref().map(|node| node.id);
        self.path == other.path && id(self) == id(other)
    }

    /// Opens the file that was judged, to read it, through no link. None if
    /// nothing was there, and still nothing is.
    pub(crate) fn open(&self) -> Result<Option<File>, Refusal> {
        paths::open_judged(&self.path, self.node.as_ref())
    }
}

/// A tool call that waits for a yes. Dropping it allows nothing.
#[derive(Debug)]
pub struct Approval {
    pub call: Call,
    /// The files and folders it names.
    pub targets: Vec<Target>,
    /// Files the engine reads with the call, which it doesn't name. Only
    /// `brings` sets them, so none goes unchecked.
    also: Vec<PathBuf>,
    session: Session,
    /// The session's mode says yes, so there is no card.
    by_mode: bool,
}

impl Approval {
    /// Whether the yes comes from the mode rather than the owner.
    pub fn by_mode(&self) -> bool {
        self.by_mode
    }

    /// Whether the chat may read what the call names without a card, so that a
    /// change may be told by what a file holds. A list of passwords may be
    /// changed but not read so.
    pub(crate) fn reads_unasked(&self) -> bool {
        self.session.reads_unasked()
            && !self
                .targets
                .iter()
                .any(|target| is_password_list(&target.path))
    }

    /// The files the engine reads with the call.
    pub(crate) fn also(&self) -> &[PathBuf] {
        &self.also
    }

    /// The session's folder, as a real path.
    pub(crate) fn folder(&self) -> &Path {
        &self.session.folder
    }

    /// Why this yes no longer holds, in words for whoever gave it. The mode
    /// showed no card and had no approval of the owner, so the path says which
    /// read it was.
    pub(crate) fn lapsed(&self, what: &str) -> Refusal {
        // A read or a search, which is all the mode says yes to, names one.
        let named = self.call.paths().join(", ");
        Refusal::new(match self.by_mode {
            false => format!("{what} while the card was open, so it is not what you approved"),
            true => {
                format!("{what} since Rook looked, so {named:?} was not read. Ask for it again")
            }
        })
    }

    /// Notes what the engine reads besides. The mode says yes only if it would
    /// for each of these files too.
    pub(crate) fn brings(&mut self, also: Vec<PathBuf>) {
        let folder = &self.session.folder;
        self.by_mode &= also
            .iter()
            .all(|file| file.starts_with(folder) && !asks_in_chat(file, 1));
        self.also = also;
    }
}

/// What a call names, as it is now.
#[derive(Debug)]
struct Judged {
    targets: Vec<Target>,
    /// Whether it would read something that may hold a sign-in or personal
    /// data, so that the owner has to say yes. Only looked at where the mode
    /// could.
    needs_card: bool,
}

#[derive(Debug)]
pub enum Verdict {
    Ask(Box<Approval>),
    /// No mode and no owner's answer changes this.
    Refuse(Refusal),
}

#[derive(Clone, Debug)]
pub struct Policy {
    places: Places,
    /// Lets a call for a path outside the folder go on to the other rules, so
    /// that a test can show what they, or the sandbox, hold back by themselves.
    /// No real build has it.
    #[cfg(test)]
    asks_outside: bool,
}

impl Policy {
    /// `var` reads one environment variable.
    pub fn new(var: impl Fn(&str) -> Option<OsString>) -> Result<Policy, Refusal> {
        Ok(Policy {
            places: Places::from(var)?,
            #[cfg(test)]
            asks_outside: false,
        })
    }

    /// The real path of a folder a session may be bound to.
    pub fn session_folder(&self, folder: &Path) -> Result<PathBuf, Refusal> {
        if !folder.is_absolute() {
            return Err(Refusal::new(format!("{folder:?} is not an absolute path")));
        }
        let found = paths::resolve(folder).map_err(|lost| lost.refusal(folder))?;
        if !found.node.as_ref().is_some_and(|node| node.is_dir) {
            return Err(Refusal::new(format!("{folder:?} is not a folder")));
        }
        let (mut secrets, _) = self.secrets(&[&found.real], Budget::full())?;
        // Only the owner reads why a folder can't be used, so a profile's mark
        // above it is named too.
        secrets.named_in = Some(PathBuf::from("/"));
        secrets.refuse(folder, &found)?;
        Ok(found.real)
    }

    pub fn judge(&self, session: &Session, call: Call) -> Verdict {
        let judged = match self.targets(session, &call, Budget::full()) {
            Ok(judged) => judged,
            Err(refusal) => return Verdict::Refuse(refusal),
        };
        let by_mode = self.mode_allows(session, call.action, &judged);
        Verdict::Ask(Box::new(Approval {
            call,
            targets: judged.targets,
            also: Vec::new(),
            session: session.clone(),
            by_mode,
        }))
    }

    /// Turns a yes, the owner's or the mode's, into a pass for a call that
    /// changes nothing. A change goes to `approve_change`.
    pub fn approve(&self, approval: Approval) -> Result<Pass, Refusal> {
        self.judge_again(&approval)?;
        // No engine makes a change itself: Rook writes what the card showed.
        if approval.call.action == Action::Write {
            return Err(write::no_change());
        }
        Ok(Pass(()))
    }

    /// At a yes everything is judged again, since a path may have been swapped
    /// since the card was made.
    fn judge_again(&self, approval: &Approval) -> Result<(), Refusal> {
        let session = &approval.session;
        let now = self.targets(session, &approval.call, Budget::full())?;
        let same = now.targets.len() == approval.targets.len()
            && now
                .targets
                .iter()
                .zip(&approval.targets)
                .all(|(now, shown)| now.is_same(shown));
        if !same {
            return Err(approval.lapsed("a file changed place"));
        }
        self.refuse_brought(approval)?;
        if approval.by_mode && !self.mode_allows(session, approval.call.action, &now) {
            return Err(approval.lapsed(
                "something that may hold a sign-in or personal data, or has a second name, came into what it reads",
            ));
        }
        Ok(())
    }

    /// Whether the session's mode says yes to a call that isn't refused. Only
    /// reading in the session's folder ever needs no card.
    fn mode_allows(&self, session: &Session, action: Action, judged: &Judged) -> bool {
        session.reads_unasked()
            && matches!(action, Action::Read | Action::Search)
            && !judged.needs_card
            && judged
                .targets
                .iter()
                .all(|target| target.path.starts_with(&session.folder))
            && !self.holds_home(&session.folder)
    }

    pub(crate) fn home(&self) -> &Path {
        self.places.home()
    }

    /// Whether `folder`, a real path, is the home folder or holds it. A chat
    /// there always asks, and changes nothing.
    pub(crate) fn holds_home(&self, folder: &Path) -> bool {
        self.places.holds_home(folder)
    }

    /// For the cloud, the files the engine reads besides pass the rules of a
    /// file it names. Locally they only count for the mode (`brings`).
    pub(crate) fn refuse_brought(&self, approval: &Approval) -> Result<(), Refusal> {
        let session = &approval.session;
        if session.is_local() {
            return Ok(());
        }
        let folder = &session.folder;
        for file in &approval.also {
            let Some(text) = file.to_str() else {
                return Err(Refusal::new(format!(
                    "Rook can't read the name {file:?}, so a cloud chat doesn't read it"
                )));
            };
            // Nothing outside the folder is looked at.
            let outside = || {
                Refusal::new(format!(
                    "{text:?} is or leads outside this chat's folder, so a cloud chat never reads it"
                ))
            };
            if !file.starts_with(folder) {
                return Err(outside());
            }
            let named = Named::follow(folder, text)?;
            if !named.found.real.starts_with(folder) {
                return Err(outside());
            }
            let around = [folder.as_path(), &named.plain, &named.found.real];
            let (mut secrets, _) = self.secrets(&around, Budget::full())?;
            secrets.named_in = Some(folder.clone());
            secrets.refuse(&named.plain, &named.found)?;
            named.refuse_for_cloud(text)?;
        }
        Ok(())
    }

    /// Everything a call names, or why it is refused.
    fn targets(&self, session: &Session, call: &Call, budget: Budget) -> Result<Judged, Refusal> {
        if !session.is_local() && call.action != Action::Read {
            return Err(Refusal::new(
                "A cloud chat only reads files: it changes and searches nothing".into(),
            ));
        }
        // A call goes no further than the session's folder. Refused first,
        // before anything outside is looked at.
        self.refuse_outside(&session.folder, call)?;
        let named = call
            .paths()
            .iter()
            .map(|path| Named::follow(&session.folder, path))
            .collect::<Result<Vec<_>, _>>()?;
        // The session's folder counts too: its repository's settings can name
        // files outside it.
        let mut around = vec![session.folder.as_path()];
        for Named { plain, found } in &named {
            around.extend([plain.as_path(), found.real.as_path()]);
        }

        let (mut secrets, git) = self.secrets(&around, budget)?;
        secrets.named_in = Some(session.folder.clone());
        for Named { plain, found } in &named {
            secrets.refuse(plain, found)?;
        }
        if !session.is_local() {
            for (file, written) in named.iter().zip(call.paths()) {
                file.refuse_for_cloud(written)?;
            }
        }
        // Looking for what needs a card is only for the mode.
        let mut needs_card = session.reads_unasked() && named.iter().any(Named::asks);
        if call.action == Action::Write {
            let settings = EngineSettings::around(&around)?;
            let changes = Changes::in_folder(&self.places, &session.folder)?;
            for (Named { plain, found }, written) in named.iter().zip(call.paths()) {
                for path in [plain, &found.real] {
                    git.refuse_write(path)?;
                    settings.refuse_write(path)?;
                }
                refuse_unclear_write(found)?;
                changes.refuse(written, &found.real)?;
            }
        } else {
            // A read of a folder lists it; a search reads what it finds.
            let lists = call.action == Action::Read;
            for Named { found, .. } in &named {
                if let Some(node) = found.node.as_ref().filter(|node| node.is_dir) {
                    needs_card |= self.search(&secrets, session, found, node.id, lists)?;
                }
            }
        }
        let target = |Named { found, .. }: Named| Target {
            path: found.real,
            node: found.node,
        };
        Ok(Judged {
            targets: named.into_iter().map(target).collect(),
            needs_card,
        })
    }

    /// Where `path` leaves the chat's folder, if it does. Nothing outside is
    /// looked at to tell.
    fn leaving(&self, folder: &Path, path: &Path) -> Option<PathBuf> {
        #[cfg(test)]
        if self.asks_outside {
            return None;
        }
        paths::leaves(folder, path)
    }

    /// Refuses a call for a path outside `folder`, with the same words whether
    /// or not anything is there.
    fn refuse_outside(&self, folder: &Path, call: &Call) -> Result<(), Refusal> {
        for text in call.paths() {
            let ways = both_ways(folder, text)?;
            let Some(outside) = ways.iter().find_map(|way| self.leaving(folder, way)) else {
                continue;
            };
            // A private place keeps its own message, told by its name alone.
            let (secrets, _) = self.secrets(&[folder], Budget::full())?;
            let [_, plain] = &ways;
            for path in [plain, &outside] {
                secrets.refuse_name(path)?;
            }
            // The name as written is in the folder, and a link takes it out.
            let linked = plain.starts_with(folder) && self.leaving(folder, plain).is_some();
            let ends = [plain.as_path(), &outside];
            return Err(outside_refusal(call.action, text, folder, ends, linked));
        }
        Ok(())
    }

    /// The deny list and the Git side around `paths`, as they are now.
    fn secrets(&self, paths: &[&Path], budget: Budget) -> Result<(Secrets, GitSide), Refusal> {
        let git = GitSide::around(&self.places, paths)?;
        let credentials = git.credentials.keys().cloned().collect();
        let secrets = Secrets::now(&self.places, credentials, budget)?;
        Ok((secrets, git))
    }

    /// Refuses a folder that holds a private place at any depth, or a link to
    /// one: Rook can't tell what a search leaves out. A link out of the chat's
    /// folder isn't followed: a listing only names it, and a search, which would
    /// read through it, is refused. Returns whether, in a chat that reads
    /// without asking, it would read a file that needs a card.
    fn search(
        &self,
        secrets: &Secrets,
        session: &Session,
        found: &Found,
        id: Id,
        lists: bool,
    ) -> Result<bool, Refusal> {
        let folder = &found.real;
        // A listing reads no file.
        let checks_files = !lists && session.reads_unasked();
        let mut needs_card = false;
        #[cfg(test)]
        testing::searching(folder);
        let within = |refusal: Refusal| {
            Refusal::new(format!("{folder:?} can't be searched or listed: {refusal}"))
        };
        let mut entered = HashSet::from([id]);
        paths::walk(folder, &secrets.budget.searched, &mut |path, meta| {
            secrets.refuse_entry(path, meta)?;
            if !meta.is_symlink() {
                needs_card |= checks_files && meta.is_file() && asks_in_chat(path, meta.nlink());
                let enter = meta.is_dir() && entered.insert(Id::of(meta));
                return Ok(enter.then(|| path.to_path_buf()));
            }
            if self.leaving(&session.folder, path).is_some() {
                // Only the link is named, never where it leads.
                return match lists {
                    true => Ok(None),
                    false => Err(Refusal::new(format!(
                        "{path:?} is a link that leads outside this chat's folder"
                    ))),
                };
            }
            let found = match paths::resolve(path) {
                Ok(found) => found,
                // Nothing there to read.
                Err(Lost::Dangling) => return Ok(None),
                Err(lost) => return Err(lost.refusal(path)),
            };
            secrets.refuse(path, &found)?;
            let file = found.node.as_ref().filter(|node| !node.is_dir);
            needs_card |= checks_files
                && file.is_some_and(|node| {
                    asks_in_chat(path, node.links) || asks_in_chat(&found.real, node.links)
                });
            match found.node {
                Some(node) if node.is_dir && entered.insert(node.id) => Ok(Some(found.real)),
                _ => Ok(None),
            }
        })
        .map_err(within)?;
        Ok(needs_card)
    }
}

/// Whether reading this file may put a sign-in or personal data in a chat: its
/// name says so, or it has other names, one of which could.
fn may_leak(path: &Path, links: u64) -> bool {
    links > 1 || needs_card_by_name(path)
}

/// Whether a chat that reads without asking asks before this file all the same:
/// what `may_leak`, and a list of passwords. The editor doesn't ask for a list.
fn asks_in_chat(path: &Path, links: u64) -> bool {
    may_leak(path, links) || is_password_list(path)
}

/// What the owner is told about the path `text`, which is outside `folder`, by
/// way of a link in the folder if `linked`. `ends` are the path without `.` and
/// `..` and where it leaves the folder. The advice goes by those names alone:
/// nothing outside is looked at.
fn outside_refusal(
    action: Action,
    text: &str,
    folder: &Path,
    ends: [&Path; 2],
    linked: bool,
) -> Refusal {
    let (what, advice) = match linked {
        true => (
            "is or goes through a link that leads outside this chat's folder",
            " If what it leads to holds no password, key, token or other sign-in, you can \
             put a copy of it in the folder.",
        ),
        false => (
            "is outside this chat's folder",
            " If it is already in that folder, name it by its path inside it. \
             If it holds no password, key, token or other sign-in, you can put a copy of it \
             there.",
        ),
    };
    // A copy would not help a change, which would not reach the file. And chats
    // open only in Home or in a folder directly in the projects folder.
    if action == Action::Write {
        return Refusal::new(format!(
            "{text:?} {what}, so it can't be changed here; if it is in another project, open a \
             chat there, and otherwise change it by hand."
        ));
    }
    // What holds the chat's folder can't be copied into it.
    let holds_it = ends.iter().any(|end| folder.starts_with(end));
    let advice = if holds_it { "" } else { advice };
    Refusal::new(format!(
        "{text:?} {what}, so Rook refuses it without asking. \
         Only files in that folder can be read.{advice}"
    ))
}

/// A path as an engine named it, and where it leads.
struct Named {
    /// With `.` and `..` taken out.
    plain: PathBuf,
    found: Found,
}

/// The two ways an engine may read a path it names in `folder`: as written,
/// and with `.` and `..` taken out first, as some programs do before they
/// follow links.
fn both_ways(folder: &Path, text: &str) -> Result<[PathBuf; 2], Refusal> {
    let named = folder.join(paths::vet(text)?);
    let plain = paths::plain(&named);
    Ok([named, plain])
}

impl Named {
    /// How many names the file has.
    fn links(&self) -> u64 {
        let file = self.found.node.as_ref().filter(|node| !node.is_dir);
        // A folder has several names by nature, and none of them is a second one.
        file.map_or(1, |node| node.links)
    }

    /// See `needs_card_by_name`, by the name as written and by the real one.
    fn has_asking_name(&self) -> bool {
        needs_card_by_name(&self.plain) || needs_card_by_name(&self.found.real)
    }

    /// See `is_password_list`, by the name as written and by the real one.
    fn is_listed(&self) -> bool {
        is_password_list(&self.plain) || is_password_list(&self.found.real)
    }

    /// See `asks_in_chat`.
    fn asks(&self) -> bool {
        self.has_asking_name() || self.is_listed() || self.links() > 1
    }

    /// What a local chat asks about for `asks`, a cloud one never reads.
    fn refuse_for_cloud(&self, written: &str) -> Result<(), Refusal> {
        let why = match (self.has_asking_name() || self.is_listed(), self.links()) {
            (true, _) => "may hold a password, a key or personal data, going by its name",
            (false, 2..) => "has a second name, which may be that of a file with a password or key",
            (false, _) => return Ok(()),
        };
        Err(Refusal::new(format!(
            "{written:?} {why}, so a cloud chat never reads it. A chat with a local model can"
        )))
    }

    fn follow(folder: &Path, text: &str) -> Result<Named, Refusal> {
        let [named, plain] = both_ways(folder, text)?;
        let resolve = |path: &Path| paths::resolve(path).map_err(|lost| lost.refusal(path));
        let found = resolve(&named)?;
        // Both ways must lead to one file, or Rook can't tell which one the
        // engine opens.
        if resolve(&plain)?.real != found.real {
            return Err(Refusal::new(format!(
                "{text:?} can mean {plain:?} or {:?}",
                found.real
            )));
        }
        Ok(Named { plain, found })
    }
}

/// Refuses to write a folder, or a file with several names.
fn refuse_unclear_write(found: &Found) -> Result<(), Refusal> {
    let refuse = |why: &str| Err(Refusal::new(format!("{:?} {why}", found.real)));
    match &found.node {
        Some(node) if node.is_dir => refuse("is a folder, not a file"),
        Some(node) if node.links > 1 => {
            refuse("has more than one name, so writing it changes another file")
        }
        _ => Ok(()),
    }
}
