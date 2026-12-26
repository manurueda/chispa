//! Replays edits through a cache or an engine and compares every answer with a clean build.

#![forbid(unsafe_code)]

mod answer;
pub mod cli;
pub mod command;
mod disk;
mod errand;
mod facts;
mod git;
mod hunt;
mod lab;
mod layout;
mod oracle;
mod project;
mod prune;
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
pub use hunt::{Effort, Found, News, Rivals, Verdict, hunt};
pub use lab::{Lab, place};
pub use layout::Layout;
pub use project::Project;
pub use replay::{Bytes, CannotJudge, Pace};
pub use rng::Rng;
pub use sequence::sequence;
pub use specimen::{Change, Knob, Specimen};
pub use step::{Moment, Part, Signal, Step};
pub use system::System;
