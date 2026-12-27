//! Rook's Git screen runs the installed `git` program. Everything goes through
//! `run`, and dangerous actions through `crate::confirm`. See docs/rook-git.md.
//
// Parallel branches add lines here: one module per line, new ones at the end.
pub mod branch;
pub mod changes;
pub mod chats;
pub mod clone;
pub mod closing;
pub mod commit;
pub mod copies;
pub mod diff;
pub mod discard;
pub mod exchange;
pub mod forge;
pub mod forgejo;
pub mod history;
mod host_api;
pub(crate) use host_api::github_last;
pub mod committed;
pub mod hosts;
mod index;
pub mod lines;
pub mod log;
pub mod merge;
pub mod merging;
pub mod overwrite;
pub mod patch;
pub mod read;
pub mod remember;
pub mod replace;
pub mod repos;
pub mod rule;
pub mod run;
pub mod screen;
mod shared_run;
pub mod stage;
pub mod stash;
pub mod status;
pub mod switch;
pub mod sync;
#[cfg(test)]
mod test_repo;
pub mod trash;
pub mod watch;
mod works;
pub mod worktrees;
