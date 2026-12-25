//! What somebody gets who starts a compiler by its name: [which one it is](rustup), and [what it loads](loaded) from
//! outside of its toolchain. The shared cache needs both to tell one compiler from another, and so does the name of
//! what is around a build.
//!
//! And what the [options] of `cargo test` mean.

#![forbid(unsafe_code)]

pub mod loaded;
pub mod options;
pub mod rustup;
