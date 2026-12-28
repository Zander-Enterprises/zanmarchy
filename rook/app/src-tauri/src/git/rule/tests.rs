//! The push rule on temporary repositories, with a stand-in `ssh` that only
//! records what would have connected, and a stand-in `forgejo-api`.

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::super::run::{Args, Cancel, Options};
use super::super::test_repo::{TestRepo, script};
use super::*;

const FORGE: &str = "ssh://git@forge.example.com:2222/o/thing.git";
const HUB: &str = "https://github.com/o/thing.git";

struct Test {
    s: TestRepo,
    rule: Rule,
    file: PathBuf,
}

fn within() -> Deadline {
    Deadline::new(Duration::from_secs(60), None)
}

impl Test {
    /// A repository in the folder `repo`, before Rook has reached Forgejo.
    /// Forgejo is up, and holds one other repository.
    fn new(name: &str) -> Test {
        let mut s = TestRepo::new(name);
        let bin = s.stand_ins();
        let root = s.root.display();
        script(
            &bin.join("ssh"),
            &format!(
                r#"case " $* " in
*" -G "*) [ -e '{root}/slow' ] && sleep 2.5 ;;
esac
if [ -e '{root}/answered' ]; then
    touch '{root}/reading'
    i=0
    while [ ! -e '{root}/go' ] && [ $i -lt 100 ]; do sleep 0.05; i=$((i + 1)); done
fi
case " $* " in
*" -G "*hidden-hub*|*" -G "*github.com*) echo "hostname github.com" ;;
*" -G "*unreadable*) exit 255 ;;
*" -G "*) echo "hostname forge.example.com" ;;
*) echo "$*" >> '{root}/connected'
    [ -e '{root}/slow' ] && sleep 60
    exit 255 ;;
esac"#
            ),
        );
        script(
            &bin.join("forgejo-api"),
            &format!(
                r#"[ -e '{root}/down' ] && {{ echo "cannot connect" >&2; exit 1; }}
[ -e '{root}/hangs' ] && {{ touch '{root}/asked'; sleep 60; }}
[ -e '{root}/hold' ] && touch '{root}/answered'
[ -e '{root}/new-config' ] && cp '{root}/new-config' '{root}/repo/.git/config'
case "$2" in
*page=1) cat '{root}/listed' ;;
*) echo '{{"data":[]}}' ;;
esac"#
            ),
        );
        let file = s.root.join("data/rook/git.json");
        let rule = Rule::open(file.clone());
        let t = Test { s, rule, file };
        t.forgejo_has(&["other"]);
        t
    }

    /// The same, after Forgejo has answered once.
    fn reached(name: &str) -> Test {
        let t = Test::new(name);
        t.refresh().unwrap();
        t
    }

    fn forgejo_has(&self, names: &[&str]) {
        let repos: Vec<String> = names
            .iter()
            .map(|n| {
                format!(
                    r#"{{"name":"{n}","ssh_url":"ssh://git@forge.example.com:2222/o/{n}.git"}}"#
                )
            })
            .collect();
        let body = format!(r#"{{"ok":true,"data":[{}]}}"#, repos.join(","));
        fs::write(self.s.root.join("listed"), body).unwrap();
    }

    fn forgejo_is_down(&self) {
        fs::write(self.s.root.join("down"), "").unwrap();
    }

    fn remote(&self, name: &str, url: &str) {
        self.s
            .config(&format!("[remote \"{name}\"]\n\turl = {url}\n"));
    }

    /// Rook closed and opened again.
    fn restart(&mut self) {
        self.rule = Rule::open(self.file.clone());
    }

    fn look(&self) -> Look {
        let (git, repo) = (&self.s.git, &self.s.repo);
        self.rule.look(git, repo, &within()).unwrap()
    }

    fn refresh(&self) -> Result<Answer, Failure> {
        self.rule.refresh(&self.s.git, &within())
    }

    /// A yes to the question as the screen would ask it now.
    fn confirm(&self) -> Result<(), No> {
        self.confirm_asked(&self.look().to_confirm.unwrap_or_default())
    }

    fn confirm_asked(&self, asked: &str) -> Result<(), No> {
        let (git, repo) = (&self.s.git, &self.s.repo);
        self.rule.confirm_github_only(git, repo, asked, &within())
    }

    fn kind(&self) -> HostKind {
        self.look().kind
    }

    /// What a look says about a push from each side is what the check says.
    fn assert_look_agrees(&self, case: &str, sides: &[Side]) {
        let look = self.look();
        for &side in sides {
            let shown = match side {
                Side::Forgejo => &look.forgejo,
                Side::GitHub => &look.github,
            };
            let remote = shown.remote.as_deref().expect(case);
            let checked = self.check(Write::Push { side, remote });
            assert_eq!(shown.push, checked, "{case}");
        }
    }

    /// The side that uses this remote, by its first `url` in the settings.
    fn side_of(&self, remote: &str) -> Side {
        let config = fs::read_to_string(self.s.repo.join(".git/config")).unwrap();
        let start = format!("[remote \"{remote}\"]\n\turl = ");
        let rest = config.split(&start).nth(1).unwrap_or_default();
        let url = rest.lines().next().unwrap_or_default();
        // The stand-in `ssh` leads `hidden-hub` to GitHub.
        if url.contains("github.com") || url.contains("hidden-hub") {
            Side::GitHub
        } else {
            Side::Forgejo
        }
    }

    fn check(&self, write: Write<'_>) -> Result<(), No> {
        let (git, repo) = (&self.s.git, &self.s.repo);
        self.rule.check(git, repo, write, &within())
    }

    fn may_push(&self, remote: &str) -> Result<(), No> {
        let side = self.side_of(remote);
        self.check(Write::Push { side, remote })
    }

    /// Runs a real `git push` through the runner.
    fn push(&self, remote: &str) -> GitError {
        self.push_with(remote, Duration::from_secs(60), None)
    }

    fn push_with(&self, remote: &str, time_limit: Duration, cancel: Option<Cancel>) -> GitError {
        let options = Options {
            push_rule: Some((&self.rule, self.side_of(remote))),
            time_limit,
            cancel,
            ..Options::default()
        };
        let args = Args::push_to(remote).same_branch("main");
        let kind = super::super::run::Kind::Change;
        self.s
            .git
            .run(&self.s.repo, kind, &args, options)
            .unwrap_err()
    }

    fn commit(&self) {
        let args = Args::new("commit")
            .opt("--allow-empty")
            .opt_value("--message", "x");
        self.s.git.change(&self.s.repo, &args).unwrap();
    }

    fn connected(&self) -> Option<String> {
        fs::read_to_string(self.s.root.join("connected")).ok()
    }

    /// The push is refused by the rule, and nothing connected anywhere.
    fn assert_refused(&self, remote: &str) -> No {
        let error = self.push(remote);
        let GitError::PushRefused(no) = error else {
            panic!("{remote}: {error:?}");
        };
        assert_eq!(self.connected(), None, "{remote}");
        assert!(!no.to_string().is_empty());
        no
    }
}

#[test]
fn a_push_to_forgejo_runs_and_reaches_only_forgejo() {
    let t = Test::reached("rule-push");
    t.commit();
    t.remote("origin", FORGE);
    t.may_push("origin").unwrap();
    // The stand-in ssh ends the connection, so Git fails after connecting.
    let error = t.push("origin");
    assert!(matches!(error, GitError::Failed { .. }), "{error:?}");
    let connected = t.connected().unwrap();
    assert_eq!(connected.lines().count(), 1, "{connected}");
    assert!(connected.contains("git@forge.example.com git-receive-pack"));
}

/// Forgejo on loopback answers with a redirect to another server.
#[test]
fn a_push_does_not_follow_a_redirect_and_an_override_is_refused() {
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    elsewhere.set_nonblocking(true).unwrap();
    let forge = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = forge.local_addr().unwrap().port();
    let reply = format!(
        "HTTP/1.1 302 Found\r\nLocation: http://{}/o/thing.git/info/refs?service=git-receive-pack\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        elsewhere.local_addr().unwrap()
    );
    let (asked, was_asked) = mpsc::channel();
    std::thread::spawn(move || {
        for mut stream in forge.incoming().flatten().take(5) {
            let _ = asked.send(());
            let _ = stream.read(&mut [0u8; 4096]);
            let _ = stream.write_all(reply.as_bytes());
        }
    });

    let t = Test::new("rule-redirect");
    t.commit();
    let base = format!("http://127.0.0.1:{port}");
    let listed = format!(r#"{{"data":[{{"name":"thing","clone_url":"{base}/o/thing.git"}}]}}"#);
    fs::write(t.s.root.join("listed"), listed).unwrap();
    t.refresh().unwrap();
    t.remote("origin", &format!("{base}/o/thing.git"));
    let error = t.push("origin");
    assert!(matches!(error, GitError::Failed { .. }), "{error:?}");
    assert!(
        was_asked.try_recv().is_ok(),
        "the push never reached Forgejo"
    );
    assert!(
        elsewhere.accept().is_err(),
        "the push followed the redirect"
    );

    while was_asked.try_recv().is_ok() {}
    t.s.config(&format!("[http \"{base}\"]\n\tfollowRedirects = true\n"));
    let no = t.assert_refused("origin");
    assert!(matches!(no, No::Unidentified { .. }), "{no:?}");
    assert!(was_asked.try_recv().is_err(), "a refused push connected");
    assert!(elsewhere.accept().is_err());
}

/// The clone every PC should have: `github` can't be pushed to.
#[test]
fn a_correct_clone_is_forgejo_first_and_its_github_side_is_read_only() {
    let t = Test::reached("rule-correct");
    t.remote("origin", FORGE);
    t.s.config(&format!(
        "[remote \"github\"]\n\turl = {HUB}\n\tpushurl = DISABLED\n"
    ));
    let look = t.look();
    assert_eq!(look.kind, HostKind::ForgejoFirst);
    assert_eq!(look.github.remote.as_deref(), Some("github"));
    assert_eq!(look.origin_warning, None);
    t.may_push("origin").unwrap();
    let refused = No::ForgejoFirst {
        by_name: false,
        needs_conversion: false,
    };
    assert_eq!(t.assert_refused("github"), refused);
    t.check(Write::PullRequest(Side::Forgejo)).unwrap();
    assert_eq!(
        t.check(Write::PullRequest(Side::GitHub)).unwrap_err(),
        refused
    );
    assert_eq!(
        t.assert_refused("missing"),
        No::NoSuchRemote("missing".into())
    );
}

/// Each remote leads to Forgejo for fetches, and to GitHub for a push. The
/// refusal names the setting at fault. Converting the clone would not help.
#[test]
fn a_push_that_would_reach_github_is_refused_however_it_is_hidden() {
    let forge = "ssh://git@forge.example.com:2222/";
    let lfs = "https://github.com/o/thing.git/info/lfs";
    let cases = [
        ("pushurl", format!("\tpushurl = {HUB}\n"), ".pushurl`"),
        (
            "ssh-alias",
            "\tpushurl = git@hidden-hub:o/thing.git\n".into(),
            "`remote.origin.pushurl`",
        ),
        (
            "ssh-port-443",
            "\tpushurl = ssh://ssh.github.com:443/o/thing.git\n".into(),
            "`remote.origin.pushurl`",
        ),
        (
            "one-of-several",
            format!("\tpushurl = {FORGE}\n\tpushurl = {HUB}\n"),
            "`remote.origin.pushurl`",
        ),
        (
            "push-instead-of",
            format!("[url \"https://github.com/\"]\n\tpushInsteadOf = {forge}\n"),
            "`url.https://github.com/.pushInsteadOf`",
        ),
        (
            "instead-of",
            "\tpushurl = work:o/thing.git\n[url \"git@github.com:\"]\n\tinsteadOf = work:\n".into(),
            concat!("`url.git", "@github.com:.insteadOf`"),
        ),
        (
            "second-url",
            format!("\turl = {HUB}\n"),
            "`remote.origin.url`",
        ),
        ("lfs", format!("[lfs]\n\turl = {lfs}\n"), "`lfs.url`"),
        (
            "lfs-of-remote",
            format!("\tlfspushurl = {lfs}\n"),
            "`remote.origin.lfspushurl`",
        ),
        // Git pushes to the `pushurl` as it is; Git LFS rewrites it.
        (
            "lfs-rewritten",
            format!(
                "\tpushurl = {FORGE}\n[url \"https://github.com/\"]\n\tpushInsteadOf = {forge}\n"
            ),
            "`url.https://github.com/.pushInsteadOf`",
        ),
    ];
    for (name, more, setting) in cases {
        // What the remote is called makes no difference.
        let remotes: &[&str] = match name {
            "pushurl" => &["origin", "forgejo", "x"],
            _ => &["origin"],
        };
        for &remote in remotes {
            let t = Test::reached(&format!("rule-hidden-{name}"));
            t.commit();
            t.s.config(&format!("[remote \"{remote}\"]\n\turl = {FORGE}\n{more}"));
            let look = t.look();
            assert_eq!(look.kind, HostKind::ForgejoFirst, "{name}");
            let warning = look.origin_warning.unwrap_or_default();
            assert!(!warning.contains(CONVERT), "{name}: {warning}");
            let no = t.assert_refused(remote);
            let No::LeadsToGitHub { address, .. } = &no else {
                panic!("{name}: {no:?}");
            };
            assert_eq!(address.lfs, name.starts_with("lfs"), "{name}");
            let text = no.to_string();
            assert!(text.contains(setting), "{name}: {text}");
            let remove = if setting.starts_with("`url.") {
                "remove that setting ("
            } else {
                "remove it from that setting ("
            };
            assert!(text.contains(remove), "{name}: {text}");
            let about_lfs = text.contains("even if the repository has no large files");
            assert_eq!(about_lfs, address.lfs, "{name}: {text}");
            assert!(!text.contains("git remote rename"), "{name}: {text}");
        }
    }
}

/// Git takes the name of a push for a group before it looks for a remote.
#[test]
fn a_push_to_a_name_that_is_also_a_group_is_refused() {
    let t = Test::reached("rule-group");
    t.commit();
    t.remote("origin", FORGE);
    t.remote("github", HUB);
    t.may_push("origin").unwrap();
    t.s.config("[remotes]\n\torigin = github\n\tall = origin\n");
    let no = t.assert_refused("origin");
    assert_eq!(no, No::Group("origin".into()));
    assert!(no.to_string().contains("`remotes.origin`"), "{no}");
    let no = t.assert_refused("all");
    assert_eq!(no, No::NoSuchRemote("all".into()));
}

/// Forgejo by name, by its fetches from GitHub, and with a `github` remote
/// already there.
#[test]
fn only_a_clone_that_fetches_from_github_is_told_to_convert() {
    let t = Test::reached("rule-convert");
    t.remote("origin", HUB);
    t.remote("forgejo", FORGE);
    t.remote("github", HUB);
    assert_eq!(t.look().origin_warning.as_deref(), Some(CONVERT));
    for remote in ["origin", "github"] {
        let no = t.assert_refused(remote);
        assert!(matches!(no, No::ForgejoFirst { .. }), "{remote}: {no:?}");
        // The warning has the steps, so this side doesn't repeat them.
        assert!(!no.to_string().contains(CONVERT), "{remote}: {no}");
        let side = Side::Forgejo;
        let no = t.check(Write::Push { side, remote }).unwrap_err();
        let text = no.to_string();
        for step in [
            "git remote rename origin github",
            "git remote set-url --push github DISABLED",
            "If it already has a `github` remote",
            "git remote set-url origin",
        ] {
            assert!(text.contains(step), "{remote}: {text}");
        }
    }
    t.may_push("forgejo").unwrap();
}

#[test]
fn a_committed_lfsconfig_on_github_stops_the_push() {
    let t = Test::reached("rule-lfsconfig");
    t.remote("origin", FORGE);
    let text = "[lfs]\n\turl = https://github.com/o/thing.git/info/lfs\n";
    fs::write(t.s.repo.join(".lfsconfig"), text).unwrap();
    let no = t.assert_refused("origin");
    assert!(matches!(no, No::LeadsToGitHub { .. }), "{no:?}");
    let text = no.to_string();
    assert!(
        text.contains("`lfs.url` in `.lfsconfig`: remove it from `.lfsconfig` and commit that."),
        "{text}"
    );
    // Its list of settings leaves that file out.
    assert!(!text.contains("git config"), "{text}");

    fs::write(t.s.repo.join(".lfsconfig"), "[include]\n\tpath = other\n").unwrap();
    let no = t.assert_refused("origin");
    assert!(matches!(no, No::Unidentified { .. }), "{no:?}");
    let text = no.to_string();
    assert!(text.contains("it takes in another file"), "{text}");
}

#[test]
fn a_push_address_that_cannot_be_followed_or_is_elsewhere_is_refused() {
    let t = Test::reached("rule-elsewhere");
    for (name, url) in [
        ("unreadable", "unreadable:o/thing.git"),
        (
            "disguised",
            // Split so tests/privacy-check doesn't read a made-up address as an email.
            concat!("ssh://forge.example.com%2Fx", "@github.com/o/thing"),
        ),
        ("helper", "ext::sh -c x"),
    ] {
        t.s.config(&format!(
            "[remote \"{name}\"]\n\turl = {FORGE}\n\tpushurl = {url}\n"
        ));
        let no = t.assert_refused(name);
        assert!(matches!(no, No::Unidentified { .. }), "{name}: {no:?}");
    }
    for (name, url) in [
        ("third", "https://code.example.com/o/thing.git"),
        ("folder", "/srv/thing.git"),
    ] {
        t.s.config(&format!(
            "[remote \"{name}\"]\n\turl = {FORGE}\n\tpushurl = {url}\n"
        ));
        let no = t.assert_refused(name);
        assert!(matches!(no, No::WrongHost { .. }), "{name}: {no:?}");
        let text = no.to_string();
        assert!(text.contains("use the address Forgejo shows"), "{text}");
    }

    // The remote's own address is right here, so another setting must go.
    let refusal = |t: &Test| {
        let no = t.assert_refused("origin");
        assert!(matches!(no, No::WrongHost { .. }), "{no:?}");
        let text = no.to_string();
        assert!(!text.contains("use the address Forgejo shows"), "{text}");
        text
    };
    let t = Test::reached("rule-elsewhere-lfs");
    t.remote("origin", FORGE);
    let lfs = "[lfs]\n\turl = https://code.example.com/o/thing.git/info/lfs\n";
    fs::write(t.s.repo.join(".lfsconfig"), lfs).unwrap();
    let text = refusal(&t);
    let expected = "remove it from `.lfsconfig` and commit that.";
    assert!(text.contains(expected), "{text}");

    let t = Test::reached("rule-elsewhere-rewritten");
    t.remote("origin", FORGE);
    t.s.config(concat!(
        "[url \"https://code.example.com/\"]\n",
        "\tpushInsteadOf = ssh://git@forge.example.com:2222/\n",
    ));
    let text = refusal(&t);
    assert!(text.contains("remove that setting ("), "{text}");
}

/// A check asks Forgejo itself when Rook has never reached it.
#[test]
fn before_the_first_answer_every_push_is_refused_and_after_it_none_needs_a_restart() {
    let t = Test::new("rule-never");
    t.forgejo_is_down();
    t.remote("origin", FORGE);
    t.remote("github", HUB);
    assert_eq!(t.kind(), HostKind::Unknown(Why::NeverReached));
    for remote in ["origin", "github"] {
        let no = t.assert_refused(remote);
        assert_eq!(no, No::Unknown(Why::NeverReached));
        assert!(no.to_string().contains("has not reached Forgejo yet"));
    }
    fs::remove_file(t.s.root.join("down")).unwrap();
    t.may_push("origin").unwrap();
    let no = t.assert_refused("github");
    assert!(matches!(no, No::ForgejoFirst { .. }), "{no:?}");
}

/// Stop and the push's own time limit also end the question to Forgejo.
#[test]
fn a_push_can_be_stopped_while_forgejo_hangs() {
    let t = Test::reached("rule-hangs");
    t.remote("origin", HUB);
    fs::write(t.s.root.join("hangs"), "").unwrap();
    let started = Instant::now();

    let cancel = Cancel::new();
    let (asked, stop) = (t.s.root.join("asked"), cancel.clone());
    let stopper = std::thread::spawn(move || {
        while !asked.exists() && started.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.cancel();
    });
    let error = t.push_with("origin", Duration::from_secs(50), Some(cancel));
    stopper.join().unwrap();
    assert_eq!(error, GitError::Cancelled);

    let error = t.push_with("origin", Duration::from_secs(2), None);
    assert!(matches!(error, GitError::PushRefused(_)), "{error:?}");
    assert!(started.elapsed() < Duration::from_secs(40));
    assert_eq!(t.connected(), None);
}

/// The check asks the stand-in `ssh` twice, 2.5 seconds each, and the push then
/// hangs. With a limit of its own the push would take 15 seconds in all.
#[test]
fn a_push_gets_only_the_time_its_check_left() {
    let t = Test::reached("rule-slow");
    t.commit();
    t.remote("origin", FORGE);
    fs::write(t.s.root.join("slow"), "").unwrap();
    let started = Instant::now();
    let error = t.push_with("origin", Duration::from_secs(10), None);
    let took = started.elapsed();
    assert_eq!(error, GitError::TimedOut);
    assert!(t.connected().is_some(), "the push never started");
    assert!(took < Duration::from_secs(13), "{took:?}");
}

/// Another caller asked earlier, and its answer arrives after this check's own.
#[test]
fn a_check_goes_by_its_own_answer_not_an_older_one() {
    let t = Test::reached("rule-older");
    // An SSH address, so that the check's second look at the remotes runs the
    // stand-in `ssh`, which waits for `go`.
    t.remote("origin", "git@hidden-hub:o/thing.git");
    t.confirm().unwrap();
    t.may_push("origin").unwrap();
    let older = t.rule.answer().clone();
    assert!(older.is_ok());
    t.forgejo_has(&["thing"]);
    fs::write(t.s.root.join("hold"), "").unwrap();
    let reading = t.s.root.join("reading");
    let checked = std::thread::scope(|scope| {
        let check = scope.spawn(|| t.may_push("origin"));
        let started = Instant::now();
        while !reading.exists() && started.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        *t.rule.answer() = older;
        fs::write(t.s.root.join("go"), "").unwrap();
        check.join().unwrap()
    });
    assert!(reading.exists(), "the check never read the remotes again");
    let no = checked.unwrap_err();
    assert!(matches!(no, No::ForgejoFirst { .. }), "{no:?}");
}

#[test]
fn settings_that_change_while_forgejo_answers_are_seen() {
    let t = Test::reached("rule-meanwhile");
    t.remote("origin", HUB);
    t.confirm().unwrap();
    t.may_push("origin").unwrap();
    let config = fs::read_to_string(t.s.repo.join(".git/config")).unwrap();
    let config = config.replace("o/thing", "o/another");
    fs::write(t.s.root.join("new-config"), config).unwrap();
    assert_eq!(t.may_push("origin").unwrap_err(), No::NotConfirmed);
}

#[test]
fn while_forgejo_is_down_a_known_remote_stays_and_nothing_becomes_github_only() {
    let mut t = Test::reached("rule-down");
    t.remote("github", HUB);
    assert_eq!(t.kind(), HostKind::GitHubOnly);
    t.confirm().unwrap();
    t.may_push("github").unwrap();
    t.forgejo_is_down();
    // Even with the owner's confirmation, and an answer from before.
    let no = t.assert_refused("github");
    assert!(matches!(no, No::Unknown(Why::NoAnswer(_))), "{no:?}");
    assert!(t.refresh().is_err());
    assert!(matches!(t.kind(), HostKind::Unknown(Why::NoAnswer(_))));

    t.restart();
    assert!(matches!(t.kind(), HostKind::Unknown(Why::NoAnswer(_))));
    t.remote("origin", FORGE);
    assert_eq!(t.kind(), HostKind::ForgejoFirst);
    t.may_push("origin").unwrap();
    assert!(t.may_push("github").is_err());
}

#[test]
fn a_stop_by_the_owner_keeps_what_forgejo_said_before() {
    let stop = |t: &Test| {
        fs::write(t.s.root.join("hangs"), "").unwrap();
        let cancel = Cancel::new();
        cancel.cancel();
        let within = Deadline::new(Duration::from_secs(60), Some(cancel));
        let failure = t.rule.refresh(&t.s.git, &within).unwrap_err();
        assert_eq!(failure.kind, Trouble::Stopped);
        failure
    };
    let t = Test::reached("rule-stopped");
    t.remote("origin", HUB);
    stop(&t);
    assert_eq!(t.rule.forgejo(), (true, None));
    assert_eq!(t.kind(), HostKind::GitHubOnly);

    // Without an earlier answer, the page has to say why there is none.
    let t = Test::new("rule-stopped-first");
    let stopped = stop(&t);
    assert_eq!(t.rule.forgejo(), (false, Some(stopped)));

    let t = Test::new("rule-stopped-down");
    t.forgejo_is_down();
    let failure = t.refresh().unwrap_err();
    fs::remove_file(t.s.root.join("down")).unwrap();
    stop(&t);
    assert_eq!(t.rule.forgejo(), (false, Some(failure)));
}

#[test]
fn a_repository_forgejo_has_by_name_is_forgejo_first() {
    let t = Test::reached("rule-name");
    t.remote("origin", HUB);
    assert_eq!(t.kind(), HostKind::GitHubOnly);
    // By the remote's name, in any case; then by the folder's.
    for names in [["Thing"], ["repo"]] {
        t.forgejo_has(&names);
        t.refresh().unwrap();
        let look = t.look();
        assert_eq!(look.kind, HostKind::ForgejoFirst);
        assert_eq!(look.github.remote.as_deref(), Some("origin"));
        let no = t.assert_refused("origin");
        let text = no.to_string();
        for part in [
            "the name of this folder or of the repository in a remote's address",
            "rename what has its name: this folder, or the repository on its host and then the address in its remote.",
        ] {
            assert!(text.contains(part), "{text}");
        }
        assert!(text.contains(CONVERT), "{text}");
    }
}

#[test]
fn a_chats_worktree_goes_by_its_projects_name_and_not_its_own() {
    let mut t = Test::reached("rule-worktree");
    t.remote("origin", HUB);
    t.s.write("a.txt", "a\n");
    t.s.commit_all();
    let worktree = t.s.root.join(".rook-worktrees/repo/fix-bar");
    let add = Args::new("worktree").opt("add").opt("--quiet");
    t.s.git.change(&t.s.repo, &add.path(&worktree)).unwrap();
    t.s.repo = worktree;
    for (name, kind) in [
        ("fix-bar", HostKind::GitHubOnly),
        ("repo", HostKind::ForgejoFirst),
    ] {
        t.forgejo_has(&[name]);
        t.refresh().unwrap();
        assert_eq!(t.kind(), kind, "{name}");
    }
    // A push to GitHub is refused, and no yes of the owner's opens the way.
    let side = Side::GitHub;
    let push = || {
        t.check(Write::Push {
            side,
            remote: "origin",
        })
    };
    assert_ne!(push().unwrap_err(), No::NotConfirmed);
    t.confirm().unwrap_err();
    assert_ne!(push().unwrap_err(), No::NotConfirmed);
}

#[test]
fn github_only_needs_one_confirmation_which_lapses() {
    let mut t = Test::reached("rule-confirm");
    t.remote("origin", HUB);
    assert_eq!(t.assert_refused("origin"), No::NotConfirmed);
    let pull = Write::PullRequest(Side::GitHub);
    assert_eq!(t.check(pull).unwrap_err(), No::NotConfirmed);
    t.confirm().unwrap();
    t.restart();
    t.may_push("origin").unwrap();
    t.check(pull).unwrap();
    let (side, remote) = (Side::Forgejo, "origin");
    for write in [Write::PullRequest(side), Write::Push { side, remote }] {
        assert_eq!(t.check(write).unwrap_err(), No::NotOnForgejo);
    }

    // Forgejo gets one of that name: noticed at the push itself, and the
    // confirmation stays gone when Forgejo's copy goes again.
    t.forgejo_has(&["thing"]);
    let no = t.assert_refused("origin");
    assert!(matches!(no, No::ForgejoFirst { .. }), "{no:?}");
    t.forgejo_has(&["other"]);
    assert_eq!(t.assert_refused("origin"), No::NotConfirmed);
    t.restart();
    assert_eq!(t.assert_refused("origin"), No::NotConfirmed);
}

#[test]
fn a_confirmation_is_for_the_address_it_was_given_for() {
    let t = Test::reached("rule-confirm-address");
    t.remote("origin", HUB);
    let old = t.look().to_confirm.unwrap();
    t.confirm().unwrap();
    t.may_push("origin").unwrap();
    let is_confirmed = || t.rule.is_confirmed(&t.s.git, &t.s.repo, &within());
    assert_eq!(is_confirmed(), Ok(true));
    let config = t.s.repo.join(".git/config");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, text.replace("o/thing", "o/another")).unwrap();
    assert_eq!(is_confirmed(), Ok(false));
    assert_eq!(t.assert_refused("origin"), No::NotConfirmed);
    // A question that was still open about the old address.
    assert_eq!(t.confirm_asked(&old).unwrap_err(), No::ConfirmedAnother);
    assert_eq!(t.assert_refused("origin"), No::NotConfirmed);
}

#[test]
fn only_a_github_only_repository_can_be_confirmed() {
    let t = Test::reached("rule-confirm-refused");
    let confirm = || t.confirm();
    assert_eq!(confirm().unwrap_err(), No::Neither);
    t.remote("origin", FORGE);
    t.remote("github", HUB);
    let no = confirm().unwrap_err();
    assert!(matches!(no, No::ForgejoFirst { .. }), "{no:?}");
    assert!(t.rule.store.now().github_only.is_empty());
}

#[test]
fn a_confirmation_that_cannot_be_saved_does_not_count() {
    let t = Test::reached("rule-confirm-unsaved");
    t.remote("origin", HUB);
    // A folder where the file should be: it can't be replaced.
    fs::remove_file(&t.file).unwrap();
    fs::create_dir(&t.file).unwrap();
    let no = t.confirm().unwrap_err();
    assert!(matches!(no, No::NotSaved(_)), "{no:?}");
    assert_eq!(t.assert_refused("origin"), No::NotConfirmed);
}

#[test]
fn github_only_pushes_to_github_alone() {
    let t = Test::reached("rule-github-extra");
    t.s.config(&format!(
        "[remote \"origin\"]\n\turl = {HUB}\n\tpushurl = {HUB}\n\tpushurl = https://code.example.com/o/thing\n"
    ));
    t.remote("mine", HUB);
    t.confirm().unwrap();
    let no = t.assert_refused("origin");
    assert!(matches!(no, No::WrongHost { .. }), "{no:?}");
    let text = no.to_string();
    let expected = "`remote.origin.pushurl`, which is not GitHub: remove it from that setting (";
    assert!(text.contains(expected), "{text}");
    let no = t.assert_refused("mine");
    assert!(matches!(no, No::NotTheGitHubRemote { .. }), "{no:?}");
}

#[test]
fn a_remote_that_cannot_be_identified_makes_a_github_clone_unknown() {
    let t = Test::reached("rule-unidentified");
    t.remote("github", HUB);
    t.remote("other", "unreadable:o/thing.git");
    let HostKind::Unknown(why) = t.kind() else {
        panic!("{:?}", t.kind());
    };
    let Why::Unidentified { remote, address } = &why else {
        panic!("{why:?}");
    };
    assert_eq!(remote, "other");
    assert!(matches!(address.host, Host::Unidentified(_)), "{address:?}");
    let text = why.to_string();
    assert!(text.contains("`ssh -G` could not say"), "{text}");
    assert_eq!(t.assert_refused("github"), No::Unknown(why));
}

#[test]
fn a_repository_on_neither_host_is_not_pushed() {
    let t = Test::reached("rule-neither");
    assert_eq!(t.kind(), HostKind::Neither);
    t.remote("backup", "/srv/thing.git");
    assert_eq!(t.kind(), HostKind::Neither);
    t.remote("third", "https://code.example.com/o/thing.git");
    assert_eq!(t.kind(), HostKind::Neither);
    for remote in ["backup", "third"] {
        let no = t.assert_refused(remote);
        assert_eq!(no, No::Neither);
        assert!(no.to_string().contains("neither Forgejo nor GitHub"));
    }
}

#[test]
fn the_github_remote_is_github_then_origin_and_never_upstream() {
    let chosen = |remotes: &[(&str, &str)]| {
        let t = Test::reached("rule-choose");
        for (name, url) in remotes {
            t.remote(name, url);
        }
        t.look().github.remote
    };
    assert_eq!(
        chosen(&[("origin", HUB), ("github", HUB)]).as_deref(),
        Some("github")
    );
    assert_eq!(chosen(&[("origin", HUB)]).as_deref(), Some("origin"));
    assert_eq!(chosen(&[("origin", FORGE), ("upstream", HUB)]), None);
    assert_eq!(chosen(&[]), None);

    // Git fetches from the first `url` only, but pushes to both.
    let t = Test::reached("rule-second-url");
    t.remote("github", HUB);
    t.s.config("\turl = https://code.example.com/o/thing.git\n");
    assert_eq!(t.look().github.remote.as_deref(), Some("github"));
    t.confirm().unwrap();
    let no = t.assert_refused("github");
    assert!(matches!(no, No::WrongHost { .. }), "{no:?}");

    let t = Test::reached("rule-upstream");
    t.remote("upstream", HUB);
    assert_eq!(t.kind(), HostKind::GitHubOnly);
    let no = t.assert_refused("upstream");
    assert_eq!(no, No::NoGitHubRemote);
    assert_eq!(no.to_string(), "This copy has no GitHub remote.");
}

fn outlook(remote: Option<&str>, push: Result<(), No>) -> Outlook {
    Outlook {
        remote: remote.map(String::from),
        push,
    }
}

#[test]
fn a_look_shows_what_each_side_can_do_and_agrees_with_the_check() {
    let t = Test::reached("rule-look");
    let look = t.look();
    assert!(!look.on_third_host);
    assert_eq!(look.forgejo, outlook(None, Err(No::Neither)));
    assert_eq!(look.github, outlook(None, Err(No::Neither)));
    t.remote("backup", "/srv/thing.git");
    assert!(!t.look().on_third_host);

    t.remote("origin", FORGE);
    let look = t.look();
    assert_eq!(look.forgejo, outlook(Some("origin"), Ok(())));
    assert_eq!(look.github, outlook(None, Err(No::NoGitHubRemote)));
    assert_eq!(look.origin_warning, None);

    // Its push address would even be allowed, but it is Forgejo's.
    t.s.config(&format!(
        "[remote \"github\"]\n\turl = {HUB}\n\tpushurl = {FORGE}\n"
    ));
    let read_only = No::ForgejoFirst {
        by_name: false,
        needs_conversion: false,
    };
    let look = t.look();
    assert_eq!(look.forgejo, outlook(Some("origin"), Ok(())));
    assert_eq!(look.github, outlook(Some("github"), Err(read_only)));

    let t = Test::reached("rule-look-third");
    t.remote("third", "https://code.example.com/o/thing.git");
    let look = t.look();
    assert_eq!(look.kind, HostKind::Neither);
    assert!(look.on_third_host);

    let origin = |more: &str| format!("[remote \"origin\"]\n{more}");
    let elsewhere = "https://code.example.com/o/thing.git";
    for (case, side, config) in [
        ("well", Side::Forgejo, origin(&format!("\turl = {FORGE}\n"))),
        (
            "hidden",
            Side::Forgejo,
            origin(&format!("\turl = {FORGE}\n\tpushurl = {HUB}\n")),
        ),
        (
            "elsewhere",
            Side::Forgejo,
            origin(&format!("\turl = {FORGE}\n\tpushurl = {elsewhere}\n")),
        ),
        (
            "group",
            Side::Forgejo,
            origin(&format!("\turl = {FORGE}\n[remotes]\n\torigin = x\n")),
        ),
        (
            "read-only",
            Side::GitHub,
            origin(&format!("\turl = {HUB}\n\tpushurl = {FORGE}\n")),
        ),
        ("hub", Side::GitHub, origin(&format!("\turl = {HUB}\n"))),
        (
            "hub-elsewhere",
            Side::GitHub,
            origin(&format!("\turl = {HUB}\n\tpushurl = {elsewhere}\n")),
        ),
        (
            "unclear",
            Side::GitHub,
            origin(&format!(
                "\turl = {HUB}\n[remote \"x\"]\n\turl = unreadable:o/thing.git\n"
            )),
        ),
    ] {
        let t = Test::reached(&format!("rule-look-{case}"));
        t.s.config(&config);
        t.assert_look_agrees(case, &[side]);
        if case == "hub" {
            t.confirm().unwrap();
            assert_eq!(t.look().github.push, Ok(()));
            t.assert_look_agrees("confirmed", &[side]);
        }
    }
}

/// The screen would otherwise name a remote that `remote_of` does not use.
#[test]
fn a_look_names_the_remote_that_is_used() {
    let t = Test::reached("rule-look-push-only");
    t.s.config(&format!(
        "[remote \"origin\"]\n\turl = {HUB}\n\tpushurl = {FORGE}\n"
    ));
    let used = || {
        let remote = t
            .rule
            .remote_of(&t.s.git, &t.s.repo, Side::Forgejo, &within());
        remote.unwrap().map(|remote| remote.name)
    };
    let look = t.look();
    assert_eq!(look.kind, HostKind::ForgejoFirst);
    assert_eq!(look.forgejo, outlook(None, Err(No::NoForgejoRemote)));
    assert_eq!(used(), None);
    t.remote("work", FORGE);
    assert_eq!(t.look().forgejo, outlook(Some("work"), Ok(())));
    assert_eq!(used().as_deref(), Some("work"));
}

#[test]
fn an_unknown_repository_says_whether_it_has_a_github_remote() {
    let t = Test::new("rule-look-unknown");
    let never = || Err(No::Unknown(Why::NeverReached));
    let look = t.look();
    assert_eq!(look.forgejo, outlook(None, never()));
    assert_eq!(look.github, outlook(None, Err(No::NoGitHubRemote)));
    // It may lead to GitHub: Rook can't say that there is none.
    t.remote("origin", "unreadable:o/thing.git");
    assert_eq!(t.look().github, outlook(None, never()));
    t.remote("github", HUB);
    assert_eq!(t.look().github, outlook(Some("github"), never()));
}

#[test]
fn a_look_at_a_github_only_repository_says_whether_it_was_confirmed() {
    let t = Test::reached("rule-look-github");
    t.remote("origin", HUB);
    let look = t.look();
    assert_eq!(look.kind, HostKind::GitHubOnly);
    assert_eq!(look.forgejo, outlook(None, Err(No::NotOnForgejo)));
    assert_eq!(look.github, outlook(Some("origin"), Err(No::NotConfirmed)));
    t.confirm().unwrap();
    assert_eq!(t.look().github, outlook(Some("origin"), Ok(())));

    t.forgejo_is_down();
    let failure = t.refresh().unwrap_err();
    assert_eq!(t.rule.forgejo(), (true, Some(failure)));
    let look = t.look();
    assert!(matches!(look.kind, HostKind::Unknown(Why::NoAnswer(_))));
    assert!(matches!(look.github.push, Err(No::Unknown(_))));
}

#[test]
fn a_look_warns_about_an_origin_that_leads_to_github_without_its_token() {
    let t = Test::reached("rule-look-origin");
    t.forgejo_has(&["thing"]);
    t.refresh().unwrap();
    t.remote("origin", HUB);
    // Only the name ties it to Forgejo, so it may be a stranger's repository.
    let look = t.look();
    let warning = look.origin_warning.unwrap();
    let caveat = warning.find("If that is another repository, rename");
    let steps = warning.find(CONVERT);
    assert!(caveat.is_some() && caveat < steps, "{warning}");
    assert_eq!(look.forgejo, outlook(None, Err(No::NoForgejoRemote)));
    // The page shows a shared text once.
    assert_eq!(look.github.push.unwrap_err().to_string(), warning);

    let t = Test::reached("rule-look-name-push");
    t.forgejo_has(&["thing"]);
    t.refresh().unwrap();
    t.s.config(&format!(
        "[remote \"origin\"]\n\turl = https://code.example.com/o/thing\n\tpushurl = {HUB}\n"
    ));
    let warning = t.look().origin_warning.unwrap();
    assert!(
        warning.contains("If that is another repository"),
        "{warning}"
    );
    assert!(!warning.contains("git remote"), "{warning}");

    let t = Test::reached("rule-look-push");
    let secret = "s3cret";
    t.s.config(&format!(
        "[remote \"origin\"]\n\turl = {FORGE}\n\tpushurl = https://me:{secret}@github.com/o/thing\n"
    ));
    let warning = t.look().origin_warning.unwrap();
    assert!(warning.contains("github.com/o/thing"), "{warning}");
    assert!(!warning.contains(secret), "{warning}");
}

#[test]
fn a_repository_whose_remotes_cannot_be_read_is_refused() {
    let t = Test::reached("rule-unreadable");
    t.remote("origin", FORGE);
    t.s.config("[filter \"x\"]\n\tclean = x\n");
    let no = t.assert_refused("origin");
    assert!(matches!(no, No::CannotRead(_)), "{no:?}");
}
