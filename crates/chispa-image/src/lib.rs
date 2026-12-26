//! Reads, checks and compares Mach-O files for arm64, whoever linked them.
//!
//! A linked file is a set of tables that describe each other. [`check`] says whether they still agree, and
//! names the rule that is broken when they do not. What it does not understand is reported as not checked,
//! never as fine.

#![forbid(unsafe_code)]

mod arm64;
mod budget;
pub mod compare;
mod debug_map;
mod exports;
mod fixups;
mod functions;
mod image;
mod jumps;
mod numbers;
mod objects;
mod registers;
mod report;
mod request;
pub mod rules;
#[cfg(test)]
mod samples;
mod signature;
mod start;
mod symbols;
mod unwind;

pub use compare::{Comparison, Conclusion, compare};
pub use objects::{ObjectFiles, Objects};
pub use report::{Finding, Report, Rule, Verdict};
pub use rules::check;
