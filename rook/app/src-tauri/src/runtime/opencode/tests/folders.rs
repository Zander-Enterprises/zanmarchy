//! Deleting the folders of ended launches, on scratch folders in the wall's
//! `/tmp`.

use std::os::unix::fs::symlink;
use std::process::{Child, Command, Stdio};

use super::super::cleanup::{self, Kept, clear, open_all, sweep};
use super::*;

/// A launch folder with a chat copy in it, in a data folder of its own.
fn used_folder() -> (PathBuf, LaunchFolder) {
    let data = testing::temp_file("cleanup");
    let folder = LaunchFolder::new(&data, &json!({})).unwrap();
    let chats = folder.root.join("data/opencode/secret words");
    fs::create_dir_all(&chats).unwrap();
    fs::write(chats.join("chat.db"), "a chat").unwrap();
    (data, folder)
}

fn name_of(folder: &LaunchFolder) -> String {
    let name = folder.root.file_name().unwrap();
    name.to_str().unwrap().to_string()
}

/// Sweeps until `root` is gone. Right after another cleanup it can still count
/// as in use: a program that another test starts just then holds a copy of the
/// locked file for a moment.
fn finish(all: &Path, root: &Path) {
    let began = Instant::now();
    while root.exists() {
        assert!(began.elapsed() < Duration::from_secs(5), "it stays");
        assert_eq!(sweep(all), Vec::<String>::new());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn what_a_crash_left_goes_and_nothing_else() {
    crate::test_wall::require();
    let (data, folder) = used_folder();
    let root = folder.root.clone();
    let store = data.join("rook.db");
    let neighbour = data.join("opencode/notes");
    let outside = testing::temp_file("outside");
    fs::create_dir(&outside).unwrap();
    let kept = outside.join("kept");
    for file in [&store, &neighbour, &kept] {
        fs::write(file, "keep").unwrap();
    }
    symlink(&outside, root.join("data/folder-link")).unwrap();
    symlink(&kept, root.join("data/file-link")).unwrap();
    // A crash frees the lock and deletes nothing.
    folder.release();

    assert_eq!(sweep(&data.join("opencode")), Vec::<String>::new());
    assert!(!root.exists());
    for file in [&store, &neighbour, &kept] {
        assert_eq!(fs::read_to_string(file).unwrap(), "keep");
    }
}

#[test]
fn a_folder_without_rooks_sign_stays() {
    crate::test_wall::require();
    let (data, folder) = used_folder();
    let all = data.join("opencode");
    let (root, name) = (folder.root.clone(), name_of(&folder));
    folder.release();

    // A link where the launch folder was, to a folder that is right otherwise.
    let moved = testing::temp_file("moved");
    fs::create_dir(&moved).unwrap();
    let moved = moved.join(&name);
    fs::rename(&root, &moved).unwrap();
    symlink(&moved, &root).unwrap();
    // A name Rook doesn't make, with a mark that fits it.
    let wrong = all.join("backup");
    fs::create_dir(&wrong).unwrap();
    fs::write(wrong.join("rook-launch"), "backup").unwrap();
    // One from before there was a mark, and one with the mark of another.
    let old = all.join("0".repeat(32));
    fs::create_dir(&old).unwrap();
    let copied = all.join("1".repeat(32));
    fs::create_dir(&copied).unwrap();
    fs::write(copied.join("rook-launch"), &name).unwrap();

    assert_eq!(sweep(&all), Vec::<String>::new());
    assert!(root.is_symlink());
    assert!(moved.join("data/opencode/secret words/chat.db").exists());
    assert!(wrong.join("rook-launch").exists());
    assert!(old.exists());
    assert!(copied.join("rook-launch").exists());
}

#[test]
fn a_folder_in_use_stays_until_it_is_free() {
    crate::test_wall::require();
    let (data, folder) = used_folder();
    let all = data.join("opencode");
    let (root, name) = (folder.root.clone(), name_of(&folder));
    let chat = root.join("data/opencode/secret words/chat.db");
    let clear = || clear(&open_all(&all).unwrap(), &name, &mut 1000, Instant::now());

    // Another Rook still has it.
    assert_eq!(clear(), Err(Kept::InUse));
    folder.release();

    // That Rook crashed, but a program it started lives on. `cat` ends by
    // itself once its input is closed.
    let mut ways = [(); 3].map(|()| Command::new("/bin/cat"));
    ways[0].env("XDG_DATA_HOME", root.join("data"));
    ways[1].current_dir(root.join("work"));
    ways[2].stdout(File::open(&chat).unwrap());
    for mut program in ways {
        let mut left_over = program.stdin(Stdio::piped()).spawn().unwrap();
        // It has Rook's copy of an opened file no more.
        drop(program);
        let result = clear();
        drop(left_over.stdin.take());
        left_over.wait().unwrap();
        assert_eq!(result, Err(Kept::InUse));
        assert!(chat.exists());
    }

    finish(&all, &root);
}

/// Another program that holds the mark of `root` locked until its input closes.
fn holds_the_mark(root: &Path) -> Child {
    let mut holder = Command::new("/usr/bin/flock")
        .arg(root.join("rook-launch"))
        .args(["/bin/sh", "-c", "echo; exec /bin/cat"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Its line says that it has the lock.
    let out = holder.stdout.as_mut().unwrap();
    assert_eq!(out.read(&mut [0]).unwrap(), 1);
    holder
}

/// Another program with a folder in `root` as its working folder, until its
/// input closes. The mark is free.
fn works_in(root: &Path) -> Child {
    Command::new("/bin/cat")
        .current_dir(root.join("work"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

fn end(mut holder: Child) {
    drop(holder.stdin.take());
    holder.wait().unwrap();
}

/// Ends `holder` well after a cleanup's first two questions, and well within
/// its wait.
fn lets_go_soon(holder: Child) -> std::thread::JoinHandle<()> {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(300));
        end(holder);
    })
}

#[test]
fn a_cleanup_waits_for_a_program_that_lets_go_soon() {
    crate::test_wall::require();
    for hold in [holds_the_mark, works_in] {
        let (data, folder) = used_folder();
        let root = folder.root.clone();
        folder.release();

        let ending = lets_go_soon(hold(&root));
        assert_eq!(sweep(&data.join("opencode")), Vec::<String>::new());
        assert!(!root.exists());
        ending.join().unwrap();
    }
}

#[test]
fn a_discard_waits_for_a_program_that_lets_go_soon() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let launch = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    // Already ended, so that the time until the folder goes is the cleanup's.
    bench.runtime.children.stop(Name::OpenCode);

    let ending = lets_go_soon(works_in(&launch.root));
    assert!(bench.runtime.discard_opencode(&launch));
    assert_eq!(bench.launch_folders(), 0);
    ending.join().unwrap();
}

#[test]
fn a_sweep_gives_up_on_folders_that_stay_in_use() {
    crate::test_wall::require();
    let (data, first) = used_folder();
    let second = LaunchFolder::new(&data, &json!({})).unwrap();
    let roots = [first.root.clone(), second.root.clone()];
    first.release();
    second.release();
    let holders = [holds_the_mark(&roots[0]), works_in(&roots[1])];

    let began = Instant::now();
    assert_eq!(sweep(&data.join("opencode")), Vec::<String>::new());
    let took = began.elapsed();

    assert!(roots.iter().all(|root| root.exists()));
    // One wait for both, not one for each.
    assert!(
        took >= cleanup::WAIT && took < 2 * cleanup::WAIT,
        "{took:?}"
    );
    holders.into_iter().for_each(end);
}

#[test]
fn closing_rook_does_not_wait_for_a_folder_in_use() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let launch = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    bench.runtime.children.stop(Name::OpenCode);
    let holder = works_in(&launch.root);

    let began = Instant::now();
    bench.runtime.stop_all();
    let took = began.elapsed();

    assert!(took < cleanup::WAIT, "{took:?}");
    assert_eq!(bench.launch_folders(), 1);
    end(holder);
}

#[test]
fn a_cleanup_that_fails_halfway_is_finished_later() {
    crate::test_wall::require();
    let (data, folder) = used_folder();
    let all = data.join("opencode");
    let (root, name) = (folder.root.clone(), name_of(&folder));
    folder.release();

    let result = clear(&open_all(&all).unwrap(), &name, &mut 3, Instant::now());
    let Err(Kept::Failed(why)) = result else {
        panic!("{result:?}");
    };
    // The names of files could hold words of a chat.
    assert!(!why.contains("secret"), "{why}");
    assert!(root.join("rook-launch").exists());

    finish(&all, &root);
    assert!(all.exists());
}

#[test]
fn a_cleanup_goes_on_past_what_it_cannot_delete() {
    crate::test_wall::require();
    let (data, folder) = used_folder();
    let all = data.join("opencode");
    let (root, name) = (folder.root.clone(), name_of(&folder));
    folder.release();
    // In whatever order they are listed, one file comes after the closed folder.
    let inside = root.join("data");
    let (before, closed, after) = (
        inside.join("before"),
        inside.join("closed"),
        inside.join("after"),
    );
    fs::write(&before, "a chat").unwrap();
    fs::create_dir(&closed).unwrap();
    fs::write(closed.join("chat"), "a chat").unwrap();
    fs::set_permissions(&closed, Permissions::from_mode(0o000)).unwrap();
    fs::write(&after, "a chat").unwrap();

    let failed = sweep(&all);
    assert_eq!(failed.len(), 1);
    assert!(failed[0].starts_with(&name), "{failed:?}");
    assert!(failed[0].contains("Permission denied"), "{failed:?}");
    assert!(closed.exists());
    assert!(!before.exists() && !after.exists());
    assert!(!inside.join("opencode").exists());
    assert!(root.join("rook-launch").exists());

    fs::set_permissions(&closed, Permissions::from_mode(0o700)).unwrap();
    finish(&all, &root);
}

#[test]
fn the_next_launch_deletes_what_a_crash_left() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let folder = LaunchFolder::new(&bench.data, &json!({})).unwrap();
    let root = folder.root.clone();
    folder.release();
    assert!(bench.opencode(CHAT, CONTEXT).is_ok());
    assert!(!root.exists());
}

#[test]
fn a_discard_waits_for_the_turn_and_then_ends_opencode() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let launch = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    let turn = bench.runtime.free_turn().unwrap();
    std::thread::scope(|scope| {
        let discard = scope.spawn(|| bench.runtime.discard_opencode(&launch));
        let began = Instant::now();
        while bench
            .runtime
            .waited
            .load(std::sync::atomic::Ordering::SeqCst)
            == 0
        {
            assert!(began.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(bench.is_running());
        drop(turn);
        assert!(discard.join().unwrap());
    });
    assert!(!bench.is_running());
    assert_eq!(bench.launch_folders(), 0);
}

#[test]
fn a_discard_of_a_replaced_launch_waits_for_no_turn_and_leaves_the_new_one() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let first = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    bench.opencode(OTHER, CONTEXT).unwrap();
    let turn = bench.runtime.free_turn().unwrap();

    let discarded = std::thread::scope(|scope| {
        let discard = scope.spawn(|| bench.runtime.discard_opencode(&first));
        let began = Instant::now();
        while !discard.is_finished() && began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let is_finished = discard.is_finished();
        // Before the thread is joined, so that one that waits for it fails the
        // test and does not hang it.
        drop(turn);
        assert!(is_finished, "it waited for the turn");
        discard.join().unwrap()
    });

    assert!(discarded);
    assert!(bench.is_running());
    assert_eq!(bench.launch_folders(), 1);

    // Its folder is gone, but one that can't be looked at counts as there.
    let all = bench.data.join("opencode");
    fs::set_permissions(&all, Permissions::from_mode(0o000)).unwrap();
    let unseen = bench.runtime.discard_opencode(&first);
    fs::set_permissions(&all, Permissions::from_mode(0o700)).unwrap();
    assert!(!unseen);
}

#[test]
fn a_discard_leaves_a_server_that_started_before_it_got_the_turn() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let first = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    bench.opencode(OTHER, CONTEXT).unwrap();
    // The discard of the first gets the turn only now, after that start.
    let turn = bench.runtime.free_turn().unwrap();

    assert!(bench.runtime.discard_held(&first, turn));

    assert!(bench.is_running());
    assert_eq!(bench.launch_folders(), 1);
}

#[test]
fn a_discard_says_when_a_replaced_launch_left_its_folder() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let first = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    let data = folder(&bench.launches()[0], "XDG_DATA_HOME");
    let closed = data.join("closed");
    fs::create_dir(&closed).unwrap();
    fs::write(closed.join("chat"), "a chat").unwrap();
    fs::set_permissions(&closed, Permissions::from_mode(0o000)).unwrap();
    bench.opencode(OTHER, CONTEXT).unwrap();
    // Now it could be removed, but a discard only looks.
    fs::set_permissions(&closed, Permissions::from_mode(0o700)).unwrap();

    assert!(!bench.runtime.discard_opencode(&first));

    assert!(closed.exists());
    assert!(bench.is_running());
    finish(&bench.data.join("opencode"), data.parent().unwrap());
}

#[test]
fn a_discard_says_when_the_folder_stays() {
    crate::test_wall::require();
    let bench = Bench::new("");
    let launch = bench.opencode(CHAT, CONTEXT).unwrap().launch().clone();
    let data = folder(&bench.launches()[0], "XDG_DATA_HOME");
    // A folder that can't be opened stops the removal.
    let closed = data.join("closed");
    fs::create_dir(&closed).unwrap();
    fs::write(closed.join("chat"), "a chat").unwrap();
    fs::set_permissions(&closed, Permissions::from_mode(0o000)).unwrap();

    assert!(!bench.runtime.discard_opencode(&launch));

    assert!(!bench.is_running());
    assert!(closed.exists());
    fs::set_permissions(&closed, Permissions::from_mode(0o700)).unwrap();
    finish(&bench.data.join("opencode"), data.parent().unwrap());
}
