//! Tests for the walk on several threads that looks through everything an engine
//! is shown: it must find what one thread finds, and do no more work.

use std::collections::{BTreeSet, HashSet};
use std::os::unix::net::UnixListener;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::*;
use crate::policy::paths::Entries;

/// Folders with more files than one batch holds, many small and deep ones, and
/// one to leave out.
fn tree(s: &Scratch) -> PathBuf {
    let top = s.project();
    for n in 0..700 {
        s.file(&top.join(format!("big/{n}")), "");
    }
    for n in 0..60 {
        s.file(&top.join(format!("many/{n}/a/b/file")), "");
    }
    for n in 0..30 {
        s.file(&top.join(format!("skip/{n}/file")), "");
    }
    top
}

/// The folder a walk goes into for this entry: every one but `skip`.
fn entered(path: &Path, meta: &std::fs::Metadata) -> Option<PathBuf> {
    (meta.is_dir() && !path.ends_with("skip")).then(|| path.to_path_buf())
}

#[test]
fn threads_judge_each_entry_of_the_entered_folders_once_and_no_other() {
    let s = Scratch::new("walk-steps");
    let top = tree(&s);
    let mut one_thread = BTreeSet::new();
    paths::walk(&top, &Entries::new(10_000, None), &mut |path, meta| {
        one_thread.insert(path.to_path_buf());
        Ok(entered(path, meta))
    })
    .unwrap();

    let judged = Mutex::new(Vec::new());
    let judge = |path: &Path, _: &std::fs::Metadata| {
        judged.lock().unwrap().push(path.to_path_buf());
        path.to_path_buf()
    };
    let mut visited = BTreeSet::new();
    let mut folders = HashSet::from([top.clone()]);
    let budget = Entries::new(one_thread.len(), None);
    paths::walk_judged(&top, &budget, &judge, &mut |path, meta, told| {
        assert_eq!(told, path, "another entry's verdict");
        assert!(folders.contains(path.parent().unwrap()), "{path:?} early");
        folders.extend(entered(path, meta));
        assert!(visited.insert(path.to_path_buf()), "{path:?} twice");
        Ok(entered(path, meta))
    })
    .unwrap();

    assert_eq!(visited, one_thread);
    let judged = judged.into_inner().unwrap();
    assert_eq!(judged.len(), one_thread.len());
    assert_eq!(judged.into_iter().collect::<BTreeSet<_>>(), one_thread);
}

#[test]
fn a_passed_limit_stops_the_threads_soon() {
    let s = Scratch::new("walk-limit");
    for n in 0..5000 {
        s.file(&s.project().join(n.to_string()), "");
    }
    let judged = AtomicUsize::new(0);
    let judge = |_: &Path, _: &std::fs::Metadata| {
        judged.fetch_add(1, Ordering::Relaxed);
    };
    let budget = Entries::new(10, Some("Start a project chat instead"));
    let mut visited = 0;
    let answer = paths::walk_judged(&s.project(), &budget, &judge, &mut |_, _, ()| {
        visited += 1;
        Ok(None)
    });
    let why = answer.unwrap_err().to_string();
    assert!(why.contains("more than 10 files"), "{why}");
    assert_eq!(visited, 10);
    // What the channel holds and no more: not the whole folder.
    let judged = judged.into_inner();
    assert!(judged < 4000, "{judged}");
}

#[test]
fn a_refusal_of_the_visit_ends_the_walk() {
    let s = Scratch::new("walk-refused");
    let top = tree(&s);
    let budget = Entries::new(10_000, None);
    let answer = paths::walk_judged(&top, &budget, &|_, _| (), &mut |_, _, ()| {
        Err(Refusal::new("stop here".into()))
    });
    assert_eq!(answer.unwrap_err().to_string(), "stop here");
}

/// The threads can't get ahead here: each waits with its first file until the
/// visit has refused, with every folder queued by then.
#[test]
fn a_refusal_leaves_the_queued_folders_alone() {
    const FOLDERS: usize = 2000;
    let s = Scratch::new("walk-queued");
    for n in 0..FOLDERS {
        s.file(&s.project().join(format!("{n}/file")), "");
    }
    let refused = AtomicBool::new(false);
    let judged = AtomicUsize::new(0);
    let judge = |path: &Path, _: &std::fs::Metadata| {
        if !path.ends_with("file") {
            return;
        }
        while !refused.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        judged.fetch_add(1, Ordering::SeqCst);
    };
    let mut queued = 0;
    let budget = Entries::new(10_000, None);
    let answer = paths::walk_judged(&s.project(), &budget, &judge, &mut |path, meta, ()| {
        queued += usize::from(meta.is_dir());
        if queued < FOLDERS {
            return Ok(entered(path, meta));
        }
        refused.store(true, Ordering::SeqCst);
        Err(Refusal::new("stop here".into()))
    });
    assert_eq!(answer.unwrap_err().to_string(), "stop here");
    // A few for each thread and each place in the channel, not one for each folder.
    let judged = judged.into_inner();
    assert!(judged < 200, "{judged}");
}

#[test]
fn a_thread_that_fails_refuses_the_walk_instead_of_hanging_it() {
    let s = Scratch::new("walk-panic");
    let top = tree(&s);
    let budget = Entries::new(10_000, None);
    let judge = |path: &Path, _: &std::fs::Metadata| {
        assert!(!path.ends_with("350"), "made up to fail");
    };
    let answer = paths::walk_judged(&top, &budget, &judge, &mut |path, meta, ()| {
        Ok(entered(path, meta))
    });
    let why = answer.unwrap_err().to_string();
    assert!(why.contains("failed"), "{why}");
}

/// The threads look at most entries, so what they find is held against what one
/// thread finds, for every kind of private place.
#[test]
fn the_survey_leaves_out_what_one_look_after_another_leaves_out() {
    let s = Scratch::new("walk-s");
    let home = s.home();
    let policy = s.policy();
    for place in policy.every_denied_place(&home.join("Documents")) {
        s.file(&place.join("secret"), "made up");
    }
    let profile = home.join("Documents/some-app");
    s.file(&profile.join("Cookies"), "");
    let other_name = home.join("Documents/notes");
    s.hard_link(&home.join(".ssh/secret"), &other_name);
    for n in 0..300 {
        s.file(&home.join(format!("Documents/plain/{n}/file")), "");
    }
    s.link(&home.join(".ssh"), &home.join("Documents/a-link"));
    let socket = home.join("Documents/s");
    let _listening = UnixListener::bind(&socket).unwrap();
    s.adopt(&socket);

    let view = policy.view(&home, false).unwrap();
    let found = view.survey(&home, false, &|| false).unwrap();
    let mut left_out = HashSet::new();
    let mut covered = HashSet::new();
    paths::walk(&home, &Entries::new(100_000, None), &mut |path, meta| {
        match view.look(path, meta)? {
            crate::policy::Look::LeftOut => left_out.insert(path.to_path_buf()),
            crate::policy::Look::Covered => covered.insert(path.to_path_buf()),
            _ => return Ok(meta.is_dir().then(|| path.to_path_buf())),
        };
        Ok(None)
    })
    .unwrap();

    assert_eq!(found.left_out, left_out);
    assert_eq!(found.covered, covered);
    for path in [&home.join(".ssh"), &profile, &other_name] {
        assert!(left_out.contains(path), "{path:?}");
    }
    assert_eq!(covered, HashSet::from([socket]));
}
