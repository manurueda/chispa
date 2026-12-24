//! `chispa-rustc`: what Cargo runs instead of rustc when it is the `RUSTC_WRAPPER`.

use std::process::ExitCode;

fn main() -> ExitCode {
    chispa_cache::stand_in(&std::env::args_os().collect::<Vec<_>>())
}
