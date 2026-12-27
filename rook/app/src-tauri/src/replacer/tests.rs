//! Each guard of the replacer, in temporary folders. Nothing deletes them: the
//! wall's `/tmp` is its own and goes with the wall.

use std::os::unix::fs::symlink;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use super::*;
use crate::test_wall;
use crate::writer::{Point, testing};

const OLD: &[u8] = b"old\n";
const NEW: &[u8] = b"new\n";

/// `folder/f`, holding the old text.
struct Scene {
    top: PathBuf,
}

impl Scene {
    fn new(name: &str) -> Scene {
        test_wall::require();
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let folder = format!("rook-replacer-{name}-{}-{n}", std::process::id());
        let top = std::env::temp_dir().join(folder);
        fs::create_dir_all(top.join("folder")).unwrap();
        let scene = Scene { top };
        fs::write(scene.f(), OLD).unwrap();
        scene
    }

    fn path(&self, name: &str) -> PathBuf {
        self.top.join(name)
    }

    fn f(&self) -> PathBuf {
        self.path("folder/f")
    }

    fn folder(&self) -> Folder {
        Folder::open(&self.top, Path::new("folder")).unwrap()
    }
}

/// What is longer than anything Rook writes is not its own, and isn't read.
#[test]
fn a_hash_is_taken_of_no_more_than_rook_writes() {
    let scene = Scene::new("long");
    let hash = || scene.folder().hash(OsStr::new("f"));
    fs::write(scene.f(), vec![b'x'; SIZE_LIMIT]).unwrap();
    assert!(hash().unwrap().is_some());

    fs::write(scene.f(), vec![b'x'; SIZE_LIMIT + 1]).unwrap();
    assert!(hash().is_err());
}

/// A new file with the new text.
fn new_text(folder: &Folder) -> New {
    New::file(folder, NEW, Mode::Exactly(0o644)).unwrap()
}

/// Whether a plain file with these bytes is at a path.
fn holds(path: &Path, bytes: &[u8]) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.is_file())
        && fs::read(path).is_ok_and(|there| there == bytes)
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// The files of Rook's own names in a folder.
fn own(folder: &Path) -> Vec<PathBuf> {
    let names = names(folder).into_iter();
    let own = names.filter(|name| name.starts_with(PREFIX));
    own.map(|name| folder.join(name)).collect()
}

fn inode(path: &Path) -> u64 {
    path.symlink_metadata().unwrap().ino()
}

fn mode(path: &Path) -> u32 {
    path.symlink_metadata().unwrap().mode() & 0o7777
}

fn chmod(path: &Path, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

/// Puts new text in place of `f`, or takes `f` away, as the Git page does.
/// `meanwhile` runs after the look at the old file, before the swap, and `after`
/// looks at what came out, once it is under Rook's name.
fn change(
    scene: &Scene,
    goes: bool,
    meanwhile: impl FnOnce(),
    after: impl FnOnce(&Path) -> bool,
) -> Result<(), Stopped> {
    let folder = scene.folder();
    let new = (!goes).then(|| new_text(&folder));
    let waits = new.as_ref().map(|new| (&folder, new));
    let go = |_: &Seen| {
        meanwhile();
        Ok(())
    };
    let result = swap(&folder, OsStr::new("f"), waits, go, after);
    if let Some(new) = &new {
        new.remove(&folder);
    }
    result
}

fn is_old(path: &Path) -> bool {
    holds(path, OLD)
}

/// Stopped, and nothing is changed. The reason is returned.
fn refused(result: Result<(), Stopped>) -> String {
    let stopped = result.expect_err("it was not refused");
    assert!(!stopped.is_changed, "{}", stopped.why);
    stopped.why
}

fn worked(result: Result<(), Stopped>) {
    if let Err(stopped) = result {
        panic!("{}", stopped.why);
    }
}

/// What a stop at each step would leave: the old file or the new one, whole.
#[test]
fn a_stop_after_any_step_leaves_the_old_or_the_new_file_whole() {
    for goes in [false, true] {
        let scene = Scene::new("steps");
        let folder = scene.folder();
        let new = (!goes).then(|| new_text(&folder));
        // Written, and not yet in place.
        assert!(is_old(&scene.f()));
        let waits = new.as_ref().map(|new| (&folder, new));
        let go = |old: &Seen| {
            if let Some(new) = &new {
                assert_eq!(new.keep(&folder, old).unwrap(), None);
                assert!(is_old(&scene.f()));
                assert!(holds(&own(&scene.path("folder"))[0], NEW));
            }
            Ok(())
        };
        let came_out = |old: &Path| {
            // Swapped: the new one is in place, and the old one still there.
            assert!(is_old(old));
            if goes {
                assert!(!scene.f().exists());
            } else {
                assert!(holds(&scene.f(), NEW));
            }
            true
        };
        worked(swap(&folder, OsStr::new("f"), waits, go, came_out));
        assert_eq!(holds(&scene.f(), NEW), !goes);
        assert_eq!(own(&scene.path("folder")), Vec::<PathBuf>::new());
    }

    let scene = Scene::new("steps-add");
    let folder = scene.folder();
    let new = new_text(&folder);
    assert!(!scene.path("folder/g").exists());
    worked(add(&folder, &new, &folder, OsStr::new("g")));
    assert!(holds(&scene.path("folder/g"), NEW));
    assert_eq!(names(&scene.path("folder")), ["f", "g"]);
}

#[test]
fn a_target_changed_meanwhile_is_left_as_it_is() {
    for goes in [false, true] {
        // Refused before the swap, and says why.
        let scene = Scene::new("no");
        let folder = scene.folder();
        let new = (!goes).then(|| new_text(&folder));
        let waits = new.as_ref().map(|new| (&folder, new));
        let inode_before = inode(&scene.f());
        let go = |_: &Seen| Err(io::Error::other("no"));
        let why = refused(swap(&folder, OsStr::new("f"), waits, go, |_| panic!()));
        assert_eq!(why, "no");
        assert_eq!(inode(&scene.f()), inode_before);
        assert!(is_old(&scene.f()));

        // It changes after the look at it, so only what came out shows it.
        let scene = Scene::new("changed");
        let write = || fs::write(scene.f(), "newer\n").unwrap();
        let why = refused(change(&scene, goes, write, is_old));
        // Nothing stood in the new file's place, so nothing more is named.
        assert_eq!(
            why,
            "it changed in the last moment, so Rook took its change back"
        );
        assert!(holds(&scene.f(), b"newer\n"));
        assert_eq!(names(&scene.path("folder")), ["f"]);
    }
}

#[test]
fn a_link_or_a_folder_put_in_its_place_stays() {
    for goes in [false, true] {
        let scene = Scene::new("link");
        fs::write(scene.path("elsewhere"), OLD).unwrap();
        let to_link = || {
            fs::remove_file(scene.f()).unwrap();
            symlink("../elsewhere", scene.f()).unwrap();
        };
        // Following the link, a look would find what it expects.
        refused(change(&scene, goes, to_link, |_| true));
        assert_eq!(fs::read_link(scene.f()).unwrap(), Path::new("../elsewhere"));
        assert!(is_old(&scene.path("elsewhere")));
        assert_eq!(names(&scene.path("folder")), ["f"]);

        let scene = Scene::new("became-folder");
        let to_folder = || {
            fs::remove_file(scene.f()).unwrap();
            fs::create_dir(scene.f()).unwrap();
            fs::write(scene.f().join("theirs"), OLD).unwrap();
        };
        refused(change(&scene, goes, to_folder, |_| true));
        assert_eq!(names(&scene.f()), ["theirs"]);
        assert_eq!(names(&scene.path("folder")), ["f"]);
    }
}

#[test]
fn a_second_name_given_meanwhile_stops_it() {
    for goes in [false, true] {
        let scene = Scene::new("name");
        let other = scene.path("folder/other");
        let name = || fs::hard_link(scene.f(), &other).unwrap();
        refused(change(&scene, goes, name, is_old));
        assert_eq!(inode(&scene.f()), inode(&other));
        assert!(is_old(&scene.f()));
        assert_eq!(names(&scene.path("folder")), ["f", "other"]);

        // One that had two names before is still changed, as Git does.
        worked(change(&scene, goes, || {}, is_old));
        assert!(is_old(&other));
        assert_eq!(holds(&scene.f(), NEW), !goes);
    }
}

#[test]
fn another_file_of_the_same_content_is_not_taken_for_it() {
    for goes in [false, true] {
        let scene = Scene::new("twin");
        let twin = scene.path("twin");
        fs::write(&twin, OLD).unwrap();
        let theirs = inode(&twin);
        let swap_in = || fs::rename(&twin, scene.f()).unwrap();
        refused(change(&scene, goes, swap_in, is_old));
        assert_eq!(inode(&scene.f()), theirs);
    }
}

#[test]
fn an_attribute_changed_meanwhile_stops_it() {
    for goes in [false, true] {
        let scene = Scene::new("attribute");
        let note = || set(&scene.f(), "user.note", b"theirs");
        refused(change(&scene, goes, note, is_old));
        assert_eq!(get(&scene.f(), "user.note"), Some(b"theirs".to_vec()));
        assert_eq!(names(&scene.path("folder")), ["f"]);
    }
}

#[test]
fn a_write_while_what_came_out_is_looked_at_counts() {
    let scene = Scene::new("late");
    let result = change(
        &scene,
        false,
        || {},
        |old| {
            let looked = is_old(old);
            fs::write(old, "newer\n").unwrap();
            looked
        },
    );
    refused(result);
    assert!(holds(&scene.f(), b"newer\n"));
}

/// The folder goes elsewhere, and a link or another folder takes its path:
/// nothing may be written there, and the change in the moved one is taken back.
#[test]
fn a_folder_swapped_for_another_redirects_nothing() {
    let swapped = |scene: &Scene, by_link: bool| {
        fs::rename(scene.path("folder"), scene.path("moved")).unwrap();
        let other = scene.path(if by_link { "elsewhere" } else { "folder" });
        fs::create_dir(&other).unwrap();
        fs::write(other.join("f"), OLD).unwrap();
        if by_link {
            symlink("elsewhere", scene.path("folder")).unwrap();
        }
    };
    let untouched = |scene: &Scene, why: String| {
        // The same for `add`, where there is no old file to speak of.
        assert_eq!(
            why,
            "its folder was moved or replaced, so Rook took its change back"
        );
        assert_eq!(names(&scene.path("folder")), ["f"]);
        assert!(is_old(&scene.path("folder/f")));
        assert!(is_old(&scene.path("moved/f")));
        assert_eq!(names(&scene.path("moved")), ["f"]);
    };
    for by_link in [false, true] {
        for goes in [false, true] {
            let scene = Scene::new("parent");
            let why = refused(change(&scene, goes, || swapped(&scene, by_link), is_old));
            untouched(&scene, why);
            // Nor is it entered through the link.
            let entered = Folder::open(&scene.top, Path::new("folder"));
            assert_eq!(entered.is_err(), by_link);
        }

        let scene = Scene::new("parent-add");
        let folder = scene.folder();
        let new = new_text(&folder);
        swapped(&scene, by_link);
        let why = refused(add(&folder, &new, &folder, OsStr::new("g")));
        new.remove(&folder);
        untouched(&scene, why);
    }

    // Saved over as well: the folder decides, and the change is taken back.
    let scene = Scene::new("moved-and-saved");
    let after = |old: &Path| {
        fs::write(scene.f(), "theirs\n").unwrap();
        swapped(&scene, false);
        is_old(old)
    };
    let why = refused(change(&scene, false, || {}, after));
    assert!(is_old(&scene.path("moved/f")));
    let [left] = &own(&scene.path("moved"))[..] else {
        panic!("{:?}", names(&scene.path("moved")));
    };
    assert!(holds(left, b"theirs\n"));
    let there = left.display();
    assert_eq!(
        why,
        format!(
            "its folder was moved or replaced, so Rook took its change back. What was there instead is now {there}"
        )
    );
}

#[test]
fn folders_are_not_made_through_a_link() {
    let scene = Scene::new("make");
    symlink("folder", scene.path("link")).unwrap();
    assert!(Folder::make(&scene.top, Path::new("link/below")).is_err());
    assert!(Folder::make(&scene.top, Path::new("a/../../below")).is_err());
    assert_eq!(names(&scene.path("folder")), ["f"]);
    let made = Folder::make(&scene.top, Path::new("folder/a/b")).unwrap();
    assert_eq!(made.below(), Path::new("folder/a/b"));
    assert!(scene.path("folder/a/b").is_dir());

    // A link stops the search for the nearest folder.
    let nearest = Folder::nearest(&scene.top, Path::new("link/below")).unwrap();
    assert_eq!(nearest.below(), Path::new(""));
}

#[test]
fn a_new_file_never_overwrites_one_that_appeared() {
    let scene = Scene::new("appeared");
    let folder = scene.folder();
    let new = new_text(&folder);
    let g = scene.path("folder/g");
    fs::write(&g, "theirs\n").unwrap();
    let why = refused(add(&folder, &new, &folder, OsStr::new("g")));
    assert!(why.contains("File exists"), "{why}");
    new.remove(&folder);
    assert!(holds(&g, b"theirs\n"));
    assert_eq!(names(&scene.path("folder")), ["f", "g"]);
}

#[test]
fn what_a_third_program_puts_in_place_meanwhile_is_not_lost() {
    let third = |scene: &Scene| {
        let _ = fs::remove_file(scene.f());
        fs::write(scene.f(), "third\n").unwrap();
    };
    // With new text in place, the way back brings the third file out under
    // Rook's name, where it stays.
    let scene = Scene::new("third");
    let why = refused(change(
        &scene,
        false,
        || {},
        |_| {
            third(&scene);
            false
        },
    ));
    assert!(is_old(&scene.f()));
    let [left] = &own(&scene.path("folder"))[..] else {
        panic!("{:?}", names(&scene.path("folder")));
    };
    assert!(holds(left, b"third\n"));
    let there = left.display();
    assert_eq!(
        why,
        format!(
            "it changed in the last moment, so Rook took its change back. What was there instead is now {there}"
        )
    );

    // Where the file went, the third one is in the way back.
    let scene = Scene::new("third-gone");
    let result = change(
        &scene,
        true,
        || {},
        |_| {
            third(&scene);
            false
        },
    );
    let stopped = result.err().unwrap();
    assert!(stopped.is_changed, "{}", stopped.why);
    assert!(holds(&scene.f(), b"third\n"));
    let [left] = &own(&scene.path("folder"))[..] else {
        panic!("{:?}", names(&scene.path("folder")));
    };
    assert!(is_old(left));
    let shown = left.display().to_string();
    assert!(stopped.why.contains(&shown), "{}", stopped.why);
}

#[test]
fn only_rooks_new_file_is_put_in_place() {
    let scene = Scene::new("usurped");
    let folder = scene.folder();
    let theirs = scene.path("theirs");
    let usurp = |new: &New| {
        let at = scene.path("folder").join(&new.name);
        fs::write(&theirs, "theirs\n").unwrap();
        chmod(&theirs, 0o640);
        fs::rename(&theirs, &at).unwrap();
        at
    };
    // Theirs is not put anywhere, and nothing is done to it.
    let untouched = |at: &Path, why: String| {
        assert!(why.contains("took the place of Rook's new file"), "{why}");
        assert!(holds(at, b"theirs\n"));
        assert_eq!(mode(at), 0o640);
        assert!(is_old(&scene.f()));
        assert!(!scene.path("folder/g").exists());
    };

    let new = new_text(&folder);
    let mut at = PathBuf::new();
    let go = |_: &Seen| {
        at = usurp(&new);
        Ok(())
    };
    let waits = Some((&folder, &new));
    let why = refused(swap(&folder, OsStr::new("f"), waits, go, is_old));
    new.remove(&folder);
    untouched(&at, why);

    let new = new_text(&folder);
    let at = usurp(&new);
    let why = refused(add(&folder, &new, &folder, OsStr::new("g")));
    new.remove(&folder);
    untouched(&at, why);

    // A new link is looked at too.
    let new = New::link(&folder, b"f").unwrap();
    let at = usurp(&new);
    let why = refused(add(&folder, &new, &folder, OsStr::new("g")));
    new.remove(&folder);
    untouched(&at, why);

    // Nor is it given the old file's attributes.
    set(&scene.f(), "user.note", b"mine");
    let new = new_text(&folder);
    let at = usurp(&new);
    let old = see(&folder, OsStr::new("f")).unwrap();
    let why = new.keep(&folder, &old).unwrap_err().to_string();
    untouched(&at, why);
    assert_eq!(get(&at, "user.note"), None);
}

#[test]
fn a_new_file_that_cant_be_opened_stops_the_change() {
    let scene = Scene::new("gone");
    let folder = scene.folder();
    set(&scene.f(), "user.note", b"mine");
    let new = new_text(&folder);
    fs::remove_file(scene.path("folder").join(&new.name)).unwrap();
    let old = see(&folder, OsStr::new("f")).unwrap();
    assert!(new.keep(&folder, &old).is_err());
    let go = |old: &Seen| new.keep(&folder, old).map(|_| ());
    let waits = Some((&folder, &new));
    let why = refused(swap(&folder, OsStr::new("f"), waits, go, |_| panic!()));
    assert!(why.contains("No such file"), "{why}");
    assert!(is_old(&scene.f()));
}

const CHANGED_IN_PLACE: &str = "the file was changed at the same moment and was left as it is";
const REMOVED: &str = "another program removed the file at the same moment";

/// Another program writes into Rook's new file while it waits: it stays out.
#[test]
fn a_new_file_rewritten_while_it_waits_does_not_go_in() {
    // Also where its own permissions keep Rook from reading it.
    for wanted in [0o644, 0o044] {
        let scene = Scene::new("rewritten");
        let folder = scene.folder();
        let inode_before = inode(&scene.f());
        let rewritten = || {
            let new = New::file(&folder, NEW, Mode::Exactly(wanted)).unwrap();
            let waiting = scene.path("folder").join(&new.name);
            fs::write(&waiting, "theirs\n").unwrap();
            (new, waiting)
        };
        // Theirs is under Rook's name still, and is not removed.
        let kept_out = |new: New, waiting: PathBuf, why: String| {
            assert_eq!(why, "Rook's new file was changed before it could go in");
            new.remove(&folder);
            chmod(&waiting, 0o600);
            assert!(holds(&waiting, b"theirs\n"));
        };

        let (new, waiting) = rewritten();
        let waits = Some((&folder, &new));
        let go = |_: &Seen| Ok(());
        let why = refused(swap(&folder, OsStr::new("f"), waits, go, |_| panic!()));
        kept_out(new, waiting, why);
        assert_eq!(inode(&scene.f()), inode_before);
        assert!(is_old(&scene.f()));

        let (new, waiting) = rewritten();
        let why = refused(add(&folder, &new, &folder, OsStr::new("g")));
        kept_out(new, waiting, why);
        assert!(!scene.path("folder/g").exists());
    }
}

/// Once the new file is in place, what another program saves there stays, and
/// so does the old file.
#[test]
fn what_is_saved_over_the_new_file_stays_and_so_does_the_old_one() {
    // What it does, what then stands there, and with which permissions.
    type Save = fn(&Path);
    let saves: [(Save, &[u8], u32); 4] = [
        (
            |path| fs::write(path, "theirs\n").unwrap(),
            b"theirs\n",
            0o644,
        ),
        (|path| chmod(path, 0o666), NEW, 0o666),
        // Once in place, the waiting permissions are not the right ones either.
        (|path| chmod(path, 0o600), NEW, 0o600),
        (
            |path| {
                let theirs = path.with_file_name("g");
                fs::write(&theirs, "theirs\n").unwrap();
                chmod(&theirs, 0o640);
                fs::rename(theirs, path).unwrap();
            },
            b"theirs\n",
            0o640,
        ),
    ];
    for (save, bytes, permissions) in saves {
        let scene = Scene::new("saved-over");
        let after = |old: &Path| {
            save(&scene.f());
            is_old(old)
        };
        let stopped = change(&scene, false, || {}, after).err().unwrap();
        assert!(stopped.is_changed);
        assert!(holds(&scene.f(), bytes));
        assert_eq!(mode(&scene.f()), permissions);
        let [left] = &own(&scene.path("folder"))[..] else {
            panic!("{:?}", names(&scene.path("folder")));
        };
        assert!(is_old(left));
        let there = left.display();
        assert_eq!(
            stopped.why,
            format!("{CHANGED_IN_PLACE}; the old version is now at {there}")
        );
    }
}

#[test]
fn what_another_program_removes_once_in_place_stays_removed() {
    let scene = Scene::new("removed");
    let after = |old: &Path| {
        fs::remove_file(scene.f()).unwrap();
        is_old(old)
    };
    let stopped = change(&scene, false, || {}, after).err().unwrap();
    assert!(stopped.is_changed);
    assert!(!scene.f().exists());
    let [left] = &own(&scene.path("folder"))[..] else {
        panic!("{:?}", names(&scene.path("folder")));
    };
    assert!(is_old(left));
    let there = left.display();
    assert_eq!(
        stopped.why,
        format!("{REMOVED}; the old version is now at {there}")
    );

    // Where there was no file, as `add` leaves it with the file gone by then.
    let folder = scene.folder();
    let new = new_text(&folder);
    fs::remove_file(scene.path("folder").join(&new.name)).unwrap();
    let stopped = added(&folder, &new, &folder, OsStr::new("g"))
        .err()
        .unwrap();
    assert!(stopped.is_changed);
    assert_eq!(stopped.why, REMOVED);
}

#[test]
fn what_is_saved_over_an_added_file_stays_and_no_old_one_is_named() {
    let scene = Scene::new("saved-add");
    let folder = scene.folder();
    let g = scene.path("folder/g");
    // As `add` leaves it, with another program's text in it by then.
    let saved_over = || {
        let new = new_text(&folder);
        fs::rename(scene.path("folder").join(&new.name), &g).unwrap();
        fs::write(&g, "theirs\n").unwrap();
        new
    };
    let new = saved_over();
    let stopped = added(&folder, &new, &folder, OsStr::new("g"))
        .err()
        .unwrap();
    assert!(stopped.is_changed);
    assert_eq!(stopped.why, CHANGED_IN_PLACE);
    assert!(holds(&g, b"theirs\n"));
    assert_eq!(names(&scene.path("folder")), ["f", "g"]);

    // With the folder moved as well, the change is taken back.
    fs::remove_file(&g).unwrap();
    let new = saved_over();
    fs::rename(scene.path("folder"), scene.path("moved")).unwrap();
    fs::create_dir(scene.path("folder")).unwrap();
    let why = refused(added(&folder, &new, &folder, OsStr::new("g")));
    let there = scene.path("moved").join(&new.name);
    assert!(holds(&there, b"theirs\n"));
    let there = there.display();
    assert_eq!(
        why,
        format!(
            "its folder was moved or replaced, so Rook took its change back. What was there instead is now {there}"
        )
    );
}

/// Rook does not say that the file was changed when it could not look. A folder
/// passed off as the new file opens like one and fails to be read, as a file on
/// a failing drive would.
#[test]
fn a_new_file_that_cant_be_checked_is_not_said_to_be_changed() {
    let scene = Scene::new("unchecked");
    let folder = scene.folder();
    let g = scene.path("folder/g");
    fs::create_dir(&g).unwrap();
    let meta = g.symlink_metadata().unwrap();
    let new = New {
        name: own_name().unwrap(),
        id: identity(&meta),
        holds: Holds::File {
            sha: [0; 32],
            mode: Cell::new(mode(&g)),
        },
    };
    let stopped = added(&folder, &new, &folder, OsStr::new("g"))
        .err()
        .unwrap();
    assert!(stopped.is_changed);
    assert_eq!(
        stopped.why,
        "Rook couldn't check the new file, so it was left as it is"
    );
    assert!(g.is_dir());
}

#[test]
fn a_new_file_is_closed_to_others_until_it_goes_in() {
    // Permissions that let others read, and some that let Rook itself not.
    for wanted in [0o644, 0o755, 0o044] {
        let scene = Scene::new("closed");
        let folder = scene.folder();
        let new = New::file(&folder, NEW, Mode::Exactly(wanted)).unwrap();
        let waiting = scene.path("folder").join(&new.name);
        assert_eq!(mode(&waiting), 0o600);
        // The old file has nothing that the new one lacks.
        let go = |old: &Seen| {
            assert_eq!(new.keep(&folder, old).unwrap(), None);
            assert_eq!(mode(&waiting), 0o600);
            Ok(())
        };
        let waits = Some((&folder, &new));
        worked(swap(&folder, OsStr::new("f"), waits, go, is_old));
        assert_eq!(mode(&scene.f()), wanted);

        let new = New::file(&folder, NEW, Mode::Exactly(wanted)).unwrap();
        worked(add(&folder, &new, &folder, OsStr::new("g")));
        assert_eq!(mode(&scene.path("folder/g")), wanted);
        assert_eq!(names(&scene.path("folder")), ["f", "g"]);
    }
}

/// Some drives take a change of permissions without making all of it. Here
/// the file's kind is asked for too, which no drive takes as permissions.
#[test]
fn the_permissions_the_drive_gives_are_the_ones_looked_for() {
    let scene = Scene::new("given");
    let folder = scene.folder();
    let new = New::file(&folder, NEW, Mode::Exactly(0o100_644)).unwrap();
    let go = |_: &Seen| Ok(());
    let waits = Some((&folder, &new));
    worked(swap(&folder, OsStr::new("f"), waits, go, is_old));
    assert_eq!(mode(&scene.f()), 0o644);
    assert!(holds(&scene.f(), NEW));
}

/// Only a watched swap keeps an old file that changed after the look: `swap`,
/// which the Git page uses, removes it as before.
#[test]
fn only_a_watched_swap_keeps_an_old_file_written_to_late() {
    // Longer than the old text, and as long as it: then only its times differ.
    let writes: [&'static [u8]; 2] = [b"written late", b"OLD\n"];
    for (is_watched, written) in [false, true]
        .into_iter()
        .flat_map(|w| writes.map(|b| (w, b)))
    {
        let scene = Scene::new("watched");
        let folder = scene.folder();
        let new = new_text(&folder);
        let old = scene.path("folder").join(&new.name);
        let late = old.clone();
        testing::at(&scene.top, Point::Looked, move || {
            // Past the step in which the file system counts time.
            thread::sleep(Duration::from_millis(50));
            fs::write(late, written).unwrap();
        });
        let waits = Some((&folder, &new));
        let go = |_: &Seen| Ok(());

        let done = match is_watched {
            true => swap_watching(&folder, OsStr::new("f"), waits, go, is_old),
            false => swap(&folder, OsStr::new("f"), waits, go, is_old),
        };

        let len = written.len();
        assert!(holds(&scene.f(), NEW));
        assert_eq!(holds(&old, written), is_watched, "{len}");
        assert_eq!(old.exists(), is_watched, "{len}");
        assert_eq!(done.is_err(), is_watched, "{len}");
    }
}

#[test]
fn an_added_file_that_cant_be_taken_back_is_named_where_it_is() {
    let scene = Scene::new("stuck");
    let folder = scene.folder();
    let new = new_text(&folder);
    let waited = scene.path("folder").join(&new.name);
    // As `add` leaves it, with Rook's name taken again and the folder moved.
    fs::rename(&waited, scene.path("folder/g")).unwrap();
    fs::write(&waited, "theirs\n").unwrap();
    fs::rename(scene.path("folder"), scene.path("moved")).unwrap();
    let stopped = added(&folder, &new, &folder, OsStr::new("g"))
        .err()
        .unwrap();
    assert!(stopped.is_changed);
    let g = scene.path("moved/g");
    let there = g.display();
    let expected = format!(
        "its folder was moved or replaced, and it could not be put back: what Rook added is now {there}: "
    );
    assert!(stopped.why.starts_with(&expected), "{}", stopped.why);
    assert!(holds(&g, NEW));
    assert!(holds(&scene.path("moved").join(&new.name), b"theirs\n"));
}

#[test]
fn a_folder_that_cant_be_saved_is_reported_and_one_with_nothing_to_save_is_left() {
    let scene = Scene::new("unsaved");
    // A handle that is no folder, so it can't be opened to be saved.
    let broken = Folder {
        handle: File::open(scene.f()).unwrap(),
        top: scene.top.clone(),
        below: PathBuf::new(),
        is_real: false,
    };
    let stopped = saved(&broken).err().unwrap();
    assert!(stopped.is_changed);
    assert!(
        stopped.why.contains("may not be on the disk"),
        "{}",
        stopped.why
    );
    // The system's own folder of processes answers that there is nothing to do.
    let system = Folder::open(Path::new("/proc"), Path::new("")).unwrap();
    worked(saved(&system));
}

#[test]
fn a_new_folder_that_cant_be_saved_is_taken_away_again() {
    let scene = Scene::new("unsaved-folder");
    let folder = scene.folder();
    let name = OsStr::new("made");
    let path = folder.path(name);
    let mut was_there = false;

    let added = folder.add_folder_saved_by(name, || {
        was_there = path.is_dir();
        Err(io::Error::other("the disk is full"))
    });

    assert!(was_there);
    assert_eq!(added.unwrap_err().to_string(), "the disk is full");
    assert!(!path.exists());
}

#[test]
fn a_full_or_failing_drive_is_not_an_attribute_that_cant_be_kept() {
    let answer = |errno| Err(io::Error::from_raw_os_error(errno));
    let mut lost = Vec::new();
    for errno in [libc::ENOSPC, libc::EDQUOT, libc::EIO] {
        let e = or_lost(answer(errno), "a".into(), &mut lost).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(errno));
    }
    assert_eq!(lost, Vec::<String>::new());
    or_lost(answer(libc::EPERM), "a".into(), &mut lost).unwrap();
    or_lost(Ok(()), "b".into(), &mut lost).unwrap();
    assert_eq!(lost, ["a"]);

    // Nor is it something of the old file that Rook may not read.
    let e = if_readable::<()>(answer(libc::EIO)).unwrap_err();
    assert_eq!(e.raw_os_error(), Some(libc::EIO));
    assert_eq!(if_readable::<()>(answer(libc::EACCES)).unwrap(), None);
    assert_eq!(if_readable(Ok(1)).unwrap(), Some(1));
}

#[test]
fn only_what_rook_wrote_is_removed() {
    let scene = Scene::new("remove");
    let folder = scene.folder();
    let at = |new: &New| scene.path("folder").join(&new.name);
    let kept = |change: &dyn Fn(&Path)| {
        let new = new_text(&folder);
        change(&at(&new));
        new.remove(&folder);
        at(&new).symlink_metadata().is_ok()
    };
    // Still waiting, or given its own permissions already.
    assert!(!kept(&|_| {}));
    assert!(!kept(&|path| chmod(path, 0o644)));
    assert!(kept(&|path| fs::write(path, "theirs\n").unwrap()));
    assert!(kept(&|path| chmod(path, 0o640)));
    // One that Rook may not read can't be known to hold what it wrote.
    let unread = New::file(&folder, NEW, Mode::Exactly(0o044)).unwrap();
    chmod(&at(&unread), 0o044);
    unread.remove(&folder);
    assert!(at(&unread).exists());
    let twin = scene.path("twin");
    let replace = |path: &Path| {
        fs::write(&twin, NEW).unwrap();
        fs::set_permissions(&twin, Permissions::from_mode(0o644)).unwrap();
        fs::rename(&twin, path).unwrap();
    };
    assert!(kept(&replace));

    let kept = |change: &dyn Fn(&Path)| {
        let new = New::link(&folder, b"target").unwrap();
        change(&at(&new));
        new.remove(&folder);
        at(&new).symlink_metadata().is_ok()
    };
    assert!(!kept(&|_| {}));
    assert!(kept(&|path| {
        symlink("target", &twin).unwrap();
        fs::rename(&twin, path).unwrap();
    }));
}

/// An attribute as it is stored, on a file or a folder.
pub(crate) fn set(path: &Path, name: &str, value: &[u8]) {
    let path = c_string(path.as_os_str()).unwrap();
    let name = CString::new(name).unwrap();
    // SAFETY: both texts end in a NUL, and the value is as long as said.
    done(unsafe {
        libc::setxattr(
            path.as_ptr(),
            name.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
        )
    })
    .unwrap();
}

fn all(path: &Path) -> Attributes {
    attributes(&File::open(path).unwrap()).unwrap()
}

pub(crate) fn get(path: &Path, name: &str) -> Option<Vec<u8>> {
    all(path).remove(&CString::new(name).unwrap())?
}

const ACCESS: &str = "system.posix_acl_access";

/// An access list that also lets `user` read and write.
fn access_list(user: u32) -> Vec<u8> {
    const NOBODY: u32 = u32::MAX;
    // The tag, the permissions and whom it is for: the owner, `user`, the
    // group, the mask and the others.
    let entries: [(u16, u16, u32); 5] = [
        (0x01, 6, NOBODY),
        (0x02, 6, user),
        (0x04, 4, NOBODY),
        (0x10, 6, NOBODY),
        (0x20, 0, NOBODY),
    ];
    let mut list = 2u32.to_le_bytes().to_vec();
    for (tag, permissions, id) in entries {
        list.extend(tag.to_le_bytes());
        list.extend(permissions.to_le_bytes());
        list.extend(id.to_le_bytes());
    }
    list
}

fn own_user() -> u32 {
    // SAFETY: geteuid only reads the process's user id.
    unsafe { libc::geteuid() }
}

/// Swaps in a new file that has been given what the old one has.
fn keeping(scene: &Scene, mode: u32) {
    let folder = scene.folder();
    let new = New::file(&folder, NEW, Mode::Exactly(mode)).unwrap();
    let go = |old: &Seen| {
        assert_eq!(new.keep(&folder, old).unwrap(), None);
        // Given what the old one has, and still closed to others.
        let waiting = scene.path("folder").join(&new.name);
        assert_eq!(waiting.metadata().unwrap().mode() & 0o7777, 0o600);
        Ok(())
    };
    let waits = Some((&folder, &new));
    worked(swap(&folder, OsStr::new("f"), waits, go, is_old));
    assert!(holds(&scene.f(), NEW));
}

#[test]
fn the_new_file_keeps_the_group_attributes_and_access_list() {
    for mode in [0o660, 0o440] {
        let scene = Scene::new("keep");
        set(&scene.f(), "user.note", b"mine");
        set(&scene.f(), ACCESS, &access_list(own_user()));
        fs::set_permissions(scene.f(), Permissions::from_mode(mode)).unwrap();
        let before = all(&scene.f());
        assert_eq!(before.len(), 2);
        let group = scene.f().metadata().unwrap().gid();

        keeping(&scene, mode);
        assert_eq!(all(&scene.f()), before);
        let meta = scene.f().metadata().unwrap();
        assert_eq!((meta.gid(), meta.mode() & 0o7777), (group, mode));
    }
}

/// A folder's default access list is for new files only.
#[test]
fn a_replaced_file_gets_no_access_list_from_its_folder() {
    let scene = Scene::new("default");
    let folder = scene.path("folder");
    set(
        &folder,
        "system.posix_acl_default",
        &access_list(own_user()),
    );

    keeping(&scene, 0o644);
    assert_eq!(all(&scene.f()), Attributes::new());
    assert_eq!(scene.f().metadata().unwrap().mode() & 0o7777, 0o644);

    let held = scene.folder();
    let new = New::file(&held, NEW, Mode::AsNew(0o666)).unwrap();
    worked(add(&held, &new, &held, OsStr::new("g")));
    assert!(get(&folder.join("g"), ACCESS).is_some());
}

/// Each of these can't be kept, alone: it is named, and the rest is kept.
#[test]
fn what_cant_be_kept_is_named() {
    let scene = Scene::new("lost");
    let folder = scene.folder();
    let group = scene.f().metadata().unwrap().gid();
    let name = |name: &str| CString::new(name).unwrap();
    let kept = |group: u32, extra: Option<Option<Attributes>>| {
        let new = new_text(&folder);
        let note = (name("user.note"), Some(b"mine".to_vec()));
        let attributes = match extra {
            None => Some(Attributes::from([note])),
            Some(Some(mut extra)) => {
                extra.extend([note]);
                Some(extra)
            }
            Some(None) => None,
        };
        let old = Seen {
            id: (0, 0),
            names: 1,
            file: Some(Extras { group, attributes }),
        };
        let lost = new.keep(&folder, &old).unwrap();
        let path = scene.path("folder").join(&new.name);
        let rest = get(&path, "user.note");
        assert_eq!(mode(&path), 0o600);
        new.remove(&folder);
        assert!(!path.exists());
        (lost, rest)
    };
    let mine = Some(b"mine".to_vec());
    let with = |attribute: &str, value: Option<Vec<u8>>| {
        Some(Some(Attributes::from([(name(attribute), value)])))
    };
    let cant = |what: &str| Some(format!("Rook can't keep its {what}"));

    assert_eq!(kept(group, None), (None, mine.clone()));
    // A group that is not the owner's.
    assert_eq!(kept(group + 12_345, None), (cant("group"), mine.clone()));
    // Only an administrator may set this one.
    assert_eq!(
        kept(group, with("trusted.note", Some(b"x".to_vec()))),
        (cant("attribute trusted.note"), mine.clone())
    );
    // One that could not be read.
    assert_eq!(
        kept(group, with("user.unread", None)),
        (cant("attribute user.unread"), mine.clone())
    );
    // An access list that names a user nobody here knows.
    assert_eq!(
        kept(group, with(ACCESS, Some(access_list(own_user() + 12_345)))),
        (cant("attribute system.posix_acl_access"), mine.clone())
    );
    assert_eq!(
        kept(group, Some(None)),
        (cant("extended attributes, which Rook can't read"), None)
    );

    // The group alone, of a file with no attribute that would need writing.
    let new = new_text(&folder);
    let old = Seen {
        id: (0, 0),
        names: 1,
        file: Some(Extras {
            group: group + 12_345,
            attributes: Some(Attributes::new()),
        }),
    };
    assert_eq!(new.keep(&folder, &old).unwrap(), cant("group"));
    new.remove(&folder);

    // Writing an attribute takes the right to write, which this one lacks.
    let new = New::file(&folder, NEW, Mode::AsNew(0o444)).unwrap();
    let note = Attributes::from([(name("user.note"), mine.clone())]);
    let attributes = Some(note);
    let old = Seen {
        id: (0, 0),
        names: 1,
        file: Some(Extras { group, attributes }),
    };
    assert_eq!(new.keep(&folder, &old).unwrap(), None);
    assert_eq!(
        get(&scene.path("folder").join(&new.name), "user.note"),
        mine
    );
}

#[test]
fn a_folder_that_cant_be_read_still_takes_a_change() {
    let scene = Scene::new("unread");
    let folder = scene.path("folder");
    fs::set_permissions(&folder, Permissions::from_mode(0o300)).unwrap();
    assert!(fs::read_dir(&folder).is_err());
    worked(change(&scene, false, || {}, is_old));
    assert!(holds(&scene.f(), NEW));
    fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn a_folder_that_is_read_only_is_reported_and_loses_nothing() {
    let scene = Scene::new("unwritable");
    let folder = scene.folder();
    let path = scene.path("folder");
    let lock = |mode| fs::set_permissions(&path, Permissions::from_mode(mode)).unwrap();

    // From the start: nothing is made or removed.
    lock(0o500);
    let e = New::file(&folder, NEW, Mode::Exactly(0o644)).err().unwrap();
    assert_eq!(e.kind(), ErrorKind::PermissionDenied);
    let go = |_: &Seen| Ok(());
    refused(swap(&folder, OsStr::new("f"), None, go, is_old));
    assert_eq!(names(&path), ["f"]);
    assert!(is_old(&scene.f()));
    lock(0o700);

    // After the swap, so neither the way back nor the clearing up works.
    for expected in [false, true] {
        let stopped = change(
            &scene,
            false,
            || {},
            |_| {
                lock(0o500);
                expected
            },
        )
        .err()
        .unwrap();
        lock(0o700);
        assert!(stopped.is_changed);
        let [left] = &own(&path)[..] else {
            panic!("{:?}", names(&path));
        };
        assert!(holds(&scene.f(), NEW) && is_old(left));
        assert!(
            stopped.why.contains(&left.display().to_string()),
            "{}",
            stopped.why
        );
        let said = if expected {
            "could not be removed"
        } else {
            "could not be put back"
        };
        assert!(stopped.why.contains(said), "{}", stopped.why);
        fs::rename(left, scene.f()).unwrap();
    }
}

/// A folder moved into itself is refused as a drive that can't swap refuses.
#[test]
fn a_rename_the_drive_refuses_says_so() {
    let scene = Scene::new("refused");
    let top = Folder::open(&scene.top, Path::new("")).unwrap();
    let inner = scene.folder();
    let name = OsStr::new("folder");
    let e = rename(&top, name, &inner, name, libc::RENAME_NOREPLACE)
        .err()
        .unwrap();
    assert!(e.to_string().contains("can't replace a file safely"), "{e}");
    assert!(is_old(&scene.f()));
}

/// Run by the test below, on drives of its own.
#[test]
#[ignore = "needs the drives that the next test makes"]
fn on_drives_that_refuse() {
    let Some(drives) = std::env::var_os("ROOK_TEST_DRIVES") else {
        return;
    };
    test_wall::require();
    let drives = PathBuf::from(drives);
    let big = vec![b'x'; 1024 * 1024];

    // A full one: the old file stays whole, and nothing of the new one.
    let full = drives.join("full");
    let folder = Folder::open(&full, Path::new("")).unwrap();
    let e = New::file(&folder, &big, Mode::Exactly(0o644))
        .err()
        .unwrap();
    assert_eq!(e.raw_os_error(), Some(libc::ENOSPC));
    assert_eq!(names(&full), ["f"]);
    assert!(is_old(&full.join("f")));

    // A read-only one: nothing is made, moved or removed.
    let locked = drives.join("locked");
    let folder = Folder::open(&locked, Path::new("")).unwrap();
    let e = New::file(&folder, NEW, Mode::Exactly(0o644)).err().unwrap();
    assert_eq!(e.raw_os_error(), Some(libc::EROFS));
    let go = |_: &Seen| Ok(());
    let why = refused(swap(&folder, OsStr::new("f"), None, go, is_old));
    assert!(why.contains("Read-only file system"), "{why}");
    assert!(Folder::make(&locked, Path::new("below")).is_err());
    assert_eq!(names(&locked), ["f"]);
    assert!(is_old(&locked.join("f")));

    // One with no room for an attribute: an error, not one that can't be kept,
    // and the new file is still known as Rook's.
    let tight = drives.join("tight");
    let folder = Folder::open(&tight, Path::new("")).unwrap();
    let new = New::file(&folder, NEW, Mode::Exactly(0o644)).unwrap();
    let name = CString::new("user.big").unwrap();
    let old = Seen {
        id: (0, 0),
        names: 1,
        file: Some(Extras {
            group: tight.join("f").metadata().unwrap().gid(),
            attributes: Some(Attributes::from([(name, Some(vec![b'x'; 30_000]))])),
        }),
    };
    let e = new.keep(&folder, &old).unwrap_err();
    assert_eq!(e.raw_os_error(), Some(libc::ENOSPC), "{e}");
    new.remove(&folder);
    assert_eq!(names(&tight), ["f"]);
}

/// The drives are mounted in a namespace of this test's own, inside the wall,
/// and go with it.
#[test]
fn a_full_or_read_only_drive_leaves_the_file_whole() {
    let scene = Scene::new("drives");
    let script = r#"
        set -e
        for drive in full:size=64k locked:size=64k tight:nr_inodes=16; do
            mkdir "$1/${drive%:*}"
            mount -t tmpfs -o "${drive#*:}" rook-test "$1/${drive%:*}"
            printf 'old\n' >"$1/${drive%:*}/f"
        done
        mount -o remount,bind,ro "$1/locked"
        ROOK_TEST_DRIVES=$1 exec "$2" --ignored --exact replacer::tests::on_drives_that_refuse
    "#;
    let output = Command::new("unshare")
        .args([
            "--user",
            "--map-root-user",
            "--mount",
            "sh",
            "-c",
            script,
            "sh",
        ])
        .arg(&scene.top)
        .arg(std::env::current_exe().unwrap())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    let complained = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}{complained}");
    assert!(said.contains("1 passed"), "{said}{complained}");
}
