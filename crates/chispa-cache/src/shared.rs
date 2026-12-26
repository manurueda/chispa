//! What is in one place for all the worktrees, because it belongs to none of them.

use std::path::{Path, PathBuf};

use crate::inputs::Environment;

/// Where Cargo and rustup keep what everybody uses.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Shared {
    cargo: Option<PathBuf>,
    rustup: Option<PathBuf>,
}

/// What only the system changes, except [`OF_THE_PERSON`].
const OF_THE_SYSTEM: [&str; 5] = ["/System", "/bin", "/dev", "/sbin", "/usr"];
const OF_THE_PERSON: &str = "/usr/local";

impl Shared {
    pub fn new(environment: &Environment) -> Self {
        let place = |variable: &str, usual: &str| {
            let usual = || environment.get("HOME").map(|it| Path::new(it).join(usual));
            let place = environment.get(variable).map(PathBuf::from).or_else(usual)?;
            // The system says where we are without links.
            Some(place.canonicalize().unwrap_or(place))
        };
        Self { cargo: place("CARGO_HOME", ".cargo"), rustup: place("RUSTUP_HOME", ".rustup") }
    }

    /// Whether a package is one that Cargo downloaded, so every worktree has the same one and nobody edits it.
    pub fn has_package(&self, package: &Path) -> bool {
        is_in(&self.cargo, "registry/src", package) || is_in(&self.cargo, "git/checkouts", package)
    }

    /// Whether something is the same for everybody. Which toolchain compiles is in every name already.
    pub fn has(&self, place: &Path) -> bool {
        let is_of_the_system =
            OF_THE_SYSTEM.iter().any(|it| place.starts_with(it)) && !place.starts_with(OF_THE_PERSON);
        is_of_the_system || self.has_package(place) || is_in(&self.rustup, "toolchains", place)
    }
}

fn is_in(home: &Option<PathBuf>, folder: &str, place: &Path) -> bool {
    home.as_ref().and_then(|it| place.strip_prefix(it).ok()).is_some_and(|it| it.starts_with(folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cargo_downloads_the_toolchains_and_the_system_belong_to_everybody() {
        let homes = [("CARGO_HOME", "/fast/cargo"), ("HOME", "/home/me")];
        let shared = Shared::new(&homes.map(|(name, value)| (name.to_owned(), value.to_owned())).into());
        let serde = "/fast/cargo/registry/src/index/serde-1.0.228/src/lib.rs";
        assert!(shared.has_package(Path::new(serde)) && shared.has(Path::new(serde)));
        for place in ["/home/me/.rustup/toolchains/1.100.1/lib/x.dylib", "/usr/bin/git", "/dev/null", "/System/x"] {
            assert!(shared.has(Path::new(place)) && !shared.has_package(Path::new(place)), "{place}");
        }
        for place in
            ["/fast/cargo/config.toml", "/home/me/.rustup/settings.toml", "/usr/local/bin/x", "/home/me/.cargo/x"]
        {
            assert!(!shared.has(Path::new(place)), "{place}");
        }
        assert!(!Shared::default().has(Path::new(serde)));
    }
}
