//! Tests for a whole job, from the owner's words to the job's branch, with
//! stand-in models and a real Git.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use super::super::job::{State, run};
use super::super::plan::Size;
use super::*;
use crate::chat::tests::engine::{Does, MADE, Stage};
use crate::policy::testing::Scratch;

/// A project with a commit, and one stage for each model.
pub(in crate::team) struct Room {
    scratch: Scratch,
    pub git: Arc<Git>,
    stages: HashMap<&'static str, Stage>,
    desk: Desk,
    /// Whether the owner's chat is at work.
    owner: Arc<AtomicBool>,
}

const MODELS: [&str; 3] = ["manager", "coder", "reviewer"];

impl Room {
    pub fn new(name: &str) -> Room {
        let scratch = Scratch::new(&format!("crew-{name}"));
        scratch.file(&scratch.project().join("AGENTS.md"), "BIBLE-SAID");
        scratch.file(&scratch.project().join("a.txt"), "old\n");
        scratch.file(&scratch.project().join("b.txt"), "old\n");
        let settings = "[user]\n\tname = Test\n\temail = test@example.com\n";
        scratch.file(&scratch.home().join(".gitconfig"), settings);
        let env = vec![
            ("HOME".into(), scratch.home().into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ];
        let git = Arc::new(Git::with_env("git", env).unwrap());
        for words in [
            &["init", "--quiet"][..],
            &["add", "--all"],
            &["commit", "--quiet", "-mone"],
        ] {
            use crate::git::run::Args;
            let args = words[1..].iter();
            let args = args.fold(Args::new(words[0]), |args, word| args.opt(word));
            git.change(&scratch.project(), &args).unwrap();
        }
        for made in [".git", ".cache/rook-jobs"] {
            let at = if made == ".git" {
                scratch.project()
            } else {
                scratch.home()
            };
            scratch.adopt(&at.join(made));
        }
        let stages = HashMap::from(MODELS.map(|name| (name, Stage::default())));
        let of_model = stages.clone();
        let engine = move |model: &str| {
            let stage = of_model.get(model).ok_or("no such model")?;
            let mut chosen = stage.chosen(Some(model));
            chosen.max_message = 64 * 1024;
            Ok(chosen)
        };
        let owner = Arc::new(AtomicBool::new(false));
        let is_busy = Arc::clone(&owner);
        let desk = Desk::new(engine, scratch.var(&[]), move || {
            is_busy.load(Ordering::SeqCst)
        });
        Room {
            scratch,
            git,
            stages,
            desk,
            owner,
        }
    }

    pub fn project(&self) -> PathBuf {
        self.scratch.project()
    }

    pub fn stage(&self, model: &str) -> Stage {
        self.stages[model].clone()
    }

    /// For a job, which owns its desk.
    pub fn take_desk(&mut self) -> Desk {
        let none = Desk::new(|_| Err("taken".into()), |_| None, || false);
        std::mem::replace(&mut self.desk, none)
    }

    pub fn plays(&self, model: &str, steps: impl IntoIterator<Item = Does>) {
        self.stages[model].plays(steps.into_iter().chain([Does::Done(None)]));
    }

    /// What `model` was told, prompt by prompt.
    fn told(&self, model: &str) -> Vec<String> {
        let prompts = self.stages[model].log().prompts;
        prompts.into_iter().map(|(_, _, text)| text).collect()
    }

    fn copies(&self) -> Copies {
        let place = place(self.scratch.var(&[])).unwrap();
        Copies::begin(&self.git, &self.scratch.project(), &place, "job").unwrap()
    }

    /// Runs `plan` with the coder and the reviewer.
    fn run(&self, plan: &Plan, copies: &Copies, control: &Control) -> Vec<State> {
        let words = Words::from([("coder", "WORDS-SAID".to_string())]);
        let team = Team {
            desk: &self.desk,
            git: &self.git,
            copies,
            words: &words,
            reviewer: "reviewer".into(),
            taken: Mutex::default(),
        };
        let coder = Source {
            name: "coder".into(),
            suits: Size::Large,
        };
        run(plan, &[coder], &team, control, &|_, _| {}).tasks
    }
}

pub(in crate::team) fn written(tasks: &[(&str, &str)]) -> Value {
    let tasks: Vec<_> = tasks
        .iter()
        .map(|(name, file)| {
            json!({
                "name": name, "size": "small", "files": [file], "after": [],
                "change": "BRIEF-SAID", "leave_alone": "", "checked_by": "eye",
            })
        })
        .collect();
    json!({ "tasks": tasks })
}

fn planned(tasks: &[(&str, &str)]) -> Plan {
    Plan::read(&written(tasks).to_string()).unwrap()
}

/// An answer that hands in a file.
pub(in crate::team) fn hands_in(path: &str, text: &str) -> Does {
    says(format!("=== FILE {path} ===\n{text}=== END ===\n"))
}

/// A stand-in's words live as long as the test program.
pub(in crate::team) fn says(text: impl Into<String>) -> Does {
    Does::Say(Box::leak(text.into().into_boxed_str()))
}

fn read(folder: PathBuf, file: &str) -> String {
    fs::read_to_string(folder.join(file)).unwrap()
}

fn done() -> State {
    State::Done {
        source: "coder".into(),
    }
}

#[test]
fn a_job_goes_from_the_owners_words_to_a_branch_of_its_own() {
    let room = Room::new("whole");
    let control = Control::default();
    room.plays("manager", [says(written(&[("one", "a.txt")]).to_string())]);
    let folder = room.scratch.project();
    let words = Words::new();
    let made = plan(
        &room.desk,
        &words,
        "manager",
        &folder,
        "CHAT-SAID",
        &control,
    )
    .unwrap();
    let to_manager = &room.told("manager")[0];
    assert!(to_manager.contains("CHAT-SAID") && to_manager.contains("BIBLE-SAID"));

    room.plays("coder", [hands_in("a.txt", MADE), says("REASONING-SAID")]);
    room.plays("reviewer", [says("PASS")]);
    let copies = room.copies();
    assert_eq!(room.run(&made, &copies, &control), [done()]);
    assert_eq!(read(copies.whole(), "a.txt"), MADE);
    // The owner's own folder is as it was.
    assert_eq!(read(folder, "a.txt"), "old\n");

    let (to_coder, to_reviewer) = (&room.told("coder")[0], &room.told("reviewer")[0]);
    for text in [to_coder, to_reviewer] {
        assert!(text.contains("BIBLE-SAID") && text.contains("BRIEF-SAID"));
        assert!(!text.contains("CHAT-SAID"));
    }
    assert!(to_coder.contains("WORDS-SAID"));
    assert!(to_reviewer.contains("+one\n+two") && to_reviewer.contains("ran no tests"));
    assert!(!to_reviewer.contains("REASONING-SAID"));
}

#[test]
fn a_plan_that_can_not_be_used_goes_back_with_the_reason() {
    let room = Room::new("badplan");
    let ask = || {
        let folder = room.scratch.project();
        plan(
            &room.desk,
            &Words::new(),
            "manager",
            &folder,
            "x",
            &Control::default(),
        )
    };
    room.plays("manager", [says("I would rather not.")]);
    room.plays("manager", [says(written(&[("one", "a.txt")]).to_string())]);
    assert!(ask().is_ok());
    assert!(room.told("manager")[1].contains("there is no plan in the answer"));
    for _ in 0..MAX_TRIES {
        room.plays("manager", [says("No.")]);
    }
    assert!(matches!(ask(), Err(Trouble::Failed(_))));
}

#[test]
fn a_coder_changes_nothing_but_by_its_answer() {
    let room = Room::new("limits");
    let steps = [
        Does::Make("a.txt"),
        Does::Commands(1),
        hands_in("b.txt", MADE),
    ];
    room.plays("coder", steps);
    room.plays("coder", [hands_in("a.txt", MADE)]);
    room.plays("reviewer", [says("PASS")]);
    let copies = room.copies();
    let ends = room.run(&planned(&[("one", "a.txt")]), &copies, &Control::default());
    assert_eq!(ends, [done()]);
    assert_eq!(read(copies.whole(), "a.txt"), MADE);
    assert_eq!(read(copies.whole(), "b.txt"), "old\n");
    let log = room.stages["coder"].log();
    assert_eq!((log.writes, log.refused.len()), (0, 2));
    // It hears why its first answer could not be used.
    assert!(room.told("coder")[1].contains("not in the brief, so they may not be changed: b.txt"));
}

#[test]
fn an_agent_that_thinks_first_is_heard_to_its_end() {
    let room = Room::new("thinks");
    let thinks = || [Does::Think(true), Does::Think(false)];
    room.plays(
        "coder",
        thinks().into_iter().chain([hands_in("a.txt", MADE)]),
    );
    room.plays("reviewer", thinks().into_iter().chain([says("PASS")]));
    let copies = room.copies();
    let ends = room.run(&planned(&[("one", "a.txt")]), &copies, &Control::default());
    assert_eq!(ends, [done()]);
    assert_eq!(read(copies.whole(), "a.txt"), MADE);
}

#[test]
fn the_manager_and_the_reviewer_change_nothing() {
    let room = Room::new("readers");
    let plan_text = written(&[("one", "a.txt")]).to_string();
    room.plays("manager", [Does::Make("a.txt"), says(plan_text)]);
    let folder = room.scratch.project();
    let control = Control::default();
    let made = plan(&room.desk, &Words::new(), "manager", &folder, "x", &control).unwrap();
    assert_eq!(read(folder, "a.txt"), "old\n");
    room.plays("coder", [hands_in("a.txt", MADE)]);
    room.plays("reviewer", [Does::MakeWith("a.txt", "mine"), says("PASS")]);
    let copies = room.copies();
    assert_eq!(room.run(&made, &copies, &control), [done()]);
    assert_eq!(read(copies.whole(), "a.txt"), MADE);
    assert_eq!(room.stages["reviewer"].log().writes, 0);
}

#[test]
fn findings_reach_the_coder_and_its_second_try_is_kept() {
    let room = Room::new("findings");
    room.plays("coder", [hands_in("a.txt", "wrong\n")]);
    room.plays("reviewer", [says("FINDINGS\na.txt: it is wrong")]);
    room.plays("coder", [hands_in("a.txt", "right\n")]);
    room.plays("reviewer", [says("PASS")]);
    let copies = room.copies();
    let ends = room.run(&planned(&[("one", "a.txt")]), &copies, &Control::default());
    assert_eq!(ends, [done()]);
    assert_eq!(read(copies.whole(), "a.txt"), "right\n");
    let told = room.told("coder");
    assert!(!told[0].contains("it is wrong") && told[1].contains("a.txt: it is wrong"));
}

#[test]
fn a_coder_that_changes_nothing_twice_is_stuck() {
    let room = Room::new("lazy");
    for _ in 0..MAX_TRIES {
        room.plays("coder", [hands_in("a.txt", "old\n")]);
    }
    let ends = room.run(
        &planned(&[("one", "a.txt")]),
        &room.copies(),
        &Control::default(),
    );
    let why = "no file was changed".into();
    assert_eq!(ends, [State::Stuck { why }]);
    assert!(room.told("reviewer").is_empty());
}

#[test]
fn the_copies_go_in_the_cache_folder() {
    let of = |vars: &[(&str, &str)]| {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|(name, value)| (name.to_string(), value.into()))
            .collect();
        place(move |name| vars.get(name).cloned())
    };
    let home = ("HOME", "/home/user");
    let usual = Some("/home/user/.cache/rook-jobs".into());
    assert_eq!(of(&[home]), usual);
    assert_eq!(of(&[home, ("XDG_CACHE_HOME", "relative")]), usual);
    let moved = of(&[home, ("XDG_CACHE_HOME", "/tmp/c")]);
    assert_eq!(moved, Some("/tmp/c/rook-jobs".into()));
    assert_eq!(of(&[]), None);
}

#[test]
fn an_unclear_review_is_no_pass() {
    assert_eq!(verdict(" PASS \nwell done"), Ok(Verdict::Pass));
    let found = Verdict::Findings("a\nb".into());
    assert_eq!(verdict("FINDINGS\na\nb"), Ok(found));
    for answer in [
        "",
        "FINDINGS",
        "It looks good. PASS",
        "PASS?",
        "pass",
        "NOT PASS",
    ] {
        assert!(verdict(answer).is_err(), "{answer}");
    }
}

#[test]
fn an_answer_that_breaks_off_costs_a_try_and_not_the_model() {
    let room = Room::new("brokeoff");
    room.plays("coder", [Does::Crash]);
    room.plays("coder", [hands_in("a.txt", MADE)]);
    room.plays("reviewer", [says("PASS")]);
    let plan = planned(&[("one", "a.txt")]);
    let ends = room.run(&plan, &room.copies(), &Control::default());
    assert_eq!(ends, [done()]);
    assert!(room.told("coder")[1].contains("the engine has crashed"));
}

#[test]
fn a_reviewer_without_a_clear_answer_is_asked_once_more() {
    let room = Room::new("askagain");
    room.plays("coder", [hands_in("a.txt", MADE)]);
    room.plays("reviewer", [says("**PASS**")]);
    room.plays("reviewer", [says("PASS")]);
    room.plays("coder", [hands_in("b.txt", MADE)]);
    room.plays("reviewer", [says("Fine.")]);
    room.plays("reviewer", [Does::Crash]);
    let plan = planned(&[("one", "a.txt"), ("two", "b.txt")]);
    let ends = room.run(&plan, &room.copies(), &Control::default());
    assert_eq!(ends[0], done());
    assert!(matches!(&ends[1], State::Stuck { why } if why.contains("could not be checked")));
}

#[test]
fn a_change_too_long_for_the_reviewer_goes_back_to_the_coder() {
    let room = Room::new("toolong");
    room.plays(
        "coder",
        [hands_in(
            "a.txt",
            &format!("{}\n", "long ".repeat(20)).repeat(700),
        )],
    );
    room.plays("coder", [hands_in("a.txt", MADE)]);
    room.plays("reviewer", [says("PASS")]);
    let plan = planned(&[("one", "a.txt")]);
    let ends = room.run(&plan, &room.copies(), &Control::default());
    assert_eq!(ends, [done()]);
    assert!(room.told("coder")[1].contains("too long for the reviewer"));
}

#[test]
fn a_start_that_fails_once_costs_the_task_nothing() {
    let room = Room::new("startagain");
    room.stages["coder"].breaks("another chat has it");
    room.plays("coder", [hands_in("a.txt", MADE)]);
    room.plays("reviewer", [says("PASS")]);
    let ends = room.run(
        &planned(&[("one", "a.txt")]),
        &room.copies(),
        &Control::default(),
    );
    assert_eq!(ends, [done()]);
}

#[test]
fn an_agent_waits_until_the_owners_chat_is_done() {
    let room = Room::new("ownerfirst");
    room.plays("coder", [hands_in("a.txt", MADE)]);
    room.plays("reviewer", [says("PASS")]);
    room.owner.store(true, Ordering::SeqCst);
    let (coder, owner) = (room.stage("coder"), Arc::clone(&room.owner));
    let ends_chat = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let starts = coder.log().starts.len();
        owner.store(false, Ordering::SeqCst);
        starts
    });
    let ends = room.run(
        &planned(&[("one", "a.txt")]),
        &room.copies(),
        &Control::default(),
    );
    assert_eq!((ends_chat.join().unwrap(), ends), (0, vec![done()]));
}

#[test]
fn a_model_that_is_gone_leaves_its_task_waiting() {
    let mut room = Room::new("gone");
    room.desk.engine = Box::new(|_| Err("it is offline".into()));
    let ends = room.run(
        &planned(&[("one", "a.txt")]),
        &room.copies(),
        &Control::default(),
    );
    assert_eq!(ends, [State::Waiting]);
}

#[test]
fn a_stop_ends_a_coder_that_is_at_work() {
    let room = Room::new("stop");
    room.plays("coder", [Does::Wait, hands_in("a.txt", MADE)]);
    let (copies, control) = (room.copies(), Arc::new(Control::default()));
    let from_outside = Arc::clone(&control);
    let coder = room.stages["coder"].clone();
    let stops = std::thread::spawn(move || {
        while coder.log().waits == 0 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        from_outside.stop();
    });
    let ends = room.run(&planned(&[("one", "a.txt")]), &copies, &control);
    stops.join().unwrap();
    assert_eq!(ends, [State::Waiting]);
    assert_eq!(room.stages["coder"].log().stops, 1);
    assert_eq!(read(copies.whole(), "a.txt"), "old\n");
}

#[test]
fn rules_that_can_not_be_used_stop_the_task_at_once() {
    let room = Room::new("badrules");
    let copies = room.copies();
    let copy = copies.of_task(&room.git, "one").unwrap();
    fs::write(copy.join("AGENTS.md"), [0xff, 0xfe]).unwrap();
    let ends = room.run(&planned(&[("one", "a.txt")]), &copies, &Control::default());
    assert!(
        matches!(&ends[0], State::Stuck { why } if why.contains("AGENTS.md")),
        "{ends:?}"
    );
    assert!(room.told("coder").is_empty());
}
