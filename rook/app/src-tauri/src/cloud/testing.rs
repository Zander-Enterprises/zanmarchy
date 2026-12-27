//! The relay's stand-ins, for tests outside this module: never the gateway and
//! never the real keyring.

use std::time::Duration;

use super::client_tests::{Stand, answering, at, whole};
use super::key::Keyring;
use super::relay::Upstream;

/// What the stand-in keyring holds.
pub(crate) const KEY: &str = "made-up-gateway-key-123";

/// A gateway that answers every request with an empty object.
pub(crate) fn gateway() -> Stand {
    answering(whole(200, "{}"))
}

/// What a relay sends to `gateway` with, saying `yes` to each request or not.
pub(crate) fn upstream(gateway: &Stand, yes: bool) -> Upstream {
    let script = format!("printf %s {KEY}");
    Upstream {
        client: at(&gateway.address),
        keyring: Keyring::stand_in(Duration::from_secs(5), vec!["-c".into(), script.into()]),
        var: Box::new(|_| None),
        may_send: Box::new(move || yes),
    }
}
