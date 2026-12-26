//! The judge: real workspaces, built by plain Cargo and by Cargo with our linker. What comes out has to do and to say
//! the same.
//!
//! They also say how each program has to be linked, on a Mac with Apple silicon. We do not know the linkers of the
//! rest: there everything is linked as rustc asks, and only `failures` checks that we change nothing.

mod boundaries;
mod failures;
mod memory;
mod ours;
mod profiles;
// Some of it is only for what is shared.
#[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), allow(dead_code))]
mod project;
mod repeat;
mod starts;
mod together;
