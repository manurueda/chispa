//! Replays edits through a cache or an engine and compares every answer with a clean build.

#![forbid(unsafe_code)]

mod answer;
pub mod cli;
pub mod command;
mod disk;
mod errand;
mod facts;
mod git;
mod history;
mod hunt;
mod lab;
mod layout;
mod oracle;
mod project;
mod replay;
mod report;
mod rng;
mod sequence;
mod shrink;
mod specimen;
mod step;
mod system;
#[cfg(test)]
mod toy;
mod tree;
mod worktree;

pub use errand::Errand;
pub use facts::{Difference, Facts, Transcript};
pub use history::{Commit, History};
pub use hunt::{Found, Rivals, Verdict, hunt};
pub use lab::{End, Family, Given, Lab, Until, place};
pub use layout::{Layout, Place};
pub use project::Project;
pub use replay::{Bytes, CannotJudge, Finding, Referee};
pub use report::{Report, Subject};
pub use rng::Rng;
pub use sequence::sequence;
pub use shrink::shrink;
pub use specimen::{Change, Knob, Specimen, Version};
pub use step::{Moment, PATIENCE_MS, Step};
pub use system::System;
pub use tree::{Entry, Times, Tree};
