//! The examples in the documentation of a library, all in one program.
//!
//! rustdoc compiles a program for each example, and links every one with all the libraries. For the edition of 2024 it
//! compiles them only once, together, and then starts that program for each example, so what one does is gone when the
//! next one starts. For older editions it can do the same, with an option that is not stable yet.
//!
//! What does not compile together it compiles apart. But an example can notice the difference: its modules have other
//! names, and it may use what is not stable. So we only go by those that pass.

use super::launch::Launch;

/// With this one, the tools of a stable Rust accept what is not stable.
const BOOTSTRAP: &str = "RUSTC_BOOTSTRAP";

/// Whether the rustdoc of this version of Rust has that option: `1.100.1 (abcdef012 2026-01-01)`.
pub(super) fn can_join(version: &str) -> bool {
    const SINCE: u32 = 94;
    let mut numbers = version.split('.').map(|it| it.parse().ok());
    numbers.next() == Some(Some(1)) && numbers.next().flatten().is_some_and(|it: u32| it >= SINCE)
}

/// How to start rustdoc so that it compiles them together. Nothing if it does so already, or if the person has chosen
/// what we would have to change.
pub(super) fn joined(launch: &Launch) -> Option<Launch> {
    let is_chosen = [BOOTSTRAP, "RUSTDOC"].iter().any(|it| launch.variable(it).is_some());
    let edition = launch.args.iter().find_map(|it| it.to_str()?.strip_prefix("--edition="));
    if !launch.is_documentation() || is_chosen || edition.is_some_and(|it| it >= "2024") {
        return None;
    }
    let mut launch = launch.clone();
    launch.args.extend(["-Zunstable-options", "--merge-doctests=auto"].map(Into::into));
    launch.variables.insert(BOOTSTRAP.into(), "1".into());
    Some(launch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_every_rustdoc_can() {
        for version in ["1.94.0", "1.100.1 (abcdef012 2026-01-01)", "1.95.0-nightly (abcdef012 2026-01-01)"] {
            assert!(can_join(version), "{version}");
        }
        for version in ["1.93.1 (abcdef012 2026-01-01)", "2.0.0", "1", "", "1.x.0", "ohm 1.100.0"] {
            assert!(!can_join(version), "{version}");
        }
    }

    #[test]
    fn it_is_started_in_another_way_only_if_that_changes_something() {
        let launch = |args: &str, variables: &[&str]| Launch {
            program: "rustdoc".into(),
            args: args.split(' ').map(Into::into).collect(),
            dir: "/work".into(),
            variables: variables.iter().map(|it| ((*it).into(), "0".into())).collect(),
        };
        const LEAF: &str = "--crate-name leaf --test leaf/src/lib.rs --extern leaf=/work/target/libleaf.rlib";
        for edition in ["", " --edition=2018", " --edition=2021"] {
            let usual = launch(&format!("{LEAF}{edition}"), &["PATH"]);
            let joined = joined(&usual).unwrap();
            assert_eq!(joined.args[..usual.args.len()], usual.args);
            assert_eq!(joined.args[usual.args.len()..], ["-Zunstable-options", "--merge-doctests=auto"]);
            assert_eq!((joined.variable(BOOTSTRAP), joined.variables.len()), (Some("1".as_ref()), 2));
            assert_eq!(joined.made(), usual.made());
        }
        assert_eq!(joined(&launch(&format!("{LEAF} --edition=2024"), &[])), None, "it does it by itself");
        assert_eq!(joined(&launch("--exact adds", &[])), None, "a test program");
        for chosen in ["RUSTDOC", BOOTSTRAP] {
            assert_eq!(joined(&launch(LEAF, &[chosen])), None, "{chosen}");
        }
    }
}
