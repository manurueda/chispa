//! Where Cargo builds for each profile in a target directory.
//!
//! It only keeps others away from the directories of the profile that it builds: while `cargo build --release` runs,
//! `cargo test` does not wait. So whoever has to be alone there before Cargo builds goes by [the
//! profile](asked_profiles) too.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::dates::inside;
use crate::options;

/// What Cargo leaves in each target directory about rustc.
const ABOUT_RUSTC: &str = ".rustc_info.json";

/// Where the directories of the profiles are in `target`, for this machine and for others. Not all of these are one,
/// but all of them are directories, so whoever looks for [a lock](super::Lock) in one hears that there is none, and
/// nothing worse.
///
/// A folder can be a target directory too, such as the one of an editor or ours. That has a life of its own: whoever
/// builds there locks nothing here, and has all of it made again if we take away its notes.
pub fn profiles(target: &Path) -> Vec<PathBuf> {
    let is_apart = |it: &PathBuf| it.join(ABOUT_RUSTC).exists();
    let all = inside(target).filter(|it| !is_apart(it)).flat_map(|it| inside(&it).chain([it]));
    all.filter(|it| it.is_dir()).collect()
}

/// What the directories are called of the profile that Cargo takes for a command with these `args`. If they name none,
/// it is the usual one, or since 1.101 the one that somebody has `chosen` with `build.profile`. An older Cargo does not
/// know that, so then it can be both. With an option that we do not know it can be any of them, and that is an empty
/// name, which every path ends with.
pub fn asked_profiles(args: &[OsString], chosen: Option<&str>) -> BTreeSet<String> {
    let words = options::of_cargo(args);
    if words.iter().any(|it| !it.is_name() && !it.is_known) {
        return [String::new()].into();
    }
    // With both options, it depends on the command and on the version which one counts.
    let named = words.into_iter().filter_map(|it| {
        let profile = it.value.filter(|_| it.has("--profile"));
        profile.map(OsStr::to_string_lossy).or_else(|| it.has("--release").then(|| "release".into()))
    });
    let named: BTreeSet<_> = named.map(|it| directory(&it)).collect();
    let usual = || ["dev"].into_iter().chain(chosen).map(directory).collect();
    if named.is_empty() { usual() } else { named }
}

/// What the directory of a profile is called.
fn directory(profile: &str) -> String {
    match profile {
        "dev" | "test" => "debug",
        "bench" => "release",
        other => other,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::Lock;
    use super::*;

    #[test]
    fn what_cargo_leaves_next_to_the_profiles_keeps_nobody_from_having_their_locks() {
        let dir = tempfile::tempdir().unwrap();
        ["debug/build", "there/release"].iter().for_each(|it| fs::create_dir_all(dir.path().join(it)).unwrap());
        ["CACHEDIR.TAG", "debug/leaf.d"].iter().for_each(|it| fs::write(dir.path().join(it), "").unwrap());
        let mut found = profiles(dir.path());
        found.sort_unstable();
        assert_eq!(found, ["debug", "debug/build", "there", "there/release"].map(|it| dir.path().join(it)));
        assert!(Lock::take_all(&found).is_ok() && Lock::take_all(&[dir.path().join("CACHEDIR.TAG")]).is_err());
    }

    #[test]
    fn the_words_of_a_command_say_where_cargo_builds() {
        for (args, chosen, expected) in [
            ("", None, "debug"),
            ("-p leaf --lib -- --release -r --profile fast", None, "debug"),
            ("--release", None, "release"),
            ("-p leaf -r", Some("fast"), "release"),
            ("--profile fast -p leaf", None, "fast"),
            ("--profile=test", Some("fast"), "debug"),
            ("--profile=bench", None, "release"),
            ("--release --profile test", None, "debug release"),
            ("-p leaf", Some("fast"), "debug fast"),
            ("", Some("dev"), "debug"),
            ("--profile", None, "debug"),
            ("-vr", None, "release"),
            ("-rvpleaf", None, "release"),
            ("-pother -j4 --no-run error", None, "debug"),
            ("-mother/Cargo.toml", None, "debug"),
            ("--release --new", None, ""),
            ("-rX", None, ""),
        ] {
            let args: Vec<_> = args.split_whitespace().map(OsString::from).collect();
            let asked: Vec<_> = asked_profiles(&args, chosen).into_iter().collect();
            assert_eq!(asked.join(" "), expected, "{args:?} {chosen:?}");
        }
    }
}
