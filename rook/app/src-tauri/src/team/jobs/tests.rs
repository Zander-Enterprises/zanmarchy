//! Tests for the one job that Rook runs: what the window hears of it, and what
//! it leaves.

use std::sync::Condvar;
use std::time::Duration;

use super::super::crew::tests::{Room, hands_in, says, written};
use super::*;
use crate::chat::tests::engine::Does;

/// What the window heard, and a way to wait for more of it.
#[derive(Clone, Default)]
struct Window(Arc<(Mutex<Vec<JobView>>, Condvar)>);

impl Window {
    fn hears(&self, view: &JobView) {
        self.0.0.lock().unwrap().push(view.clone());
        self.0.1.notify_all();
    }

    /// Waits until the last thing it heard is `right`.
    fn until(&self, right: impl Fn(&JobView) -> bool) -> JobView {
        let heard = self.0.0.lock().unwrap();
        let limit = Duration::from_secs(20);
        let is_not_there = |heard: &mut Vec<JobView>| !heard.last().is_some_and(&right);
        let waited = self.0.1.wait_timeout_while(heard, limit, is_not_there);
        let (heard, late) = waited.unwrap();
        assert!(!late.timed_out(), "{:?}", heard.last());
        heard.last().unwrap().clone()
    }

    fn end(&self) -> JobView {
        self.until(|view| !view.runs())
    }
}

fn jobs(room: &mut Room) -> (Jobs, Window) {
    let window = Window::default();
    let (hears, git) = (window.clone(), Arc::clone(&room.git));
    let desk = Desk {
        agents: room.take_desk(),
        git: Box::new(move || Ok(Arc::clone(&git))),
        words: Box::new(|| Ok(Words::new())),
        tell: Box::new(move |view| hears.hears(view)),
    };
    (Jobs::new(desk), window)
}

fn order(room: &Room, asked: &str, coders: &[&str]) -> Order {
    let coder = |model: &&str| Coder {
        model: model.to_string(),
        suits: Size::Large,
    };
    Order {
        project: "project".into(),
        repo: room.project(),
        asked: asked.into(),
        models: Models {
            manager: "manager".into(),
            reviewer: "reviewer".into(),
            coders: coders.iter().map(coder).collect(),
        },
    }
}

#[test]
fn a_job_runs_from_the_order_to_its_branch() {
    let mut room = Room::new("jobs-whole");
    room.plays("manager", [says(written(&[("one", "a.txt")]).to_string())]);
    room.plays("coder", [hands_in("a.txt", "new\n")]);
    room.plays("reviewer", [says("PASS")]);
    let (jobs, window) = jobs(&mut room);
    assert_eq!(jobs.look(), None);
    jobs.start(order(&room, "Change it", &["coder"])).unwrap();
    let end = window.end();
    assert_eq!((&end.phase, &end.left), (&Phase::Ended, &None));
    let branch = end.branch.clone().unwrap();
    assert!(branch.starts_with("rook/job-"), "{branch}");
    let source = "coder".into();
    assert_eq!(end.tasks[0].state, State::Done { source });
    assert_eq!(jobs.look(), Some(end));
    // The manager worked in the job's copy, not in the owner's folder.
    let folder = &room.stage("manager").log().starts[0];
    assert!(folder.ends_with("whole"), "{folder:?}");
}

#[test]
fn an_order_that_can_not_be_a_job_is_refused() {
    let mut room = Room::new("jobs-refused");
    let (jobs, _) = jobs(&mut room);
    let refused =
        |asked: &str, coders: &[&str]| jobs.start(order(&room, asked, coders)).unwrap_err();
    assert!(refused(" \n", &["coder"]).contains("say what"));
    assert!(refused(&"x".repeat(MAX_ASKED + 1), &["coder"]).contains("too long"));
    assert!(refused("x", &[]).contains("between one"));
    assert!(refused("x", &["a", "b", "c", "d", "e", "f", "g", "h", "i"]).contains("between one"));
    assert!(refused("x", &["coder", "coder"]).contains("only once"));
    assert_eq!(jobs.look(), None);
}

#[test]
fn a_job_without_a_plan_fails_and_leaves_nothing() {
    let mut room = Room::new("jobs-noplan");
    room.plays("manager", [says("No.")]);
    room.plays("manager", [says("No.")]);
    let (jobs, window) = jobs(&mut room);
    jobs.start(order(&room, "x", &["coder"])).unwrap();
    let end = window.end();
    assert!(matches!(&end.phase, Phase::Failed { why } if why.contains("no usable plan")));
    assert_eq!((end.branch, end.left), (None, None));
}

#[test]
fn a_running_job_can_be_paused_and_stopped_and_is_the_only_one() {
    let mut room = Room::new("jobs-stop");
    room.plays("manager", [says(written(&[("one", "a.txt")]).to_string())]);
    room.plays("coder", [hands_in("a.txt", "new\n")]);
    room.plays("reviewer", [Does::Wait]);
    let reviewer = room.stage("reviewer");
    let (jobs, window) = jobs(&mut room);
    jobs.start(order(&room, "x", &["coder"])).unwrap();
    while reviewer.log().waits == 0 {
        thread::sleep(Duration::from_millis(5));
    }
    let second = jobs.start(order(&room, "y", &["coder"]));
    assert!(second.unwrap_err().contains("running already"));
    jobs.pause(true);
    window.until(|view| view.is_paused);
    jobs.pause(false);
    window.until(|view| !view.is_paused);
    jobs.stop();
    let end = window.end();
    assert!(end.is_stopped && end.phase == Phase::Ended && end.branch.is_none());
    // What the coder had begun is still there for the owner.
    let left = PathBuf::from(end.left.unwrap());
    assert!(left.join("one/a.txt").exists());
    // Nothing changes a job that has ended.
    jobs.pause(true);
    assert!(!jobs.look().unwrap().is_paused);
}

#[test]
fn a_model_that_is_lost_is_named_with_the_reason() {
    let mut room = Room::new("jobs-lost");
    room.plays("manager", [says(written(&[("one", "a.txt")]).to_string())]);
    let (jobs, window) = jobs(&mut room);
    jobs.start(order(&room, "x", &["nobody"])).unwrap();
    let end = window.end();
    let lost = Lost {
        source: "nobody".into(),
        why: "no such model".into(),
    };
    assert_eq!(end.lost, [lost]);
    assert_eq!(end.tasks[0].state, State::Waiting);
}
