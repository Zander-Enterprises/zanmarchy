//! The steps of the Git page that change a repository, while they run, so that
//! closing Rook can stop them and wait for them.

use std::sync::{Condvar, MutexGuard};
use std::time::Duration;

use super::run::Cancel;

/// How long closing Rook waits for what it stopped. Hooks get ten seconds to
/// stop before Git is killed.
pub(super) const CLOSE_LIMIT: Duration = Duration::from_secs(15);

/// A step under way. Each view keeps a list of them beside its other state,
/// under one lock, so that both change together.
pub(super) struct Work<T> {
    pub number: u64,
    pub repository: String,
    /// What tells the view's kinds of step apart.
    pub task: T,
    /// None when a stop could leave the files half changed.
    pub cancel: Option<Cancel>,
}

/// Takes the step with this number off the list.
pub(super) fn take_off<T>(works: &mut Vec<Work<T>>, ended: &Condvar, number: u64) {
    works.retain(|work| work.number != number);
    ended.notify_all();
}

/// Stops every step that can be stopped, and waits until all have ended.
pub(super) fn stop_and_wait<S, T>(
    state: MutexGuard<'_, S>,
    ended: &Condvar,
    works: fn(&S) -> &Vec<Work<T>>,
) {
    for cancel in works(&state).iter().filter_map(|work| work.cancel.as_ref()) {
        cancel.cancel();
    }
    let are_there = |state: &mut S| !works(state).is_empty();
    drop(ended.wait_timeout_while(state, CLOSE_LIMIT, are_there));
}
