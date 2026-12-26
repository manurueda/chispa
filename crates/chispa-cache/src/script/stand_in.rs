//! What lies where Cargo looks for the program of a build script (`stand-in/main.rs`).

use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process;

use chispa_store::Digest;

use super::{is_worth_it, next_to};
use crate::arguments::{Compile, Product};
use crate::cache::Cache;
use crate::inputs::Environment;

/// The program, or nothing if we were compiled for a machine where we cannot see what scripts do.
const STAND_IN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/stand-in"));

/// The name of the script itself, next to its stand-in. That one looks for the same name.
pub(super) const SCRIPT: &str = "real-build-script";

/// Leaves a stand-in for a program that is ready, if it is a build script that is worth it. If it does not work, the
/// script stays where it is. `here` is where the compiler ran.
pub(crate) fn take_place(compile: &Compile, here: &Path, environment: &Environment, cache: &Cache) {
    if !STAND_IN.is_empty() && is_script(compile, environment) {
        let program = compile.out_dir.join(compile.stem());
        // Without a stand-in it runs in every worktree, and that is all.
        let _ = put_in_place(&program, |script| is_worth_it(script, here, environment, cache));
    }
}

/// Whether that is the program of a build script. Any other that happens to have a name like that has the variable too.
pub(crate) fn is_script(compile: &Compile, environment: &Environment) -> bool {
    compile.makes == Product::Program
        && compile.crate_name.starts_with("build_script_")
        && !environment.contains_key("CARGO_BIN_NAME")
}

/// If Cargo is gone, the next one may be doing the same here. So whatever we put next to the stand-in is a copy that
/// nobody else touches, and we have seen that it is not a stand-in: one that starts itself never ends.
fn put_in_place(program: &Path, is_worth_it: impl FnOnce(Digest) -> bool) -> io::Result<()> {
    let ours = |what: &str| program.with_extension(format!("{what}-{}", process::id()));
    let (script, stand_in) = (ours("script"), ours("stand-in"));
    let done = (|| {
        fs::copy(program, &script)?;
        let digest = Digest::of_file(&script)?;
        if digest == Digest::of(STAND_IN) || !is_worth_it(digest) {
            return Ok(());
        }
        fs::write(&stand_in, STAND_IN)?;
        fs::set_permissions(&stand_in, Permissions::from_mode(0o755))?;
        fs::rename(&script, next_to(program))?;
        fs::rename(&stand_in, program)
    })();
    let _ = (fs::remove_file(script), fs::remove_file(stand_in));
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arguments::{Request, parse};

    #[test]
    fn only_a_build_script_gets_one() {
        let is_one = |name: &str, kind: &str, variables: &[&str]| {
            let words = format!(
                "--crate-name {name} --crate-type {kind} build.rs --emit=dep-info,link --json=artifacts --out-dir /w/out"
            );
            let words: Vec<_> = words.split(' ').map(Into::into).collect();
            let Ok(Request::Compile(compile)) = parse(&words) else { panic!("{words:?}") };
            is_script(&compile, &variables.iter().map(|it| (it.to_string(), "1".into())).collect())
        };
        assert!(is_one("build_script_build", "bin", &["OUT_DIR"]));
        assert!(!is_one("build_script_build", "bin", &["CARGO_BIN_NAME"]));
        assert!(!is_one("build_script_build", "lib", &[]));
        assert!(!is_one("tool", "bin", &[]));
    }

    #[test]
    fn the_script_is_next_to_it_however_many_do_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("build_script_build-0123456789abcdef");
        let read = |file: &Path| fs::read(file).unwrap();
        fs::write(&program, "a script").unwrap();
        put_in_place(&program, |_| false).unwrap();
        assert_eq!((read(&program), fs::read_dir(dir.path()).unwrap().count()), (b"a script".to_vec(), 1));
        // The second one comes from a build that somebody killed.
        for _ in 0..2 {
            put_in_place(&program, |_| true).unwrap();
            assert_eq!((read(&program), read(&next_to(&program))), (STAND_IN.to_vec(), b"a script".to_vec()));
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2, "nothing else stays");
        }
        assert_eq!(fs::metadata(&program).unwrap().permissions().mode() & 0o777, 0o755);
    }
}
