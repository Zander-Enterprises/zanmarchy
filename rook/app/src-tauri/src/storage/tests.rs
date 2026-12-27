//! Every folder here is made up, in a scratch folder.

use std::fs::Permissions;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Command;

use serde_json::{Value, json};

use super::*;
use crate::instance::tests::Scratch;

const PLENTY: usize = 10_000;
const LONG: Duration = Duration::from_secs(600);

/// A file of `size` real bytes under `scratch`, with its folders.
fn file(scratch: &Scratch, name: &str, size: usize) -> PathBuf {
    let path = scratch.root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, vec![7; size]).unwrap();
    path
}

fn on_disk(path: &Path) -> u64 {
    path.symlink_metadata().unwrap().blocks() * 512
}

fn scan_with(scratch: &Scratch, entries: usize, time: Duration) -> Scan {
    let home = File::open(&scratch.root).unwrap();
    measure(&home, entries, time).unwrap()
}

fn scan(scratch: &Scratch) -> Scan {
    scan_with(scratch, PLENTY, LONG)
}

/// The bytes and `at_least` of one part.
fn part(scan: &Scan, kind: Kind) -> Option<(u64, bool)> {
    let part = scan.parts.iter().find(|part| part.kind == kind)?;
    Some((part.bytes, part.at_least))
}

/// A walk of the scratch folder, for one step of a scan.
fn walk(scratch: &Scratch) -> Walk {
    Walk {
        mount: mount_id(&scratch.root).unwrap(),
        left: PLENTY,
        until: Instant::now() + LONG,
        counted: HashSet::new(),
        stopped: false,
        unread: false,
    }
}

#[test]
fn only_the_fixed_folders_are_measured() {
    let scratch = Scratch::new();
    let photo = file(&scratch, "Pictures/a/one", 8192);
    let song = file(&scratch, "Music/two", 4096);
    file(&scratch, "Elsewhere/three", 8192);
    file(&scratch, "loose", 8192);

    let scan = scan(&scratch);

    // Both count toward one part; a folder that is not there gives none.
    assert_eq!(
        part(&scan, Kind::Media),
        Some((on_disk(&photo) + on_disk(&song), false))
    );
    assert_eq!(scan.parts.len(), 1);
    assert!(!scan.stopped && !scan.unread);
}

#[test]
fn a_file_counts_what_it_takes_not_its_length() {
    let scratch = Scratch::new();
    let path = scratch.root.join("Videos");
    fs::create_dir(&path).unwrap();
    File::create(path.join("sparse"))
        .unwrap()
        .set_len(1 << 30)
        .unwrap();

    assert_eq!(part(&scan(&scratch), Kind::Media), Some((0, false)));
}

#[test]
fn a_file_with_two_names_counts_once() {
    let scratch = Scratch::new();
    let one = file(&scratch, "Videos/one", 16384);
    fs::hard_link(&one, scratch.root.join("Videos/two")).unwrap();
    fs::create_dir(scratch.root.join("Downloads")).unwrap();
    fs::hard_link(&one, scratch.root.join("Downloads/three")).unwrap();

    let scan = scan(&scratch);

    assert_eq!(part(&scan, Kind::Media), Some((on_disk(&one), false)));
    assert_eq!(part(&scan, Kind::Downloads), Some((0, false)));
}

#[test]
fn projects_are_not_counted_again_in_documents() {
    let scratch = Scratch::new();
    let code = file(&scratch, "Documents/Projects/app/main", 16384);
    let letter = file(&scratch, "Documents/letter", 8192);

    let scan = scan(&scratch);

    assert_eq!(part(&scan, Kind::Projects), Some((on_disk(&code), false)));
    assert_eq!(
        part(&scan, Kind::Documents),
        Some((on_disk(&letter), false))
    );
}

#[test]
fn no_link_is_followed() {
    let scratch = Scratch::new();
    file(&scratch, "outside/big", 65536);
    let own = file(&scratch, "Videos/own", 4096);
    symlink(
        scratch.root.join("outside"),
        scratch.root.join("Videos/folder"),
    )
    .unwrap();
    symlink(
        scratch.root.join("outside/big"),
        scratch.root.join("Videos/file"),
    )
    .unwrap();
    symlink(
        scratch.root.join("Videos"),
        scratch.root.join("Videos/loop"),
    )
    .unwrap();
    // A measured folder that is a link, and one under a link.
    symlink(scratch.root.join("outside"), scratch.root.join("Downloads")).unwrap();
    file(&scratch, "moved/Projects/app", 4096);
    symlink(scratch.root.join("moved"), scratch.root.join("Documents")).unwrap();

    let scan = scan(&scratch);

    assert_eq!(part(&scan, Kind::Media), Some((on_disk(&own), false)));
    assert_eq!(part(&scan, Kind::Downloads), Some((0, true)));
    assert_eq!(part(&scan, Kind::Projects), Some((0, true)));
    assert_eq!(part(&scan, Kind::Documents), Some((0, true)));
    assert!(scan.unread && !scan.stopped);
}

#[test]
fn a_folder_opens_only_as_itself() {
    let scratch = Scratch::new();
    let plain = file(&scratch, "plain", 1);
    symlink(&scratch.root, scratch.root.join("link")).unwrap();

    // As after a listed folder was swapped for a link or a file.
    assert!(directory(&scratch.root.join("link")).is_err());
    assert!(directory(&plain).is_err());
    assert!(directory(&scratch.root).is_ok());
}

#[test]
fn a_file_in_place_of_a_folder_is_a_gap() {
    let scratch = Scratch::new();
    file(&scratch, "Videos", 4096);

    let scan = scan(&scratch);

    assert_eq!(part(&scan, Kind::Media), Some((0, true)));
    assert!(scan.unread);
}

#[test]
fn a_part_of_several_folders_is_short_if_any_of_them_is() {
    for (broken, whole) in [("Videos", "Pictures"), ("Music", "Videos")] {
        let scratch = Scratch::new();
        file(&scratch, broken, 1);
        let one = file(&scratch, &format!("{whole}/one"), 4096);

        assert_eq!(
            part(&scan(&scratch), Kind::Media),
            Some((on_disk(&one), true)),
            "{broken}"
        );
    }
}

#[test]
fn a_folder_that_cannot_be_read_is_said() {
    let scratch = Scratch::new();
    let own = file(&scratch, "Videos/own", 4096);
    file(&scratch, "Videos/shut/big", 65536);
    let shut = scratch.root.join("Videos/shut");
    fs::set_permissions(&shut, Permissions::from_mode(0o000)).unwrap();
    let after = file(&scratch, "Downloads/after", 4096);

    let scan = scan(&scratch);
    fs::set_permissions(&shut, Permissions::from_mode(0o700)).unwrap();

    assert_eq!(part(&scan, Kind::Media), Some((on_disk(&own), true)));
    // The gap is that part's alone.
    assert_eq!(part(&scan, Kind::Downloads), Some((on_disk(&after), false)));
    assert!(scan.unread && !scan.stopped);
}

#[test]
fn a_file_that_cannot_be_looked_at_is_said() {
    let scratch = Scratch::new();
    file(&scratch, "Videos/list-only/one", 4096);
    let folder = scratch.root.join("Videos/list-only");
    // Its names can be listed, but nothing in it can be asked about.
    fs::set_permissions(&folder, Permissions::from_mode(0o400)).unwrap();

    let scan = scan(&scratch);
    fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();

    assert_eq!(part(&scan, Kind::Media), Some((0, true)));
}

#[test]
fn what_vanishes_during_the_scan_is_no_gap() {
    let scratch = Scratch::new();
    let gone = scratch.root.join("gone");
    let mut walk = walk(&scratch);

    // Listed, then removed before it was asked about.
    let error = walk.entry(&gone, 0).unwrap_err();
    walk.failed(&error);
    assert!(!walk.unread);
    // Opened, then removed before it was listed.
    fs::create_dir(&gone).unwrap();
    let open = directory(&gone).unwrap();
    fs::remove_dir(&gone).unwrap();
    assert_eq!(walk.size(&open, 0), 0);
    assert!(!walk.unread && !walk.stopped);
}

#[test]
fn too_many_entries_stop_the_scan() {
    let scratch = Scratch::new();
    file(&scratch, "Videos/one", 4096);
    file(&scratch, "Videos/two", 4096);
    file(&scratch, "Downloads/three", 4096);

    let enough = scan_with(&scratch, 3, LONG);
    assert!(!enough.stopped);
    assert_eq!(
        part(&enough, Kind::Downloads).map(|(_, at_least)| at_least),
        Some(false)
    );

    let short = scan_with(&scratch, 1, LONG);
    assert!(short.stopped && !short.unread);
    let (media, at_least) = part(&short, Kind::Media).unwrap();
    assert!(at_least && media == on_disk(&scratch.root.join("Videos/one")));
    assert_eq!(part(&short, Kind::Downloads), Some((0, true)));
}

#[test]
fn the_time_limit_stops_the_scan() {
    let scratch = Scratch::new();
    file(&scratch, "Videos/one", 4096);

    let scan = scan_with(&scratch, PLENTY, Duration::ZERO);

    assert!(scan.stopped);
    assert_eq!(part(&scan, Kind::Media), Some((0, true)));
}

#[test]
fn folders_deeper_than_the_limit_are_left() {
    let scratch = Scratch::new();
    let deepest = format!("Videos{}", "/d".repeat(MOST_DEPTH - 1));
    file(&scratch, &format!("{deepest}/in"), 4096);
    assert!(!scan(&scratch).stopped);

    file(&scratch, &format!("{deepest}/d/out"), 4096);
    let after = file(&scratch, "Downloads/after", 4096);
    let scan = scan(&scratch);
    assert!(scan.stopped && !scan.unread);
    assert_eq!(
        part(&scan, Kind::Media).map(|(_, at_least)| at_least),
        Some(true)
    );
    // What was read to its end after it is whole.
    assert_eq!(part(&scan, Kind::Downloads), Some((on_disk(&after), false)));
}

#[test]
fn another_drive_is_not_entered() {
    let scratch = Scratch::new();
    file(&scratch, "one", 4096);
    let mut walk = walk(&scratch);
    walk.mount += 1;

    assert_eq!(walk.size(&directory(&scratch.root).unwrap(), 0), 0);
    assert!(walk.unread);
}

/// Makes a real mount, in a namespace of its own inside the test wall, and runs
/// itself again there.
#[test]
fn a_mount_inside_a_folder_is_left_out() {
    const INSIDE: &str = "ROOK_TEST_MOUNTED_HOME";
    if let Some(home) = std::env::var_os(INSIDE) {
        let home = PathBuf::from(home);
        let scan = measure(&File::open(&home).unwrap(), PLENTY, LONG).unwrap();
        let own = on_disk(&home.join("Videos/own"));
        assert_eq!(on_disk(&home.join("Videos/drive/big")), 65536);
        assert_eq!(part(&scan, Kind::Media), Some((own, true)));
        return;
    }
    let scratch = Scratch::new();
    file(&scratch, "Videos/own", 4096);
    fs::create_dir(scratch.root.join("Videos/drive")).unwrap();
    let mounted = "mount -t tmpfs none \"$1\" && head -c 65536 /dev/zero >\"$1/big\" && \
                   exec \"$2\" storage::tests::a_mount_inside_a_folder_is_left_out --exact";
    let output = Command::new("unshare")
        .args([
            "--user",
            "--map-root-user",
            "--mount",
            "sh",
            "-c",
            mounted,
            "sh",
        ])
        .arg(scratch.root.join("Videos/drive"))
        .arg(std::env::current_exe().unwrap())
        .env(INSIDE, &scratch.root)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    let complained = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && said.contains("1 passed"),
        "{said}{complained}"
    );
}

#[test]
fn a_home_that_is_no_folder_of_the_owner_is_refused() {
    for home in [None, Some(""), Some("relative/home"), Some("/")] {
        let answer = usage(home.map(OsString::from), false);
        assert_eq!(answer.unwrap_err(), NO_HOME, "{home:?}");
    }
    let scratch = Scratch::new();
    let gone = scratch.root.join("gone").into_os_string();
    assert_eq!(usage(Some(gone), false).unwrap_err(), NOT_MEASURED);
}

// The only test that takes the lock, so that no other can make it busy.
#[test]
fn one_scan_at_a_time_and_only_when_asked() {
    let scratch = Scratch::new();
    file(&scratch, "home/Videos/one", 4096);
    symlink(scratch.root.join("home"), scratch.root.join("linked")).unwrap();
    let home = || Some(scratch.root.join("linked").into_os_string());

    let unasked = usage(home(), false).unwrap();
    assert!(unasked.scan.is_none() && unasked.total >= unasked.used);
    let held = SCANNING.lock().unwrap();
    assert_eq!(usage(home(), true).unwrap_err(), BUSY);
    assert!(usage(home(), false).is_ok());
    drop(held);
    assert_eq!(usage(home(), true).unwrap().scan.unwrap().parts.len(), 1);

    let panicked = std::thread::spawn(|| {
        let _held = SCANNING.lock().unwrap();
        panic!("a scan that failed");
    });
    assert!(panicked.join().is_err());
    assert!(usage(home(), true).unwrap().scan.is_some());
}

#[test]
fn the_disk_is_counted_as_df_does() {
    let scratch = Scratch::new();
    let mut stats = statfs(&File::open(&scratch.root).unwrap()).unwrap();
    (stats.f_frsize, stats.f_blocks) = (4096, 100);
    (stats.f_bfree, stats.f_bavail) = (40, 30);
    stats.f_type = BTRFS;

    let usage = space(&stats);

    assert_eq!(
        (usage.total, usage.used, usage.free),
        (409_600, 245_760, 122_880)
    );
    assert!(usage.btrfs);
    stats.f_type = 0xEF53;
    stats.f_bfree = 200;
    let odd = space(&stats);
    assert!(!odd.btrfs && odd.used == 0);
}

#[test]
fn no_name_leaves_the_backend() {
    let scratch = Scratch::new();
    file(&scratch, "Documents/Projects/secret-plan/notes", 4096);
    file(&scratch, ".ollama/models/hidden-model", 4096);
    let mut usage = space(&statfs(&File::open(&scratch.root).unwrap()).unwrap());
    usage.scan = Some(scan(&scratch));

    let said = serde_json::to_string(&usage).unwrap();

    for name in ["secret", "notes", "hidden", "ollama", "/"] {
        assert!(!said.contains(name), "{name} in {said}");
    }
    let said: Value = serde_json::from_str(&said).unwrap();
    let kinds: Vec<&Value> = said["scan"]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["kind"])
        .collect();
    assert_eq!(
        kinds,
        [&json!("models"), &json!("projects"), &json!("documents")]
    );
}

// HOME is the test wall's own, and only free space is asked for.
#[test]
fn the_window_can_ask_for_the_disk() {
    use crate::tests::{call, main_window};
    use tauri::test::{mock_builder, mock_context, noop_assets};

    let app = crate::register(mock_builder())
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = main_window(&app);

    let answer = call(&window, "disk_usage", json!({ "scan": false })).unwrap();
    assert_eq!(answer["scan"], Value::Null);
    assert!(answer["total"].as_u64().unwrap() > 0);
    let refused = call(&window, "disk_usage", json!({ "scan": "/etc" })).unwrap_err();
    assert!(refused.to_string().contains("invalid args"), "{refused}");
}
