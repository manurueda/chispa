//! What people get: real Cargo in real worktrees, with a cache between it and rustc.
//!
//! Every test has a cache, a repository and a Cargo home of its own. What was compiled is not what our log
//! says, but what the compiler itself wrote down.

mod checks;
mod clippy;
pub(crate) mod desk;
#[cfg(target_os = "macos")]
mod full;
mod leftovers;
mod macros;
mod relink;
mod resume;
mod reuse;
mod review;
mod scripts;
mod stale;
mod tricks;
mod trouble;
mod turns;
