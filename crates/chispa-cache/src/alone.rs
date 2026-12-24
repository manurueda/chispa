//! Runs the compiler for whatever we do not understand or cannot share, as if we had never been there.

use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};

use crate::compiler::code;
use crate::queue::{Build, Turn};

/// What a command line without the name of a crate counts as.
const UNKNOWN: &str = "something else";

/// Runs a command line. If it compiles something, it waits for its turn like everybody else.
pub(crate) fn run(command: &[OsString], build: Option<&Build>) -> ExitCode {
    let Some((compiler, args)) = command.split_first() else {
        eprintln!("chispa: this is for Cargo, which says what to compile");
        return ExitCode::FAILURE;
    };
    let words: Vec<_> = args.iter().map(|it| it.to_string_lossy()).collect();
    let turn = build.filter(|_| compiles(&words)).and_then(|it| it.turn(name(&words)));
    let mut command = Command::new(compiler);
    command.args(args);
    if let Some(code) = turn.and_then(|turn| run_in(turn, &mut command)) {
        return code;
    }
    // Nobody has to stay here, so it takes our place.
    let error = command.exec();
    eprintln!("chispa: {} cannot run: {error}", compiler.display());
    ExitCode::FAILURE
}

/// A turn ends with whoever has it, so here we stay until the compiler ends. Nothing if it did not start.
fn run_in(turn: Turn, compiler: &mut Command) -> Option<ExitCode> {
    turn.limit(compiler);
    let ended = chispa_process::wait(compiler.spawn().ok()?).ok()?;
    turn.end(ended.largest_process);
    Some(code(ended.status))
}

/// Whether there is something to compile, and not only a question. Cargo gives the arguments in a file if
/// they are too long for a command line.
fn compiles(args: &[impl AsRef<str>]) -> bool {
    let mut args = args.iter().map(AsRef::as_ref);
    let is_question = args.clone().any(|it| it.starts_with("--print"));
    !is_question && args.any(|it: &str| it.ends_with(".rs") || it == "-" || it.starts_with('@'))
}

/// The name of the crate that a command line is about.
pub(crate) fn name(args: &[impl AsRef<str>]) -> &str {
    args.iter().map(AsRef::as_ref).skip_while(|it| *it != "--crate-name").nth(1).unwrap_or(UNKNOWN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_told_from_a_compile_that_we_do_not_understand() {
        let compiles = |line: &str| compiles(&line.split_whitespace().collect::<Vec<_>>());
        for line in [
            "a.rs",
            "--crate-name a - --crate-type lib",
            "/usr/bin/rustc --crate-name a src/lib.rs --emit=dep-info,metadata",
            "@/tmp/arguments",
        ] {
            assert!(compiles(line), "{line}");
        }
        for line in ["", "-vV", "--explain E0599", "-C help", "- --crate-name ___ --print=file-names"] {
            assert!(!compiles(line), "{line}");
        }
    }

    #[test]
    fn it_goes_by_the_name_of_its_crate() {
        assert_eq!(name(&["--edition=2021", "--crate-name", "leaf", "a.rs"]), "leaf");
        assert_eq!((name(&["a.rs"]), name(&["--crate-name"])), (UNKNOWN, UNKNOWN));
    }
}
