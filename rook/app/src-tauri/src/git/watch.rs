//! Reads a repository's status again and again while it is on screen, and
//! reports when something changed. It asks Git instead of the kernel's file
//! events, which need a watch per folder and can be lost. See docs/rook-git.md.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use super::read::Reader;
use super::run::{Cancel, Git, GitError};
use super::status::Status;

/// The shortest wait between two reads.
const PAUSE: Duration = Duration::from_secs(2);
/// The rest is this many times as long as a read, so a large repository does
/// not keep the PC busy.
const REST: u32 = 20;

/// Stops when dropped.
pub struct Watch {
    ask: Sender<()>,
    cancel: Cancel,
}

impl Watch {
    /// Calls `report` from a thread of its own: once with the first status,
    /// then after every change and every `refresh`. A failure is reported
    /// once, until something else happens.
    pub fn start(
        git: Arc<Git>,
        repo: PathBuf,
        mut report: impl FnMut(Result<Status, GitError>) + Send + 'static,
    ) -> Watch {
        let (ask, asked) = mpsc::channel();
        let cancel = Cancel::new();
        let watch = Watch {
            ask,
            cancel: cancel.clone(),
        };
        std::thread::spawn(move || {
            let mut last = None;
            let mut wanted = true;
            // How long the read before took. Zero at first, so a slow first
            // read, from a cold disk, is not followed by a long rest.
            let mut before = Duration::ZERO;
            loop {
                // One read answers every request made before it starts.
                match take_all(&asked) {
                    Asked::Yes => wanted = true,
                    Asked::No => {}
                    Asked::Stop => return,
                }
                let started = Instant::now();
                let look = Reader::new(&git, &repo).cancel(&cancel).look();
                let took = started.elapsed();
                let timed_out = matches!(look, Err(GitError::TimedOut));
                let rest = rest_after(took, before, timed_out);
                before = took;
                let (status, seen) = match look {
                    Ok((status, seen)) => (Ok(status), Ok(seen)),
                    Err(GitError::Cancelled) => return,
                    Err(e) => (Err(e.clone()), Err(e)),
                };
                // A request made during the read is not answered by it: it
                // may have missed what the owner just did.
                let again = match take_all(&asked) {
                    Asked::Yes => true,
                    Asked::No => false,
                    Asked::Stop => return,
                };
                if (wanted && !again) || last.as_ref() != Some(&seen) {
                    report(status);
                    last = Some(seen);
                }
                if again {
                    wanted = true;
                    continue;
                }
                wanted = match asked.recv_timeout(rest) {
                    Ok(()) => true,
                    Err(RecvTimeoutError::Timeout) => false,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
            }
        });
        watch
    }

    /// The owner asked: read now, and report even if nothing changed.
    pub fn refresh(&self) {
        // The thread is gone only if `report` panicked.
        let _ = self.ask.send(());
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

enum Asked {
    Yes,
    No,
    /// The `Watch` was dropped.
    Stop,
}

fn take_all(asked: &Receiver<()>) -> Asked {
    let mut answer = Asked::No;
    loop {
        match asked.try_recv() {
            Ok(()) => answer = Asked::Yes,
            Err(TryRecvError::Empty) => return answer,
            Err(TryRecvError::Disconnected) => return Asked::Stop,
        }
    }
}

/// Goes by the faster of the last two reads, so that a single slow one does not
/// stop the refreshing for minutes. One that hit a time limit counts by itself.
///
/// Without an upper limit, which would let slow reads run almost back to back.
/// So after a command that hit its two-minute time limit, Rook waits at least
/// 40 minutes, or until the owner asks.
fn rest_after(read: Duration, before: Duration, timed_out: bool) -> Duration {
    let read = if timed_out { read } else { read.min(before) };
    (read * REST).max(PAUSE)
}

#[cfg(test)]
mod tests {
    use super::super::test_repo::{TestRepo, wait_for};
    use super::*;
    use std::fs;

    const SOON: Duration = Duration::from_secs(30);

    fn watch(r: &TestRepo, git: &Arc<Git>) -> (Watch, Receiver<Result<Status, GitError>>) {
        let (tell, told) = mpsc::channel();
        let watch = Watch::start(git.clone(), r.repo.clone(), move |status| {
            let _ = tell.send(status);
        });
        (watch, told)
    }

    #[test]
    fn changes_are_reported_and_nothing_else() {
        let r = TestRepo::new("watch");
        r.write("f", "1\n");
        r.commit_all();
        let (watch, told) = watch(&r, &r.git);
        assert_eq!(told.recv_timeout(SOON).unwrap().unwrap().total, 0);
        r.write("f", "2\n");
        let changed = told.recv_timeout(SOON).unwrap().unwrap();
        assert_eq!(changed.total, 1);
        // Changed again: the same status, but another diff.
        r.write("f", "3 and more\n");
        assert_eq!(told.recv_timeout(SOON).unwrap().unwrap(), changed);
        // Nothing happens, so nothing is said, until the owner asks.
        assert!(told.recv_timeout(PAUSE * 3).is_err());
        watch.refresh();
        assert_eq!(told.recv_timeout(SOON).unwrap().unwrap(), changed);
        // Dropped: the thread ends, and with it the sender it held.
        drop(watch);
        assert_eq!(
            told.recv_timeout(SOON).unwrap_err(),
            RecvTimeoutError::Disconnected
        );
    }

    #[test]
    fn requests_during_a_read_get_one_newer_read() {
        let r = TestRepo::new("watch-asked");
        r.write("f", "1\n");
        r.commit_all();
        let hold = r.root.join("hold");
        let held = r.root.join("held");
        let reads = r.root.join("reads");
        // While `hold` is there, a status waits after Git gave its answer.
        let git = r.git_after(&format!(
            "case \" $* \" in *' status '*)\n\
             echo read >> '{reads}'\n\
             if [ -e '{hold}' ]; then\n\
             git \"$@\"; code=$?; touch '{held}'\n\
             while [ -e '{hold}' ]; do sleep 0.02; done\n\
             exit $code\nfi ;;\nesac",
            reads = reads.display(),
            hold = hold.display(),
            held = held.display(),
        ));
        let (watch, told) = watch(&r, &git);
        assert_eq!(told.recv_timeout(SOON).unwrap().unwrap().total, 0);
        fs::write(&hold, "").unwrap();
        watch.refresh();
        wait_for(&held);
        // Git has answered already, and does not know of this change.
        r.write("f", "2\n");
        for _ in 0..10 {
            watch.refresh();
        }
        fs::remove_file(&hold).unwrap();
        // The next report is the newer read's, not the held one's.
        assert_eq!(told.recv_timeout(SOON).unwrap().unwrap().total, 1);
        // Ten requests made one read: the first, the held one, and this.
        assert!(told.recv_timeout(PAUSE / 2).is_err());
        let reads = fs::read_to_string(&reads).unwrap();
        assert_eq!(reads.lines().count(), 3);
    }

    #[test]
    fn only_repeated_slow_reads_and_timeouts_get_a_long_rest() {
        let seconds = Duration::from_secs;
        let fast = Duration::from_millis(5);
        assert_eq!(rest_after(fast, fast, false), PAUSE);
        // One slow read: the first of all, after a fast one, before a fast one.
        assert_eq!(rest_after(seconds(15), Duration::ZERO, false), PAUSE);
        assert_eq!(rest_after(seconds(15), fast, false), PAUSE);
        assert_eq!(rest_after(fast, seconds(15), false), PAUSE);
        // Two in a row: the faster one counts, and there is no upper limit.
        assert_eq!(rest_after(seconds(15), seconds(10), false), seconds(200));
        assert_eq!(rest_after(seconds(10), seconds(15), false), seconds(200));
        // A time limit counts at once, whatever came before.
        assert_eq!(rest_after(seconds(10), fast, true), seconds(200));
        assert_eq!(rest_after(seconds(120), fast, true), seconds(2400));
    }

    #[test]
    fn a_failure_is_reported_once() {
        let r = TestRepo::new("watch-failure");
        let git_folder = r.repo.join(".git");
        let (_watch, told) = watch(&r, &r.git);
        assert!(told.recv_timeout(SOON).unwrap().is_ok());
        fs::rename(&git_folder, r.root.join("away")).unwrap();
        assert!(told.recv_timeout(SOON).unwrap().is_err());
        assert!(told.recv_timeout(PAUSE * 3).is_err());
        fs::rename(r.root.join("away"), &git_folder).unwrap();
        assert!(told.recv_timeout(SOON).unwrap().is_ok());
    }
}
