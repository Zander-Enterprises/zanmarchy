//! Saving through the editor, in temporary folders. Nothing here reads the
//! real HOME, a real secret or a real environment variable.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::thread;
use std::time::Duration;

use super::SaveAnswer;
use crate::editor::tests::Room;
use crate::editor::{Editor, MAX_BYTES, OpenAnswer};
use crate::replacer::PREFIX;
use crate::replacer::tests::{get, set};
use crate::writer::{Point, testing};

fn refused<T: std::fmt::Debug>(result: Result<T, String>) -> String {
    match result {
        Ok(value) => panic!("it should be refused, but got {value:?}"),
        Err(why) => why,
    }
}

fn saved(answer: Result<SaveAnswer, String>) -> String {
    match answer.unwrap() {
        SaveAnswer::Saved { stamp, .. } => stamp,
        other => panic!("it should be saved, but got {other:?}"),
    }
}

fn asked(answer: Result<SaveAnswer, String>) -> String {
    match answer.unwrap() {
        SaveAnswer::Ask { file } => file,
        other => panic!("it should ask first, but got {other:?}"),
    }
}

fn changed(answer: Result<SaveAnswer, String>) {
    match answer {
        Ok(SaveAnswer::Changed) => {}
        other => panic!("it should be changed, but got {other:?}"),
    }
}

fn open(editor: &Editor, session: i64, path: &str) -> (String, String) {
    let (text, stamp, _) = open_asking(editor, session, path);
    (text, stamp)
}

fn open_asking(editor: &Editor, session: i64, path: &str) -> (String, String, Option<String>) {
    match editor.open(session, path, None).unwrap() {
        OpenAnswer::Text { text, stamp } => (text, stamp, None),
        OpenAnswer::Ask { file } => match editor.open(session, path, Some(&file)).unwrap() {
            OpenAnswer::Text { text, stamp } => (text, stamp, Some(file)),
            OpenAnswer::Ask { .. } => panic!("it should open after the yes"),
        },
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn it_saves_the_exact_text_including_windows_line_endings() {
    let room = Room::new("save-windows");
    let session = room.project_session();
    let path = room.project().join("notes.txt");
    room.file(&path, "first\r\nsecond\r\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "notes.txt");

    let exact = "one\r\ntwo\r\n\r\nthree";
    saved(editor.save(session, "notes.txt", exact, &stamp, None));
    assert_eq!(fs::read(&path).unwrap(), exact.as_bytes());
}

#[test]
fn the_new_stamp_opens_and_saves_again() {
    let room = Room::new("save-stamp");
    let session = room.project_session();
    let path = room.project().join("note.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    let first = saved(editor.save(session, "note.txt", "first\n", &stamp, None));
    let (text, opened) = open(&editor, session, "note.txt");
    assert_eq!(text, "first\n");
    assert_eq!(opened, first);

    let second = saved(editor.save(session, "note.txt", "second\n", &first, None));
    assert_ne!(first, second);
    assert_eq!(fs::read_to_string(&path).unwrap(), "second\n");
}

#[test]
fn a_file_changed_since_opening_is_not_written() {
    let room = Room::new("save-changed");
    let session = room.project_session();
    let path = room.project().join("note.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    fs::write(&path, "from another program\n").unwrap();
    changed(editor.save(session, "note.txt", "mine\n", &stamp, None));
    assert_eq!(fs::read_to_string(&path).unwrap(), "from another program\n");
}

#[test]
fn a_change_in_the_last_moment_before_the_swap_is_changed() {
    let room = Room::new("save-last-moment");
    let session = room.project_session();
    let path = room.project().join("note.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    let changing = path.clone();
    testing::at(&room.project(), Point::LastLook, move || {
        fs::write(changing, "from another program\n").unwrap();
    });
    changed(editor.save(session, "note.txt", "mine\n", &stamp, None));
    assert_eq!(fs::read_to_string(&path).unwrap(), "from another program\n");
    assert_eq!(names(&room.project()), ["note.txt"]);
}

/// Only its times tell, so the look after the swap can't find it.
#[test]
fn a_touch_before_the_last_look_is_changed() {
    let room = Room::new("save-touched");
    let session = room.project_session();
    let path = room.project().join("note.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    let touching = path.clone();
    testing::at(&room.project(), Point::Temporary, move || {
        thread::sleep(Duration::from_millis(20));
        fs::write(touching, "old\n").unwrap();
    });
    changed(editor.save(session, "note.txt", "mine\n", &stamp, None));
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
    assert_eq!(names(&room.project()), ["note.txt"]);
}

#[test]
fn a_late_write_to_the_old_file_is_kept_and_both_versions_are_named() {
    let room = Room::new("save-late");
    let session = room.project_session();
    let path = room.project().join("note.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    let hook_project = room.project();
    testing::at(&room.project(), Point::Looked, move || {
        thread::sleep(Duration::from_millis(50));
        let old = fs::read_dir(&hook_project)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(PREFIX))
            })
            .expect("the old file should wait under Rook's name");
        fs::write(old, "written late\n").unwrap();
    });

    let why = refused(editor.save(session, "note.txt", "mine\n", &stamp, None));
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine\n");
    let old: Vec<_> = fs::read_dir(room.project())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(PREFIX))
        })
        .collect();
    assert_eq!(old.len(), 1, "{old:?}");
    let old = old[0].clone();
    assert_eq!(fs::read_to_string(&old).unwrap(), "written late\n");
    assert!(why.contains(&path.display().to_string()), "{why}");
    assert!(why.contains(&old.display().to_string()), "{why}");
    fs::remove_file(old).unwrap();
}

#[test]
fn a_deleted_file_is_changed() {
    let room = Room::new("save-deleted");
    let session = room.project_session();
    let path = room.project().join("gone.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "gone.txt");

    fs::remove_file(&path).unwrap();
    changed(editor.save(session, "gone.txt", "mine\n", &stamp, None));
    assert!(!path.exists());
}

#[test]
fn a_file_replaced_by_a_link_is_changed() {
    let room = Room::new("save-link");
    let session = room.project_session();
    let project = room.project();
    let path = project.join("note.txt");
    let other = project.join("other.txt");
    room.file(&path, "same");
    room.file(&other, "same");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    fs::remove_file(&path).unwrap();
    room.scratch.link(&other, &path);
    changed(editor.save(session, "note.txt", "mine\n", &stamp, None));
    assert!(path.symlink_metadata().unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&other).unwrap(), "same");
    assert_eq!(fs::read_to_string(&path).unwrap(), "same");
}

#[test]
fn a_hard_link_is_not_saved() {
    let room = Room::new("save-hard-link");
    let session = room.project_session();
    let project = room.project();
    let one = project.join("one.txt");
    let two = project.join("two.txt");
    room.file(&one, "old\n");
    room.scratch.hard_link(&one, &two);
    let editor = room.editor();
    let (_, stamp, confirmed) = open_asking(&editor, session, "one.txt");
    assert!(confirmed.is_some());

    let why = refused(editor.save(session, "one.txt", "mine\n", &stamp, confirmed.as_deref()));
    assert!(
        why.contains("more than one name") || why.contains("hard link"),
        "{why}"
    );
    assert_eq!(fs::read_to_string(&one).unwrap(), "old\n");
    assert_eq!(fs::read_to_string(&two).unwrap(), "old\n");
}

#[test]
fn a_read_only_file_is_not_saved() {
    let room = Room::new("save-read-only");
    let session = room.project_session();
    let path = room.project().join("note.txt");
    room.file(&path, "old\n");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    let why = refused(editor.save(session, "note.txt", "mine\n", &stamp, None));
    assert!(why.contains("read-only") || why.contains("write"), "{why}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
}

#[test]
fn nothing_in_a_git_folder_is_saved() {
    let room = Room::new("save-git");
    let session = room.project_session();
    let project = room.project();
    room.scratch
        .repository(&project, "[core]\n\tbare = false\n");
    let path = project.join(".git/config");
    let editor = room.editor();
    let (_, stamp, confirmed) = open_asking(&editor, session, ".git/config");

    let why = refused(editor.save(
        session,
        ".git/config",
        "[core]\n\tbare = true\n",
        &stamp,
        confirmed.as_deref(),
    ));
    assert!(why.contains(".git"), "{why}");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "[core]\n\tbare = false\n"
    );
}

#[test]
fn a_sign_in_file_asks_before_saving() {
    let room = Room::new("save-env");
    let session = room.project_session();
    let path = room.project().join(".env");
    room.file(&path, "TOKEN=one\n");
    let editor = room.editor();
    let (_, stamp, confirmed) = open_asking(&editor, session, ".env");
    let confirmed = confirmed.expect("opening .env should ask");

    let ask = asked(editor.save(session, ".env", "TOKEN=two\n", &stamp, None));
    assert_eq!(ask, confirmed);
    assert_eq!(fs::read_to_string(&path).unwrap(), "TOKEN=one\n");

    let first = editor.save(session, ".env", "TOKEN=two\n", &stamp, Some(&confirmed));
    let SaveAnswer::Saved { stamp, file, .. } = first.unwrap() else {
        panic!("it should be saved after the yes");
    };
    assert_eq!(fs::read_to_string(&path).unwrap(), "TOKEN=two\n");

    // The yes goes on for what Rook itself wrote, and for nothing else.
    let old_yes = editor.save(session, ".env", "TOKEN=three\n", &stamp, Some(&confirmed));
    let file = file.expect("the yes should go on");
    assert_eq!(asked(old_yes), file);
    saved(editor.save(session, ".env", "TOKEN=three\n", &stamp, Some(&file)));
    assert_eq!(fs::read_to_string(&path).unwrap(), "TOKEN=three\n");
}

#[test]
fn a_path_outside_the_project_is_refused() {
    let room = Room::new("save-outside");
    let session = room.project_session();
    let project = room.project();
    let inside = project.join("in.txt");
    let outside = room.scratch.home().join("outside.txt");
    room.file(&inside, "inside\n");
    room.scratch.file(&outside, "outside\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "in.txt");

    let why = refused(editor.save(session, "../outside.txt", "mine\n", &stamp, None));
    assert!(why.contains("..") || why.contains("outside"), "{why}");

    let link = project.join("out.txt");
    room.scratch.link(&outside, &link);
    let why = refused(editor.save(session, "out.txt", "mine\n", &stamp, None));
    assert!(why.contains("outside"), "{why}");
    assert_eq!(fs::read_to_string(&inside).unwrap(), "inside\n");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "outside\n");
}

#[test]
fn over_the_limit_text_is_refused() {
    let room = Room::new("save-limit");
    let session = room.project_session();
    let path = room.project().join("note.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    let too_long = "a".repeat(MAX_BYTES as usize + 1);
    let why = refused(editor.save(session, "note.txt", &too_long, &stamp, None));
    assert!(why.contains("larger"), "{why}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
}

#[test]
fn text_with_a_nul_byte_is_refused() {
    let room = Room::new("save-nul");
    let session = room.project_session();
    let path = room.project().join("note.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    let why = refused(editor.save(session, "note.txt", "before\0after", &stamp, None));
    assert!(why.contains("NUL"), "{why}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
}

#[test]
fn permissions_group_and_attributes_are_kept_also_for_a_runnable_file() {
    for (mode, old, new) in [
        (0o640, "old\n", "new\n"),
        (0o755, "#!/bin/sh\necho old\n", "#!/bin/sh\necho new\n"),
    ] {
        let room = Room::new(&format!("save-mode-{mode:o}"));
        let session = room.project_session();
        let path = room.project().join("tool");
        room.file(&path, old);
        set(&path, "user.note", b"mine");
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        let editor = room.editor();
        let (_, stamp) = open(&editor, session, "tool");

        saved(editor.save(session, "tool", new, &stamp, None));
        assert_eq!(fs::read_to_string(&path).unwrap(), new);
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o7777, mode);
        assert_eq!(get(&path, "user.note"), Some(b"mine".to_vec()));
    }
}

#[test]
fn a_file_of_rooks_own_or_a_git_leftover_is_refused() {
    for (index, name) in [".rook-x", ".rook-write-0123456789abcdef", ".rook-discard-1"]
        .iter()
        .enumerate()
    {
        let room = Room::new(&format!("save-rooks-own-{index}"));
        let session = room.project_session();
        let path = room.project().join(name);
        room.file(&path, "old\n");
        let editor = room.editor();
        let (_, stamp, confirmed) = open_asking(&editor, session, name);

        let why = refused(editor.save(session, name, "mine\n", &stamp, confirmed.as_deref()));
        assert!(why.contains("Rook keeps"), "{name}: {why}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
    }
}

#[test]
fn a_file_a_login_uses_is_not_saved() {
    let room = Room::new("save-login");
    let session = room.project_session();
    let path = room.project().join(".bashrc");
    room.file(&path, "alias x='y'\n");
    let editor = room.editor();
    let (_, stamp, confirmed) = open_asking(&editor, session, ".bashrc");

    let why = refused(editor.save(
        session,
        ".bashrc",
        "alias x='z'\n",
        &stamp,
        confirmed.as_deref(),
    ));
    assert!(why.contains("logging in"), "{why}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "alias x='y'\n");
}

#[test]
fn nothing_is_saved_in_a_read_only_folder() {
    let room = Room::new("save-failed");
    let session = room.project_session();
    let path = room.project().join("note.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    let folder = room.project();
    let original = fs::metadata(&folder).unwrap().permissions();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
    let why = refused(editor.save(session, "note.txt", "mine\n", &stamp, None));
    fs::set_permissions(&folder, original).unwrap();
    assert!(why.contains("read-only"), "{why}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
    assert_eq!(names(&folder), ["note.txt"]);
}

#[test]
fn another_programs_file_that_the_way_back_hides_is_named() {
    let room = Room::new("save-third");
    let session = room.project_session();
    let project = room.project();
    let path = project.join("note.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    // The old file changes just before the swap, and just after it a third
    // program puts its own file in the place.
    let changing = path.clone();
    testing::at(&project, Point::LastLook, move || {
        fs::write(changing, "second\n").unwrap();
    });
    let (third, place) = (project.join("third"), path.clone());
    testing::at(&project, Point::Moved, move || {
        fs::write(&third, "third\n").unwrap();
        fs::rename(third, place).unwrap();
    });
    let why = refused(editor.save(session, "note.txt", "mine\n", &stamp, None));

    assert_eq!(fs::read_to_string(&path).unwrap(), "second\n");
    let names = names(&project);
    let hidden = names.iter().find(|name| name.starts_with(PREFIX)).unwrap();
    assert!(why.contains(hidden.as_str()), "{why}");
    let hidden = project.join(hidden);
    assert_eq!(fs::read_to_string(&hidden).unwrap(), "third\n");
    fs::remove_file(hidden).unwrap();
}

#[test]
fn a_file_that_vanishes_after_the_swap_is_not_called_saved() {
    let room = Room::new("save-vanished");
    let session = room.project_session();
    let project = room.project();
    let path = project.join("note.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    let place = path.clone();
    testing::at(&project, Point::Moved, move || {
        fs::remove_file(place).unwrap();
    });
    let why = refused(editor.save(session, "note.txt", "mine\n", &stamp, None));
    assert!(why.contains("Keep the text here"), "{why}");
    let names = names(&project);
    assert_eq!(names.len(), 1, "{names:?}");
    assert!(why.contains(&names[0]), "{why}");
    let old = project.join(&names[0]);
    assert_eq!(fs::read_to_string(&old).unwrap(), "old\n");
    fs::remove_file(old).unwrap();
}

#[test]
fn a_file_whose_access_rights_cant_be_kept_is_not_saved() {
    let room = Room::new("save-losing");
    let session = room.project_session();
    let path = room.project().join("note.txt");
    room.file(&path, "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");

    testing::that_loses_something(&room.project());
    let why = refused(editor.save(session, "note.txt", "mine\n", &stamp, None));
    assert!(why.contains("can't keep its group"), "{why}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
    assert_eq!(names(&room.project()), ["note.txt"]);
}

#[test]
fn a_file_with_a_special_permission_is_not_saved() {
    let room = Room::new("save-setuid");
    let session = room.project_session();
    let path = room.project().join("tool");
    room.file(&path, "old\n");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o4755)).unwrap();
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "tool");

    let why = refused(editor.save(session, "tool", "mine\n", &stamp, None));
    assert!(why.contains("special permission"), "{why}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
}

/// What a link leads to counts, not only the name the page sent.
#[test]
fn a_link_leads_round_no_refusal() {
    for (index, (real, expected)) in [
        (".git/config", ".git"),
        (".rook-x", "Rook keeps"),
        (".bashrc", "logging in"),
    ]
    .into_iter()
    .enumerate()
    {
        let room = Room::new(&format!("save-link-round-{index}"));
        let session = room.project_session();
        let project = room.project();
        let path = project.join(real);
        room.file(&path, "old\n");
        room.scratch.link(&path, &project.join("plain.txt"));
        let editor = room.editor();
        let (_, stamp, yes) = open_asking(&editor, session, "plain.txt");

        let why = refused(editor.save(session, "plain.txt", "mine\n", &stamp, yes.as_deref()));
        assert!(why.contains(expected), "{real}: {why}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
    }
}

#[test]
fn a_folder_is_not_saved() {
    let room = Room::new("save-folder");
    let session = room.project_session();
    room.scratch.dir(&room.project().join("src"));
    let why = refused(room.editor().save(session, "src", "mine\n", "any", None));
    assert!(why.contains("is a folder"), "{why}");
}

/// Else a file that turns into one with a secret would never be asked about.
#[test]
fn a_save_that_asked_nothing_gives_no_yes() {
    let room = Room::new("save-no-yes");
    let session = room.project_session();
    room.file(&room.project().join("note.txt"), "old\n");
    let editor = room.editor();
    let (_, stamp) = open(&editor, session, "note.txt");
    let answer = editor.save(session, "note.txt", "mine\n", &stamp, None);
    let Ok(SaveAnswer::Saved { file, .. }) = answer else {
        panic!("it should be saved, but got {answer:?}");
    };
    assert_eq!(file, None);
}
