//! Measures builds by the [benchmark
//! protocol](https://github.com/manurueda/chispa/blob/main/docs/benchmark-protocol.md).
//!
//! A [`Scenario`](scenario::Scenario) says what to measure. The rest exists so that nobody has to
//! remember the protocol: the order is random, a busy machine is refused, wrong results never count
//! as fast, and what failed is kept.

#![deny(unsafe_code)]

pub mod changes;
pub mod cli;
pub mod clients;
pub mod clock;
pub mod conclusions;
pub mod correct;
pub mod counts;
pub mod daemon;
pub mod edits;
pub mod environment;
pub mod history;
pub mod hunts;
pub mod launch;
pub mod machine;
pub mod measure;
pub mod memory;
pub mod night;
pub mod overhead;
pub mod plan;
pub mod prices;
pub mod privacy;
pub mod questions;
pub mod random;
pub mod readiness;
pub mod report;
pub mod results;
pub mod run;
pub mod scenario;
pub mod source;
pub mod stats;
pub mod summary;
mod sys;
pub mod table;
#[cfg(test)]
mod testing;
mod words;
pub mod workshop;
pub mod workspace;
