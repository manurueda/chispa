//! What somebody is going to start or load as soon as it is there: programs with tests, those that the tests start, and
//! macros.
//!
//! On a Mac whoever does that for the first time waits until the system has looked through the file. Cargo starts the
//! tests one after another, and rustc loads the macros of a crate in the same way. A macro that comes from the cache is
//! another file in each worktree, though the system has seen the same one before, and then it takes less, but it does
//! take. So whoever puts them there asks the system to look at once ([`Looks`](chispa_process::Looks)). Nobody asks for
//! the other programs, because the system would look for nothing through all those that nobody starts.

use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
use std::path::PathBuf;

use crate::arguments::{Compile, Product};
use crate::inputs::Environment;

/// Only whoever compiles tests that see their package from outside, or something that is timed, hears of a folder for
/// what they write. It is how one knows those without the harness of Rust.
const FOR_TESTS: &str = "CARGO_TARGET_TMPDIR";

/// How the names of the variables begin that tell such tests where the programs of their package are.
const PROGRAM: &str = "CARGO_BIN_EXE_";

/// Those that the tests of this compile start. They are there before it begins.
pub(crate) fn by_tests(compile: &Compile, environment: &Environment) -> impl Iterator<Item = PathBuf> {
    let has_tests = has_tests(compile, environment);
    let told = environment.iter().filter(move |(name, _)| has_tests && name.starts_with(PROGRAM));
    told.map(|(_, program)| program.into())
}

/// What this compile makes, if it is a program with tests or macros.
pub(crate) fn made(compile: &Compile, environment: &Environment) -> Option<PathBuf> {
    let name = match compile.makes {
        Product::Macro => format!("{DLL_PREFIX}{}{DLL_SUFFIX}", compile.stem()),
        _ if has_tests(compile, environment) => compile.stem(),
        _ => return None,
    };
    Some(compile.out_dir.join(name))
}

/// A check of the same tests makes no program.
fn has_tests(compile: &Compile, environment: &Environment) -> bool {
    let says_so = compile.settings.iter().any(|it| it == "--test") || environment.contains_key(FOR_TESTS);
    says_so && compile.makes == Product::Program
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arguments::{Request, parse};

    /// What somebody is going to start or load because of a compile, with what is there before it first.
    fn started(kind: &str, emit: &str, variables: &[(&str, &str)]) -> Vec<String> {
        let line = format!(
            "--crate-name leaf --edition=2024 src/leaf.rs --error-format=json --json=artifacts {kind} --emit={emit} \
             -C extra-filename=-1f2e --out-dir /w/target/debug/deps -L dependency=/w/target/debug/deps"
        );
        let Ok(Request::Compile(compile)) = parse(&line.split(' ').map(str::to_owned).collect::<Vec<_>>()) else {
            panic!("nobody understands {line}")
        };
        let environment = variables.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
        let all = by_tests(&compile, &environment).chain(made(&compile, &environment));
        all.map(|it| it.display().to_string()).collect()
    }

    const PROGRAMS: &[(&str, &str)] =
        &[("CARGO_BIN_EXE_one", "/w/target/debug/one"), ("CARGO_BIN_EXE_two", "/w/target/debug/two"), ("CARGO", "/c")];

    #[test]
    fn a_program_with_tests_is_started_and_so_are_those_that_it_is_told_about() {
        let (own, all) = ("/w/target/debug/deps/leaf-1f2e", "dep-info,link");
        assert_eq!(started("--test", all, &[]), [own]);
        assert_eq!(started("--test", all, PROGRAMS), ["/w/target/debug/one", "/w/target/debug/two", own]);
        // Without the harness of Rust it is a program like the others.
        assert_eq!(started("--crate-type bin", all, &[(FOR_TESTS, "/w/target/tmp")]), [own]);
    }

    #[test]
    fn the_compiler_loads_macros() {
        let macros = format!("/w/target/debug/deps/{DLL_PREFIX}leaf-1f2e{DLL_SUFFIX}");
        assert_eq!(started("--crate-type proc-macro", "dep-info,link", PROGRAMS), [macros]);
    }

    #[test]
    fn nobody_starts_what_has_no_tests_or_is_only_checked() {
        for kind in ["--crate-type bin", "--crate-type lib"] {
            assert!(started(kind, "dep-info,metadata,link", PROGRAMS).is_empty(), "{kind}");
        }
        for kind in ["--test", "--crate-type proc-macro"] {
            assert!(started(kind, "dep-info,metadata", PROGRAMS).is_empty(), "{kind}");
        }
    }
}
