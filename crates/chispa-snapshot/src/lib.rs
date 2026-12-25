//! Names a version of the source, notices when it changes, and keeps shadow copies.
//!
//! A verdict is about one exact version of the source, so that version needs a [name](Id). It is
//! made of what the files contain and of nothing else: the same files have the same name committed,
//! staged or neither, in any worktree. [`Worktree::snapshot`] names what is on disk,
//! [`Worktree::staged`] what a commit would contain, and [`Environment`] the tools around them.
//!
//! Nobody stops typing while an engine works. [`Snapshot::changed_since`] says whether the files
//! are still those that were named, and a [`Shadow`] is a copy where they stay still.

#![forbid(unsafe_code)]

mod above;
mod arguments;
mod asked;
mod behind;
mod claim;
mod complete;
mod configurations;
mod content;
mod conversion;
mod environment;
mod error;
mod files;
mod found;
mod git;
mod id;
mod ignored;
mod incoming;
mod index;
mod key;
mod look;
mod memory;
mod names;
mod needs;
mod original;
mod paths;
mod pattern;
mod place;
mod pool;
mod read;
mod rules;
mod settings;
mod shadow;
mod shell;
mod snapshot;
mod stat;
mod stored;
#[cfg(test)]
mod tests;
mod tools;
mod tree;
mod variables;
mod wanted;
mod worktree;

pub use arguments::{chosen, given_variables};
pub use asked::NEWEST_RUSTUP;
pub use claim::{Claim, Kept};
pub use environment::{Environment, rustc, told_to_rustc, wrapper};
pub use error::Error;
pub use id::Id;
pub use ignored::LeftOut;
pub use key::Key;
pub use shadow::{Shadow, Updated};
pub use snapshot::Snapshot;
pub use variables::matters;
pub use worktree::Worktree;
