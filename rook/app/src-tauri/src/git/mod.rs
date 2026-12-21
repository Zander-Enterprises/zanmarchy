//! Rook's Git screen runs the installed `git` program. Everything goes through
//! `run`, and dangerous actions through `confirm`. See docs/rook-git.md.
//
// Parallel branches add lines here: one module per line, new ones at the end.
pub mod confirm;
pub mod run;
