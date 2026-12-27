//! Tests for the manager's loop, with a stand-in crew.

use std::collections::HashMap;
use std::sync::Barrier;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::super::plan::testing::task;
use super::*;

/// What the stand-in coder or reviewer does with one try of a task.
#[derive(Clone)]
enum Does {
    Fails,
    Breaks,
    Finds,
    LosesItsSource,
    CannotBeChecked,
    CannotBeKept,
    Panics,
    Stops,
    Pauses,
}

#[derive(Default)]
struct Stage {
    /// What goes wrong in a task's tries, first to last. After them all is well.
    script: Mutex<HashMap<&'static str, Vec<Does>>>,
    /// Each try: the source, the task and how many findings it was given.
    tries: Mutex<Vec<(String, String, usize)>>,
    kept: Mutex<Vec<String>>,
    keeping: AtomicUsize,
    /// Coders wait here for each other, which shows that they work at once.
    together: Option<Barrier>,
}

impl Stage {
    fn with(script: &[(&'static str, &[Does])]) -> Stage {
        let script = script.iter().map(|(task, does)| (*task, does.to_vec()));
        Stage {
            script: Mutex::new(script.collect()),
            ..Stage::default()
        }
    }

    /// Takes the task's next mishap, if it is one of the `kinds`.
    fn next(&self, task: &Task, kinds: fn(&Does) -> bool) -> Option<Does> {
        let mut script = lock(&self.script);
        let does = script.get_mut(task.name.as_str())?;
        does.first().is_some_and(kinds).then(|| does.remove(0))
    }

    fn tries_of(&self, name: &str) -> Vec<(String, usize)> {
        let tries = lock(&self.tries);
        let its = tries.iter().filter(|(_, task, _)| task == name);
        its.map(|(source, _, found)| (source.clone(), *found))
            .collect()
    }
}

impl Crew for Stage {
    fn code(
        &self,
        source: &Source,
        task: &Task,
        findings: &[String],
        control: &Control,
    ) -> Result<Work, Trouble> {
        let one = (source.name.clone(), task.name.clone(), findings.len());
        lock(&self.tries).push(one);
        if let Some(barrier) = &self.together {
            barrier.wait();
        }
        let while_coding = |does: &Does| {
            !matches!(
                does,
                Does::Finds | Does::CannotBeChecked | Does::CannotBeKept
            )
        };
        match self.next(task, while_coding) {
            Some(Does::Fails) => return Err(Trouble::Failed("it gave up".into())),
            Some(Does::Breaks) => return Err(Trouble::Broken("no such branch".into())),
            Some(Does::LosesItsSource) => return Err(Trouble::SourceGone("offline".into())),
            Some(Does::Panics) => panic!("a stand-in crash"),
            Some(Does::Stops) => control.stop(),
            Some(Does::Pauses) => control.pause(),
            _ => {}
        }
        Ok(Work {
            change: task.name.clone(),
            checks: String::new(),
        })
    }

    fn review(&self, task: &Task, _: &Work, _: &Control) -> Result<Verdict, String> {
        match self.next(task, |does| {
            matches!(does, Does::Finds | Does::CannotBeChecked)
        }) {
            Some(Does::Finds) => Ok(Verdict::Findings("it is wrong".into())),
            Some(_) => Err("no reviewer".into()),
            None => Ok(Verdict::Pass),
        }
    }

    fn keep(&self, task: &Task) -> Result<(), String> {
        assert_eq!(self.keeping.fetch_add(1, Ordering::SeqCst), 0);
        thread::sleep(Duration::from_millis(5));
        self.keeping.fetch_sub(1, Ordering::SeqCst);
        if self
            .next(task, |does| matches!(does, Does::CannotBeKept))
            .is_some()
        {
            return Err("it doesn't fit".into());
        }
        lock(&self.kept).push(task.name.clone());
        Ok(())
    }
}

fn source(name: &str, suits: Size) -> Source {
    Source {
        name: name.into(),
        suits,
    }
}

fn small(name: &str) -> Source {
    source(name, Size::Small)
}

fn run_all(tasks: Vec<Task>, sources: &[Source], stage: &Stage) -> Vec<State> {
    run(
        &Plan { tasks },
        sources,
        stage,
        &Control::default(),
        &|_, _| {},
    )
    .tasks
}

fn done(source: &str) -> State {
    State::Done {
        source: source.into(),
    }
}

fn is_done(state: &State) -> bool {
    matches!(state, State::Done { .. })
}

#[test]
fn every_source_works_at_the_same_time() {
    // Each coder waits until all three have begun: one at a time would hang.
    let stage = Stage {
        together: Some(Barrier::new(3)),
        ..Stage::default()
    };
    let tasks = ["a", "b", "c"].map(|name| task(name, Size::Small, &[]));
    let sources = [small("one"), small("two"), source("three", Size::Large)];
    let ends = run_all(tasks.into(), &sources, &stage);
    assert!(ends.iter().all(is_done), "{ends:?}");
    let mut used: Vec<_> = lock(&stage.tries).iter().map(|one| one.0.clone()).collect();
    used.sort();
    assert_eq!(used, ["one", "three", "two"]);
}

#[test]
fn a_task_begins_only_after_those_it_waits_for_are_kept() {
    let stage = Stage::default();
    let tasks = vec![
        task("last", Size::Small, &[1, 2]),
        task("middle", Size::Small, &[2]),
        task("first", Size::Small, &[]),
    ];
    run_all(tasks, &[small("one"), small("two")], &stage);
    assert_eq!(*lock(&stage.kept), ["first", "middle", "last"]);
}

#[test]
fn findings_go_back_to_a_coder_and_the_second_try_can_pass() {
    for mishap in [Does::Finds, Does::Fails, Does::Panics] {
        let stage = Stage::with(&[("a", &[mishap])]);
        let ends = run_all(vec![task("a", Size::Small, &[])], &[small("one")], &stage);
        assert_eq!(ends, [done("one")]);
        assert_eq!(stage.tries_of("a"), [("one".into(), 0), ("one".into(), 1)]);
    }
}

#[test]
fn after_two_tries_a_task_is_stuck_and_what_does_not_need_it_goes_on() {
    let stage = Stage::with(&[("a", &[Does::Fails, Does::Finds])]);
    let tasks = vec![
        task("a", Size::Small, &[]),
        task("needs-a", Size::Small, &[0]),
        task("free", Size::Small, &[]),
    ];
    let ends = run_all(tasks, &[small("one")], &stage);
    let why = "it is wrong".into();
    assert_eq!(ends, [State::Stuck { why }, State::Waiting, done("one")]);
    assert_eq!(stage.tries_of("a").len(), MAX_TRIES);
    assert!(stage.tries_of("needs-a").is_empty());
}

#[test]
fn work_that_was_not_checked_or_does_not_fit_is_never_done() {
    for (mishap, why) in [
        (
            Does::CannotBeChecked,
            "it could not be checked: no reviewer",
        ),
        (Does::CannotBeKept, "it doesn't fit"),
        (Does::Breaks, "no such branch"),
    ] {
        let stage = Stage::with(&[("a", &[mishap])]);
        let ends = run_all(vec![task("a", Size::Small, &[])], &[small("one")], &stage);
        assert_eq!(ends, [State::Stuck { why: why.into() }]);
        assert!(lock(&stage.kept).is_empty());
    }
}

#[test]
fn a_lost_source_costs_the_task_no_try_and_gets_no_more_work() {
    let stage = Stage::with(&[("a", &[Does::LosesItsSource, Does::Fails])]);
    let sources = [source("big", Size::Large), small("one")];
    let ends = run_all(vec![task("a", Size::Large, &[])], &sources, &stage);
    // The small one takes the large task only once the large source is gone.
    assert_eq!(ends, [done("one")]);
    let tries = [("big".into(), 0), ("one".into(), 0), ("one".into(), 1)];
    assert_eq!(stage.tries_of("a"), tries);
}

#[test]
fn without_any_source_left_the_job_ends_with_its_tasks_waiting() {
    let stage = Stage::with(&[("a", &[Does::LosesItsSource])]);
    let ends = run_all(vec![task("a", Size::Small, &[])], &[small("one")], &stage);
    assert_eq!(ends, [State::Waiting]);
    let ends = run_all(vec![task("a", Size::Small, &[])], &[], &stage);
    assert_eq!(ends, [State::Waiting]);
}

#[test]
fn a_large_source_takes_large_tasks_first_and_then_small_ones() {
    let stage = Stage::default();
    let tasks = vec![task("s", Size::Small, &[]), task("l", Size::Large, &[])];
    run_all(tasks, &[source("big", Size::Large)], &stage);
    assert_eq!(*lock(&stage.kept), ["l", "s"]);
}

#[test]
fn a_stop_keeps_nothing_more_and_begins_nothing_new() {
    let stage = Stage::with(&[("a", &[Does::Stops])]);
    let tasks = vec![task("a", Size::Small, &[]), task("b", Size::Small, &[])];
    let ends = run_all(tasks, &[small("one")], &stage);
    assert_eq!(ends, [State::Waiting, State::Waiting]);
    assert!(lock(&stage.kept).is_empty() && stage.tries_of("b").is_empty());
}

#[test]
fn a_stop_also_ends_a_source_that_waits_for_another_ones_task() {
    // The small source waits: both large tasks are for the large one.
    for _ in 0..50 {
        let stage = Stage::with(&[("a", &[Does::Stops])]);
        let tasks = vec![task("a", Size::Large, &[]), task("b", Size::Large, &[])];
        let sources = [small("one"), source("big", Size::Large)];
        let ends = run_all(tasks, &sources, &stage);
        assert_eq!(ends, [State::Waiting, State::Waiting]);
    }
}

#[test]
fn a_pause_finishes_what_runs_and_the_job_goes_on_later() {
    let stage = Stage::with(&[("a", &[Does::Pauses])]);
    let tasks = vec![task("a", Size::Small, &[]), task("b", Size::Small, &[])];
    let (plan, control) = (Plan { tasks }, Control::default());
    let (told, hears) = std::sync::mpsc::channel();
    thread::scope(|scope| {
        let tell = |at: usize, state: &State| told.send((at, state.clone())).unwrap();
        let sources = [small("one")];
        let (plan, control, stage) = (&plan, &control, &stage);
        let job = scope.spawn(move || run(plan, &sources, stage, control, &tell));
        // The first task ends although the job is paused by then.
        while hears.recv().unwrap() != (0, done("one")) {}
        assert!(hears.recv_timeout(Duration::from_millis(100)).is_err());
        control.go_on();
        assert!(job.join().unwrap().tasks.iter().all(is_done));
    });
}

#[test]
fn a_stop_ends_a_paused_job_and_can_not_be_taken_back() {
    let control = Control::default();
    control.pause();
    control.stop();
    control.go_on();
    assert!(control.is_stopped() && !control.may_begin());
}
