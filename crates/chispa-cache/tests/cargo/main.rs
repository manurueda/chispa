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
mod linked;
mod links;
/// Nowhere else can we see what they look at. What that means for whoever uses them there is in `trusted`.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod macros;
mod made;
mod relink;
mod resume;
mod reuse;
mod review;
mod rustup;
/// Nowhere else do they leave anything for others: they run in every worktree, as `stale` has it.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod scripts;
mod shown;
mod stale;
mod targets;
mod tools;
mod tricks;
mod trouble;
mod trusted;
mod turns;
