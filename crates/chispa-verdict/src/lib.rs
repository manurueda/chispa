//! Decides what a fast answer is worth: what a verdict is, how two answers compare, how trust is counted, when to
//! confirm, and how all of it is kept.
//!
//! Nothing here starts a process, opens a connection, prints or looks at the clock. Whoever calls does that, and
//! passes the time and the directories in.

#![forbid(unsafe_code)]

pub mod book;
pub mod compare;
pub mod costs;
mod disk;
#[cfg(test)]
mod examples;
pub mod flaky;
pub mod journal;
mod kept;
pub mod ledger;
pub mod message;
pub mod policy;
pub mod report;
pub mod secrets;
pub mod smaller;
pub mod time;
pub mod trial;
pub mod verdict;
