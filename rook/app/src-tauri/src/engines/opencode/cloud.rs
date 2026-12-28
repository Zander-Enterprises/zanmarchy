//! The adapter for OpenCode with the cloud model, which it reaches through the
//! relay. It reads and no more, and takes no turn of the graphics card: see
//! "The cloud engine" in docs/rook-cloud.md.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::server::{Reached, Server};
use super::{Conversation, SETTLE, TOOLS, directory_of, failed};
use crate::cloud::client::MODEL;
use crate::cloud::relay::Upstream;
use crate::engines::{Engine, EngineError, EngineSession, Start};
use crate::policy::Tool;
use crate::runtime::opencode::CloudLaunch;
use crate::runtime::{Runtime, RuntimeError};

/// The read tool only, the first of the local ones.
fn tools() -> &'static [Tool] {
    &TOOLS[..1]
}

/// What the relay of one start sends with.
pub type NewUpstream = Box<dyn Fn() -> Upstream + Send>;

/// OpenCode for the cloud model.
pub struct Adapter {
    runtime: Arc<Runtime>,
    /// Asked at each start, since every relay gets its own.
    upstream: NewUpstream,
    /// As the local adapter's.
    request: Option<u64>,
    /// `SETTLE`, except in tests.
    settle: Duration,
}

impl Adapter {
    pub fn new(runtime: Arc<Runtime>, upstream: NewUpstream) -> Adapter {
        Adapter {
            runtime,
            upstream,
            request: None,
            settle: SETTLE,
        }
    }
}

impl Engine for Adapter {
    fn name(&self) -> &'static str {
        "opencode"
    }

    fn tools(&self) -> &'static [Tool] {
        tools()
    }

    fn start(
        &mut self,
        start: &Start,
        ended: &dyn Fn() -> bool,
    ) -> Result<Box<dyn EngineSession>, EngineError> {
        let directory = directory_of(&self.runtime, start)?;
        let request = self.request.take();
        let request = request.unwrap_or_else(|| self.runtime.next_request());
        let upstream = (self.upstream)();
        let launch = self
            .runtime
            .opencode_cloud_for(request, upstream, start, ended)
            .map_err(failed)?;
        if ended() {
            return Err(EngineError::Stopped);
        }
        let server = Cloud {
            runtime: Arc::clone(&self.runtime),
            launch,
        };
        let conversation = Conversation {
            directory,
            folder: start.folder(),
            model: MODEL,
            expected_context: server.context(),
            settle: self.settle,
        };
        let opened = server.held(());
        conversation.begin(server.clone(), &opened)
    }

    fn keep_request(&mut self, request: u64) {
        self.request = Some(request);
    }
}

/// The server for the cloud model.
#[derive(Clone)]
struct Cloud {
    runtime: Arc<Runtime>,
    launch: CloudLaunch,
}

/// That server, which uses nothing of this PC that others wait for.
struct Open<'a>(&'a Cloud);

impl Server for Cloud {
    type Turn = ();
    type Open<'a> = Open<'a>;

    fn tools(&self) -> &'static [Tool] {
        tools()
    }

    /// The check waits for no turn, so there is nothing for `ended` to end.
    fn again(&self, _ended: &dyn Fn() -> bool) -> Result<Open<'_>, RuntimeError> {
        self.runtime.cloud_opencode_again(&self.launch)?;
        Ok(Open(self))
    }

    fn held(&self, (): ()) -> Open<'_> {
        Open(self)
    }

    fn asked_again(&self) -> u64 {
        self.runtime.cloud_asked_again(&self.launch)
    }

    fn context(&self) -> u32 {
        self.launch.context()
    }

    fn check_folder(&self) -> Result<(), RuntimeError> {
        self.launch.check_folder()
    }

    fn runs(&self) -> Result<(), RuntimeError> {
        self.runtime.cloud_opencode_runs(&self.launch)
    }

    fn interrupt(&self, session: &str) -> Result<(), RuntimeError> {
        // Rook's side first: a paid request must not depend on OpenCode.
        self.runtime.stop_cloud_answers(&self.launch);
        self.runtime.interrupt_cloud_opencode(&self.launch, session)
    }

    fn discard(&self) -> bool {
        self.runtime.discard_cloud_opencode(&self.launch)
    }

    fn why_no_answer(&self) -> Option<String> {
        self.launch.take_failure().map(|why| why.to_string())
    }

    /// It is never offered `write`, so no change is ever asked about.
    fn sees_changes_to(&self, _file: &Path) -> bool {
        false
    }
}

impl Reached for Open<'_> {
    type Turn = ();

    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError> {
        let cloud = self.0;
        cloud
            .runtime
            .cloud_call(&cloud.launch, method, path, body, limit)
    }

    fn model(&self) -> Value {
        self.0.launch.model()
    }

    fn source(&self) -> &str {
        MODEL
    }

    fn is_slow(&self) -> bool {
        false
    }

    fn into_turn(self) {}
}
