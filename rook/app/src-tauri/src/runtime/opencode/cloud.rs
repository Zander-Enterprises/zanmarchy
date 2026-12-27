//! A server of OpenCode for the cloud model, which it reaches through a relay
//! of its own. Nothing in Rook starts one yet: see docs/rook-cloud.md.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::cloud::client::MODEL;
use crate::cloud::relay::{Failure, Failures, Relay, RelayAddress, Upstream};

/// The name in OpenCode of the one provider, which is the relay.
const PROVIDER: &str = "rook-cloud";
/// The tokens OpenCode plans with. They are not the model's measured figures.
const CONTEXT: u32 = 128_000;
const OUTPUT: u32 = 8_192;

/// One start of OpenCode for the cloud model. It is not a `Launch`, so nothing
/// that expects a model on this PC takes it.
#[derive(Clone)]
pub struct CloudLaunch {
    client: Client,
    relay: RelayAddress,
    /// The session's folder, and which folder was there.
    folder: PathBuf,
    folder_id: (u64, u64),
    /// The folder of this start, with OpenCode's copy of the chat.
    root: PathBuf,
    /// Why this start's relay refused.
    failures: Failures,
}

/// The cloud server Rook started last, with what ends with it.
pub(in crate::runtime) struct CloudLaunched {
    launch: CloudLaunch,
    /// `None` once OpenCode has ended.
    relay: Option<Relay>,
    folder: LaunchFolder,
    latest_request: u64,
}

impl CloudLaunched {
    pub(super) fn latest_request(&self) -> u64 {
        self.latest_request
    }
}

impl CloudLaunch {
    /// The model as OpenCode's API names it.
    pub fn model(&self) -> Value {
        json!({ "providerID": PROVIDER, "id": MODEL })
    }

    /// The tokens OpenCode plans with in this start.
    pub(crate) fn context(&self) -> u32 {
        CONTEXT
    }

    /// Refused once another folder stands at the path of the session's.
    pub(crate) fn check_folder(&self) -> Result<(), RuntimeError> {
        check_same_folder(&self.folder, self.folder_id)
    }

    /// Why the latest refused request got no answer, once.
    pub fn take_failure(&self) -> Option<Failure> {
        self.failures.take()
    }

    /// Whether both are the same start. The password is new for each one.
    fn is(&self, other: &str) -> bool {
        self.client.authorization == other
    }

    fn offer(&self) -> Offer<'static> {
        Offer {
            provider: PROVIDER,
            model: MODEL,
            base_url: self.relay.base_url(),
        }
    }
}

/// Nothing of a cloud server was ever meant to be local.
fn never_local(error: RuntimeError) -> RuntimeError {
    match error {
        RuntimeError::NotLocal(why) => RuntimeError::Start(why),
        error => error,
    }
}

/// Rook's config for a server whose one provider is `relay`. The token is the
/// relay's own, never the gateway key.
fn config(relay: RelayAddress, token: &str) -> Value {
    let provider = json!({
        "name": "DeepSeek through Rook",
        "package": PACKAGE,
        "settings": { "baseURL": relay.base_url(), "apiKey": token },
        "models": { MODEL: model_entry(CONTEXT, OUTPUT) },
    });
    // No chat uses this server yet, so it gets no `write`.
    config_with(PROVIDER, MODEL, provider, false)
}

impl Runtime {
    /// Starts OpenCode for the cloud model in the sandbox around the folder of
    /// `start`, with a relay that sends what `upstream` allows. The relay lives
    /// as long as that server. Like `opencode`, it stops the server that ran,
    /// and it gives up once `ended` says so.
    pub fn opencode_cloud(
        self: &Arc<Self>,
        upstream: Upstream,
        start: &Start,
        ended: &dyn Fn() -> bool,
    ) -> Result<CloudLaunch, RuntimeError> {
        self.opencode_cloud_for(self.next_request(), upstream, start, ended)
    }

    /// The same for the request numbered `request`, as `opencode_for` is.
    pub(crate) fn opencode_cloud_for(
        self: &Arc<Self>,
        request: u64,
        upstream: Upstream,
        start: &Start,
        ended: &dyn Fn() -> bool,
    ) -> Result<CloudLaunch, RuntimeError> {
        self.opencode_cloud_through(Relay::start(upstream), request, start, ended)
    }

    /// The same for the request numbered `request`, with the relay as its start
    /// came out. Every way out without a server drops the relay.
    pub(super) fn opencode_cloud_through(
        self: &Arc<Self>,
        relay: io::Result<Relay>,
        request: u64,
        start: &Start,
        ended: &dyn Fn() -> bool,
    ) -> Result<CloudLaunch, RuntimeError> {
        let relay =
            relay.map_err(|e| RuntimeError::Start(format!("no relay for the cloud model: {e}")))?;
        self.refuse_if_overtaken(request)?;
        let (address, token) = (relay.address(), relay.token().to_string());
        let port = address.socket().port();
        let folder_id = identity(start.folder())?;
        let server = self.prepare_server(&config(address, &token), port, start, ended)?;
        let launch = CloudLaunch {
            client: Client::new(server.program.addr, &server.password),
            relay: address,
            folder: start.folder().to_path_buf(),
            folder_id,
            root: server.root.clone(),
            failures: relay.failures(),
        };
        // Only so that one start at a time replaces the server: this one uses
        // no graphics card.
        let _turn = self.turn_unless(ended)?;
        self.refuse_if_overtaken(request)?;
        let started = self.run_server(server, &[&token], |folder| {
            *lock(&self.cloud) = Some(CloudLaunched {
                launch: launch.clone(),
                relay: Some(relay),
                folder,
                latest_request: request,
            });
        });
        started
            .and_then(|()| self.check_cloud(&launch))
            .and_then(|()| self.watch_cloud(&launch))
            .map_err(|error| {
                self.stop_opencode();
                never_local(error)
            })?;
        Ok(launch)
    }

    /// The checks of `wait_until_checked`, for the cloud model's one provider.
    fn check_cloud(&self, launch: &CloudLaunch) -> Result<(), RuntimeError> {
        self.wait_until_settled(|| self.check_cloud_offer(launch))?;
        let get = |path: &str| self.ask_cloud(launch, path);
        self.wait_until_settled(|| launch.offer().check_in_folder(&launch.folder, get))
            .map_err(|error| refused_folder(&launch.folder, error))
    }

    /// Checks once that the server is a known version and offers the relay's
    /// model and nothing else.
    fn check_cloud_offer(&self, launch: &CloudLaunch) -> Result<(), RuntimeError> {
        check_version(&self.ask_cloud(launch, "/api/info")?)?;
        launch.offer().check(|path| self.ask_cloud(launch, path))
    }

    /// One of the checks' questions.
    fn ask_cloud(&self, launch: &CloudLaunch, path: &str) -> Result<Value, RuntimeError> {
        let limit = self.config.opencode_check_limit;
        let current = || self.is_current_cloud(launch);
        self.send_to(&launch.client, &current, ("GET", path), None, limit)
    }

    /// Checks the server of `launch` again, before a conversation goes on in it.
    /// It never starts one. One that only didn't answer in time runs on; any
    /// other fault of it stops it.
    pub fn cloud_opencode_again(&self, launch: &CloudLaunch) -> Result<(), RuntimeError> {
        launch.check_folder()?;
        self.cloud_opencode_runs(launch)?;
        let checked = refuse_system_config(&self.config.opencode_system_config)
            .and_then(|()| self.check_cloud_offer(launch));
        match checked {
            Ok(()) => Ok(()),
            Err(error @ RuntimeError::TimedOut(_)) => Err(error),
            Err(error) => {
                self.discard_cloud_opencode(launch);
                Err(never_local(error))
            }
        }
    }

    /// Numbers a new request in a cloud conversation that runs already, as
    /// `opencode_asked_again` does, and forgets why an older one was refused.
    pub fn cloud_asked_again(&self, launch: &CloudLaunch) -> u64 {
        launch.failures.take();
        let request = self.next_request();
        let mut launched = lock(&self.cloud);
        let authorization = &launch.client.authorization;
        if let Some(launched) = launched.as_mut().filter(|l| l.launch.is(authorization)) {
            launched.latest_request = launched.latest_request.max(request);
        }
        request
    }

    /// Sends one of the requests in `ROUTES` to the server of `launch`.
    pub fn cloud_call(
        &self,
        launch: &CloudLaunch,
        method: &str,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, RuntimeError> {
        refuse_unless_route(method, path)?;
        let current = || self.is_current_cloud(launch);
        self.send_to(&launch.client, &current, (method, path), body, limit)
    }

    /// Ends what `session` does now, as `interrupt_opencode` does.
    pub fn interrupt_cloud_opencode(
        &self,
        launch: &CloudLaunch,
        session: &str,
    ) -> Result<(), RuntimeError> {
        let path = format!("/api/session/{session}/interrupt");
        let answer = self.cloud_call(launch, "POST", &path, None, INTERRUPT_LIMIT);
        answer.map(drop)
    }

    /// Ends the answers that the relay of `launch` is getting, if that server is
    /// still the one. Its OpenCode need not do anything, and no turn is waited
    /// for.
    pub fn stop_cloud_answers(&self, launch: &CloudLaunch) {
        let launched = lock(&self.cloud);
        let authorization = &launch.client.authorization;
        let meant = launched.as_ref().filter(|l| l.launch.is(authorization));
        if let Some(relay) = meant.and_then(|l| l.relay.as_ref()) {
            relay.stop_answers();
        }
    }

    /// Where the relay of the cloud server listens and its token, so that a test
    /// can send what OpenCode would.
    #[cfg(test)]
    pub(crate) fn cloud_relay_seen(&self) -> Option<(std::net::SocketAddr, String)> {
        let launched = lock(&self.cloud);
        let relay = launched.as_ref()?.relay.as_ref()?;
        Some((relay.address().socket(), relay.token().to_string()))
    }

    /// Ends the server of `launch`, if it is still the one, with its relay and
    /// folder. False if the folder stays.
    pub fn discard_cloud_opencode(&self, launch: &CloudLaunch) -> bool {
        let Ok(turn) = self.turn_unless(&|| !self.is_current_cloud(launch)) else {
            return is_folder_gone(&launch.root);
        };
        self.stop_if_current(self.is_current_cloud(launch), &launch.root, turn)
    }

    /// Closes the relay of the cloud server, if `is_meant` says so of the folder
    /// it works in, so that no request still goes out. It waits for no turn.
    /// Returns that server, which runs on.
    pub fn close_cloud_relay_where(&self, is_meant: &dyn Fn(&Path) -> bool) -> Option<CloudLaunch> {
        let mut launched = lock(&self.cloud);
        let meant = launched.as_mut().filter(|l| is_meant(&l.launch.folder))?;
        // Closed under the lock, as in `keep_relay`.
        meant.relay = None;
        Some(meant.launch.clone())
    }

    /// Ends that server: its relay at once, the rest when the turn is free.
    pub fn discard_cloud_opencode_where(&self, is_meant: &dyn Fn(&Path) -> bool) {
        if let Some(launch) = self.close_cloud_relay_where(is_meant) {
            self.discard_cloud_opencode(&launch);
        }
    }

    fn is_current_cloud(&self, launch: &CloudLaunch) -> bool {
        let launched = lock(&self.cloud);
        launched
            .as_ref()
            .is_some_and(|l| l.launch.is(&launch.client.authorization))
    }

    /// Whether the server of `launch` still runs.
    pub fn cloud_opencode_runs(&self, launch: &CloudLaunch) -> Result<(), RuntimeError> {
        if self.is_current_cloud(launch) && self.children.is_running(Name::OpenCode) {
            return Ok(());
        }
        Err(gone())
    }

    /// Closes the relay soon after its OpenCode ends by itself. Rook's own
    /// stops close it at once, in `forget_cloud`.
    fn watch_cloud(self: &Arc<Self>, launch: &CloudLaunch) -> Result<(), RuntimeError> {
        let runtime: Weak<Runtime> = Arc::downgrade(self);
        let authorization = launch.client.authorization.clone();
        let watch = move || {
            while runtime
                .upgrade()
                .is_some_and(|runtime| runtime.keep_relay(&authorization))
            {
                std::thread::sleep(TICK);
            }
        };
        let thread = std::thread::Builder::new().name("cloud-watch".into());
        // A stack that no system can give, so that a test sees the refusal.
        #[cfg(test)]
        let thread = match self.no_watch.load(Ordering::SeqCst) {
            true => thread.stack_size(1 << 60),
            false => thread,
        };
        thread
            .spawn(watch)
            .map(drop)
            .map_err(|e| RuntimeError::Start(format!("no watch over the relay: {e}")))
    }

    /// False once there is nothing left to watch of the start with
    /// `authorization`. Closes its relay if its OpenCode has ended.
    fn keep_relay(&self, authorization: &str) -> bool {
        let mut launched = lock(&self.cloud);
        let Some(launched) = launched.as_mut().filter(|l| l.launch.is(authorization)) else {
            return false;
        };
        if self.children.is_running(Name::OpenCode) {
            return true;
        }
        // Closed under the lock, so that a stop that comes meanwhile returns
        // only once the relay is closed.
        launched.relay = None;
        false
    }

    /// The part of `forget_opencode` for a cloud server: closes its relay, also
    /// if OpenCode did not end. False if its folder stays. On Rook's exit this
    /// is the main thread: closing the relay waits two seconds at most.
    pub(super) fn forget_cloud(&self, ended: bool, wait: Duration) -> bool {
        let Some(launched) = lock(&self.cloud).take() else {
            return true;
        };
        drop(launched.relay);
        launched.folder.let_go(ended, wait)
    }
}
