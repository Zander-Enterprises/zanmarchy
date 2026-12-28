use super::super::test_repo::{TestRepo, script};
use super::*;
use std::fs;

fn host(name: &str) -> Host {
    Host::Named(name.into())
}

/// A repository whose `ssh` knows a few aliases and records what it is
/// asked.
fn with_ssh(name: &str) -> TestRepo {
    let mut s = TestRepo::new(name);
    let bin = s.stand_ins();
    script(
        &bin.join("ssh"),
        &format!(
            "printf '%s|' \"$@\" >> '{}'\npwd -P > '{}'\n{}",
            s.root.join("ssh-asked").display(),
            s.root.join("ssh-folder").display(),
            r#"case "$*" in
*proxied*) echo "hostname forge.example.com"; echo "proxycommand nc github.com 22" ;;
*silent*) exit 255 ;;
*hub-alias*) echo "user git"; echo "hostname GitHub.com" ;;
*) echo "hostname forge.example.com" ;;
esac"#
        ),
    );
    s
}

fn within() -> Deadline {
    Deadline::new(Duration::from_secs(60), None)
}

fn all_remotes(s: &TestRepo) -> Vec<Remote> {
    remotes(&s.git, &s.repo, &within()).unwrap()
}

fn only_remote(s: &TestRepo) -> Remote {
    let mut all = all_remotes(s);
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

fn hosts(addresses: &[Address]) -> Vec<Host> {
    addresses.iter().map(|a| a.host.clone()).collect()
}

/// Whether `address` can't be followed for a reason that holds `why`.
fn is_unclear(address: &Address, why: &str) -> bool {
    matches!(address.host, Host::Unidentified(text) if text.contains(why))
}

#[test]
fn plain_addresses_name_their_host() {
    for url in [
        "https://GitHub.com/o/r.git",
        "https://git@github.com:443/o/r",
        "git@github.com:o/r.git",
        "github.com:o/r.git",
        "ssh://git@github.com:22/o/r.git",
        "git+ssh://github.com/o/r.git",
        "https://github.com./o/r",
    ] {
        assert_eq!(literal_host(url), host("github.com"), "{url}");
    }
    assert_eq!(literal_host("/srv/r.git"), Host::Local);
    assert_eq!(literal_host("file:///srv/r.git"), Host::Local);
}

#[test]
fn a_password_in_a_push_address_is_kept_for_git_but_never_shown() {
    let s = with_ssh("hosts-password");
    let url = "https://me:hunter2@example.com/o/r.git";
    s.config(&format!("[remote \"origin\"]\n\turl = {url}\n"));
    let remote = only_remote(&s);
    assert_eq!(remote.push_urls.0, [url]);
    assert!(!format!("{remote:?}").contains("hunter2"));
}

/// Each of these is read one way by a simple parser and another by Git,
/// ssh or curl, or can't be followed at all.
#[test]
fn an_address_that_can_be_read_two_ways_is_not_identified() {
    for url in [
        "ssh://github.com%2Fx@forge.example.com/o/r",
        // Split so tests/privacy-check doesn't read a made-up address as an email.
        concat!("ssh://forge.example.com?x", "@github.com/o/r"),
        concat!("ssh://forge.example.com#x", "@github.com/o/r"),
        "https://forge.example.com\\@github.com/o/r",
        "ssh://github%2ecom/o/r",
        "https://a@git@github.com/o/r",
        "[git@github.com:22]:o/r",
        "ssh://[::1]/o/r",
        "ssh://-oProxyCommand=x/o/r",
        "-oProxyCommand=x:o/r",
        "SSH://github.com/o/r",
        "ext::sh -c x",
        "https::https://github.com/o/r",
        "git://github.com/o/r",
        "foo://github.com/o/r",
        "https://github.com:x/o/r",
        "https:///o/r",
        "a/b:c",
        "DISABLED",
        "../r",
        "",
    ] {
        assert_eq!(literal_host(url), Host::Unidentified(UNREADABLE), "{url}");
    }
}

#[test]
fn only_githubs_own_names_are_github() {
    for name in ["github.com", "ssh.github.com", "www.github.com"] {
        assert!(is_github(name), "{name}");
    }
    for name in [
        "notgithub.com",
        "github.com.example.com",
        "forge.example.com",
    ] {
        assert!(!is_github(name), "{name}");
    }
}

#[test]
fn repository_names_are_compared_without_dot_git_and_case() {
    assert_eq!(repo_name("git@host:o/Name.git").as_deref(), Some("name"));
    assert_eq!(repo_name("https://host/o/name/").as_deref(), Some("name"));
    assert_eq!(repo_name("host:name").as_deref(), Some("name"));
    assert_eq!(repo_name("https://host/o/na%6De"), None);
}

#[test]
fn an_address_gives_its_path_only_with_a_readable_server() {
    for (url, path) in [
        (
            "https://me:pass@host:8443/git/o/r.git",
            Some("/git/o/r.git"),
        ),
        ("https://host", Some("")),
        ("ssh://git@host:2222/o/r", Some("/o/r")),
        ("git@host:o/r.git", Some("o/r.git")),
        ("/srv/o/r", None),
        ("file:///srv/o/r", None),
        ("ext::sh -c x/o/r", None),
        ("https://ho%73t/o/r", None),
    ] {
        assert_eq!(path_on_server(url), path, "{url}");
    }
}

#[test]
fn an_ssh_alias_is_followed_with_gits_user_port_command_and_folder() {
    let s = with_ssh("hosts-alias");
    s.config("[remote \"origin\"]\n\turl = ssh://git@hub-alias:2222/o/r.git\n");
    let remote = only_remote(&s);
    assert_eq!(hosts(&remote.fetch), [host("github.com")]);
    assert_eq!(hosts(&remote.push), [host("github.com")]);
    let asked = fs::read_to_string(s.root.join("ssh-asked")).unwrap();
    assert_eq!(
        asked,
        "-G|-p|2222|git@hub-alias|git-upload-pack '/o/r.git'|\
         -G|-p|2222|git@hub-alias|git-receive-pack '/o/r.git'|"
    );
    let folder = fs::read_to_string(s.root.join("ssh-folder")).unwrap();
    assert_eq!(Path::new(folder.trim()), s.repo.canonicalize().unwrap());
}

#[test]
fn an_alias_ssh_cannot_explain_or_that_uses_a_proxy_command_is_not_identified() {
    let s = with_ssh("hosts-proxy");
    s.config("[remote \"a\"]\n\turl = silent:o/r\n[remote \"b\"]\n\turl = proxied:o/r\n");
    let all = all_remotes(&s);
    assert_eq!(all.len(), 2);
    for (remote, why) in all.iter().zip(["`ssh -G` could not say", "`ProxyCommand`"]) {
        assert_eq!(remote.push.len(), 1);
        assert!(is_unclear(&remote.push[0], why), "{remote:?}");
    }
}

#[test]
fn rewritten_and_extra_push_addresses_are_all_seen() {
    let s = with_ssh("hosts-rewrite");
    s.config(concat!(
        "[remote \"origin\"]\n\turl = https://forge.example.com/o/r.git\n",
        "[remote \"two\"]\n\turl = https://forge.example.com/o/r.git\n",
        "\tpushurl = https://forge.example.com/o/r.git\n",
        "\tpushurl = gh:o/r.git\n",
        "[url \"https://github.com/\"]\n",
        "\tpushInsteadOf = https://forge.example.com/\n\tinsteadOf = gh:\n",
    ));
    let all = all_remotes(&s);
    assert_eq!(hosts(&all[0].fetch), [host("forge.example.com")]);
    assert_eq!(hosts(&all[0].push), [host("github.com")]);
    // Git applies pushInsteadOf only to a remote without a pushurl.
    assert_eq!(
        hosts(&all[1].push),
        [host("forge.example.com"), host("github.com")]
    );
    // Each names the setting behind it.
    let settings = |remote: &Remote| -> Vec<String> {
        remote.push.iter().map(|a| a.setting.clone()).collect()
    };
    assert_eq!(
        settings(&all[0]),
        ["`url.https://github.com/.pushInsteadOf`"]
    );
    assert_eq!(
        settings(&all[1]),
        [
            "`remote.two.pushurl`",
            "`url.https://github.com/.insteadOf`"
        ]
    );
}

/// Git LFS applies pushInsteadOf where Git does not.
#[test]
fn lfs_uploads_follow_a_rewritten_pushurl() {
    for committed in ["", "[lfs]\n\turl = https://code.example.com/o/r\n"] {
        let s = with_ssh("hosts-lfs-rewrite");
        s.config(concat!(
            "[remote \"origin\"]\n\turl = https://forge.example.com/o/r.git\n",
            "\tpushurl = https://forge.example.com/o/r.git\n",
            "[url \"https://github.com/\"]\n",
            "\tpushInsteadOf = https://forge.example.com/\n",
        ));
        fs::write(s.repo.join(".lfsconfig"), committed).unwrap();
        let remote = only_remote(&s);
        assert_eq!(hosts(&remote.push), [host("forge.example.com")]);
        let lfs = hosts(&remote.lfs_push);
        assert!(lfs.contains(&host("github.com")), "{committed:?}: {lfs:?}");
    }
    // An empty `pushurl` takes back the one before it, so the `url` counts.
    let s = with_ssh("hosts-lfs-taken-back");
    s.config(concat!(
        "[remote \"origin\"]\n\turl = https://forge.example.com/o/r.git\n",
        "\tpushurl = https://code.example.com/o/r.git\n\tpushurl =\n",
        "[url \"https://github.com/\"]\n",
        "\tpushInsteadOf = https://forge.example.com/\n",
    ));
    let lfs = hosts(&only_remote(&s).lfs_push);
    assert!(lfs.contains(&host("github.com")), "{lfs:?}");
}

/// Git uses the first of two rules for the same prefix; Git LFS may not.
#[test]
fn lfs_uploads_count_every_rule_for_the_same_prefix() {
    for key in ["url", "pushurl"] {
        let s = with_ssh("hosts-lfs-tie");
        s.config(&format!(
            "[remote \"origin\"]\n\turl = work:o/r.git\n\t{key} = work:o/r.git\n{}",
            concat!(
                "[url \"https://forge.example.com/\"]\n\tinsteadOf = work:\n",
                "[url \"https://github.com/\"]\n\tinsteadOf = work:\n",
            )
        ));
        let remote = only_remote(&s);
        assert!(!remote.push.iter().any(Address::is_github), "{remote:?}");
        assert!(remote.lfs_push.iter().any(Address::is_github), "{key}");
    }
}

/// The usual "fetch over HTTPS, push over SSH" rule, for a `url` that no
/// push uses.
#[test]
fn a_rule_that_matches_only_the_unused_url_does_not_count() {
    let s = with_ssh("hosts-lfs-unused");
    s.config(concat!(
        "[remote \"origin\"]\n\turl = https://github.com/o/r.git\n",
        "\tpushurl = https://forge.example.com/o/r.git\n",
        "[url \"git@github.com:\"]\n\tpushInsteadOf = https://github.com/\n",
    ));
    let remote = only_remote(&s);
    assert_eq!(hosts(&remote.push), [host("forge.example.com")]);
    assert!(remote.lfs_push.is_empty(), "{remote:?}");
}

#[test]
fn an_lfsconfig_that_includes_another_file_is_not_identified() {
    for include in ["[include]", "[includeIf \"gitdir:/\"]"] {
        let s = with_ssh("hosts-lfs-include");
        let config = "[remote \"origin\"]\n\turl = https://forge.example.com/o/r.git\n";
        s.config(config);
        assert!(only_remote(&s).lfs_push.is_empty());
        let file = s.repo.join(".lfsconfig");
        fs::write(&file, format!("{include}\n\tpath = other\n")).unwrap();
        let assert_noticed = || {
            let lfs = only_remote(&s).lfs_push;
            assert_eq!(lfs.len(), 1, "{include}: {lfs:?}");
            assert!(is_unclear(&lfs[0], "another file"), "{include}: {lfs:?}");
        };
        assert_noticed();
        // Then only in the index.
        let add = Args::new("add").path(".lfsconfig");
        s.git.change(&s.repo, &add).unwrap();
        fs::remove_file(&file).unwrap();
        assert_noticed();
    }
}

#[test]
fn a_group_with_the_name_of_a_remote_is_noticed() {
    let s = with_ssh("hosts-group");
    s.config(concat!(
        "[remote \"origin\"]\n\turl = https://forge.example.com/o/r.git\n",
        "[remote \"other\"]\n\turl = https://forge.example.com/o/r.git\n",
        "[remotes]\n\torigin = other\n\tall = origin other\n",
    ));
    let groups: Vec<bool> = all_remotes(&s).iter().map(|r| r.is_group).collect();
    assert_eq!(groups, [true, false]);

    // Git puts the group's name in lower case; Rook ignores case.
    let s = with_ssh("hosts-group-case");
    s.config(concat!(
        "[remote \"Origin\"]\n\turl = https://forge.example.com/o/r.git\n",
        "[remotes]\n\torigin = other\n",
    ));
    assert!(only_remote(&s).is_group);
}

#[test]
fn lfs_uploads_are_found_wherever_they_are_set() {
    let base = "[remote \"origin\"]\n\turl = https://forge.example.com/o/r.git\n";
    let lfs = "https://github.com/o/r.git/info/lfs";
    let settings = [
        format!("[lfs]\n\turl = {lfs}\n"),
        format!("[lfs]\n\tpushurl = {lfs}\n"),
        format!("[remote \"origin\"]\n\tlfsurl = {lfs}\n"),
        format!("[remote \"origin\"]\n\tlfspushurl = {lfs}\n"),
        "[lfs]\n\turl = gh:o/r\n[url \"https://github.com/\"]\n\tinsteadOf = gh:\n".into(),
    ];
    for own in settings {
        let s = with_ssh("hosts-lfs");
        s.config(&format!("{base}{own}"));
        let found = hosts(&only_remote(&s).lfs_push);
        assert_eq!(found, [host("github.com")], "{own}");
    }
}

#[test]
fn a_committed_lfsconfig_counts_even_when_deleted_and_git_config_beats_it() {
    let s = with_ssh("hosts-lfsconfig");
    s.config("[remote \"origin\"]\n\turl = https://forge.example.com/o/r.git\n");
    let file = s.repo.join(".lfsconfig");
    fs::write(&file, "[lfs]\n\turl = https://github.com/o/r\n").unwrap();
    assert_eq!(hosts(&only_remote(&s).lfs_push), [host("github.com")]);
    s.git
        .change(&s.repo, &Args::new("add").path(".lfsconfig"))
        .unwrap();
    fs::remove_file(&file).unwrap();
    // Now only in the index.
    assert_eq!(hosts(&only_remote(&s).lfs_push), [host("github.com")]);
    s.config("[lfs]\n\turl = https://forge.example.com/o/r\n");
    assert_eq!(
        hosts(&only_remote(&s).lfs_push),
        [host("forge.example.com")]
    );
}

/// The rule's reads never fetch, so what a partial clone left out stays
/// unknown.
#[test]
fn a_partial_clone_without_the_content_of_lfsconfig_is_an_error() {
    let r = TestRepo::new("hosts-partial");
    r.write(".lfsconfig", "[lfs]\n\turl = https://github.com/o/r\n");
    r.commit_all();
    r.config("[uploadpack]\n\tallowFilter = true\n");
    let clone = Args::new("clone")
        .opt("--quiet")
        .opt("--no-checkout")
        .opt("--filter=blob:none")
        .url(format!("file://{}", r.repo.display()))
        .path("partial");
    r.git.change(&r.root, &clone).unwrap();
    let partial = r.root.join("partial");
    assert!(remotes(&r.git, &partial, &within()).is_err());
    // A change may fetch, and gets it.
    let checkout = Args::new("checkout").opt("--quiet").name("main");
    r.git.change(&partial, &checkout).unwrap();
    let all = remotes(&r.git, &partial, &within()).unwrap();
    assert!(all[0].lfs_push.iter().any(Address::is_github), "{all:?}");
}

/// As in a partial clone, which leaves objects out.
#[test]
fn a_committed_lfsconfig_git_cannot_read_is_an_error_not_an_absence() {
    for missing in ["HEAD^{tree}", "HEAD:.lfsconfig"] {
        let s = with_ssh("hosts-lfsconfig-missing");
        let file = s.repo.join(".lfsconfig");
        fs::write(&file, "[lfs]\n\turl = https://github.com/o/r\n").unwrap();
        let add = Args::new("add").path(".lfsconfig");
        s.git.change(&s.repo, &add).unwrap();
        let commit = Args::new("commit").opt_value("--message", "x");
        s.git.change(&s.repo, &commit).unwrap();
        let id = Args::new("rev-parse").opt(missing);
        let id = s.git.read(&s.repo, &id).unwrap().stdout;
        let id = String::from_utf8(id).unwrap();
        let (folder, name) = id.trim().split_at(2);
        fs::remove_file(&file).unwrap();
        fs::remove_file(s.repo.join(".git/index")).unwrap();
        let within = within();
        let look = Lookups {
            git: &s.git,
            repo: &s.repo,
            within: &within,
        };
        assert_eq!(look.committed_lfs().unwrap().len(), 1);
        let object = s.repo.join(".git/objects").join(folder).join(name);
        fs::remove_file(object).unwrap();
        assert!(look.committed_lfs().is_err(), "{missing}");
    }
}

#[test]
fn settings_that_hand_the_transfer_to_something_else_leave_it_unidentified() {
    let base = "[remote \"origin\"]\n\turl = https://forge.example.com/o/r.git\n";
    for (more, why) in [
        (
            "[http \"https://forge.example.com\"]\n\tfollowRedirects = true\n",
            "followRedirects",
        ),
        (
            "[lfs]\n\tstandaloneTransferAgent = x\n",
            "send large files anywhere",
        ),
        (
            "[lfs \"https://forge.example.com\"]\n\tstandaloneTransferAgent = x\n",
            "send large files anywhere",
        ),
    ] {
        let s = with_ssh("hosts-other");
        s.config(base);
        let unidentified = || {
            only_remote(&s)
                .push_targets()
                .any(|address| is_unclear(address, why))
        };
        assert!(!unidentified());
        s.config(more);
        assert!(unidentified(), "{more}");
    }
    // `vcs` in the owner's global config, which reads don't refuse.
    let s = with_ssh("hosts-vcs");
    s.config(base);
    s.global_config("[remote \"origin\"]\n\tvcs = other\n");
    let push = only_remote(&s).push;
    assert_eq!(push.len(), 1);
    assert!(is_unclear(&push[0], "`vcs`"), "{push:?}");
}

#[test]
fn a_remote_without_a_usable_address_is_not_identified() {
    let s = with_ssh("hosts-unusable");
    s.config(concat!(
        "[remote \"github\"]\n\turl = https://github.com/o/r.git\n",
        "\tpushurl = DISABLED\n",
        "[remote \"odd:name\"]\n\turl = https://forge.example.com/o/r\n",
    ));
    let all = all_remotes(&s);
    assert_eq!(all.len(), 2);
    for remote in all {
        let unclear = Host::Unidentified(UNREADABLE);
        assert_eq!(hosts(&remote.push), [unclear], "{remote:?}");
    }
}
