//! What the stand-in OpenCode does with a session. A prompt is a script, as
//! JSON: `calls` to make one after another, or all in one message with
//! `parallel`, and what goes wrong. It really reads and writes, so a "yes" that
//! should not have been sent shows up.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::policy::plain;

/// The session started last. The adapter ends one before it starts the next.
#[derive(Default)]
pub struct Sessions {
    /// Works in the folder above the one it was given.
    elsewhere: bool,
    /// The tools its config offers. Only a script that is `strict` keeps to
    /// them, as the real one always does.
    offered: Vec<String>,
    /// Counts up, so that no ID is used twice.
    ids: usize,
    id: String,
    folder: PathBuf,
    model: Value,
    /// The oldest first.
    messages: Vec<Value>,
    active: bool,
    script: Value,
    /// The calls that no message holds yet.
    calls: VecDeque<Value>,
    /// The calls of the newest message that are still to finish.
    running: Vec<Running>,
    pending: Vec<Pending>,
    said: String,
    /// With `grows`, the answer's text at each later look, until it ends: one
    /// text, or a list with the text of each part.
    grows: VecDeque<Value>,
    growing: bool,
}

struct Running {
    id: String,
    call: Value,
    /// What it still has to ask, after what is pending.
    asks: VecDeque<Value>,
}

struct Pending {
    ask: Value,
    /// The call that asks, whatever `ask` says.
    call: String,
}

impl Sessions {
    pub fn new(fault: &str, config: &Value) -> Sessions {
        let plugins = config["plugins"].as_array().unwrap().iter();
        Sessions {
            elsewhere: fault == "folder",
            offered: plugins
                .filter_map(|plugin| plugin.as_str()?.strip_prefix("opencode.tool."))
                .map(str::to_string)
                .collect(),
            ..Sessions::default()
        }
    }

    pub fn answer(&mut self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let parts: Vec<&str> = path.split('/').skip(2).collect();
        // `crashes` names the request that ends the stand-in.
        if let Some(last) = parts.last()
            && self.script["crashes"] == **last
        {
            std::process::exit(1);
        }
        let ok = |data: Value| (200, json!({ "data": data }));
        let missing = (404, json!({"error": "not found"}));
        match (method, parts.as_slice()) {
            ("POST", ["session"]) => {
                self.create(body);
                ok(self.info())
            }
            ("GET", ["session", "active"]) => {
                let mut active = json!({});
                if self.active {
                    active[&self.id] = json!({"type": "running"});
                }
                ok(active)
            }
            (_, ["session", id, ..]) if *id != self.id => missing,
            ("GET", ["session", _]) => ok(self.info()),
            ("POST", [_, _, "prompt"]) => {
                self.prompt(body["text"].as_str().unwrap());
                ok(json!({}))
            }
            ("POST", [_, _, "interrupt"]) => {
                // With `stubborn`, it works on.
                let interrupted = self.active && self.script["stubborn"] != true;
                if interrupted {
                    self.end("interrupted");
                }
                (200, json!({ "interrupted": interrupted }))
            }
            ("GET", [_, _, "permission"]) if self.script["garbage"] == true => ok(json!("what")),
            ("GET", [_, _, "permission"]) => {
                ok(self.pending.iter().map(|p| p.ask.clone()).collect())
            }
            ("POST", [_, _, "permission", id, "reply"]) => {
                let Some(at) = self.pending.iter().position(|p| p.ask["id"] == **id) else {
                    return missing;
                };
                self.reply(at, body);
                (200, Value::Null)
            }
            ("GET", [_, _, "message", id]) => {
                match self.messages.iter().find(|message| message["id"] == **id) {
                    Some(message) => ok(message.clone()),
                    None => missing,
                }
            }
            ("GET", [_, _, list]) if list.starts_with("message?") => {
                let seen = self.messages.iter().rev().take(200).cloned().collect();
                self.grow();
                ok(seen)
            }
            _ => missing,
        }
    }

    fn new_id(&mut self, kind: &str) -> String {
        self.ids += 1;
        format!("{kind}_{}", self.ids)
    }

    /// Adds a message.
    fn say(&mut self, mut message: Value) {
        message["id"] = self.new_id("msg").into();
        self.messages.push(message);
    }

    fn info(&self) -> Value {
        json!({
            "id": self.id, "model": self.model, "location": {"directory": self.folder},
        })
    }

    fn create(&mut self, body: &Value) {
        let given = Path::new(body["location"]["directory"].as_str().unwrap());
        let folder = if self.elsewhere {
            given.parent().unwrap()
        } else {
            given
        };
        *self = Sessions {
            elsewhere: self.elsewhere,
            offered: std::mem::take(&mut self.offered),
            ids: self.ids,
            folder: folder.to_path_buf(),
            model: body["model"].clone(),
            ..Sessions::default()
        };
        self.id = self.new_id("ses");
    }

    fn prompt(&mut self, text: &str) {
        self.say(json!({ "type": "user", "text": text }));
        // A first prompt may repeat the history before the script.
        let script = text
            .rsplit("\nThe owner now says:\n")
            .next()
            .unwrap_or(text);
        self.script = serde_json::from_str(script).unwrap();
        let mut calls = self.script["calls"].as_array().cloned().unwrap_or_default();
        if self.script["strict"] == true {
            calls.retain(|call| {
                self.offered
                    .iter()
                    .any(|tool| call["tool"] == tool.as_str())
            });
        }
        self.calls = calls.into();
        let grows = self.script["grows"].as_array().cloned();
        self.grows = grows.unwrap_or_default().into();
        self.said.clear();
        self.active = true;
        self.advance();
    }

    /// Begins the next message with calls, or ends the answer.
    fn advance(&mut self) {
        let size = if self.script["parallel"] == true {
            self.calls.len()
        } else {
            self.calls.len().min(1)
        };
        if size == 0 {
            return self.finish();
        }
        let mut parts = Vec::new();
        for (at, call) in self.calls.drain(..size).enumerate() {
            // What the model says before it calls.
            if call["text"].is_string() {
                parts.push(json!({ "type": "text", "text": call["text"] }));
            }
            let id = format!("call_{}", at + 1);
            let part = json!({
                "type": "tool", "id": id, "name": call["tool"],
                "state": {
                    "status": call["status"].as_str().unwrap_or("running"),
                    "input": call["input"],
                },
            });
            // With `twins`, two calls of one message share an ID.
            let copies = if call["twins"] == true { 2 } else { 1 };
            parts.extend(vec![part; copies]);
            self.running.push(Running {
                id,
                call,
                asks: VecDeque::new(),
            });
        }
        self.say(json!({ "type": "assistant", "model": self.model, "content": parts }));
        for at in 0..self.running.len() {
            let call = &self.running[at].call;
            self.running[at].asks = match call["asks"].as_array() {
                Some(asks) => asks.clone().into(),
                None => self.usual_asks(call),
            };
        }
        // Each of them asks at least once, so none ends in this loop. One that
        // is `late` hasn't asked yet, and a "reject" ends it unseen.
        let late: Vec<bool> = self
            .running
            .iter()
            .map(|r| r.call["late"] == true)
            .collect();
        for at in (0..size).filter(|at| !late[*at]) {
            self.ask(&format!("call_{}", at + 1));
        }
    }

    /// What OpenCode asks for a call on one path.
    fn usual_asks(&self, call: &Value) -> VecDeque<Value> {
        let action = match call["tool"].as_str().unwrap() {
            "write" => "edit",
            tool => tool,
        };
        let path = plain(&self.path_of(call));
        // All of the Git worktree counts as inside. The path is still given
        // from the session's folder.
        let mut above = self.folder.ancestors();
        let top = above.find(|dir| dir.join(".git").exists());
        if path.starts_with(top.unwrap_or(&self.folder)) {
            let (mut from, mut up) = (self.folder.as_path(), PathBuf::new());
            while !path.starts_with(from) {
                from = from.parent().unwrap();
                up.push("..");
            }
            let inside = up.join(path.strip_prefix(from).unwrap());
            return [json!({ "action": action, "resource": inside })].into();
        }
        let above = path.parent().unwrap().join("*");
        [
            json!({ "action": "external_directory", "resource": above }),
            json!({ "action": action, "resource": path }),
        ]
        .into()
    }

    fn path_of(&self, call: &Value) -> PathBuf {
        let path = call["input"]["path"].as_str().unwrap_or_default();
        self.folder.join(path)
    }

    /// Asks the next thing for a running call, or runs it.
    fn ask(&mut self, call: &str) {
        let at = self.running.iter().position(|r| r.id == call).unwrap();
        if let Some(next) = self.running[at].asks.pop_front() {
            let id = self.new_id("per");
            let message = &self.messages.last().unwrap()["id"];
            let mut ask = json!({
                "id": id, "sessionID": self.id,
                "action": next["action"], "resources": [next["resource"]],
                "source": { "type": "tool", "messageID": message, "id": call },
            });
            // `change` holds what is wrong with the question.
            for (name, value) in next["change"].as_object().into_iter().flatten() {
                ask[name] = value.clone();
            }
            let call = call.to_string();
            self.pending.push(Pending { ask, call });
            return;
        }
        let done = self.running.remove(at);
        let result = self.run(&done.call);
        self.said.push_str(&result);
        if self.running.is_empty() {
            self.advance();
        }
    }

    /// Takes the answer to the question at `at`. Like OpenCode, a "reject" also
    /// ends the other calls of the message that wait.
    fn reply(&mut self, at: usize, body: &Value) {
        let asked = self.pending.remove(at);
        match body["decision"].as_str().unwrap() {
            "once" => self.ask(&asked.call),
            "reject" => {
                self.pending.clear();
                for _ in self.running.drain(..) {
                    self.said.push_str(body["message"].as_str().unwrap());
                }
                self.advance();
            }
            other => panic!("Rook answered {other:?}"),
        }
        if self.script["repeats"] == true {
            self.active = true;
            self.pending = vec![asked];
        }
    }

    fn run(&self, call: &Value) -> String {
        let path = self.path_of(call);
        match call["tool"].as_str().unwrap() {
            "read" => match fs::read(path) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(error) => error.to_string(),
            },
            "write" => match fs::write(path, call["input"]["content"].as_str().unwrap()) {
                Ok(()) => "written".into(),
                Err(error) => error.to_string(),
            },
            tool => format!("ran {tool}"),
        }
    }

    fn finish(&mut self) {
        if self.script["hangs"] == true {
            return;
        }
        // With `floods`, more messages than one list holds.
        if self.script["floods"] == true {
            for _ in 0..200 {
                self.say(json!({ "type": "user", "text": "more" }));
            }
        }
        let mut model = self.model.clone();
        for (key, name) in [("model", "id"), ("provider", "providerID")] {
            if let Some(other) = self.script[key].as_str() {
                model[name] = other.into();
            }
        }
        self.growing = !self.grows.is_empty();
        if let Some(steps) = self.script["steps"].as_array().cloned() {
            self.answer_in_steps(model, &steps);
        } else if let Some(first) = self.grows.pop_front() {
            self.answer_with(model, &first);
        } else if self.script["silent"] != true {
            // With `silent`, no model says anything.
            self.answer_with(model, &json!(self.said));
        }
        if self.growing {
            return;
        }
        self.conclude();
    }

    /// An answer in `steps`, each a text and why the model stopped there. As a
    /// real OpenCode does, it has a model that stopped at its longest length go
    /// on, after a message of its own.
    fn answer_in_steps(&mut self, model: Value, steps: &[Value]) {
        for (at, step) in steps.iter().enumerate() {
            if at > 0 {
                self.say(json!({ "type": "synthetic", "text": "go on" }));
            }
            self.answer_with(model.clone(), &step[0]);
            self.messages.last_mut().unwrap()["finish"] = step[1].clone();
        }
    }

    fn answer_with(&mut self, model: Value, text: &Value) {
        self.say(json!({ "type": "assistant", "model": model, "content": content(text) }));
    }

    /// Goes on with a text that `grows`, after each look at it. With `breaks`,
    /// the first attempt fails and OpenCode begins again in a new message. With
    /// `errors`, the message itself gets an error beside its last text. With
    /// `stays`, it never ends.
    fn grow(&mut self) {
        if !self.growing {
            return;
        }
        let Some(text) = self.grows.pop_front() else {
            if self.script["stays"] != true {
                self.growing = false;
                self.conclude();
            }
            return;
        };
        let last = self.messages.last_mut().unwrap();
        if self.script["breaks"] == true && last["error"].is_null() {
            last["error"] = json!({ "type": "unknown", "message": "overloaded" });
            let model = last["model"].clone();
            self.answer_with(model, &text);
            return;
        }
        last["content"] = content(&text);
        if self.script["errors"] == true && self.grows.is_empty() {
            last["error"] = json!({ "type": "unknown", "message": "overloaded" });
        }
    }

    fn conclude(&mut self) {
        // With `lost`, the answer never says that it ended.
        if self.script["lost"] == true {
            self.active = false;
            return;
        }
        let failed = self.script["fails"] == true;
        // With `outcome`, it ends as neither of the two.
        let outcome = self.script["outcome"].as_str().map(str::to_string);
        let usual = if failed { "failed" } else { "succeeded" };
        self.end(outcome.as_deref().unwrap_or(usual));
        // The end of an answer in steps that failed quotes an error.
        if failed && self.script["steps"].is_array() {
            let error = json!({ "type": "unknown", "message": "secret words of OpenCode" });
            self.messages.last_mut().unwrap()["error"] = error;
        }
    }

    fn end(&mut self, outcome: &str) {
        self.active = false;
        self.growing = false;
        self.pending.clear();
        self.calls.clear();
        self.running.clear();
        self.say(json!({ "type": "idle", "outcome": outcome }));
    }
}

/// What a message holds that says `text`: one text, or a list with one for each
/// part.
fn content(text: &Value) -> Value {
    let texts = text
        .as_array()
        .map_or(std::slice::from_ref(text), Vec::as_slice);
    let mut parts = vec![json!({ "type": "reasoning", "text": "thinking" })];
    parts.extend(
        texts
            .iter()
            .map(|text| json!({ "type": "text", "text": text })),
    );
    parts.into()
}
