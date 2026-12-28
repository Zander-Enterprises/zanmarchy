//! What an adapter can ask for, also through `Conversation::start` as a real
//! one does.

use std::sync::Arc;

use super::*;
use crate::engines::{
    Answer, Conversation, Engine, EngineError, EngineSession, Event, RequestId, Start, Stopper,
};
use crate::policy::{Mode, Tool};
use crate::store::Folder;

/// An adapter whose engine only says where it works, and ends.
struct InSandbox {
    need: Need,
    started: bool,
}

struct Ended {
    folder: PathBuf,
}

impl Engine for InSandbox {
    fn name(&self) -> &'static str {
        "stand-in"
    }

    fn tools(&self) -> &'static [Tool] {
        &[]
    }

    fn kind(&self) -> crate::memory::EngineKind {
        crate::memory::EngineKind::Local
    }

    fn start(
        &mut self,
        start: &Start,
        unwanted: &dyn Fn() -> bool,
    ) -> Result<Box<dyn EngineSession>, EngineError> {
        let ready = start.sandbox(&self.need, unwanted)?;
        self.started = true;
        let failed = |e: io::Error| EngineError::Failed(e.to_string());
        let ended = run_with_limit(ready.command().map_err(failed)?, LIMIT).map_err(failed)?;
        let (status, output) = ended.expect("the sandbox didn't end in time");
        assert!(status.success(), "{status}");
        let folder = String::from_utf8(output).unwrap().trim().into();
        Ok(Box::new(Ended { folder }))
    }
}

impl EngineSession for Ended {
    fn folder(&mut self, _: &dyn Fn() -> bool) -> Result<PathBuf, EngineError> {
        Ok(self.folder.clone())
    }

    fn send(&mut self, _: &str, _: &str, _: &dyn Fn() -> bool) -> Result<Stopper, EngineError> {
        Err(EngineError::Stopped)
    }

    fn next_event(&mut self) -> Result<Event, EngineError> {
        Err(EngineError::Stopped)
    }

    fn answer(&mut self, _: &RequestId, _: Answer) -> Result<(), EngineError> {
        Err(EngineError::Stopped)
    }
}

fn converse(s: &Scratch, engine: &mut InSandbox) -> Result<Conversation, EngineError> {
    let folder = Folder::Project(s.project());
    let policy = Arc::new(s.policy());
    Conversation::start(engine, policy, &folder, Mode::AskAlways, s.var(&[]))
}

#[test]
fn a_conversation_starts_its_engine_in_the_sandbox_or_not_at_all() {
    test_wall::require();
    let s = Scratch::new("sandbox-engine");
    let mut engine = InSandbox {
        // Fails outside: only the sandbox has no `/run`.
        need: Need {
            args: ["-c", "test ! -e /run && pwd"].map(OsString::from).into(),
            ..Need::new("/usr/bin/sh")
        },
        started: false,
    };
    assert!(converse(&s, &mut engine).is_ok());
    assert!(engine.started);

    let ssh = s.home().join(".ssh");
    s.dir(&ssh);
    engine.need.read.push(ssh);
    engine.started = false;
    let refused = converse(&s, &mut engine).err();
    assert!(
        matches!(refused, Some(EngineError::Refused(_))),
        "{refused:?}"
    );
    assert!(!engine.started);
}

/// As OpenCode needs it: settings it can't change, and a folder to start in
/// that isn't the session's.
#[test]
fn an_engine_works_in_its_own_folder_and_can_not_change_rooks_settings() {
    test_wall::require();
    let s = Scratch::new("sandbox-own");
    let run = s.data().join("opencode/run");
    let settings = run.join("config/opencode/opencode.json");
    s.file(&settings, "{}");
    s.dir(&run.join("work"));
    let [new, config, log] =
        ["config/opencode/plugin.js", "config", "work/log"].map(|name| run.join(name));
    let need = Need {
        own_folder: Some(run.clone()),
        own_read_only: vec![run.join("config/opencode")],
        work_in: Some(run.join("work")),
        ..stand_in()
    };
    let work = run.join("work").display().to_string();
    let tries: [Try<'_>; 6] = [
        ("run", Path::new("pwd")),
        ("read", &settings),
        ("change", &settings),
        ("make", &new),
        ("move", &config),
        ("make", &log),
    ];
    let expected = [text(&work), text("{}"), None, None, None, done()];
    for folder in [s.home(), s.project()] {
        assert_eq!(tried(&s, &folder, &need, &tries), expected);
    }
}

#[test]
fn an_adapter_chooses_where_the_sign_in_file_appears() {
    test_wall::require();
    let s = Scratch::new("sandbox-sign-in-at");
    let codex = s.home().join(".codex");
    let usual = codex.join("auth.json");
    let run = s.data().join("opencode/run");
    let own = run.join("codex");
    s.dir(&own);
    for shown_in in [own, "/tmp/rook-codex".into()] {
        s.file(&usual, "codex's own");
        let need = Need {
            own_folder: Some(run.clone()),
            sign_in: Some(OwnSignIn {
                shown_in: Some(shown_in.clone()),
                ..own_sign_in(SignIn::Codex, &codex)
            }),
            ..stand_in()
        };
        let there = shown_in.join("auth.json");
        let tries: [Try<'_>; 3] = [("read", &there), ("read", &usual), ("change", &there)];
        let answers = tried(&s, &s.project(), &need, &tries);
        assert_eq!(answers, [text("codex's own"), None, done()]);
        // A renewed sign-in reaches the real file.
        let kept = fs::read_to_string(&usual).unwrap();
        assert_eq!(kept, "codex's ownchanged");
    }
}

#[test]
fn a_place_outside_what_the_engine_has_is_refused() {
    let s = Scratch::new("sandbox-outside");
    let run = s.data().join("opencode/run");
    s.dir(&run);
    let codex = s.home().join(".codex");
    s.file(&codex.join("auth.json"), SECRET);
    // An earlier engine could leave a link in a folder it writes.
    s.link(&s.home(), &run.join("link"));
    let program = s.project().join("engine");
    s.program(&program, "#!/bin/sh\n");
    let own = || Need {
        own_folder: Some(run.clone()),
        ..stand_in()
    };
    let mut needs = Vec::new();
    for path in [s.home(), run.join("link"), run.join("missing"), run.clone()] {
        let mut need = own();
        need.own_read_only.push(path);
        needs.push((need, "not in the engine's own folder"));
    }
    for path in [s.home(), run.join("link")] {
        let mut need = own();
        need.work_in = Some(path);
        needs.push((need, "not in the session's folder or the engine's own"));
    }
    let mut need = own();
    need.sign_in = Some(OwnSignIn {
        shown_in: Some("/usr/share".into()),
        ..own_sign_in(SignIn::Codex, &codex)
    });
    needs.push((need, "not in the engine's own folder or /tmp"));
    needs.push((Need::new("sh"), "is not a full path"));
    let mut need = Need::new(&program);
    need.writes = true;
    needs.push((need, "is in a folder it could write"));
    for (need, wanted) in needs {
        let answer = prepare(&s.policy(), &s.project(), &environment(&s), &need);
        let why = answer.expect_err(wanted).to_string();
        assert!(why.contains(wanted), "{why}");
    }
}

#[test]
fn a_debug_text_has_no_value_of_a_variable() {
    let s = Scratch::new("sandbox-debug");
    let need = Need {
        env: vec![("OPENCODE_PASSWORD".into(), SECRET.into())],
        ..stand_in()
    };
    let ready = launch(&s, &s.project(), &need);
    for text in [format!("{need:?}"), format!("{ready:?}")] {
        assert!(text.contains("OPENCODE_PASSWORD"), "{text}");
        assert!(!text.contains(SECRET), "{text}");
    }
}
