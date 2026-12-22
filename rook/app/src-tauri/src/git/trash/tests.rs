//! Copies in a temporary Trash, never in the owner's.

use std::fs::Permissions;

use super::super::test_repo::TestRepo;
use super::*;

fn named(name: &str) -> Name {
    Name::new(name.as_bytes())
}

fn trash(r: &TestRepo) -> Trash {
    Trash::at(r.root.join("Trash"))
}

fn found(reader: &Reader<'_>, names: &[&str]) -> Vec<(Name, Found)> {
    let look = |name: &&str| (named(name), look(reader, &named(name)).unwrap());
    names.iter().map(look).collect()
}

/// Copies files and says whether the change ran.
fn copy(
    trash: &Trash,
    reader: &Reader<'_>,
    files: &[(Name, Found)],
) -> (Result<Vec<Copied>, TrashError>, bool) {
    let mut ran = false;
    let held = reader.git.hold(reader.path).unwrap();
    let copies = copy_then_change(&held, trash, reader, files, |copies| {
        ran = true;
        Ok(copies.to_vec())
    });
    (copies, ran)
}

fn copies(r: &TestRepo, names: &[&str]) -> Vec<Copied> {
    let reader = r.reader();
    let (copies, ran) = copy(&trash(r), &reader, &found(&reader, names));
    assert!(ran);
    copies.unwrap()
}

fn refusal(r: &TestRepo, files: &[(Name, Found)]) -> TrashError {
    let (refused, ran) = copy(&trash(r), &r.reader(), files);
    assert!(!ran, "changed without a copy");
    refused.unwrap_err()
}

/// Every name in a folder of the Trash.
fn names_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn mode(path: &Path) -> u32 {
    path.symlink_metadata().unwrap().permissions().mode() & 0o7777
}

#[test]
fn a_copy_has_the_content_a_name_and_an_info_file() {
    let r = TestRepo::new("trash-copy");
    let name = "a b/ü%.txt";
    r.write(name, b"\0\xffsecret\n");
    let file = r.repo.join(name);
    fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
    let made = copies(&r, &[name]);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].path, named(name));

    let home = r.root.join("Trash");
    let copy = home.join("files/ü%.txt");
    assert_eq!(Path::new(&made[0].copy), copy);
    assert_eq!(fs::read(&copy).unwrap(), b"\0\xffsecret\n");
    assert_eq!(fs::read(&file).unwrap(), b"\0\xffsecret\n");

    let info = home.join("info/ü%.txt.trashinfo");
    let text = fs::read_to_string(&info).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let [title, path, date] = lines[..] else {
        panic!("{text}");
    };
    assert_eq!(title, "[Trash Info]");
    let folder = r.repo.canonicalize().unwrap();
    let expected = format!("Path={}/a%20b/%C3%BC%25.txt", folder.display());
    assert_eq!(path, expected);
    let date = date.strip_prefix("DeletionDate=").unwrap();
    let shape: String = date
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    assert_eq!(shape, "0000-00-00T00:00:00");

    // Nobody else can read what is there.
    for folder in [&home, &home.join("files"), &home.join("info")] {
        assert_eq!(mode(folder), 0o700);
    }
    assert_eq!((mode(&copy), mode(&info)), (0o600, 0o600));
}

#[test]
fn nothing_in_the_trash_is_written_over() {
    let r = TestRepo::new("trash-names");
    r.write("notes.txt", "one\n");
    r.write("folder/notes.txt", "two\n");
    // Left by a program that wrote no info file.
    let files = r.root.join("Trash/files");
    fs::create_dir_all(&files).unwrap();
    fs::write(files.join("notes.2.txt"), "old\n").unwrap();
    copies(&r, &["notes.txt", "folder/notes.txt"]);
    copies(&r, &["notes.txt"]);
    let read = |name: &str| fs::read_to_string(files.join(name)).unwrap();
    assert_eq!(read("notes.txt"), "one\n");
    assert_eq!(read("notes.2.txt"), "old\n");
    assert_eq!(read("notes.3.txt"), "two\n");
    assert_eq!(read("notes.4.txt"), "one\n");
    let info = names_in(&r.root.join("Trash/info"));
    let expected = ["notes.3.txt", "notes.4.txt", "notes.txt"];
    assert_eq!(info, expected.map(|name| format!("{name}.trashinfo")));
}

#[test]
fn a_long_name_still_fits() {
    let long = "é".repeat(127);
    let numbered_name = numbered(long.as_bytes(), 12);
    assert!(numbered_name.len() + ".trashinfo".len() <= 255);
    assert!(numbered_name.to_str().unwrap().ends_with("é.12"));
    assert_eq!(numbered(b".env", 2), ".env.2");
    assert_eq!(numbered(b"a.tar.gz", 2), "a.tar.2.gz");
}

#[test]
fn a_link_is_copied_and_not_followed() {
    let r = TestRepo::new("trash-link");
    let outside = r.root.join("outside");
    fs::write(&outside, "not yours\n").unwrap();
    symlink(&outside, r.repo.join("link")).unwrap();
    let made = copies(&r, &["link"]);
    let copy: &Path = made[0].copy.as_ref();
    assert_eq!(copy.read_link().unwrap(), outside);

    // A file behind a linked folder is not one of the repository's.
    fs::create_dir(r.root.join("elsewhere")).unwrap();
    fs::write(r.root.join("elsewhere/file"), "x").unwrap();
    symlink("../elsewhere", r.repo.join("folder")).unwrap();
    let files = found(&r.reader(), &["folder/file"]);
    let refused = refusal(&r, &files);
    assert_eq!(refused, TrashError::NotAFile(named("folder/file")));
}

#[test]
fn a_program_stays_one_and_a_missing_file_has_no_copy() {
    let r = TestRepo::new("trash-mode");
    r.write("run", "1\n");
    fs::set_permissions(r.repo.join("run"), Permissions::from_mode(0o755)).unwrap();
    let made = copies(&r, &["gone", "run"]);
    assert_eq!(made.len(), 1);
    assert_eq!(mode(made[0].copy.as_ref()), 0o700);
}

#[test]
fn a_file_that_changed_stops_it_and_leaves_no_copy() {
    let r = TestRepo::new("trash-changed");
    r.write("a", "1\n");
    r.write("b", "1\n");
    let files = found(&r.reader(), &["a", "b", "gone"]);
    r.write("b", "2\n");
    assert_eq!(refusal(&r, &files), TrashError::Changed(named("b")));
    r.write("b", "1\n");
    r.write("gone", "back\n");
    assert_eq!(refusal(&r, &files), TrashError::Changed(named("gone")));
    for folder in ["Trash/files", "Trash/info"] {
        assert_eq!(names_in(&r.root.join(folder)), [""; 0]);
    }
}

#[test]
fn a_trash_that_cannot_be_used_stops_it() {
    let r = TestRepo::new("trash-broken");
    r.write("a", "1\n");
    r.write("b", "1\n");
    let files = found(&r.reader(), &["a", "b"]);
    let home = r.root.join("Trash");

    fs::write(&home, "a file\n").unwrap();
    assert_eq!(refusal(&r, &files), TrashError::NotOurs(home.clone()));
    assert_eq!(fs::read(&home).unwrap(), b"a file\n");

    // A link inside the Trash could lead anywhere.
    fs::remove_file(&home).unwrap();
    fs::create_dir(&home).unwrap();
    let outside = r.root.join("outside");
    fs::create_dir(&outside).unwrap();
    symlink(&outside, home.join("files")).unwrap();
    assert_eq!(refusal(&r, &files), TrashError::NotOurs(home.join("files")));
    assert_eq!(names_in(&outside), [""; 0]);

    // Nothing can be written.
    fs::remove_file(home.join("files")).unwrap();
    fs::create_dir(home.join("files")).unwrap();
    fs::set_permissions(home.join("files"), Permissions::from_mode(0o500)).unwrap();
    let refused = refusal(&r, &files);
    assert!(matches!(refused, TrashError::Cannot { .. }), "{refused:?}");
    assert!(refused.to_string().contains("nothing was changed"));
    assert_eq!(names_in(&home.join("info")), [""; 0]);
}

/// A copy there would show up as a new file of the repository.
#[test]
fn a_trash_inside_the_repository_must_be_ignored() {
    let r = TestRepo::new("trash-inside");
    r.write("a", "1\n");
    let reader = r.reader();
    let files = found(&reader, &["a"]);
    let inside = Trash::at(r.repo.join("own/Trash"));
    let folder = r.repo.canonicalize().unwrap().join("own/Trash");
    let refused = (Err(TrashError::InRepository(folder)), false);
    assert_eq!(copy(&inside, &reader, &files), refused);
    assert_eq!(names_in(&r.repo.join("own/Trash/files")), [""; 0]);

    r.write(".git/info/exclude", "own\n");
    let (made, ran) = copy(&inside, &reader, &files);
    assert!(ran);
    assert_eq!(made.unwrap().len(), 1);
}

/// `/dev/full` takes no byte, as a full drive does.
#[test]
fn a_full_drive_is_an_error_and_not_a_short_copy() {
    let r = TestRepo::new("trash-full");
    r.write("a", "1\n");
    let mut full = File::options().write(true).open("/dev/full").unwrap();
    let e = pour(File::open(r.repo.join("a")).unwrap(), &mut full).unwrap_err();
    assert_eq!(e.raw_os_error(), Some(libc::ENOSPC));
}

/// The wall gives `/dev/shm` a drive of its own.
#[test]
fn a_file_on_another_drive_goes_to_the_trash_of_that_drive() {
    let r = TestRepo::new("trash-drive");
    let top = Path::new("/dev/shm");
    assert_ne!(mount_id(top).unwrap(), mount_id(&r.root).unwrap());
    let repo = top.join(format!("rook-trash-{}", std::process::id()));
    fs::create_dir(&repo).unwrap();
    r.try_git_in(&repo, &["init", "--quiet"]).unwrap();
    fs::write(repo.join("a b"), "1\n").unwrap();
    let reader = Reader::new(&r.git, &repo);
    let files = found(&reader, &["a b"]);
    let copied = || copy(&trash(&r), &reader, &files);
    let user = own_id();

    let own = top.join(format!(".Trash-{user}"));
    // Without a Trash on its drive, it is not discarded.
    fs::write(&own, "a file\n").unwrap();
    assert_eq!(copied(), (Err(TrashError::NotOurs(own.clone())), false));
    fs::remove_file(&own).unwrap();

    let made = copied().0.unwrap();
    assert_eq!(Path::new(&made[0].copy), own.join("files/a b"));
    let info = fs::read_to_string(own.join("info/a b.trashinfo")).unwrap();
    // From the top of the drive, which can be mounted elsewhere next time.
    let relative = format!("\nPath=rook-trash-{}/a%20b\n", std::process::id());
    assert!(info.contains(&relative), "{info}");
    assert!(!r.root.join("Trash").exists());

    // One for all users counts only when they can't delete each other's files.
    let shared = top.join(".Trash");
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, Permissions::from_mode(0o777)).unwrap();
    let made = copied().0.unwrap();
    assert_eq!(Path::new(&made[0].copy), own.join("files/a b.2"));
    fs::set_permissions(&shared, Permissions::from_mode(0o1777)).unwrap();
    let made = copied().0.unwrap();
    let in_shared = shared.join(user.to_string()).join("files/a b");
    assert_eq!(Path::new(&made[0].copy), in_shared);
}
