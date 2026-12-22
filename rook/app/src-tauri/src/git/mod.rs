//! Rook's Git screen runs the installed `git` program. Everything goes through
//! `run`, and dangerous actions through `confirm`. See docs/rook-git.md.
//
// Parallel branches add lines here: one module per line, new ones at the end.
pub mod confirm;
pub mod diff;
pub mod overwrite;
pub mod patch;
pub mod read;
pub mod run;
pub mod status;
#[cfg(test)]
mod test_repo;
pub mod watch;
