//! The same tests with a Cargo of before 1.100, which keeps the libraries of a profile together, with those that nobody
//! uses any more. The later ones give each library a folder of its own.
//!
//! `CHISPA_OLDER_RUST` chooses another version, and 1.78 is the oldest one that we know. What each of them lacks is in
//! `docs/architecture/sharing.md`. A test that asks for it finds out by itself, with `desk::is_before`:
//!
//! ```text
//! CHISPA_OLDER_RUST=1.78.0 cargo test -p chispa-cache --test older
//! ```

#[path = "cargo/main.rs"]
mod cargo;

use cargo::desk;
