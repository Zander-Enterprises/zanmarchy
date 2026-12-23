//! Password files that Git settings name, above all those that only the settings
//! of a repository further down name.

use super::*;

/// Git settings that name each of `files` as a password file.
fn helpers(files: &[&Path]) -> String {
    let lines = files
        .iter()
        .map(|file| format!(" helper = store --file={}\n", file.display()));
    format!("[credential]\n{}", lines.collect::<String>())
}

/// What the refusal of a start in the project says. It has to name the settings
/// file and the password file, both escaped.
fn refusal(s: &Scratch, need: &Need, repository: &Path, file: &Path) -> String {
    let answer = prepare(&s.policy(), &s.project(), &environment(s), need);
    let why = answer.unwrap_err().to_string();
    let settings = repository.join(".git/config");
    let wanted = format!(
        "{settings:?} has a `credential.helper = store --file` setting that names {file:?}"
    );
    assert!(why.contains(&wanted), "{why}");
    assert!(!why.chars().any(char::is_control), "{why:?}");
    why
}

/// Each of two shown folders has a repository that names password files in the
/// other one.
#[test]
fn a_nested_repositorys_password_file_is_hidden_in_every_shown_folder() {
    test_wall::require();
    let s = Scratch::new("sandbox-nested-helper");
    let project = s.project();
    // Shown besides the session's folder.
    let extra = s.home().join("Documents/extra");
    let [here, behind_link] = ["keep/here", "keep/behind-link"].map(|name| project.join(name));
    let there = extra.join("there");
    for file in [&here, &behind_link, &there] {
        s.file(file, SECRET);
    }
    // One is named through a link elsewhere, and two have a second name.
    let pointer = s.home().join("Documents/pointer");
    s.link(&behind_link, &pointer);
    let here_again = extra.join("here-again");
    s.hard_link(&here, &here_again);
    let there_again = project.join("keep/there-again");
    s.hard_link(&there, &there_again);
    let notes = [project.join("keep/note.txt"), extra.join("note.txt")];
    for note in &notes {
        s.file(note, NOTE);
    }
    s.repository(&project.join("part"), &helpers(&[&there]));
    s.repository(&extra.join("part"), &helpers(&[&here, &pointer]));

    let secrets = [&here, &behind_link, &there, &here_again, &there_again];
    let tries = notes.iter().chain(secrets);
    let tries: Vec<Try<'_>> = tries.map(|path| ("read", path.as_path())).collect();
    let mut need = stand_in();
    need.read.push(extra.clone());
    for folder in [project.clone(), s.home()] {
        let answers = tried(&s, &folder, &need, &tries);
        assert_eq!(answers[..2], [text(NOTE), text(NOTE)], "{folder:?}");
        assert_eq!(answers[2..], vec![None; 5], "{folder:?}");
    }

    // Asked for by its other name, it stops the start.
    need.read.push(here_again.clone());
    let why = refusal(&s, &need, &extra.join("part"), &here);
    assert!(why.contains("private places"), "{why}");
}

#[test]
fn a_password_file_that_can_not_be_hidden_stops_the_start_and_names_its_setting() {
    let s = Scratch::new("sandbox-nested-refused");
    let repository = s.project().join("part");
    s.repository(&repository, "");
    // A name from a stranger's settings, with what would clear a terminal.
    let circle = s.home().join("Documents/circle\u{1b}[2J");
    s.link(&circle, &circle);
    let cases = [
        (circle, "symbolic links"),
        // A device, but not the null one.
        ("/dev/zero".into(), "not a file or a folder"),
        ("/usr/bin/env".into(), "every sandbox has it"),
        ("/etc".into(), "every sandbox has it"),
        ("/tmp".into(), "every sandbox has it"),
        ("/dev".into(), "every sandbox has it"),
        // It holds the session's folder.
        (s.home(), "private places"),
    ];
    for (file, reason) in cases {
        fs::write(repository.join(".git/config"), helpers(&[&file])).unwrap();
        let why = refusal(&s, &stand_in(), &repository, &file);
        assert!(why.contains(reason), "{why}");
    }
}

/// What every sandbox has can't be kept from an engine, by its name or by where
/// it leads.
#[test]
fn only_what_every_sandbox_has_can_not_be_hidden() {
    let s = Scratch::new("sandbox-nested-system");
    let note = s.project().join("note.txt");
    s.file(&note, NOTE);
    let into_system = s.home().join("Documents/into-system");
    s.link(Path::new("/usr/bin/env"), &into_system);
    let dead = s.home().join("Documents/dead");
    s.link(&s.home().join("gone"), &dead);

    // Each is in a mount, or holds one or a folder that `bwrap` makes.
    let system = ["/", "/usr", "/usr/bin/env", "/etc", "/etc/passwd"];
    let made = ["/proc", "/tmp", "/dev", "/dev/shm"];
    for path in system.into_iter().chain(made) {
        assert!(shown_to_all(Path::new(path)), "{path}");
    }
    assert!(shown_to_all(&into_system));
    // What only lies in `/tmp`, as these do, is not. Nothing is at the last two.
    for path in [note.clone(), s.home(), dead, s.home().join("missing")] {
        assert!(!shown_to_all(&path), "{path:?}");
    }
    // By the name alone, as for a file in `/etc` that is a link to elsewhere,
    // and for `/dev/pts`, which the test wall doesn't have.
    for named in ["/etc/resolv.conf", "/dev/pts"] {
        assert!(in_every_sandbox(Path::new(named), &note), "{named}");
    }
}

/// Git makes such a file at the first sign-in, so it may well not be there.
#[test]
fn a_password_file_that_is_not_there_does_not_stop_the_start() {
    test_wall::require();
    let s = Scratch::new("sandbox-nested-missing");
    let project = s.project();
    let repository = project.join("part");
    s.repository(&repository, "");
    let [missing, gone, dead] =
        ["missing", "gone", "dead"].map(|name| project.join("keep").join(name));
    s.link(&gone, &dead);
    let note = project.join("note.txt");
    s.file(&note, NOTE);
    let need = Need {
        writes: true,
        ..stand_in()
    };
    // The engine can't make the file either, for Git to keep a password in.
    for (named, made) in [(missing.clone(), missing), (dead, gone)] {
        fs::write(repository.join(".git/config"), helpers(&[&named])).unwrap();
        let tries = [("read", note.as_path()), ("make", made.as_path())];
        let answers = tried(&s, &project, &need, &tries);
        assert_eq!(answers, [text(NOTE), None], "{named:?}");
    }
}

#[test]
fn a_password_file_in_a_guarded_git_folder_stays_unreadable() {
    test_wall::require();
    let s = Scratch::new("sandbox-nested-guarded");
    let project = s.project();
    let git = project.join("part/.git");
    let kept = git.join("kept");
    let settings = helpers(&[&kept]);
    s.repository(&project.join("part"), &settings);
    s.file(&kept, SECRET);
    // Beside the repository, so that no private place makes it read-only.
    let note = project.join("open/note.txt");
    s.file(&note, NOTE);
    let [config, planted] = ["config", "planted"].map(|name| git.join(name));
    let need = Need {
        writes: true,
        ..stand_in()
    };
    let tries = [
        ("change", note.as_path()),
        ("read", kept.as_path()),
        ("read", config.as_path()),
        ("change", config.as_path()),
        ("make", planted.as_path()),
        ("move", git.as_path()),
    ];
    let answers = tried(&s, &project, &need, &tries);
    assert_eq!(answers, [done(), None, Some(settings), None, None, None]);
}

/// What a link in a password folder leads to is private, and so is a second name
/// of a file in it. A start that asks for one is refused, and no one setting
/// names it.
#[test]
fn a_start_that_asks_for_what_a_password_folder_leads_to_is_refused() {
    let s = Scratch::new("sandbox-nested-linked");
    let project = s.project();
    let store = project.join("keep/store");
    let target = s.home().join("Documents/target");
    s.file(&target, SECRET);
    s.link(&target, &store.join("link"));
    let inside = store.join("inside");
    s.file(&inside, SECRET);
    let second_name = s.home().join("Documents/second-name");
    s.hard_link(&inside, &second_name);
    s.repository(&project.join("part"), &helpers(&[&store]));
    for asked in [target, second_name] {
        let mut need = stand_in();
        need.read.push(asked.clone());
        let answer = prepare(&s.policy(), &project, &environment(&s), &need);
        let why = answer.unwrap_err().to_string();
        let listed = format!("{asked:?} is on Rook's list of private places");
        assert!(why.contains(&listed), "{why}");
        assert!(!why.contains("credential.helper"), "{why}");
    }
}

/// What leads into the system is in the sandbox whatever Rook does, so the check
/// inside stops the start.
#[test]
fn a_password_folder_that_links_into_the_system_stops_the_start() {
    test_wall::require();
    let s = Scratch::new("sandbox-nested-system-link");
    let project = s.project();
    let store = project.join("keep/store");
    s.link(Path::new("/usr/bin/env"), &store.join("link"));
    s.repository(&project.join("part"), &helpers(&[&store]));
    let mut command = launch(&s, &project, &stand_in()).command().unwrap();
    // The probe says it there. It ends at once, so no time limit is needed.
    let ended = command.stderr(Stdio::piped()).output().unwrap();
    let why = String::from_utf8_lossy(&ended.stderr);
    assert_eq!(ended.status.code(), Some(REFUSED_STATUS), "{why}");
    assert_eq!(why, "rook-sandbox: refused: /usr/bin/env is there\n");
}

/// The settings of a repository above a nested one count, also when it lies
/// outside everything that is shown.
#[test]
fn the_repositories_above_a_nested_one_are_read_too() {
    test_wall::require();
    let s = Scratch::new("sandbox-nested-above");
    let project = s.project();
    let kept = project.join("keep/above");
    s.file(&kept, SECRET);
    let outer = s.home().join("Documents/outer");
    s.repository(&outer, &helpers(&[&kept]));
    let extra = outer.join("extra");
    s.file(&extra.join("note.txt"), NOTE);
    let mut need = stand_in();
    need.read.push(extra.clone());
    let tries = [("read", kept.as_path())];
    // Without a repository in the shown folder, nothing leads Rook up there.
    assert_eq!(tried(&s, &project, &need, &tries), [text(SECRET)]);
    s.repository(&extra.join("part"), "");
    assert_eq!(tried(&s, &project, &need, &tries), [None]);
}

/// `store --file=/dev/null` is a usual way to have Git keep no password, in the
/// user's settings, the session's or a nested repository's.
#[test]
fn the_null_device_as_a_password_file_does_not_stop_the_start() {
    test_wall::require();
    let s = Scratch::new("sandbox-nested-null");
    let project = s.project();
    // Told by identity: a link to the device is it, a file of its name isn't.
    let link = s.home().join("Documents/nowhere");
    s.link(Path::new("/dev/null"), &link);
    let namesake = project.join("dev/null");
    s.file(&namesake, SECRET);
    let note = project.join("note.txt");
    s.file(&note, NOTE);
    let none = [Path::new("/dev/null"), link.as_path()];
    s.file(&s.home().join(".gitconfig"), &helpers(&none));
    s.repository(&project, &helpers(&none));
    let nested = helpers(&[none[0], none[1], &namesake]);
    s.repository(&project.join("part"), &nested);
    let tries = [("read", note.as_path()), ("read", namesake.as_path())];
    let answers = tried(&s, &project, &stand_in(), &tries);
    assert_eq!(answers, [text(NOTE), None]);
}
