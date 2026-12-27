//! The cloud model behind the Vercel AI Gateway. Nothing in Rook calls it yet.
//! See docs/rook-cloud.md.

pub mod client;
pub mod key;
pub mod relay;

#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod relay_opencode_tests;
#[cfg(test)]
mod relay_tests;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

use std::process::{Child, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

/// How often a wait looks again.
const SLICE: Duration = Duration::from_millis(20);

/// How `child` ended, waiting until `deadline`. None if it still runs then.
fn ended_by(child: &mut Child, deadline: Instant) -> Option<ExitStatus> {
    loop {
        if let Some(status) = child.try_wait().ok()? {
            return Some(status);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(SLICE);
    }
}
