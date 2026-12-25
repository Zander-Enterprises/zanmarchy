//! Tests for why Rook could never make a change: each reason alone, as made-up
//! places and as real files, most in a temporary folder of its own.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::*;
use crate::policy::testing::Scratch;

const ME: u32 = 1000;

/// A file of the owner's on the home drive, in a folder that can be written.
fn ordinary() -> Place {
    Place {
        home_mount: 1,
        mount: 1,
        kind: libc::BTRFS_SUPER_MAGIC,
        file: Some(OldFile {
            owner: ME,
            mode: 0o100644,
            is_writable: true,
        }),
        folder_is_writable: true,
    }
}

/// What is said against the ordinary place once `change` was made to it.
fn said(change: impl FnOnce(&mut Place)) -> Option<&'static str> {
    let mut place = ordinary();
    change(&mut place);
    place.why_impossible(ME)
}

fn file(place: &mut Place) -> &mut OldFile {
    place.file.as_mut().unwrap()
}

#[test]
fn a_file_of_the_owners_on_the_home_drive_can_be_changed() {
    assert_eq!(said(|_| ()), None);
    assert_eq!(said(|place| place.file = None), None);
    for kind in SAFE_KINDS {
        assert_eq!(said(|place| place.kind = kind), None, "{kind:#x}");
    }
}

#[test]
fn each_reason_alone_says_its_own_sentence() {
    let other_drive = said(|place| place.mount = 2);
    assert_eq!(
        other_drive,
        Some(
            "It is on another drive than your home folder, and Rook can't make changes there yet."
        )
    );
    // NTFS, FUSE, FAT, exFAT, NFS and SMB.
    for kind in [
        0x5346_544e,
        0x6573_5546,
        0x4d44,
        0x2011_bab0,
        0x6969,
        0xfe53_4d42,
    ] {
        let why = said(|place| place.kind = kind).unwrap();
        assert!(
            why.starts_with("It is on a kind of drive"),
            "{kind:#x}: {why}"
        );
    }
    let another_user = said(|place| file(place).owner = ME + 1);
    assert_eq!(another_user, Some("The file belongs to another user."));
    let read_only = said(|place| file(place).is_writable = false);
    assert_eq!(read_only, Some("The file is read-only."));
    for bit in [0o4000, 0o2000, 0o1000] {
        let why = said(|place| file(place).mode |= bit);
        assert_eq!(
            why,
            Some("The file has a special permission that Rook can't keep safely."),
            "{bit:o}"
        );
    }
    let folder = said(|place| place.folder_is_writable = false).unwrap();
    assert!(
        folder.starts_with("The folder the file is in is read-only"),
        "{folder}"
    );
    let new = said(|place| {
        place.file = None;
        place.folder_is_writable = false;
    });
    assert_eq!(new, Some("The folder it would go in is read-only."));
}

struct Desk(Scratch);

impl Desk {
    fn new(name: &str) -> Desk {
        Desk(Scratch::new(name))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.project().join(name)
    }

    fn put(&self, name: &str) {
        self.0.file(&self.path(name), "old\n");
    }

    fn set_mode(&self, name: &str, mode: u32) {
        fs::set_permissions(self.path(name), Permissions::from_mode(mode)).unwrap();
    }

    /// Which file a read of `name` would find now.
    fn read_now(&self, name: &str) -> (u64, u64) {
        identity(&fs::metadata(self.path(name)).unwrap())
    }

    /// What is said of `below`, of which `read` was read; None for a new file.
    fn why(&self, below: &str, read: Option<(u64, u64)>) -> Option<String> {
        let (folder, home) = (self.0.project(), self.0.home());
        why_impossible(&folder, Path::new(below), read, &home)
    }

    fn why_old(&self, below: &str) -> Option<String> {
        self.why(below, Some(self.read_now(below)))
    }

    fn why_new(&self, below: &str) -> Option<String> {
        self.why(below, None)
    }
}

/// That Rook said it couldn't check, which stops the change.
fn assert_unchecked(why: Option<String>) {
    let why = why.unwrap();
    assert!(
        why.starts_with(
            "Rook couldn't check whether it can change this file safely, so it won't. The system \
             said: "
        ),
        "{why}"
    );
}

#[test]
fn a_real_file_is_judged_by_what_may_be_done_with_it() {
    let desk = Desk::new("place-file");
    desk.put("sub/note");
    assert_eq!(desk.why_old("sub/note"), None);
    assert_eq!(desk.why_new("sub/new"), None);

    desk.set_mode("sub/note", 0o444);
    assert_eq!(desk.why_old("sub/note").unwrap(), "The file is read-only.");
    desk.set_mode("sub/note", 0o4644);
    let why = desk.why_old("sub/note").unwrap();
    assert!(why.contains("special permission"), "{why}");
    desk.set_mode("sub/note", 0o644);

    // The file can be written, its folder can't.
    desk.set_mode("sub", 0o555);
    let why = desk.why_old("sub/note").unwrap();
    assert!(why.starts_with("The folder the file is in"), "{why}");
    let new = "The folder it would go in is read-only.";
    assert_eq!(desk.why_new("sub/new").unwrap(), new);
    // The nearest folder that is there counts.
    assert_eq!(desk.why_new("sub/more/deeper/new").unwrap(), new);
    desk.set_mode("sub", 0o755);
}

#[test]
fn only_a_missing_folder_ends_the_walk_to_a_new_file() {
    let desk = Desk::new("place-walk");
    desk.put("sub/note");
    let elsewhere = desk.0.home().join("elsewhere");
    desk.0.dir(&elsewhere);
    desk.0.link(&elsewhere, &desk.path("link"));
    // A link and a file in the way of the folder.
    assert_unchecked(desk.why_new("link/new"));
    assert_unchecked(desk.why_new("sub/note/new"));
    // A folder that may not be looked into.
    desk.set_mode("sub", 0o000);
    let why = desk.why_new("sub/more/new");
    desk.set_mode("sub", 0o755);
    assert_unchecked(why);
}

/// The wall gives `/dev/shm` a drive of its own, so nothing is made there.
#[test]
fn a_file_on_another_drive_than_the_home_folder_is_never_changed() {
    let scratch = Scratch::new("place-drive");
    let why = why_impossible(
        Path::new("/dev/shm"),
        Path::new("new"),
        None,
        &scratch.home(),
    );
    let why = why.unwrap();
    assert!(why.starts_with("It is on another drive"), "{why}");
}

/// A file can have a mount of its own, so the held file is asked and not its
/// folder. A handle in `/proc` stands in for one.
#[test]
fn the_held_file_is_asked_which_drive_it_is_on() {
    let scratch = Scratch::new("place-held");
    let folder = Folder::open(&scratch.project(), Path::new("")).unwrap();
    let file = File::open("/proc/version").unwrap();

    let place = Place::look(&folder, Some(&file), &scratch.home()).unwrap();

    assert_ne!(place.mount, place.home_mount);
    assert_eq!(place.kind, libc::PROC_SUPER_MAGIC);
}

/// `/proc` is a kind of drive of its own, and nothing is made there.
#[test]
fn the_kind_of_drive_is_the_one_the_disk_says() {
    let proc = Path::new("/proc");
    let why = why_impossible(proc, Path::new("new"), None, proc).unwrap();
    assert!(why.starts_with("It is on a kind of drive"), "{why}");
    // Which drive it is on comes first.
    let scratch = Scratch::new("place-kind");
    let why = why_impossible(proc, Path::new("new"), None, &scratch.home()).unwrap();
    assert!(why.starts_with("It is on another drive"), "{why}");
}

/// `/etc/passwd` is not the tester's, and can't be written either.
#[test]
fn a_file_of_another_user_is_said_to_be_theirs_before_it_is_read_only() {
    let etc = Folder::open(Path::new("/etc"), Path::new("")).unwrap();
    let passwd = OldFile::look(&etc.hold(OsStr::new("passwd")).unwrap()).unwrap();
    assert!(!passwd.is_writable);
    let why = passwd.why_impossible(uid());
    assert_eq!(why, Some("The file belongs to another user."));
}

#[test]
fn what_cant_be_checked_stops_the_change() {
    let desk = Desk::new("place-unknown");
    desk.put("note");
    let read = Some(desk.read_now("note"));
    // No home folder to compare with, and no file.
    let no_home = desk.path("no-home");
    assert_unchecked(why_impossible(
        &desk.0.project(),
        Path::new("note"),
        read,
        &no_home,
    ));
    assert_unchecked(desk.why("gone", read));

    // Another file under the name since it was read.
    let another = Some("Another file is there now, so Rook won't change it.".to_string());
    desk.put("other");
    fs::rename(desk.path("other"), desk.path("note")).unwrap();
    assert_eq!(desk.why("note", read), another);

    // A link under the name, even one that leads to the very file that was read.
    let read = Some(desk.read_now("note"));
    desk.put("moved");
    fs::rename(desk.path("note"), desk.path("moved")).unwrap();
    desk.0.link(&desk.path("moved"), &desk.path("note"));
    assert_eq!(desk.why("note", read), another);
}
