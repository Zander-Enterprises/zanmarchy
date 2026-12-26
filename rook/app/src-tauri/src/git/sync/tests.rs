//! Fetch, pull and push between temporary repositories. A stand-in `ssh` runs
//! the server's side on this PC, so nothing uses the network, and it writes
//! down every connection.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::super::merge;
use super::super::remember;
use super::super::run::Version;
use super::super::test_repo::{TestRepo, script, wait_for};
use super::*;
use crate::confirm::Refused;

const FORGE: &str = "ssh://git@forge.example.com:2222";
const HUB: &str = "git@github.com:";

struct Test {
    s: TestRepo,
    rule: Rule,
    confirmations: Confirmations,
}

fn named(name: &str) -> Name {
    Name::new(name.as_bytes())
}

impl Test {
    /// A repository with one commit on `main` and no remote. Forgejo has
    /// answered, and has one other repository.
    fn new(name: &str) -> Test {
        let mut s = TestRepo::new(name);
        let bin = s.stand_ins();
        let root = s.root.display();
        script(
            &bin.join("ssh"),
            &format!(
                r#"for last; do :; done
case " $* " in
*" -G "*github.com*) echo "hostname github.com"; exit ;;
*" -G "*) echo "hostname forge.example.com"; exit ;;
esac
echo "$*" >> '{root}/connected'
if [ -e '{root}/offline' ]; then
    echo "ssh: connect to host forge.example.com port 2222: Connection timed out" >&2
    echo "fatal: Could not read from remote repository." >&2
    exit 255
fi
if [ -e '{root}/hangs' ]; then
    touch '{root}/waiting'
    sleep 60
fi
if [ -e '{root}/drops' ]; then
    # Names its branches, takes the commits, and is gone without an answer.
    sh -c "$last" </dev/null 2>/dev/null
    cat >/dev/null
    exit 255
fi
[ -e '{root}/new-config' ] && cp '{root}/new-config' '{root}/repo/.git/config'
exec sh -c "$last""#
            ),
        );
        script(
            &bin.join("forgejo-api"),
            &format!(
                r#"[ -e '{root}/down' ] && {{ echo "cannot connect" >&2; exit 1; }}
if [ -e '{root}/meanwhile' ]; then
    mv '{root}/meanwhile' '{root}/meanwhile-done'
    sh '{root}/meanwhile-done' || exit 1
fi
case "$2" in
*page=1) echo '{{"data":[{{"name":"other","ssh_url":"{FORGE}/o/other.git"}}]}}' ;;
*) echo '{{"data":[]}}' ;;
esac"#
            ),
        );
        let rule = Rule::open(remember::path(&s.root.join("data")));
        let t = Test {
            s,
            rule,
            confirmations: Confirmations::new(),
        };
        let within = Deadline::new(Duration::from_secs(60), None);
        t.rule.refresh(&t.s.git, &within).unwrap();
        t.s.write(".gitignore", ".env\n");
        t.s.write("f", "1\n");
        t.s.commit_all();
        t
    }

    /// With `origin` on Forgejo, which has `main`, and on the new branch
    /// `topic`, which it does not have.
    fn on_forgejo(name: &str) -> Test {
        let t = Test::new(name);
        t.server("forge");
        t.remote("origin", FORGE, "forge");
        t.push().unwrap();
        t.s.git(&["switch", "--quiet", "--create", "topic"]);
        t.disconnect();
        t
    }

    /// A server's repository. It has files of its own, so that a test can make
    /// commits there as someone else.
    fn server(&self, name: &str) -> PathBuf {
        let folder = self.s.root.join(name).join("thing");
        fs::create_dir_all(&folder).unwrap();
        self.at(&folder, &["init", "--quiet"]);
        let config = folder.join(".git/config");
        let mut text = fs::read_to_string(&config).unwrap();
        text.push_str("[receive]\n\tdenyCurrentBranch = ignore\n\tautogc = false\n");
        fs::write(config, text).unwrap();
        folder
    }

    fn at(&self, folder: &Path, words: &[&'static str]) {
        self.s
            .try_git_in(folder, words)
            .unwrap_or_else(|e| panic!("{words:?}: {e:?}"));
    }

    fn url(&self, host: &str, server: &str) -> String {
        format!("{host}{}/{server}/thing", self.s.root.display())
    }

    fn remote(&self, name: &str, host: &str, server: &str) {
        let url = self.url(host, server);
        self.s.config(&format!(
            "[remote \"{name}\"]\n\turl = {url}\n\tfetch = +refs/heads/*:refs/remotes/{name}/*\n"
        ));
    }

    /// Someone else's new commit on `topic` on the server, in the file `name`.
    fn someone_pushes(&self, name: &str) {
        let server = self.s.root.join("forge/thing");
        self.at(
            &server,
            &["switch", "--quiet", "--discard-changes", "topic"],
        );
        fs::write(server.join(name), "theirs\n").unwrap();
        self.at(&server, &["add", "--force", "--all"]);
        self.at(&server, &["commit", "--quiet", "--message=theirs"]);
        self.at(&server, &["switch", "--quiet", "--discard-changes", "main"]);
    }

    /// Has `git push` run these commands too, straight before and after the
    /// real one: after Rook's last look.
    fn around_push(&self, before: &str, after: &str) {
        script(
            &self.s.root.join("bin/git"),
            &format!(
                r#"real=$(PATH=${{PATH#*:}}; command -v git)
case " $* " in
*" push "*) ;;
*) exec "$real" "$@" ;;
esac
{before}
"$real" "$@"
code=$?
{after}
exit $code"#
            ),
        );
    }

    /// With `origin` on GitHub, and the owner's answer that Forgejo has no copy.
    fn github_only(name: &str) -> Test {
        let t = Test::new(name);
        t.server("hub");
        t.remote("origin", HUB, "hub");
        t.confirm_github_only();
        t
    }

    /// The owner's yes for the addresses the repository has now.
    fn confirm_github_only(&self) {
        let within = Deadline::new(Duration::from_secs(60), None);
        let look = self.rule.look(&self.s.git, &self.s.repo, &within).unwrap();
        let asked = look.to_confirm.unwrap();
        let confirmed = self
            .rule
            .confirm_github_only(&self.s.git, &self.s.repo, &asked, &within);
        confirmed.unwrap();
    }

    /// Runs `git <words>` here the next time Forgejo is asked, before it answers.
    fn while_forgejo_answers(&self, words: &str) {
        let root = self.s.root.display();
        let command = format!("git -C '{root}/repo' {words}\n");
        fs::write(self.s.root.join("meanwhile"), command).unwrap();
    }

    /// The push rule asks Forgejo about a GitHub-only repository, which can take
    /// a while. After `git <words>` in that time, nothing may go out.
    fn assert_no_push_after(&self, words: &str) {
        let shown = self.shown();
        self.while_forgejo_answers(words);
        assert_eq!(self.github().push(&shown), Err(SyncError::NotAsShown));
        assert!(self.s.root.join("meanwhile-done").exists());
        assert!(self.on_server("hub").is_empty());
    }

    /// A new commit here.
    fn commit(&self, name: &str) {
        self.s.write(name, "ours\n");
        self.s.commit_all();
    }

    fn on(&self, side: Side) -> Result<Server<'_>, SyncError> {
        Server::find(self.s.reader(), &self.rule, side)
    }

    fn forgejo(&self) -> Server<'_> {
        self.on(Side::Forgejo).unwrap()
    }

    fn github(&self) -> Server<'_> {
        self.on(Side::GitHub).unwrap()
    }

    /// The branch and commit here now. Where there is none, an empty one.
    fn shown(&self) -> Shown {
        let status = self.s.status();
        Shown {
            branch: status.branch.unwrap_or_else(|| named("")),
            commit: status.commit.unwrap_or_default(),
        }
    }

    fn push(&self) -> Result<Pushed, SyncError> {
        self.forgejo().push(&self.shown())
    }

    fn pull(&self) -> Result<Pulled, SyncError> {
        self.forgejo().pull(&self.shown(), || Ok(()))
    }

    /// Every ref of the repository in `folder`, with its commit.
    fn refs(&self, folder: &Path) -> BTreeMap<String, String> {
        let args = Args::new("for-each-ref").opt_value("--format", "%(refname) %(objectname)");
        let out = self.s.git.read(folder, &args).unwrap().stdout;
        let out = String::from_utf8(out).unwrap();
        let pairs = out.lines().map(|line| line.split_once(' ').unwrap());
        pairs.map(|(name, id)| (name.into(), id.into())).collect()
    }

    fn on_server(&self, server: &str) -> BTreeMap<String, String> {
        self.refs(&self.s.root.join(server).join("thing"))
    }

    fn head(&self) -> String {
        self.s.reader().head().unwrap().unwrap()
    }

    fn connected(&self) -> String {
        fs::read_to_string(self.s.root.join("connected")).unwrap_or_default()
    }

    fn disconnect(&self) {
        let _ = fs::remove_file(self.s.root.join("connected"));
    }

    fn flag(&self, name: &str) {
        fs::write(self.s.root.join(name), "").unwrap();
    }

    fn hook(&self, name: &str, body: &str) {
        self.s.hook(name, body);
    }

    /// The local refs, the status, and two files.
    fn here(&self) -> (BTreeMap<String, String>, Status, Vec<Option<String>>) {
        let file = |name| fs::read_to_string(self.s.repo.join(name)).ok();
        let mut refs = self.refs(&self.s.repo);
        refs.retain(|name, _| !name.starts_with("refs/remotes/"));
        let mut status = self.s.status();
        status.upstream = None;
        (refs, status, vec![file("f"), file(".env")])
    }

    /// `topic` is on the server, and both sides then got a commit of their own.
    fn apart(name: &str) -> Test {
        let t = Test::on_forgejo(name);
        t.push().unwrap();
        t.someone_pushes("theirs");
        t.commit("ours");
        t
    }

    fn rejected(&self) -> Rejected {
        match self.push() {
            Err(SyncError::Rejected(rejected)) => rejected,
            other => panic!("{other:?}"),
        }
    }

    fn ask(&self, rejected: &Rejected) -> Result<ToForce, SyncError> {
        self.forgejo().ask_to_force(&self.confirmations, rejected)
    }

    fn force(&self, token: Option<&str>) -> Result<Pushed, SyncError> {
        self.forgejo().force_push(&self.confirmations, token)
    }

    /// A force-push that waits for its yes, with the token, and `second`, a
    /// server with the same branches as `forge`.
    fn ready_to_force(name: &str) -> (Test, String) {
        let t = Test::apart(name);
        let rejected = t.rejected();
        t.forgejo().fetch().unwrap();
        let second = t.server("second");
        let branches = "+refs/heads/*:refs/heads/*";
        t.at(
            &second,
            &[
                "fetch",
                "--quiet",
                "--update-head-ok",
                "../../forge/thing",
                branches,
            ],
        );
        let asked = t.ask(&rejected).unwrap();
        (t, asked.question.token)
    }

    /// The settings as they are, and with `origin` on `second`.
    fn settings_for_both(&self) -> (String, String) {
        let here = fs::read_to_string(self.s.repo.join(".git/config")).unwrap();
        let moved = here.replace("/forge/thing", "/second/thing");
        (here, moved)
    }

    /// Takes the yes, after `change` to a server that was read before it.
    /// `at_first_connection` replaces the settings when Git next connects.
    fn force_while_settings_change(
        &self,
        token: &str,
        change: Option<&str>,
        at_first_connection: &str,
    ) {
        let before = (self.on_server("forge"), self.on_server("second"));
        let server = self.forgejo();
        if let Some(settings) = change {
            fs::write(self.s.repo.join(".git/config"), settings).unwrap();
        }
        fs::write(self.s.root.join("new-config"), at_first_connection).unwrap();
        let refused = server.force_push(&self.confirmations, Some(token));
        assert_eq!(refused, Err(SyncError::PushFirst));
        assert_eq!((self.on_server("forge"), self.on_server("second")), before);
    }

    /// Runs `call` with the server on Forgejo, and stops it as soon as
    /// `started` exists.
    fn stopped<T: Send>(
        &self,
        started: &str,
        call: impl FnOnce(&Server<'_>) -> Result<T, SyncError> + Send,
    ) -> Result<T, SyncError> {
        let cancel = Cancel::new();
        std::thread::scope(|scope| {
            let reader = self.s.reader().cancel(&cancel);
            let server = Server::find(reader, &self.rule, Side::Forgejo).unwrap();
            let running = scope.spawn(move || call(&server));
            wait_for(&self.s.root.join(started));
            cancel.cancel();
            running.join().unwrap()
        })
    }

    /// A push from this side is refused by the rule, and nothing connected.
    fn assert_refused(&self, side: Side) -> No {
        self.disconnect();
        let refused = self.on(side).and_then(|server| server.push(&self.shown()));
        let Err(SyncError::Git(GitError::PushRefused(no))) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!(self.connected(), "");
        no
    }
}

#[test]
fn the_first_push_sets_up_the_branch_and_later_ones_leave_it() {
    let t = Test::on_forgejo("sync-push");
    t.commit("new");
    let pushed = t.push().unwrap();
    assert!(pushed.now_follows);
    assert_eq!(
        (pushed.branch, pushed.remote.as_str()),
        (named("topic"), "origin")
    );
    assert_eq!(t.on_server("forge")["refs/heads/topic"], t.head());
    let upstream = t.s.status().upstream.unwrap();
    assert_eq!(upstream.name, named("origin/topic"));

    t.commit("newer");
    assert!(!t.push().unwrap().now_follows);
    assert_eq!(t.on_server("forge")["refs/heads/topic"], t.head());
    // Nothing new is fine too.
    t.push().unwrap();
}

#[test]
fn settings_do_not_widen_a_push() {
    let t = Test::on_forgejo("sync-settings");
    t.s.git(&["branch", "private"]);
    t.commit("new");
    t.s.git(&["tag", "--annotate", "--message=v1", "v1"]);
    // A submodule whose commit is not on its server: with `check`, Git refuses.
    // Without a remote branch of its own, Git would not look at it.
    t.s.nested("sub");
    let sub = t.s.repo.join("sub");
    t.at(&sub, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    t.at(
        &sub,
        &["commit", "--quiet", "--allow-empty", "--message=new"],
    );
    t.s.git(&["add", "sub"]);
    t.s.git(&["commit", "--quiet", "--message=sub"]);
    t.s.config(
        "[push]\n\tfollowTags = true\n\trecurseSubmodules = check\n\tdefault = matching\n[remote \"origin\"]\n\tpush = +refs/*:refs/*\n",
    );
    t.push().unwrap();
    let there: Vec<String> = t.on_server("forge").into_keys().collect();
    assert_eq!(there, ["refs/heads/main", "refs/heads/topic"]);
}

/// Forgejo makes a repository public on `repo.private=false`.
#[test]
fn a_push_takes_no_push_options_from_settings() {
    let t = Test::on_forgejo("sync-push-option");
    let server = t.s.root.join("forge/thing");
    let config = server.join(".git/config");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str("[receive]\n\tadvertisePushOptions = true\n");
    fs::write(config, text).unwrap();
    let seen = t.s.root.join("options");
    fs::create_dir_all(server.join(".git/hooks")).unwrap();
    script(
        &server.join(".git/hooks/pre-receive"),
        &format!(
            "echo \"${{GIT_PUSH_OPTION_COUNT:-0}}\" > '{}'",
            seen.display()
        ),
    );
    t.s.global_config("[push]\n\tpushOption = repo.private=false\n");
    t.s.config("[push]\n\tpushOption = repo.template=true\n");
    t.push().unwrap();
    assert_eq!(fs::read_to_string(seen).unwrap(), "0\n");
}

#[test]
fn a_git_that_cannot_pin_the_address_does_not_push() {
    let t = Test::on_forgejo("sync-old-git");
    let old =
        t.s.git_after("[ \"$1\" = --version ] && { echo 'git version 2.45.2'; exit; }");
    let reader = Reader::new(&old, &t.s.repo);
    let server = Server::find(reader, &t.rule, Side::Forgejo).unwrap();
    let too_old = GitError::TooOldToPush(Version(2, 45, 2));
    assert_eq!(server.push(&t.shown()), Err(too_old.into()));
    assert_eq!(t.connected(), "");
    // Everything else works.
    server.fetch().unwrap();
}

#[test]
fn a_remote_that_mirrors_is_refused() {
    let t = Test::on_forgejo("sync-mirror");
    let before = t.on_server("forge");
    t.s.config("[remote \"origin\"]\n\tmirror = true\n");
    let refused = t.push().unwrap_err();
    assert_eq!(refused, SyncError::Setting("remote.origin.mirror".into()));
    assert_eq!(
        (t.connected(), t.on_server("forge")),
        (String::new(), before)
    );
}

#[test]
fn a_forgejo_first_repository_never_pushes_to_github() {
    let t = Test::on_forgejo("sync-forgejo-first");
    t.server("hub");
    t.remote("github", HUB, "hub");
    let downstream = |no: No| matches!(no, No::ForgejoFirst { .. });
    assert!(downstream(t.assert_refused(Side::GitHub)));

    let config = t.s.repo.join(".git/config");
    let clean = fs::read_to_string(&config).unwrap();
    let (forge, hub) = (t.url(FORGE, "forge"), t.url(HUB, "hub"));
    for more in [
        format!("[remote \"origin\"]\n\tpushurl = {hub}\n"),
        // Git pushes to both.
        format!("[remote \"origin\"]\n\tpushurl = {forge}\n\tpushurl = {hub}\n"),
        format!("[url \"{HUB}\"]\n\tpushInsteadOf = {FORGE}\n"),
    ] {
        fs::write(&config, format!("{clean}{more}")).unwrap();
        let no = t.assert_refused(Side::Forgejo);
        assert!(matches!(no, No::LeadsToGitHub { .. }), "{more}: {no:?}");
    }
    assert!(t.on_server("hub").is_empty());
}

/// The rule looked before the change, so only the look afterwards can tell.
#[test]
fn addresses_that_change_during_a_push_do_not_go_unnoticed() {
    let t = Test::on_forgejo("sync-race");
    let config = fs::read_to_string(t.s.repo.join(".git/config")).unwrap();
    let hub = t.url(HUB, "hub");
    for more in [
        format!("[remote \"origin\"]\n\tpushurl = {hub}\n"),
        "[remotes]\n\torigin = other\n".into(),
    ] {
        fs::write(t.s.repo.join(".git/config"), &config).unwrap();
        fs::write(t.s.root.join("new-config"), format!("{config}{more}")).unwrap();
        let error = t.push().unwrap_err();
        assert_eq!(error, SyncError::AddressesChanged("origin".into()));
    }
}

/// Between the rule's look and Git's own, and changed back right after, so
/// that no second look can tell.
#[test]
fn a_push_goes_to_the_address_the_rule_saw() {
    let t = Test::on_forgejo("sync-pinned");
    t.server("hub");
    let (root, hub) = (t.s.root.display(), t.url(HUB, "hub"));
    let config = fs::read_to_string(t.s.repo.join(".git/config")).unwrap();
    let old = t.s.root.join("old-config");
    let new = t.s.root.join("bad-config");
    fs::write(&old, &config).unwrap();
    t.around_push(
        &format!("cp '{root}/bad-config' .git/config"),
        &format!("cp '{root}/old-config' .git/config; touch '{root}/swapped'"),
    );
    let rewrites = format!("[url \"{hub}\"]\n\tinsteadOf = {FORGE}\n\tinsteadOf = rook-\n");
    for (more, name) in [
        (format!("[remote \"origin\"]\n\tpushurl = {hub}\n"), "a"),
        (rewrites, "b"),
        (format!("[url \"{HUB}\"]\n\tpushInsteadOf = {FORGE}\n"), "c"),
    ] {
        fs::write(&new, format!("{config}{more}")).unwrap();
        t.commit(name);
        t.push().unwrap();
        assert_eq!(t.on_server("forge")["refs/heads/topic"], t.head(), "{more}");
        assert!(fs::remove_file(t.s.root.join("swapped")).is_ok());
        fs::write(t.s.repo.join(".git/config"), &config).unwrap();
    }
    assert!(!t.connected().contains("github.com"), "{}", t.connected());
    assert!(t.on_server("hub").is_empty());
}

#[test]
fn a_commit_made_while_the_rule_asks_forgejo_does_not_go_out() {
    let t = Test::github_only("sync-late-commit");
    t.assert_no_push_after("commit --quiet --allow-empty -m late");
}

/// The new branch is at the same commit.
#[test]
fn a_switch_made_while_the_rule_asks_forgejo_ends_the_push() {
    let t = Test::github_only("sync-late-switch");
    t.assert_no_push_after("switch --quiet --create other");
}

/// Such a push would reach Forgejo, and Git would then note it as GitHub's.
#[test]
fn a_github_side_that_pushes_to_forgejo_only_reads() {
    for name in ["origin", "github"] {
        let t = Test::new(&format!("sync-read-only-{name}"));
        t.server("forge");
        t.server("hub");
        t.remote(name, HUB, "hub");
        t.s.config(&format!("\tpushurl = {}\n", t.url(FORGE, "forge")));
        // Both sides have a commit of their own, so a force-push has work.
        t.s.git(&["switch", "--quiet", "--create", "topic"]);
        t.commit("theirs");
        let seen = t.head();
        let folder = t.s.repo.join(".git/refs/remotes").join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("topic"), format!("{seen}\n")).unwrap();
        t.s.git(&["reset", "--quiet", "--hard", "HEAD~1"]);
        t.commit("ours");

        let no = t.assert_refused(Side::GitHub);
        assert!(matches!(no, No::ForgejoFirst { .. }), "{name}: {no:?}");
        let within = Deadline::new(Duration::from_secs(60), None);
        let look = t.rule.look(&t.s.git, &t.s.repo, &within).unwrap();
        assert_eq!(look.github.remote.as_deref(), Some(name));
        assert_eq!(look.github.push, Err(no.clone()), "{name}");

        let refused = SyncError::Git(GitError::PushRefused(no));
        let server = t.github();
        let rejected = Rejected {
            remote: name.into(),
            branch: named("topic"),
            commit: t.head(),
        };
        let asked = server.ask_to_force(&t.confirmations, &rejected);
        assert_eq!(asked.err(), Some(refused.clone()), "{name}");
        // Even with the owner's yes to just this.
        let action = server.force_action(&named("topic"));
        let state = server.look_at_force().unwrap().state();
        let question = t
            .confirmations
            .ask(&t.s.repo, action, state, "replace?".into())
            .unwrap();
        let forced = server.force_push(&t.confirmations, Some(&question.token));
        assert_eq!(forced, Err(refused), "{name}");

        assert_eq!(t.connected(), "", "{name}");
        assert!(t.on_server("forge").is_empty(), "{name}");
        assert!(t.on_server("hub").is_empty(), "{name}");
        let refs = t.refs(&t.s.repo);
        assert_eq!(refs[&format!("refs/remotes/{name}/topic")], seen);
    }
}

/// Its fetches would show GitHub's commits as Forgejo's.
#[test]
fn a_remote_that_only_pushes_to_forgejo_is_not_its_side() {
    let t = Test::new("sync-push-only");
    let forge = t.url(FORGE, "forge");
    t.remote("origin", HUB, "hub");
    t.s.config(&format!("[remote \"origin\"]\n\tpushurl = {forge}\n"));
    let none = Some(SyncError::NoRemote(Side::Forgejo));
    assert_eq!(t.on(Side::Forgejo).err(), none);
    t.remote("work", FORGE, "forge");
    assert_eq!(t.forgejo().remote(), "work");
}

#[test]
fn a_github_only_repository_is_pushed_after_its_confirmation() {
    let t = Test::new("sync-github-only");
    t.server("hub");
    t.remote("origin", HUB, "hub");
    let push = || t.github().push(&t.shown());
    assert_eq!(push(), Err(SyncError::ConfirmGitHubOnly));
    assert_eq!(t.connected(), "");
    t.confirm_github_only();
    push().unwrap();
    assert_eq!(t.on_server("hub")["refs/heads/main"], t.head());

    // While Forgejo does not answer, nobody knows whether it has a copy.
    t.flag("down");
    let no = t.assert_refused(Side::GitHub);
    assert!(matches!(no, No::Unknown(Why::NoAnswer(_))), "{no:?}");
    assert!(no.to_string().contains("cannot tell whether Forgejo"));
    assert_eq!(
        t.on(Side::Forgejo).err(),
        Some(SyncError::NoRemote(Side::Forgejo))
    );
}

#[test]
fn settings_do_not_widen_a_fetch_and_no_local_branch_moves() {
    let t = Test::apart("sync-fetch");
    let server = t.s.root.join("forge/thing");
    t.at(&server, &["tag", "theirs"]);
    t.s.git(&["tag", "ours"]);
    t.s.git(&["update-ref", "refs/remotes/origin/gone", "HEAD"]);
    t.s.git(&["switch", "--quiet", "main"]);
    // `topic` is not checked out, so Git itself would not protect it.
    t.s.config(
        "[fetch]\n\tprune = true\n\tpruneTags = true\n\trecurseSubmodules = true\n[remote \"origin\"]\n\tfetch = +refs/heads/*:refs/heads/*\n\ttagOpt = --tags\n",
    );
    let before = t.here();
    t.forgejo().fetch().unwrap();
    assert_eq!(t.here(), before);
    let refs = t.refs(&t.s.repo);
    assert!(refs.contains_key("refs/remotes/origin/gone"));
    let there = t.on_server("forge");
    assert_eq!(refs["refs/remotes/origin/topic"], there["refs/heads/topic"]);
    assert!(!t.s.repo.join(".git/FETCH_HEAD").exists());

    t.s.config("[fetch]\n\tbundleURI = https://example.invalid/b\n");
    let refused = t.forgejo().fetch().unwrap_err();
    assert_eq!(refused, SyncError::Bundles);
}

/// Rook fetches without being asked.
#[test]
fn a_fetch_runs_no_hook_of_the_repository() {
    let t = Test::on_forgejo("sync-fetch-hooks");
    t.push().unwrap();
    let ran = t.s.root.join("ran");
    let body = format!("echo x >> '{}'", ran.display());
    let evil = t.s.script("evil", &body);
    let config = t.s.repo.join(".git/config");
    let clean = fs::read_to_string(&config).unwrap();
    t.hook("reference-transaction", &body);
    t.s.write("hooks/reference-transaction", "");
    script(&t.s.repo.join("hooks/reference-transaction"), &body);
    let only_settings = format!(
        "[core]\n\thooksPath = none\n[hook \"evil\"]\n\tevent = reference-transaction\n\tcommand = '{}'\n",
        evil.display()
    );
    for (more, name) in [
        ("", "a"),
        // A folder that is part of the project.
        ("[core]\n\thooksPath = hooks\n", "b"),
        (only_settings.as_str(), "c"),
    ] {
        fs::write(&config, format!("{clean}{more}")).unwrap();
        t.someone_pushes(name);
        let _ = fs::remove_file(&ran);
        t.forgejo().fetch().unwrap();
        assert!(!ran.exists(), "{more}");
        let there = t.on_server("forge");
        let here = t.refs(&t.s.repo);
        assert_eq!(here["refs/remotes/origin/topic"], there["refs/heads/topic"]);
        // A plain fetch does run it, so the test shows something.
        t.s.git(&["update-ref", "refs/remotes/origin/topic", "main"]);
        let _ = fs::remove_file(&ran);
        t.s.git(&["fetch", "--quiet", "origin"]);
        assert!(ran.exists(), "{more}");
    }
}

#[test]
fn a_pull_runs_only_the_hooks_of_moving_forward() {
    let t = Test::on_forgejo("sync-pull-hooks");
    t.push().unwrap();
    t.someone_pushes("theirs");
    let ran = t.s.root.join("ran");
    for name in [
        "commit-msg",
        "post-checkout",
        "post-commit",
        "post-index-change",
        "post-merge",
        "post-rewrite",
        "pre-commit",
        "pre-merge-commit",
        "prepare-commit-msg",
        "reference-transaction",
    ] {
        t.hook(name, &format!("echo {name} >> '{}'", ran.display()));
    }
    t.pull().unwrap();
    let ran = fs::read_to_string(ran).unwrap();
    let ran: BTreeSet<&str> = ran.lines().collect();
    let expected = ["post-index-change", "post-merge", "reference-transaction"];
    assert_eq!(ran, expected.into());
}

#[test]
fn only_a_fetch_that_worked_is_remembered() {
    let t = Test::on_forgejo("sync-last-fetch");
    assert_eq!(t.forgejo().last_fetch(), None);
    t.flag("offline");
    t.forgejo().fetch().unwrap_err();
    assert_eq!(t.forgejo().last_fetch(), None);
    fs::remove_file(t.s.root.join("offline")).unwrap();
    let at = t.forgejo().fetch().unwrap();
    assert!(at > 1_700_000_000);
    // Also after Rook was closed and opened again.
    let again = remember::Store::open(remember::path(&t.s.root.join("data")));
    let remote = &t.forgejo().remote;
    assert_eq!(again.last_fetch(&t.s.repo, remote), Some(at));

    // The same name for another repository: that one was never fetched.
    let config = t.s.repo.join(".git/config");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(config, text.replace("/forge/thing", "/moved/thing")).unwrap();
    assert_eq!(t.forgejo().last_fetch(), None);
}

#[test]
fn the_distance_is_to_the_branch_of_the_same_name() {
    let t = Test::on_forgejo("sync-distance");
    assert_eq!(t.forgejo().distance(), Ok(None));
    t.commit("one");
    t.push().unwrap();
    t.commit("two");
    // From there it is two commits.
    t.s.git(&["branch", "--quiet", "--set-upstream-to=origin/main"]);
    t.disconnect();
    let ahead = Distance {
        ahead: 1,
        behind: 0,
    };
    assert_eq!(t.forgejo().distance(), Ok(Some(ahead)));
    assert_eq!(t.connected(), "");
}

#[test]
fn a_pull_moves_forward_and_keeps_changes_that_are_not_in_the_way() {
    let t = Test::on_forgejo("sync-pull");
    t.push().unwrap();
    assert_eq!(t.pull().unwrap(), Pulled::NothingNew);
    t.someone_pushes("theirs");
    t.s.write("f", "changed\n");
    // Options of the branch that would make a merge instead of moving on.
    t.s.config(
        "[branch \"topic\"]\n\tmergeOptions = --no-ff -s ours\n[pull]\n\ttwohead = ours\n[merge]\n\tff = false\n",
    );
    t.hook("post-merge", "echo \"literal=$GIT_LITERAL_PATHSPECS\"");
    let Pulled::Moved { commits, files } = t.pull().unwrap() else {
        panic!("nothing new");
    };
    assert_eq!((commits, files.differ), (1, vec![]));
    assert_eq!(files.note.as_deref(), Some("literal="));
    assert_eq!(t.head(), t.on_server("forge")["refs/heads/topic"]);
    let read = |name| fs::read_to_string(t.s.repo.join(name)).unwrap();
    assert_eq!(
        (read("theirs"), read("f")),
        ("theirs\n".into(), "changed\n".into())
    );
}

#[test]
fn a_pull_that_would_overwrite_a_file_changes_nothing() {
    let t = Test::on_forgejo("sync-pull-env");
    t.push().unwrap();
    t.someone_pushes(".env");
    t.s.write(".env", "SECRET=mine\n");
    let before = t.here();
    let error = t.pull().unwrap_err();
    assert_eq!(t.here(), before);
    let SyncError::NotPulled(why) = &error else {
        panic!("{error:?}");
    };
    assert!(matches!(&**why, SwitchError::InTheWay(found) if found.files == [named(".env")]));
    assert!(error.to_string().ends_with("\n.env"), "{error}");

    fs::remove_file(t.s.repo.join(".env")).unwrap();
    t.pull().unwrap();
    // The same for a tracked file with changes.
    t.someone_pushes("f");
    t.s.write("f", "mine\n");
    let before = t.here();
    let error = t.pull().unwrap_err();
    assert!(error.to_string().contains("also changed here"), "{error}");
    assert_eq!(t.here(), before);
}

/// No status shows a change in such a file, so only Git itself can refuse.
#[test]
fn a_pull_keeps_changes_in_files_that_no_status_shows() {
    for mark in ["--assume-unchanged", "--skip-worktree"] {
        let t = Test::on_forgejo(&format!("sync-marked{mark}"));
        t.push().unwrap();
        t.someone_pushes("f");
        t.s.git(&["update-index", mark, "f"]);
        t.s.write("f", "mine\n");
        let before = t.head();
        let pulled = t.pull();
        assert!(pulled.is_err(), "{mark}: {pulled:?}");
        let file = fs::read_to_string(t.s.repo.join("f")).unwrap();
        assert_eq!((file.as_str(), t.head()), ("mine\n", before), "{mark}");
    }
}

/// And the file that a killed discard left stays.
#[test]
fn a_pull_goes_by_the_attributes_it_brings() {
    let t = Test::on_forgejo("sync-attributes");
    t.push().unwrap();
    let server = t.s.root.join("forge/thing");
    fs::write(server.join(".gitattributes"), "z eol=crlf\na eol=crlf\n").unwrap();
    fs::write(server.join("a"), "1\n").unwrap();
    t.someone_pushes("z");
    t.s.write(".rook-discard-1", "mine\n");
    let pulled = t.pull().unwrap();
    let Pulled::Moved { files, .. } = pulled else {
        panic!("{pulled:?}");
    };
    assert!(files.differ.is_empty(), "{files:?}");
    let read = |name: &str| fs::read_to_string(t.s.repo.join(name)).unwrap();
    assert_eq!(
        (read("a"), read("z")),
        ("1\r\n".into(), "theirs\r\n".into())
    );
    assert_eq!(read(".rook-discard-1"), "mine\n");
}

#[test]
fn a_pull_with_commits_on_both_sides_changes_nothing_and_leads_to_a_merge() {
    let t = Test::apart("sync-pull-apart");
    let before = t.here();
    let distance = Distance {
        ahead: 1,
        behind: 1,
    };
    let theirs = Place::Remote(named("origin/topic"));
    let both = SyncError::BothSides {
        distance,
        theirs: theirs.clone(),
    };
    assert_eq!(t.pull(), Err(both));
    assert_eq!(t.here(), before);

    // The same code as for any other branch brings the two together.
    let seen = merge::look(&t.s.reader(), &theirs).unwrap();
    assert_eq!(seen.commits, 1);
    assert_eq!(t.here(), before);
}

/// The owner's filter fails after Git has written another file.
#[test]
fn a_pull_that_stops_in_the_middle_says_what_it_left() {
    let t = Test::on_forgejo("sync-pull-halfway");
    t.s.write(".gitattributes", "*.slow filter=slow\n");
    t.s.commit_all();
    t.push().unwrap();
    t.someone_pushes("a");
    t.someone_pushes("z.slow");
    t.s.global_config("[filter \"slow\"]\n\tsmudge = false\n\tclean = cat\n\trequired = true\n");
    let before = t.head();
    let error = t.pull().unwrap_err();
    assert_eq!(t.head(), before);
    let SyncError::NotPulled(why) = &error else {
        panic!("{error:?}");
    };
    assert!(matches!(&**why, SwitchError::Halfway(left) if left.new == [named("a")]));
    let text = error.to_string();
    assert!(
        text.contains("The pull stopped in the middle; the branch is still at its old commit.")
    );
    assert!(!text.contains("switch"), "{text}");
}

#[test]
fn a_pull_can_be_stopped_until_git_replaces_files_and_not_after() {
    let t = Test::on_forgejo("sync-pull-stopped");
    t.s.write(".gitattributes", "*.slow filter=slow\n");
    t.s.commit_all();
    t.push().unwrap();
    t.someone_pushes("a");
    t.someone_pushes("z.slow");
    let started = t.s.root.join("started");
    // Slow enough for the stop to come while Git runs.
    let body = format!("echo > '{}'\nsleep 1\ncat", started.display());
    let smudge = t.s.script("smudge", &body);
    t.s.global_config(&format!(
        "[filter \"slow\"]\n\tsmudge = '{}'\n\tclean = cat\n\trequired = true\n",
        smudge.display()
    ));
    let before = t.head();
    let shown = t.shown();
    let stop = || Err(GitError::Cancelled);
    let stopped = t.forgejo().pull(&shown, stop);
    assert_eq!(stopped, Err(GitError::Cancelled.into()));
    assert_eq!(t.head(), before);
    assert!(!started.exists() && !t.s.repo.join("a").exists());

    let pulled = t.stopped("started", |server| server.pull(&shown, || Ok(())));
    assert!(
        matches!(&pulled, Ok(Pulled::Moved { commits: 2, .. })),
        "{pulled:?}"
    );
    assert!(t.s.repo.join("z.slow").exists());
}

/// Git ran, so it may have sent the commits before Rook lost track of it.
#[test]
fn a_push_whose_end_rook_never_learned_may_have_arrived() {
    let t = Test::on_forgejo("sync-unfinished");
    let lost = Err(GitError::Unfinished("its output did not end".into()));
    let ended = t
        .forgejo()
        .after_push(&[], lost, &named("main"), "0", "origin");
    assert!(
        matches!(ended, Err(SyncError::MayHaveArrived(_))),
        "{ended:?}"
    );
}

#[test]
fn a_push_without_an_answer_may_have_arrived() {
    let t = Test::on_forgejo("sync-no-answer");
    t.commit("new");
    t.flag("hangs");
    let shown = t.shown();
    let stopped = t.stopped("waiting", |server| server.push(&shown));
    let stopped = stopped.unwrap_err();
    assert!(
        matches!(stopped, SyncError::MayHaveArrived(_)),
        "{stopped:?}"
    );
    fs::remove_file(t.s.root.join("hangs")).unwrap();

    t.flag("drops");
    let cancel = Cancel::new();
    let lost = std::thread::scope(|scope| {
        let reader = t.s.reader().cancel(&cancel);
        let server = Server::find(reader, &t.rule, Side::Forgejo).unwrap();
        let shown = &shown;
        let running = scope.spawn(move || server.push(shown));
        // Should Git and the stand-in wait for each other, this ends it.
        let start = Instant::now();
        while !running.is_finished() && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        cancel.cancel();
        running.join().unwrap().unwrap_err()
    });
    // Git's own words, so it was not the stop.
    assert!(
        matches!(&lost, SyncError::MayHaveArrived(m) if m.contains("hung up")),
        "{lost:?}"
    );
}

#[test]
fn a_force_push_replaces_what_the_owner_was_told_about() {
    let t = Test::apart("sync-force");
    let rejected = t.rejected();
    // Rook has not seen the new commit yet, so it can't say what would go.
    assert_eq!(t.ask(&rejected).err(), Some(SyncError::FetchFirst));
    t.forgejo().fetch().unwrap();
    let theirs = t.on_server("forge")["refs/heads/topic"].clone();
    let asked = t.ask(&rejected).unwrap();
    assert_eq!((asked.lost, &asked.seen), (1, &theirs));
    assert!(asked.question.description.contains(&theirs));

    let not_confirmed = GitError::Refused(Refused::NotConfirmed);
    assert_eq!(t.force(None), Err(not_confirmed.into()));
    assert_eq!(t.on_server("forge")["refs/heads/topic"], theirs);
    t.force(Some(&asked.question.token)).unwrap();
    assert_eq!(t.on_server("forge")["refs/heads/topic"], t.head());
}

#[test]
fn a_force_push_is_refused_after_someone_else_pushed() {
    let t = Test::apart("sync-force-late");
    let rejected = t.rejected();
    t.forgejo().fetch().unwrap();
    let asked = t.ask(&rejected).unwrap();
    t.someone_pushes("more");
    let there = t.on_server("forge");
    // Rook does not know about it: the lease has to stop this.
    assert_eq!(t.force(Some(&asked.question.token)), Err(SyncError::Moved));
    assert_eq!(t.on_server("forge"), there);

    // A fetch in between must not make the old answer count for the new state.
    let asked = {
        t.forgejo().fetch().unwrap();
        let asked = t.ask(&rejected).unwrap();
        assert_eq!(asked.lost, 2);
        asked
    };
    t.someone_pushes("even-more");
    let there = t.on_server("forge");
    t.forgejo().fetch().unwrap();
    let changed = GitError::Refused(Refused::StateChanged);
    assert_eq!(t.force(Some(&asked.question.token)), Err(changed.into()));
    assert_eq!(t.on_server("forge"), there);
}

/// The remote leads elsewhere when it is read again, and back by the time the
/// push rule reads it: only the second reading can see that.
#[test]
fn a_force_push_is_refused_when_the_remote_is_read_anew_as_another() {
    let (t, token) = Test::ready_to_force("sync-force-moved");
    let (here, moved) = t.settings_for_both();
    t.force_while_settings_change(&token, Some(&moved), &here);
}

/// The remote changes after it was read again, while the server is asked for
/// its default branch: only what the push rule reads can show that.
#[test]
fn a_force_push_is_refused_when_the_push_rule_reads_other_addresses() {
    let (t, token) = Test::ready_to_force("sync-force-moved-late");
    let (_, moved) = t.settings_for_both();
    t.force_while_settings_change(&token, None, &moved);
}

/// A fetch moves what a lease without a commit goes by.
#[test]
fn a_fetch_at_the_last_moment_does_not_widen_a_force_push() {
    let t = Test::apart("sync-force-fetch");
    let rejected = t.rejected();
    t.forgejo().fetch().unwrap();
    let asked = t.ask(&rejected).unwrap();
    t.someone_pushes("more");
    let there = t.on_server("forge");
    t.around_push("\"$real\" fetch --quiet origin", ":");
    assert_eq!(t.force(Some(&asked.question.token)), Err(SyncError::Moved));
    assert_eq!(t.on_server("forge"), there);
    // The fetch did run.
    let refs = t.refs(&t.s.repo);
    assert_eq!(refs["refs/remotes/origin/topic"], there["refs/heads/topic"]);
}

#[test]
fn a_force_push_needs_a_refused_push_of_the_same_commit() {
    let t = Test::apart("sync-force-other");
    let rejected = t.rejected();
    t.forgejo().fetch().unwrap();
    t.commit("newer");
    assert_eq!(t.ask(&rejected).err(), Some(SyncError::PushFirst));
}

#[test]
fn the_default_branch_is_never_replaced() {
    let t = Test::apart("sync-force-default");
    let server = t.s.root.join("forge/thing");
    t.at(&server, &["symbolic-ref", "HEAD", "refs/heads/topic"]);
    let rejected = t.rejected();
    t.forgejo().fetch().unwrap();
    assert_eq!(t.ask(&rejected).err(), Some(SyncError::DefaultBranch));
    // What the clone once stored does not count when the server names none, or
    // can't be reached.
    t.s.git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ]);
    t.at(&server, &["symbolic-ref", "HEAD", "refs/heads/not-there"]);
    assert_eq!(t.ask(&rejected).err(), Some(SyncError::DefaultUnknown));
    t.at(&server, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    t.flag("offline");
    assert_eq!(t.ask(&rejected).err(), Some(SyncError::DefaultUnknown));
    fs::remove_file(t.s.root.join("offline")).unwrap();

    // And the answer can change after the question.
    let token = t.ask(&rejected).unwrap().question.token;
    let there = t.on_server("forge");
    t.at(&server, &["symbolic-ref", "HEAD", "refs/heads/topic"]);
    assert_eq!(t.force(Some(&token)), Err(SyncError::DefaultBranch));
    t.flag("offline");
    assert_eq!(t.force(Some(&token)), Err(SyncError::DefaultUnknown));
    assert_eq!(t.on_server("forge"), there);
}

/// The server that is asked for its default branch is the one Git fetches from.
#[test]
fn a_force_push_goes_only_to_the_server_that_was_asked() {
    let t = Test::apart("sync-force-elsewhere");
    let rejected = t.rejected();
    t.forgejo().fetch().unwrap();
    let token = t.ask(&rejected).unwrap().question.token;
    let config = t.s.repo.join(".git/config");
    let clean = fs::read_to_string(&config).unwrap();
    let (same, other) = (t.url(FORGE, "forge"), t.url(FORGE, "other"));
    let there = t.on_server("forge");
    for more in [
        format!("pushurl = {other}"),
        format!("pushurl = {same}\n\tpushurl = {other}"),
    ] {
        let text = format!("{clean}[remote \"origin\"]\n\t{more}\n");
        fs::write(&config, text).unwrap();
        let elsewhere = SyncError::PushesElsewhere("origin".into());
        assert_eq!(t.ask(&rejected).err(), Some(elsewhere.clone()), "{more}");
        assert_eq!(t.force(Some(&token)), Err(elsewhere), "{more}");
    }
    assert_eq!(t.on_server("forge"), there);
}

/// After Rook's last look, a commit here moves the branch.
#[test]
fn a_force_push_sends_the_commit_that_was_confirmed() {
    let t = Test::apart("sync-force-moved");
    let rejected = t.rejected();
    t.forgejo().fetch().unwrap();
    let asked = t.ask(&rejected).unwrap();
    let confirmed = t.head();
    t.around_push("\"$real\" commit --quiet --allow-empty -m late", ":");
    t.force(Some(&asked.question.token)).unwrap();
    assert_ne!(t.head(), confirmed);
    assert_eq!(t.on_server("forge")["refs/heads/topic"], confirmed);
}

#[test]
fn a_hook_sees_plain_patterns_and_its_words_come_back() {
    let t = Test::on_forgejo("sync-hook");
    t.commit("new");
    // The words of common failures must not be taken for the reason.
    t.hook(
        "pre-push",
        "echo \"literal=$GIT_LITERAL_PATHSPECS\"\necho 'Permission denied (publickey).' >&2\nexit 1",
    );
    let error = t.push().unwrap_err();
    let SyncError::NotPushed(message) = &error else {
        panic!("{error:?}");
    };
    let lines: Vec<&str> = message.lines().collect();
    assert_eq!(lines[..2], ["literal=", "Permission denied (publickey)."]);
    assert!(!t.on_server("forge").contains_key("refs/heads/topic"));
}

#[test]
fn a_refusal_by_the_server_offers_no_force_push() {
    let t = Test::on_forgejo("sync-server-hook");
    let hooks = t.s.root.join("forge/thing/.git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    script(&hooks.join("pre-receive"), "echo 'not today' >&2\nexit 1");
    let error = t.push().unwrap_err();
    assert!(
        matches!(&error, SyncError::ServerRefused(m) if m.contains("remote: not today")),
        "{error:?}"
    );
}

#[test]
fn local_work_goes_on_while_the_server_cannot_be_reached() {
    let t = Test::on_forgejo("sync-offline");
    t.flag("offline");
    let server = t.forgejo();
    let failures = [
        server.fetch().unwrap_err(),
        t.pull().unwrap_err(),
        t.push().unwrap_err(),
    ];
    for error in failures {
        assert!(matches!(error, SyncError::Offline(_)), "{error:?}");
    }
    t.commit("offline-work");
    t.s.git(&["switch", "--quiet", "main"]);
    fs::remove_file(t.s.root.join("offline")).unwrap();

    // And while a fetch waits for an answer.
    t.flag("hangs");
    let cancel = Cancel::new();
    std::thread::scope(|scope| {
        let reader = t.s.reader().cancel(&cancel);
        let server = Server::find(reader, &t.rule, Side::Forgejo).unwrap();
        let running = scope.spawn(move || server.fetch());
        wait_for(&t.s.root.join("waiting"));
        let committed =
            t.s.try_git(&["commit", "--quiet", "--allow-empty", "--message=x"]);
        let second = t.forgejo().fetch();
        cancel.cancel();
        committed.unwrap();
        assert_eq!(second, Err(GitError::Busy.into()));
        let stopped = running.join().unwrap();
        assert_eq!(stopped, Err(GitError::Cancelled.into()));
    });
}

#[test]
fn the_two_hosts_are_compared_as_of_the_last_fetch() {
    let t = Test::on_forgejo("sync-between");
    let between = || between_hosts(&t.s.reader(), &t.rule, &named("main")).unwrap();
    t.server("hub");
    assert_eq!(between(), None);
    t.remote("github", HUB, "hub");
    assert_eq!(between(), None);
    // As if GitHub had one commit of its own, and lacked two of Forgejo's.
    t.s.git(&["update-ref", "refs/remotes/github/main", "main"]);
    t.s.git(&["switch", "--quiet", "main"]);
    t.commit("one");
    t.commit("two");
    t.push().unwrap();
    let expected = |only_forgejo, only_github| {
        Some(Between {
            only_forgejo,
            only_github,
        })
    };
    assert_eq!(between(), expected(2, 0));
    t.s.git(&["switch", "--quiet", "--create", "hub", "main~2"]);
    t.commit("three");
    t.s.git(&["update-ref", "refs/remotes/github/main", "HEAD"]);
    assert_eq!(between(), expected(2, 1));
}

#[test]
fn a_branch_without_commits_and_no_branch_are_explained() {
    let t = Test::on_forgejo("sync-detached");
    t.s.git(&["switch", "--quiet", "--detach"]);
    assert_eq!(t.push(), Err(SyncError::NoBranch));
    assert_eq!(t.pull(), Err(SyncError::NoBranch));
    t.s.git(&["switch", "--quiet", "topic"]);
    let missing = SyncError::NotOnServer(named("topic"));
    assert_eq!(t.pull(), Err(missing));
    t.s.git(&["switch", "--quiet", "--orphan", "empty"]);
    assert_eq!(t.push(), Err(SyncError::NoCommits));
}

#[test]
fn only_gits_own_line_says_why_a_branch_was_refused() {
    let failed = "\nerror: failed to push some refs to 'x'";
    let (behind, by_server) = (Some(Refusal::Behind), Some(Refusal::ByServer));
    let cases = [
        (" ! [rejected]        t -> t (fetch first)", behind),
        (" ! [rejected]        t -> t (non-fast-forward)", behind),
        (
            " ! [rejected]        t -> t (stale info)",
            Some(Refusal::Moved),
        ),
        (" ! [remote rejected] t -> t (non-fast-forward)", by_server),
        // A hook's words, and then Git's own.
        (
            "! [rejected] t -> t (fetch first)\n ! [remote rejected] t -> t (no)",
            by_server,
        ),
        // The same branch, pushed to a mirror by a hook that then failed.
        (
            " ! [rejected]        t -> t (fetch first)\nerror: failed to push some refs to 'mirror'",
            None,
        ),
        // The hook went on, and then this server refused it.
        (
            " ! [rejected]        t -> t (fetch first)\nerror: failed to push some refs to 'mirror'\n ! [remote rejected] t -> t (no)",
            by_server,
        ),
        // Of another branch, such as from a push inside a hook.
        (" ! [rejected]        x -> x (fetch first)", None),
        (" ! [rejected]        t -> tt (fetch first)", None),
        ("! [rejected] (fetch first)", None),
        ("remote: ! [rejected] t -> t (fetch first)", None),
        ("Connection timed out", None),
    ];
    for (line, expected) in cases {
        let found = refusal(&format!("{line}{failed}"), "t", &named("t"));
        assert_eq!(found, expected, "{line}");
    }
    let forced = format!(" ! [rejected]        abc -> t (stale info){failed}");
    let found = refusal(&forced, "abc", &named("t"));
    assert_eq!(found, Some(Refusal::Moved));
    let cut_off = " ! [rejected]        t -> t (fetch first)";
    assert_eq!(refusal(cut_off, "t", &named("t")), None);
}

#[test]
fn what_a_failed_hook_wrote_is_not_taken_for_the_servers_answer() {
    let t = Test::on_forgejo("sync-hook-words");
    for body in [
        "echo 'Connection reset by peer' >&2\nexit 1",
        "echo ' ! [rejected]        topic -> topic (fetch first)' >&2\necho \"error: failed to push some refs to 'mirror'\" >&2\nexit 1",
    ] {
        t.hook("pre-push", body);
        let error = t.push().unwrap_err();
        assert!(matches!(error, SyncError::NotPushed(_)), "{error:?}");
    }
    assert!(!t.on_server("forge").contains_key("refs/heads/topic"));
}

#[test]
fn a_lost_connection_is_not_called_a_push_that_failed() {
    let of = |message: &str| without_an_answer(Some(1), message.into());
    let failed = "\nerror: failed to push some refs to 'x'";
    for message in [
        "send-pack: unexpected disconnect while reading sideband packet\nfatal: the remote end hung up unexpectedly",
        "client_loop: send disconnect: Broken pipe\nfatal: the remote end hung up unexpectedly",
        "error: RPC failed; curl 28 Operation timed out\nfatal: the remote end hung up unexpectedly",
    ] {
        for message in [message.to_string(), format!("{message}{failed}")] {
            let lost = of(&message);
            assert!(matches!(lost, SyncError::MayHaveArrived(_)), "{lost:?}");
        }
    }
    // Never connected, so nothing can have arrived.
    let never = of(
        "ssh: connect to host h port 22: Connection refused\nfatal: Could not read from remote repository.",
    );
    assert!(matches!(never, SyncError::Offline(_)), "{never:?}");
    let early = of(
        "kex_exchange_identification: Connection reset by peer\nfatal: Could not read from remote repository.",
    );
    assert!(matches!(early, SyncError::Offline(_)), "{early:?}");
    let denied = of(
        "error: RPC failed; HTTP 403 curl 22 The requested URL returned error: 403\nfatal: the remote end hung up unexpectedly",
    );
    assert!(matches!(denied, SyncError::NoAccess(_)), "{denied:?}");
    let hook = of(&format!("Connection timed out{failed}"));
    assert!(matches!(hook, SyncError::NotPushed(_)), "{hook:?}");
}

#[test]
fn gits_progress_lines_are_read() {
    let progress = |part, percent| Some(Progress { part, percent });
    for (line, expected) in [
        (
            "Receiving objects:  40% (4/10), 1.00 KiB | 1.00 KiB/s",
            progress(Part::Receiving, Some(40)),
        ),
        (
            "remote: Counting objects: 100% (3/3), done.",
            progress(Part::Preparing, Some(100)),
        ),
        (
            "Enumerating objects: 5, done.",
            progress(Part::Preparing, None),
        ),
        (
            "Writing objects:   7% (1/14)",
            progress(Part::Sending, Some(7)),
        ),
        (
            "Resolving deltas: 900% (9/1)",
            progress(Part::Finishing, None),
        ),
        ("remote: Create a pull request for 'topic':", None),
        ("a hook: Writing objects: 7% (1/14)", None),
    ] {
        assert_eq!(progress_of(line), expected, "{line}");
    }
}

#[test]
fn a_fetch_and_a_push_report_progress_and_leave_it_out_of_the_note() {
    let t = Test::on_forgejo("sync-progress");
    t.commit("new");
    let hook = t.s.root.join("forge/thing/.git/hooks/post-receive");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    script(&hook, "echo 'see the new branch'");
    let lines = std::sync::Mutex::new(Vec::new());
    let report = |line: &str| lines.lock().unwrap().push(line.to_string());
    let parts = || -> Vec<Part> {
        let lines = std::mem::take(&mut *lines.lock().unwrap());
        let seen = lines.iter().filter_map(|line| progress_of(line));
        seen.map(|progress| progress.part).collect()
    };
    let server = t.forgejo().progress(&report);
    let pushed = server.push(&t.shown()).unwrap();
    assert!(parts().contains(&Part::Sending));
    let note = pushed.note.unwrap();
    assert!(note.contains("see the new branch"), "{note}");
    for word in ["objects", "Delta compression", "Total"] {
        assert!(!note.contains(word), "{note}");
    }
    t.someone_pushes("theirs");
    t.forgejo().progress(&report).fetch().unwrap();
    assert!(!parts().is_empty());
}

#[test]
fn a_repository_has_the_name_from_its_address() {
    let t = Test::new("sync-repo-name");
    t.remote("origin", FORGE, "forge");
    assert_eq!(t.forgejo().repo_name(), Some("thing"));
}

#[test]
fn a_clone_without_all_files_is_told_which_branch_to_pull() {
    let error = SyncError::MissingContent {
        remote: "origin".into(),
        branch: named("a$b"),
    };
    let text = error.to_string();
    assert!(
        text.ends_with("`git pull --ff-only 'origin' 'a$b'`."),
        "{text}"
    );
    let too_many = SyncError::from(SwitchError::TooManyChanges).to_string();
    assert!(!too_many.contains("switch"), "{too_many}");
}

#[test]
fn common_failures_are_put_into_plain_words() {
    let of = |message: &str| explain(classify(Some(128), message.into()));
    let offline = of("fatal: unable to access 'https://h/r/': Could not resolve host: h");
    assert!(matches!(offline, SyncError::Offline(_)), "{offline:?}");
    for message in [
        "remote: Not found.\nfatal: repository 'https://h/r/' not found",
        "fatal: unable to access 'https://h/r/': The requested URL returned error: 403",
        "fatal: '/r' does not appear to be a git repository",
        // Forgejo and GitHub, over SSH.
        "Forgejo: User: 2:u with Key: 3:k is not authorized to write to o/r.\nfatal: Could not read from remote repository.",
        "ERROR: Permission to o/r.git denied to u.\nfatal: Could not read from remote repository.",
    ] {
        let no_access = of(message);
        assert!(matches!(no_access, SyncError::NoAccess(_)), "{no_access:?}");
    }
    // Git adds this to every failure, so it says nothing.
    let any = of(
        "fatal: Could not read from remote repository.\n\nPlease make sure you have the correct access rights\nand the repository exists.",
    );
    assert!(matches!(any, SyncError::Failed(_)), "{any:?}");
    let here = of("error: cannot open '.git/x': Permission denied");
    assert!(matches!(here, SyncError::Failed(_)), "{here:?}");
    let key = of("Host key verification failed.\nfatal: Could not read from remote repository.");
    assert_eq!(key, GitError::UnknownHostKey.into());
    // What a server writes can't move the cursor or turn the text around.
    assert_eq!(
        shown("a\x1b[2K\r\n\nb\u{202e}\n"),
        "a\\u{1b}[2K\nb\\u{202e}"
    );
}

/// `topic` on the server is one commit ahead, which changes files that are
/// closed to others here.
fn behind_with_closed_files(name: &str) -> Test {
    let t = Test::on_forgejo(name);
    t.s.commit_closed_files();
    t.s.commit_changes_to_closed_files();
    t.push().unwrap();
    t.s.git(&["reset", "--quiet", "--hard", "HEAD~1"]);
    t.s.close_files();
    t
}

#[test]
fn a_pull_leaves_files_closed_to_others() {
    let t = behind_with_closed_files("sync-pull-closed");
    let Pulled::Moved { files, .. } = t.pull().unwrap() else {
        panic!("nothing new");
    };
    assert_eq!(files, Switched::default());
    t.s.assert_still_closed();
}

#[test]
fn a_pull_says_what_it_could_not_close() {
    let t = behind_with_closed_files("sync-pull-open");
    t.s.hook("post-merge", "chmod 000 private");
    let Pulled::Moved { files, .. } = t.pull().unwrap() else {
        panic!("nothing new");
    };
    let note = files.note.unwrap();
    assert!(note.contains("could not close"), "{note}");
    assert!(note.ends_with("\nprivate"), "{note}");
}
