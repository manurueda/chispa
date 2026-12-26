//! Clippy, which is rustc with an opinion, and what its opinion depends on.
//!
//! Cargo asks it for the crates of the workspace, as `clippy-driver rustc …`, and `cargo clippy` leaves the words that
//! a person had for it in a variable. Besides what rustc reads, it looks at this, and it does not say so of everything
//! (`src/driver.rs`, `clippy_config/src/conf.rs` and `clippy_utils/src/diagnostics.rs` of 1.78, 1.96, 1.100 and 1.101):
//!
//! - some variables;
//! - the first `.clippy.toml` or `clippy.toml` in the directory of the package or above it, up to the root of the disk;
//! - the `Cargo.toml` of the directory where it runs, and this one it does say;
//! - what `cargo metadata` answers, if somebody wants the lints about packages. Then we see it start Cargo (`macros`),
//!   and nobody else gets the result.

use std::io;
use std::path::{Path, PathBuf};

use chispa_store::Digest;

use crate::arguments::Reason;
use crate::inputs::Environment;
use crate::key::Key;
use crate::roots::Roots;

/// Where `cargo clippy` leaves the words for it, each one with [`END`] behind.
const WORDS: &str = "CLIPPY_ARGS";
const END: &str = "__CLIPPY_HACKERY__";
/// The only one of those words that is not for rustc.
const NO_DEPS: &str = "--no-deps";

/// Where it starts to look for its configuration, if somebody says so.
const PLACE: &str = "CLIPPY_CONF_DIR";
/// Its configuration. If both are there, it says that it does not look at the second one.
const FILES: [&str; 2] = [".clippy.toml", "clippy.toml"];

/// The variables that it reads.
pub(crate) const READS: &[&str] = &[WORDS, PLACE, "CLIPPY_DISABLE_DOCS_LINKS"];

/// What it is told besides the arguments that it gets.
pub(crate) fn options(environment: &Environment) -> impl Iterator<Item = String> {
    words(environment).filter(|it| *it != NO_DEPS).map(str::to_owned)
}

fn words(environment: &Environment) -> impl Iterator<Item = &str> {
    environment.get(WORDS).map(String::as_str).unwrap_or_default().split(END).filter(|it| !it.is_empty())
}

/// The name of all that its opinion depends on and nobody else would tell us.
pub(crate) fn opinion(environment: &Environment, roots: &Roots) -> Result<Digest, Reason> {
    if environment.contains_key("SYSROOT") {
        return Err("SYSROOT gives Clippy other libraries".into());
    }
    let mut key = Key::new("opinion");
    for name in READS {
        if let Some(value) = environment.get(*name) {
            key.add(name, &roots.neutral(value));
        }
    }
    // Then it has nothing to say about the packages that nobody named.
    if words(environment).any(|it| it == NO_DEPS) && environment.contains_key("CARGO_PRIMARY_PACKAGE") {
        key.add("somebody named the package", "");
    }
    let unreadable = |error: io::Error| format!("the configuration of Clippy cannot be read: {error}");
    for file in configuration(environment, roots).map_err(unreadable)? {
        let digest = Digest::of_file(&file).map_err(unreadable)?;
        key.add(&roots.neutral(&file.to_string_lossy()), &digest.to_string());
    }
    Ok(key.digest())
}

/// Its configuration: what there is in the first folder with something, if there is one.
fn configuration(environment: &Environment, roots: &Roots) -> io::Result<Vec<PathBuf>> {
    let start = [PLACE, "CARGO_MANIFEST_DIR"].iter().find_map(|it| environment.get(*it));
    let start = roots.path(start.map_or(".", String::as_str)).canonicalize()?;
    let found = |folder: &Path| FILES.iter().filter_map(|it| folder.join(it).canonicalize().ok()).collect::<Vec<_>>();
    Ok(start.ancestors().map(found).find(|it| !it.is_empty()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    fn environment(variables: &[(&str, &str)]) -> Environment {
        variables.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
    }

    /// The package `leaf` of a worktree, with some files in it or above it.
    fn worktree(files: &[(&str, &str)]) -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (file, text) in [("work/leaf/Cargo.toml", "")].iter().chain(files) {
            let file = dir.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        dir
    }

    fn opinion(dir: &TempDir, variables: &[(&str, &str)]) -> Digest {
        let here = dir.path().canonicalize().unwrap().join("work");
        let package = here.join("leaf").display().to_string();
        let variables = [&[("CARGO_MANIFEST_DIR", package.as_str())], variables].concat();
        super::opinion(&environment(&variables), &Roots::of_member(&here)).unwrap()
    }

    #[test]
    fn the_words_of_a_person_are_options() {
        let words = "-D__CLIPPY_HACKERY__warnings__CLIPPY_HACKERY__--no-deps__CLIPPY_HACKERY__";
        let options = |variables: &[(&str, &str)]| super::options(&environment(variables)).collect::<Vec<_>>();
        assert_eq!(options(&[(WORDS, words)]), ["-D", "warnings"]);
        assert!(options(&[(WORDS, "")]).is_empty() && options(&[]).is_empty());
    }

    #[test]
    fn two_worktrees_have_the_same_opinion() {
        let files = [("work/clippy.toml", "a = 1")];
        assert_eq!(opinion(&worktree(&files), &[]), opinion(&worktree(&files), &[("EDITOR", "vi")]));
        assert_eq!(opinion(&worktree(&[]), &[]), opinion(&worktree(&[]), &[("CARGO_PRIMARY_PACKAGE", "1")]));
    }

    #[test]
    fn each_thing_that_it_looks_at_makes_another() {
        let files: [&[(&str, &str)]; 7] = [
            &[],
            &[("work/clippy.toml", "a = 1")],
            &[("work/clippy.toml", "a = 2")],
            &[("work/.clippy.toml", "a = 1")],
            &[("work/.clippy.toml", "a = 1"), ("work/clippy.toml", "a = 1")],
            &[("work/leaf/clippy.toml", "a = 1")],
            &[("clippy.toml", "a = 1")],
        ];
        let variables: [&[(&str, &str)]; 5] = [
            &[(PLACE, "leaf")],
            &[(WORDS, "-Dwarnings__CLIPPY_HACKERY__")],
            &[(WORDS, "--no-deps__CLIPPY_HACKERY__")],
            &[(WORDS, "--no-deps__CLIPPY_HACKERY__"), ("CARGO_PRIMARY_PACKAGE", "1")],
            &[("CLIPPY_DISABLE_DOCS_LINKS", "1")],
        ];
        let mut all: Vec<_> = files.iter().map(|it| opinion(&worktree(it), &[])).collect();
        all.extend(variables.iter().map(|it| opinion(&worktree(&[]), it)));
        for (at, one) in all.iter().enumerate() {
            assert!(!all[..at].contains(one), "number {at} is like another one");
        }
    }

    #[test]
    fn a_person_can_say_where_the_configuration_is() {
        let with = |text: &str| opinion(&worktree(&[("work/conf/clippy.toml", text)]), &[(PLACE, "conf")]);
        assert!(with("a = 1") == with("a = 1") && with("a = 1") != with("a = 2"));
    }

    #[test]
    fn the_nearest_configuration_is_the_only_one() {
        let near = [("work/leaf/clippy.toml", "a = 1")];
        let both = [near[0], ("work/clippy.toml", "a = 2"), ("clippy.toml", "a = 3")];
        assert_eq!(opinion(&worktree(&near), &[]), opinion(&worktree(&both), &[]));
    }

    #[test]
    fn what_we_cannot_follow_has_no_name() {
        let dir = worktree(&[("work/clippy.toml/inside", "")]);
        let roots = Roots::of_member(&dir.path().join("work"));
        assert!(super::opinion(&environment(&[]), &roots).unwrap_err().contains("configuration"));
        assert!(super::opinion(&environment(&[("SYSROOT", "/other")]), &roots).unwrap_err().contains("SYSROOT"));
    }
}
