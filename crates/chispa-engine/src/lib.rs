//! The interface between Chispa and the engines that answer it.
//!
//! An engine turns one version of the source into an answer. It speaks in lines of JSON, one
//! [`Event`] each, and [`read`] turns those lines into an [`Answer`]. One rule is behind every
//! decision here: *"I cannot tell" never becomes "passed"*.

#![forbid(unsafe_code)]

mod answer;
mod cargo;
mod engine;
mod event;
mod external;
pub mod kit;
mod quick;

pub use answer::{Answer, Outcome, read};
pub use cargo::{Cargo, Package, Rustc, Target};
pub use engine::{Action, Around, Engine, Question};
pub use event::{CompileError, Description, Done, Event, Finish, Test, TestResult, Unanswered};
pub use external::External;
pub use quick::{Keep, Launch, NEWEST_CARGO, OLDEST_CARGO, Past, Quick, Reason, helper as quick_helper};
