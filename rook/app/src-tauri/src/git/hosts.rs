//! Where each remote of a repository really leads, after Git's address
//! rewriting and SSH aliases: every fetch and push address, and the address
//! large files (LFS) are uploaded to. See docs/rook-git.md.
//!
//! The push rule (`rule.rs`) trusts what this says, so an address that could
//! be read in two ways is `Unidentified`, never a guess.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsStr;
use std::fmt;
use std::path::Path;
use std::time::Duration;

use super::read::config_pairs;
use super::run::{Args, Deadline, Git, GitError, Output, redact};

/// How long each lookup may take: a setting read by `git`, or `ssh -G`.
const LIMIT: Duration = Duration::from_secs(10);

/// GitHub's own servers. `ssh.github.com` takes SSH on port 443.
pub fn is_github(host: &str) -> bool {
    host == "github.com" || host.ends_with(".github.com")
}

/// Where one address leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Host {
    /// A server, by its real name, in lower case.
    Named(String),
    /// A folder on this PC.
    Local,
    /// Nothing Rook can follow, and why, for showing.
    Unidentified(&'static str),
}

/// Such as a push address made unusable on purpose, or one that two programs
/// could read differently.
const UNREADABLE: &str = "it is not an address Rook can read for certain";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// For showing, with any user name, password and query removed.
    pub shown: String,
    /// The setting it comes from, for showing; both, when one rewrites the
    /// other.
    pub setting: String,
    /// The setting rewrites addresses, and holds only the new beginning.
    pub rewritten: bool,
    /// The address is in `.lfsconfig`, a file in the repository, and not in
    /// Git's settings.
    pub in_lfsconfig: bool,
    /// Only large files (LFS) go there.
    pub lfs: bool,
    pub host: Host,
    /// The last part of the path without `.git`, as in `owner/<name>.git`, in
    /// lower case.
    pub repo_name: Option<String>,
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = if self.lfs { "the LFS address " } else { "" };
        write!(f, "{what}{:?}, set by {}", self.shown, self.setting)
    }
}

impl Address {
    pub fn is_github(&self) -> bool {
        matches!(&self.host, Host::Named(host) if is_github(host))
    }

    /// Why Rook can't tell where it leads, or which repository it names.
    pub fn unclear(&self) -> &'static str {
        match self.host {
            Host::Unidentified(why) => why,
            _ => "it does not end in a plain repository name",
        }
    }

    fn is_web(&self) -> bool {
        self.shown.starts_with("https://") || self.shown.starts_with("http://")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    /// A setting `remotes.<name>` makes a group of the same name. `git push
    /// <name>` then goes to the group's members, not to this remote.
    pub is_group: bool,
    /// Where fetches go: Git uses the first. Never empty.
    pub fetch: Vec<Address>,
    fetch_urls: Urls,
    /// Every address a push goes to: Git pushes to all of them. Never empty.
    pub push: Vec<Address>,
    pub(super) push_urls: Urls,
    /// Where LFS uploads may go besides the push addresses.
    pub lfs_push: Vec<Address>,
}

/// Addresses exactly as Git uses them, for the push itself. They can hold a
/// password, so they are never shown.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Urls(pub(super) Vec<String>);

impl fmt::Debug for Urls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Urls(..)")
    }
}

impl Remote {
    pub fn fetches_from_github(&self) -> bool {
        self.fetch.first().is_some_and(Address::is_github)
    }

    /// Whether a push goes to the one address that Git also fetches from, so
    /// that what that server says about its branches counts for the push.
    pub(super) fn pushes_where_it_fetches(&self) -> bool {
        matches!(&self.push_urls.0[..], [url] if self.fetch_urls.0.first() == Some(url))
    }

    /// The address fetches come from, without any password.
    pub(super) fn fetched_from(&self) -> &str {
        self.fetch.first().map_or("", |address| &address.shown)
    }

    /// Everything a push to this remote reaches.
    pub fn push_targets(&self) -> impl Iterator<Item = &Address> {
        self.push.iter().chain(&self.lfs_push)
    }

    /// Every address this remote has.
    pub fn addresses(&self) -> impl Iterator<Item = &Address> {
        self.fetch.iter().chain(self.push_targets())
    }
}

/// Every remote of `repo`, with each address followed to its real host.
pub fn remotes(git: &Git, repo: &Path, within: &Deadline) -> Result<Vec<Remote>, GitError> {
    let look = Lookups { git, repo, within };
    // Once for all the reads below.
    git.check_programs(repo, within.options(LIMIT))?;
    let settings = Settings::read(&look)?;
    let mut remotes = Vec::new();
    for (name, own) in &settings.remotes {
        let of = |push: bool, urls: Vec<String>, command: &str| {
            let found = urls
                .into_iter()
                .map(|url| settings.source(name, own, url, push));
            look.follow(found.collect(), command, false)
        };
        let (fetch_urls, push_urls) = (look.urls(name, false)?, look.urls(name, true)?);
        let mut remote = Remote {
            name: name.clone(),
            is_group: settings
                .groups
                .iter()
                .any(|group| group.eq_ignore_ascii_case(name)),
            fetch: of(false, fetch_urls.clone(), "git-upload-pack"),
            fetch_urls: Urls(fetch_urls),
            push: of(true, push_urls.clone(), "git-receive-pack"),
            push_urls: Urls(push_urls),
            lfs_push: look.follow(
                settings.lfs_uploads(name, own),
                "git-lfs-authenticate",
                true,
            ),
        };
        if own.vcs {
            for address in remote.fetch.iter_mut().chain(&mut remote.push) {
                address.host = Host::Unidentified(
                    "the remote's `vcs` setting hands the transfer to another program",
                );
            }
        }
        if settings.redirects {
            for address in remote.push.iter_mut().filter(|a| a.is_web()) {
                address.host = Host::Unidentified(
                    "an `http.<address>.followRedirects` setting lets the server send the push elsewhere",
                );
            }
        }
        let mut elsewhere = |shown: &str, setting: &str, why: &'static str| {
            remote.lfs_push.push(Address {
                shown: shown.into(),
                setting: setting.into(),
                rewritten: false,
                in_lfsconfig: false,
                lfs: true,
                host: Host::Unidentified(why),
                repo_name: None,
            });
        };
        if settings.lfs_program {
            let setting = "`lfs.standaloneTransferAgent`";
            let why = "that program can send large files anywhere";
            elsewhere("a program", setting, why);
        }
        if settings.lfs_include {
            let setting = "an `include` in `.lfsconfig`";
            let why = "it takes in another file, which Rook does not follow";
            elsewhere("another file", setting, why);
        }
        remotes.push(remote);
    }
    Ok(remotes)
}

/// The host an address names, taken as written: for addresses a server
/// gave, such as Forgejo's own clone addresses, where no alias applies.
pub fn literal_host(url: &str) -> Host {
    host_of(url, |destination, _, _| {
        named(destination.rsplit('@').next().unwrap_or(destination))
    })
}

/// The host `url` leads to. `ssh` answers for an SSH destination, given its
/// port and path.
fn host_of(url: &str, ssh: impl FnOnce(&str, Option<&str>, &str) -> Host) -> Host {
    match spelled(url) {
        Spelled::Ssh {
            destination,
            port,
            path,
        } => ssh(destination, port, path),
        Spelled::Web { host, .. } => named(host),
        Spelled::Local => Host::Local,
        Spelled::Unidentified => Host::Unidentified(UNREADABLE),
    }
}

/// What `url` names on its server: `/owner/name.git`, or `owner/name.git` in
/// `host:owner/name.git`. None if it leads to no server Rook can read.
pub(super) fn path_on_server(url: &str) -> Option<&str> {
    match spelled(url) {
        Spelled::Ssh { path, .. } | Spelled::Web { path, .. } => Some(path),
        Spelled::Local | Spelled::Unidentified => None,
    }
}

/// An address as Git or Git LFS would use it, and the setting behind it.
struct Found {
    url: String,
    setting: String,
    rewritten: bool,
    in_lfsconfig: bool,
}

/// The lookups of one snapshot of a repository's remotes. `remotes` checks the
/// repository's settings for programs first.
struct Lookups<'a> {
    git: &'a Git,
    repo: &'a Path,
    within: &'a Deadline,
}

impl Lookups<'_> {
    fn read(&self, args: &Args) -> Result<Output, GitError> {
        self.git
            .read_checked(self.repo, args, self.within.options(LIMIT))
    }

    /// A remote's fetch or push addresses, after `insteadOf` and
    /// `pushInsteadOf`, as Git itself works them out. A remote Git gives no
    /// address for gets an empty one, which nothing can identify.
    fn urls(&self, remote: &str, push: bool) -> Result<Vec<String>, GitError> {
        let mut args = Args::new("remote").opt("get-url");
        if push {
            args = args.opt("--push");
        }
        match self.read(&args.opt("--all").name(remote)) {
            Ok(out) => {
                // Empty lines are kept: an empty address is one Rook can't
                // follow.
                let text = String::from_utf8_lossy(&out.stdout);
                let text = text.strip_suffix('\n').unwrap_or(&text);
                Ok(text.split('\n').map(String::from).collect())
            }
            Err(GitError::Failed { .. } | GitError::BadName(_)) => Ok(vec![String::new()]),
            Err(e) => Err(e),
        }
    }

    fn config_pairs(&self, args: &Args) -> Result<Vec<(String, String)>, GitError> {
        config_pairs(self.read(args).map(|out| out.stdout))
    }

    /// The LFS settings in `.lfsconfig`. Git LFS reads it from the working
    /// tree, or else from the index, or else from HEAD; Rook takes all three.
    fn committed_lfs(&self) -> Result<Vec<(String, String)>, GitError> {
        let lookup = |from| {
            Args::new("config")
                .opt("--get-regexp")
                .opt("--null")
                .opt(from)
                .opt(LFS_KEYS)
        };
        let mut found = self.config_pairs(&lookup("--file=.lfsconfig"))?;
        if self.exists(":.lfsconfig")? {
            found.extend(self.config_pairs(&lookup("--blob=:.lfsconfig"))?);
        }
        // No HEAD before the first commit. `ls-tree` fails when a partial clone
        // lacks the tree; `rev-parse HEAD:.lfsconfig` would say "no such file".
        let in_head = Args::new("ls-tree").opt("HEAD").opt(".lfsconfig");
        if self.exists("HEAD")? && !self.read(&in_head)?.stdout.is_empty() {
            found.extend(self.config_pairs(&lookup("--blob=HEAD:.lfsconfig"))?);
        }
        Ok(found)
    }

    fn exists(&self, object: &'static str) -> Result<bool, GitError> {
        let args = Args::new("rev-parse")
            .opt("--verify")
            .opt("--quiet")
            .opt(object);
        match self.read(&args) {
            Ok(_) => Ok(true),
            Err(GitError::Failed { code: Some(1), .. }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// `command` is what Git asks the server to run for this kind of address.
    fn follow(&self, found: Vec<Found>, command: &str, lfs: bool) -> Vec<Address> {
        found
            .into_iter()
            .map(|found| Address {
                shown: redact(&found.url),
                host: host_of(&found.url, |destination, port, path| {
                    self.ssh_host(destination, port, &format!("{command} '{path}'"))
                }),
                repo_name: repo_name(&found.url),
                setting: found.setting,
                rewritten: found.rewritten,
                in_lfsconfig: found.in_lfsconfig,
                lfs,
            })
            .collect()
    }

    /// The real host behind an SSH destination, from `ssh -G`, which applies
    /// the owner's SSH config (`Host`, `Match`, `Include`) and prints the
    /// result without connecting. It gets the user, port, command and folder
    /// that Git gives `ssh`, because `Match` can choose another host by any of
    /// them.
    fn ssh_host(&self, destination: &str, port: Option<&str>, command: &str) -> Host {
        let mut args = vec!["-G"];
        if let Some(port) = port {
            args.extend(["-p", port]);
        }
        args.extend([destination, command]);
        let args: Vec<&OsStr> = args.into_iter().map(OsStr::new).collect();
        let options = self.within.options(LIMIT);
        let mut host = Host::Unidentified("`ssh -G` could not say which server that is");
        let Ok(out) = self.git.helper("ssh", &args, self.repo, options) else {
            return host;
        };
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            match line.split_once(' ') {
                Some(("hostname", name)) => host = named(name),
                // It makes the connection itself, to wherever it likes.
                Some(("proxycommand", _)) => {
                    return Host::Unidentified(
                        "SSH reaches it through a `ProxyCommand`, which can lead anywhere",
                    );
                }
                _ => {}
            }
        }
        host
    }
}

/// Git LFS also follows an include in `.lfsconfig`.
const LFS_KEYS: &str = concat!(
    r"^(lfs\.(url|pushurl)|remote\..+\.(lfsurl|lfspushurl)",
    r"|include\.path|includeif\..+\.path)$",
);

const OWN_KEYS: &str = concat!(
    r"^(lfs\.(url|pushurl)|remote\..+\.(url|pushurl|vcs|lfsurl|lfspushurl)",
    r"|remotes\..+|url\..+\.(insteadof|pushinsteadof)",
    r"|lfs\.(.+\.)?standalonetransferagent|http\..+\.followredirects)$",
);

/// One remote's own settings, before any rewriting.
#[derive(Default)]
struct Own {
    urls: Vec<String>,
    push_urls: Vec<String>,
    /// A helper program does the transfer.
    vcs: bool,
}

/// The settings that decide where pushes and LFS uploads go, beyond what
/// `git remote get-url` answers.
#[derive(Default)]
struct Settings {
    /// By name.
    remotes: BTreeMap<String, Own>,
    /// The names of remote groups. Git puts them in lower case, but not the
    /// name being pushed, so it takes over only a remote whose name is all
    /// lower case. Rook ignores case, which covers that.
    groups: BTreeSet<String>,
    /// LFS addresses by key, from Git's config. The last value wins.
    lfs: HashMap<String, String>,
    /// The same from `.lfsconfig`, every value of it.
    committed_lfs: Vec<(String, String)>,
    lfs_include: bool,
    /// LFS hands uploads to a program of its own.
    lfs_program: bool,
    /// A per-address `http.<url>.followRedirects` beats the
    /// `http.followRedirects=false` every push gets.
    redirects: bool,
    instead_of: Vec<(String, String)>,
    push_instead_of: Vec<(String, String)>,
}

impl Settings {
    fn read(look: &Lookups<'_>) -> Result<Settings, GitError> {
        let committed_lfs = look.committed_lfs()?;
        let mut settings = Settings {
            lfs_include: committed_lfs.iter().any(|(k, _)| k.starts_with("include")),
            committed_lfs,
            ..Settings::default()
        };
        let own = Args::new("config")
            .opt("--get-regexp")
            .opt("--null")
            .opt(OWN_KEYS);
        for (key, value) in look.config_pairs(&own)? {
            settings.add(key, value);
        }
        Ok(settings)
    }

    fn add(&mut self, key: String, value: String) {
        if let Some(group) = key.strip_prefix("remotes.") {
            self.groups.insert(group.into());
            return;
        }
        // `<section>.<name>.<last>`; the name may hold dots, or be missing.
        let Some((base, last)) = key.rsplit_once('.') else {
            return;
        };
        match (base.split_once('.'), last) {
            (Some(("remote", name)), "url") => self.own(name).urls.push(value),
            (Some(("remote", name)), "pushurl") => self.own(name).push_urls.push(value),
            (Some(("remote", name)), "vcs") => self.own(name).vcs = true,
            (Some(("url", to)), "insteadof") => self.instead_of.push((value, to.into())),
            (Some(("url", to)), "pushinsteadof") => self.push_instead_of.push((value, to.into())),
            (Some(("http", _)), "followredirects") => self.redirects |= value != "false",
            (_, "standalonetransferagent") => self.lfs_program = true,
            _ => {
                self.lfs.insert(key, value);
            }
        }
    }

    fn own(&mut self, remote: &str) -> &mut Own {
        self.remotes.entry(remote.into()).or_default()
    }

    /// Adds the setting that makes Git use `url` for `remote`.
    fn source(&self, remote: &str, own: &Own, url: String, push: bool) -> Found {
        let (key, values) = if push && !own.push_urls.is_empty() {
            ("pushurl", &own.push_urls)
        } else {
            ("url", &own.urls)
        };
        let as_set = Found {
            url,
            setting: format!("`remote.{remote}.{key}`"),
            rewritten: false,
            in_lfsconfig: false,
        };
        if values.contains(&as_set.url) {
            return as_set;
        }
        // Git applies pushInsteadOf only to a push without a pushurl.
        let mut rewritten = Vec::new();
        for value in values {
            if push && key == "url" {
                rewritten.extend(rewrite(value, "pushInsteadOf", &self.push_instead_of));
            }
            rewritten.extend(rewrite(value, "insteadOf", &self.instead_of));
        }
        rewritten
            .into_iter()
            .find(|found| found.url == as_set.url)
            .unwrap_or(as_set)
    }

    /// Every address LFS could upload to for `remote` besides its push
    /// addresses. Rook does not rely on which of the four keys Git LFS
    /// prefers: all of them count. Git's own config beats `.lfsconfig`, key by
    /// key.
    fn lfs_uploads(&self, remote: &str, own: &Own) -> Vec<Found> {
        let keys = [
            "lfs.pushurl".to_string(),
            "lfs.url".to_string(),
            format!("remote.{remote}.lfspushurl"),
            format!("remote.{remote}.lfsurl"),
        ];
        let mut found = Vec::new();
        for key in &keys {
            match self.lfs.get(key) {
                Some(url) => found.extend(self.rewritten(url, format!("`{key}`"))),
                None => {
                    for (_, url) in self.committed_lfs.iter().filter(|(k, _)| k == key) {
                        let uploads = self.rewritten(url, format!("`{key}` in `.lfsconfig`"));
                        found.extend(uploads.into_iter().map(|upload| Found {
                            in_lfsconfig: true,
                            ..upload
                        }));
                    }
                }
            }
        }
        // Without an address of its own, LFS starts from the remote's `pushurl`,
        // or else its `url`. It rewrites those itself, and not as Git does: it
        // applies pushInsteadOf to a `pushurl` too, and may choose the other of
        // two rules for the same prefix. An address in `.lfsconfig` does not
        // rule that out: Rook may have read it from a copy that Git LFS does
        // not use.
        if !keys.iter().any(|key| self.lfs.contains_key(key)) {
            let mut start = |key: &str, urls: &[String]| {
                for url in urls {
                    let setting = format!("`remote.{remote}.{key}`");
                    // What no rule matches is one of Git's push addresses.
                    let uploads = self.rewritten(url, setting);
                    found.extend(uploads.into_iter().filter(|upload| upload.rewritten));
                }
            };
            start("pushurl", &own.push_urls);
            // An empty `pushurl` may take back those before it.
            if own.push_urls.is_empty() || own.push_urls.iter().any(String::is_empty) {
                start("url", &own.urls);
            }
        }
        found
    }

    /// An LFS address after Git LFS's rewriting: by pushInsteadOf, or else by
    /// insteadOf, or as it is.
    fn rewritten(&self, url: &str, setting: String) -> Vec<Found> {
        let mut found = rewrite(url, "pushInsteadOf", &self.push_instead_of);
        if found.is_empty() {
            found = rewrite(url, "insteadOf", &self.instead_of);
        }
        for rewritten in &mut found {
            rewritten.setting = format!("{setting} and {}", rewritten.setting);
        }
        if found.is_empty() {
            found.push(Found {
                url: url.into(),
                setting,
                rewritten: false,
                in_lfsconfig: false,
            });
        }
        found
    }
}

/// Git's rule: the longest matching prefix is replaced by its base. When two
/// bases claim the same prefix, both count, as Git and Git LFS may not choose
/// the same one. `kind` is the rules' setting, for showing.
fn rewrite(url: &str, kind: &str, rules: &[(String, String)]) -> Vec<Found> {
    let matching = || {
        rules
            .iter()
            .filter(|(prefix, _)| !prefix.is_empty() && url.starts_with(prefix.as_str()))
    };
    let longest = matching().map(|(prefix, _)| prefix.len()).max();
    matching()
        .filter(|(prefix, _)| Some(prefix.len()) == longest)
        .map(|(prefix, base)| Found {
            url: format!("{base}{}", &url[prefix.len()..]),
            setting: redact(&format!("`url.{base}.{kind}`")),
            rewritten: true,
            in_lfsconfig: false,
        })
        .collect()
}

/// How an address names its server, as Git reads it.
enum Spelled<'a> {
    Ssh {
        /// `host` or `user@host`.
        destination: &'a str,
        port: Option<&'a str>,
        path: &'a str,
    },
    /// `https://` or `http://`.
    Web {
        host: &'a str,
        path: &'a str,
    },
    Local,
    Unidentified,
}

fn spelled(url: &str) -> Spelled<'_> {
    // `<transport>::<address>` runs a helper program; Rook never follows it.
    if url.contains("::") {
        return Spelled::Unidentified;
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        let (server, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        // Git takes schemes in lower case only.
        return match (scheme, authority(server)) {
            ("ssh" | "git+ssh" | "ssh+git", Some(server)) => Spelled::Ssh {
                destination: server.destination,
                port: server.port,
                // Git sends `/~user/x` as `~user/x`.
                path: path
                    .strip_prefix('/')
                    .filter(|p| p.starts_with('~'))
                    .unwrap_or(path),
            },
            ("https" | "http", Some(server)) => Spelled::Web {
                host: server.host,
                path,
            },
            ("file", _) => Spelled::Local,
            _ => Spelled::Unidentified,
        };
    }
    if url.starts_with('/') {
        return Spelled::Local;
    }
    // `[user@]host:path`: Git reads it as SSH when the `:` comes before any `/`.
    match url.split_once(':') {
        Some((server, path)) => match authority(server) {
            Some(server) => Spelled::Ssh {
                destination: server.destination,
                port: None,
                path,
            },
            None => Spelled::Unidentified,
        },
        None => Spelled::Unidentified,
    }
}

struct Authority<'a> {
    /// `host` or `user@host`.
    destination: &'a str,
    host: &'a str,
    port: Option<&'a str>,
}

/// Reads `[user@]host[:port]`. None for anything Git, ssh, curl and Rook
/// might read differently: in an `ssh://` address, Git decodes `%2F` before it
/// looks for the host, and takes `?` and `#` as part of the server's name.
fn authority(text: &str) -> Option<Authority<'_>> {
    let odd = |c: char| !c.is_ascii_graphic() || "%?#\\/[]'\"`<>{}|^".contains(c);
    if text.starts_with('-') || text.contains(odd) {
        return None;
    }
    // A second `@` ends up in the host, which refuses it.
    let host_at = text.find('@').map_or(0, |at| at + 1);
    let (host, port) = match text[host_at..].split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (&text[host_at..], None),
    };
    let bad_port = port.is_some_and(|p| p.is_empty() || p.contains(|c: char| !c.is_ascii_digit()));
    if !is_host(host) || bad_port {
        return None;
    }
    Some(Authority {
        destination: &text[..host_at + host.len()],
        host,
        port,
    })
}

fn is_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with(['-', '.'])
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

fn named(host: &str) -> Host {
    let host = host.strip_suffix('.').unwrap_or(host);
    if is_host(host) && !host.ends_with('.') {
        Host::Named(host.to_ascii_lowercase())
    } else {
        Host::Unidentified(UNREADABLE)
    }
}

/// `name` from `…/owner/name.git` or `host:owner/name`. None when it is
/// spelled with `%` escapes, so it is never compared wrongly.
fn repo_name(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last = path.trim_end_matches('/').rsplit(['/', ':']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    (!name.is_empty() && !name.contains('%')).then(|| name.to_lowercase())
}

#[cfg(test)]
mod tests;
