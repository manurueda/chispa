//! The judge: real workspaces, built by plain Cargo and by Cargo with our linker. What comes out has to do and to say
//! the same.
//!
//! On a Mac with Apple silicon the tests also say how each program has to be linked. We do not know the linkers of the
//! rest, so there everything is linked as rustc asks, and what is checked is that we change nothing.

mod boundaries;
mod failures;
mod memory;
mod profiles;
// Some of it is only for what is shared.
#[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), allow(dead_code))]
mod project;
mod repeat;
mod starts;
mod together;
