//! A cloud chat's reads: what may hold a password or key is refused, never
//! carded, and every other read gets a card. A local chat asks about the same.

use std::os::unix::ffi::OsStringExt;

use super::*;

const BY_NAME: &str = "may hold a password";
const SECOND_NAME: &str = "has a second name";

fn judge_for(
    engine: EngineKind,
    mode: Mode,
    policy: &Policy,
    folder: &Path,
    tool: &str,
    path: &str,
) -> Verdict {
    let session = Session {
        folder: folder.to_path_buf(),
        mode,
        engine,
    };
    let call = Call::read(&TOOLS, tool, json!({ "path": path })).unwrap();
    policy.judge(&session, call)
}

/// The card a cloud chat gets, which no mode answers.
fn carded(policy: &Policy, folder: &Path, path: &str) -> Approval {
    let mut cards = Mode::ALL.into_iter().map(|mode| {
        match judge_for(EngineKind::Cloud, mode, policy, folder, "read", path) {
            Verdict::Ask(approval) => {
                assert!(!approval.by_mode() && !approval.reads_unasked(), "{path}");
                *approval
            }
            Verdict::Refuse(why) => panic!("{path}: {why}"),
        }
    });
    cards.next_back().unwrap()
}

/// Checks that a cloud chat is refused `path` in every mode, with `words`.
fn cloud_refuses(policy: &Policy, folder: &Path, tool: &str, path: &str, words: &str) {
    for mode in Mode::ALL {
        match judge_for(EngineKind::Cloud, mode, policy, folder, tool, path) {
            Verdict::Refuse(why) => assert!(why.to_string().contains(words), "{path}: {why}"),
            Verdict::Ask(_) => panic!("{tool} {path} got a card in {mode:?}"),
        }
    }
}

/// Whether a local chat that reads without asking gets a card all the same. It
/// is refused neither way.
fn local_asks(policy: &Policy, folder: &Path, tool: &str, path: &str) -> bool {
    match judge_for(
        EngineKind::Local,
        Mode::ReadInFolder,
        policy,
        folder,
        tool,
        path,
    ) {
        Verdict::Ask(approval) => !approval.by_mode(),
        Verdict::Refuse(why) => panic!("{path}: {why}"),
    }
}

#[test]
fn what_may_hold_a_password_is_refused_by_its_name_and_not_carded() {
    let s = Scratch::new("cloud-names");
    let project = s.project();
    s.repository(&project, "");
    let policy = s.policy();
    for name in [
        ".env",
        ".env.bak",
        ".ENV",
        "#.env#",
        "sub/env.local",
        "Server.PEM",
        "my old.key~",
        "id_rsa",
        "data.db",
        "Data.SQLite-wal",
        "secrets/plain.txt",
        ".git/config",
    ] {
        if name != ".git/config" {
            s.file(&project.join(name), "x");
        }
        cloud_refuses(&policy, &project, "read", name, BY_NAME);
        assert!(local_asks(&policy, &project, "read", name), "{name}");
    }
    // A folder of such a name too, since what is in it may be one.
    cloud_refuses(&policy, &project, "read", "secrets", BY_NAME);
}

#[test]
fn a_copy_of_a_sign_in_file_is_refused_like_the_file() {
    let s = Scratch::new("cloud-copies");
    let project = s.project();
    let policy = s.policy();
    for name in [
        ".netrc~",
        ".netrc.old",
        ".pgpass.orig",
        ".git-credentials.save",
        ".git-credentials.bak",
        "sub/.NETRC.backup",
        "#.netrc#",
    ] {
        s.file(&project.join(name), "x");
        cloud_refuses(&policy, &project, "read", name, BY_NAME);
        // A local chat now asks for them too.
        assert!(local_asks(&policy, &project, "read", name), "{name}");
    }
}

#[test]
fn a_list_of_passwords_is_refused_and_a_program_about_them_is_not() {
    let s = Scratch::new("cloud-passwords");
    let project = s.project();
    let policy = s.policy();
    for name in [
        "password.txt",
        "PASSWORDS.TXT",
        "my password.csv",
        "password.json",
        "Chrome Passwords.csv",
        "old-passwords.json",
        "sub/passwords.csv.bak",
        "passwords.txt~",
        "Passwords (1).csv",
        "logins.csv",
        "bitwarden_export_20260101.csv",
        "bitwarden_org_export_20260101.json",
        "lastpass_export.csv",
        "1PasswordExport.csv",
        "vault.1pux",
        "vault.1pif",
        "Dashlane export.csv",
        "nordpass.csv",
        "Proton Pass_export.csv",
        "Proton Pass_export.json",
    ] {
        s.file(&project.join(name), "x");
        cloud_refuses(&policy, &project, "read", name, BY_NAME);
        assert!(local_asks(&policy, &project, "read", name), "{name}");
    }
    for name in [
        "password.rs",
        "password_reset.py",
        "passwords.ts",
        "auth/passwords/reset.html",
        "password-policy.md",
    ] {
        s.file(&project.join(name), "x");
        carded(&policy, &project, name);
        assert!(!local_asks(&policy, &project, "read", name), "{name}");
    }
    // By the name as written and by where it leads.
    s.file(&project.join("plain.txt"), "x");
    s.link(&project.join("password.txt"), &project.join("innocent.txt"));
    s.link(
        &project.join("plain.txt"),
        &project.join("our passwords.txt"),
    );
    for name in ["innocent.txt", "our passwords.txt"] {
        cloud_refuses(&policy, &project, "read", name, BY_NAME);
        assert!(local_asks(&policy, &project, "read", name), "{name}");
    }
}

#[test]
fn a_local_search_of_a_password_list_or_a_link_to_one_asks() {
    let s = Scratch::new("local-passwords");
    let project = s.project();
    s.file(&project.join("direct/passwords.csv"), "x");
    s.file(&project.join("password.txt"), "x");
    s.file(&project.join("plain.txt"), "x");
    // Each link leads out of the folder that is searched.
    s.link(
        &project.join("password.txt"),
        &project.join("to-list/innocent.txt"),
    );
    s.link(
        &project.join("plain.txt"),
        &project.join("by-name/passwords.csv"),
    );
    s.link(&project.join("plain.txt"), &project.join("fine/a.txt"));
    let policy = s.policy();
    for folder in ["direct", "to-list", "by-name"] {
        assert!(local_asks(&policy, &project, "grep", folder), "{folder}");
    }
    assert!(!local_asks(&policy, &project, "grep", "fine"));
}

#[test]
fn a_password_list_read_along_asks() {
    let s = Scratch::new("local-passwords-brought");
    let project = s.project();
    s.file(&project.join("note.txt"), "x");
    let policy = s.policy();
    let Verdict::Ask(mut approval) = judge_for(
        EngineKind::Local,
        Mode::ReadInFolder,
        &policy,
        &project,
        "read",
        "note.txt",
    ) else {
        panic!("refused");
    };
    assert!(approval.by_mode());
    approval.brings(vec![project.join("passwords.csv")]);
    assert!(!approval.by_mode());
}

#[test]
fn every_other_read_gets_a_card_each_time() {
    let s = Scratch::new("cloud-cards");
    let project = s.project();
    for name in ["note.txt", "env.ts", "main.sql", "sub/.env"] {
        s.file(&project.join(name), "x");
    }
    let policy = s.policy();
    // Listing a folder gives its names, not what its files hold.
    for name in ["note.txt", "env.ts", "main.sql", "sub", "."] {
        let card = carded(&policy, &project, name);
        assert!(policy.approve(card).is_ok(), "{name}");
    }
    assert!(!local_asks(&policy, &project, "read", "note.txt"));
}

#[test]
fn a_link_is_judged_by_its_name_and_by_where_it_leads() {
    let s = Scratch::new("cloud-links");
    let project = s.project();
    for name in [".env", "plain.txt", "note.txt"] {
        s.file(&project.join(name), "x");
    }
    s.file(&s.home().join("outside.txt"), "x");
    s.link(&project.join(".env"), &project.join("innocent.txt"));
    s.link(&project.join("plain.txt"), &project.join(".env.local"));
    s.link(&s.home().join("outside.txt"), &project.join("away.txt"));
    s.link(&project.join("note.txt"), &project.join("fine.txt"));
    let policy = s.policy();
    for name in ["innocent.txt", ".env.local"] {
        cloud_refuses(&policy, &project, "read", name, BY_NAME);
        assert!(local_asks(&policy, &project, "read", name), "{name}");
    }
    cloud_refuses(&policy, &project, "read", "away.txt", "outside");
    cloud_refuses(&policy, &project, "read", "../x", "outside");
    carded(&policy, &project, "fine.txt");
}

#[test]
fn a_file_with_a_second_name_is_refused() {
    let s = Scratch::new("cloud-hard");
    let project = s.project();
    s.file(&project.join("note.txt"), "x");
    s.hard_link(&project.join("note.txt"), &project.join("copy.txt"));
    let policy = s.policy();
    for name in ["note.txt", "copy.txt"] {
        cloud_refuses(&policy, &project, "read", name, SECOND_NAME);
        assert!(local_asks(&policy, &project, "read", name), "{name}");
    }
}

#[test]
fn a_cloud_chat_changes_and_searches_nothing() {
    let s = Scratch::new("cloud-only-reads");
    let project = s.project();
    s.file(&project.join("note.txt"), "x");
    let policy = s.policy();
    for (tool, path) in [("write", "note.txt"), ("write", "new.txt"), ("grep", ".")] {
        cloud_refuses(&policy, &project, tool, path, "only reads");
    }
    assert!(local_asks(&policy, &project, "write", "note.txt"));
    assert!(!local_asks(&policy, &project, "grep", "."));
}

#[test]
fn the_deny_list_stays() {
    let s = Scratch::new("cloud-deny");
    let project = s.project();
    s.file(&project.join(".netrc"), "x");
    let policy = s.policy();
    cloud_refuses(&policy, &project, "read", ".netrc", "");
}

#[test]
fn a_second_name_that_comes_while_the_card_is_open_refuses_the_yes() {
    let s = Scratch::new("cloud-at-yes");
    let project = s.project();
    s.file(&project.join("a.txt"), "x");
    let policy = s.policy();
    let cloud = carded(&policy, &project, "a.txt");
    let Verdict::Ask(local) = judge_for(
        EngineKind::Local,
        Mode::AskAlways,
        &policy,
        &project,
        "read",
        "a.txt",
    ) else {
        panic!("refused");
    };
    s.hard_link(&project.join("a.txt"), &project.join("b.txt"));
    let why = policy.approve(cloud).unwrap_err().to_string();
    assert!(why.contains(SECOND_NAME), "{why}");
    assert!(policy.approve(*local).is_ok());
}

/// The card for `x.txt` of a chat with `engine`, whose engine reads `also`
/// with it.
fn with_also(
    policy: &Policy,
    project: &Path,
    engine: EngineKind,
    also: PathBuf,
) -> Result<Approval, String> {
    let verdict = judge_for(
        engine,
        Mode::AskAlways,
        policy,
        project,
        "read",
        "deep/x.txt",
    );
    let Verdict::Ask(mut approval) = verdict else {
        panic!("refused");
    };
    approval.brings(vec![also]);
    let looked = policy.refuse_brought(&approval);
    looked.map(|()| *approval).map_err(|why| why.to_string())
}

#[test]
fn what_the_engine_reads_besides_passes_the_same_rules() {
    let s = Scratch::new("cloud-brought");
    let project = s.project();
    let moved = project.join("keys");
    for name in ["deep/x.txt", "deep/AGENTS.md", "secrets/AGENTS.md", ".env"] {
        s.file(&project.join(name), "x");
    }
    s.file(&moved.join("AGENTS.md"), "x");
    s.file(&project.join("two/AGENTS.md"), "x");
    s.hard_link(&project.join("two/AGENTS.md"), &project.join("two/other"));
    s.link(&project.join(".env"), &project.join("linked/AGENTS.md"));
    s.file(&s.home().join("outside.md"), "x");
    s.link(
        &s.home().join("outside.md"),
        &project.join("away/AGENTS.md"),
    );
    s.link(&project.join("deep"), &s.home().join("back"));
    let policy = Policy::new(s.var(&[("GNUPGHOME", moved.clone().into())])).unwrap();

    let odd = project.join(OsString::from_vec(b"odd\xff".into()));
    let cases = [
        (project.join("secrets/AGENTS.md"), BY_NAME),
        (project.join("linked/AGENTS.md"), BY_NAME),
        (project.join("two/AGENTS.md"), SECOND_NAME),
        (project.join("away/AGENTS.md"), "outside"),
        // Outside by its path, so it isn't looked at.
        (project.with_file_name("AGENTS.md"), "outside"),
        // Also one that leads back in.
        (s.home().join("back/AGENTS.md"), "outside"),
        // The deny list, which no name of the file tells.
        (moved.join("AGENTS.md"), "private places"),
        (odd, "can't read"),
    ];
    for (file, words) in cases {
        let why = with_also(&policy, &project, EngineKind::Cloud, file.clone()).unwrap_err();
        assert!(why.contains(words), "{file:?}: {why}");
        assert!(with_also(&policy, &project, EngineKind::Local, file).is_ok());
    }

    let agents = project.join("deep/AGENTS.md");
    let card = with_also(&policy, &project, EngineKind::Cloud, agents.clone()).unwrap();
    assert!(policy.approve(card).is_ok());
    // And again at the yes.
    let card = with_also(&policy, &project, EngineKind::Cloud, agents.clone()).unwrap();
    s.hard_link(&agents, &project.join("deep/again"));
    let why = policy.approve(card).unwrap_err().to_string();
    assert!(why.contains(SECOND_NAME), "{why}");
}
