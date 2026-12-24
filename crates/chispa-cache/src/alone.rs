//! Runs the compiler for whatever we do not understand or cannot share, as if we had never been there.

use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};

use chispa_process::Ended;

use crate::compiler::code;
use crate::queue::{Build, Turn};

/// What a command line without the name of a crate counts as.
const UNKNOWN: &str = "something else";

/// Runs a command line. If it compiles something, it waits for its turn like everybody else.
pub(crate) fn run(command: &[OsString], build: Option<&Build>) -> ExitCode {
    if let Some(ended) = build.and_then(|it| compile(command, it)) {
        return code(ended.status);
    }
    let Some((compiler, args)) = command.split_first() else {
        eprintln!("chispa: this is for Cargo, which says what to compile");
        return ExitCode::FAILURE;
    };
    // Nobody has to stay here, so it takes our place.
    let error = Command::new(compiler).args(args).exec();
    eprintln!("chispa: {} cannot run: {error}", compiler.display());
    ExitCode::FAILURE
}

/// Runs a command line that compiles something, when it is its turn. Nothing if it has not run: it compiles nothing, or
/// nobody can tell whose turn it is.
pub(crate) fn compile(command: &[impl AsRef<OsStr>], build: &Build) -> Option<Ended> {
    let (compiler, args) = command.split_first()?;
    let words: Vec<_> = args.iter().map(|it| it.as_ref().to_string_lossy()).collect();
    let what = compiles(&words).then(|| name(&words))?;
    run_in(build.turn(what)?, Command::new(compiler).args(args))
}

/// A turn ends with whoever has it, so here we stay until the compiler ends. Nothing if it did not start.
fn run_in(turn: Turn, compiler: &mut Command) -> Option<Ended> {
    turn.limit(compiler);
    let ended = chispa_process::wait(compiler.spawn().ok()?).ok()?;
    turn.end(ended.largest_process);
    Some(ended)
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
