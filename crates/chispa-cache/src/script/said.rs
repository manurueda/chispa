//! What a script tells Cargo about when to run it again.

/// What Cargo looks at to know whether a script has to run again.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Said {
    pub variables: Vec<String>,
    pub files: Vec<String>,
    /// Whether it says that something is wrong, and then Cargo stops although the script ended well.
    pub is_wrong: bool,
}

impl Said {
    /// Reads the standard output of a script.
    pub fn read(stdout: &str) -> Self {
        let mut said = Self::default();
        // Cargo hears it also if there is a space before it.
        for line in stdout.lines().map(str::trim) {
            let Some(line) = line.strip_prefix("cargo::").or_else(|| line.strip_prefix("cargo:")) else { continue };
            match line.split_once('=') {
                Some(("rerun-if-env-changed", name)) => said.variables.push(name.trim().into()),
                Some(("rerun-if-changed", file)) => said.files.push(file.trim().into()),
                Some(("error", _)) => said.is_wrong = true,
                _ => {}
            }
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_of_talking_to_cargo_are_understood() {
        let said = "cargo:rerun-if-env-changed=CC\ncargo::rerun-if-changed=build.rs\nrerun-if-changed=no\n\
            cargo::rustc-link-lib=z\ncargo::warning=error=1\ncargo::rerun-if-changed= src/a b.c \n\
            \x20 cargo:rerun-if-env-changed=AR";
        let expected = Said {
            variables: vec!["CC".into(), "AR".into()],
            files: vec!["build.rs".into(), "src/a b.c".into()],
            is_wrong: false,
        };
        assert_eq!(Said::read(said), expected);
        assert!(Said::read("  cargo::error=no compiler\n").is_wrong);
    }
}
