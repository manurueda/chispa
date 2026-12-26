//! What people ask of Cargo between two builds, besides building.

use std::fmt::{self, Display};

use serde::{Deserialize, Serialize};

use crate::lab::Given;

/// Another command of Cargo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[allow(missing_docs, reason = "the table below has the command of each one")]
pub enum Errand {
    Check,
    AllTargets,
    Clippy,
    Doc,
    Tests,
    Release,
    Lto,
    Profile,
    Target,
    Flags,
    Whole,
    Pieces,
    Run,
    Part,
    Forget,
    Below,
}

/// What a person would type, in the order in which [`Errand`] declares them. All of those that compile go on after an
/// error. If not, what they have said by then would depend on who was faster.
const COMMANDS: [(Errand, &str); 16] = [
    (Errand::Check, "cargo check --workspace --keep-going"),
    (Errand::AllTargets, "cargo check --workspace --keep-going --all-targets"),
    (Errand::Clippy, "cargo clippy --workspace --keep-going"),
    (Errand::Doc, "cargo doc --workspace --keep-going --no-deps"),
    // `cargo test --no-run` cannot go on after an error, and otherwise it is the same.
    (Errand::Tests, "cargo build --workspace --keep-going --tests"),
    (Errand::Release, "cargo build --workspace --keep-going --release"),
    // The compiler does not do both, and says so. The linker reads other things then than without it.
    (
        Errand::Lto,
        r#"CARGO_INCREMENTAL=0 cargo build --workspace --keep-going --release --config profile.release.lto="thin""#,
    ),
    // Only its name is not that of the usual one, and that is in the paths that the compiler writes.
    (Errand::Profile, r#"cargo build --workspace --keep-going --config profile.fast.inherits="dev" --profile fast"#),
    (Errand::Target, "cargo build --workspace --keep-going --target host-tuple"),
    (Errand::Flags, "RUSTFLAGS=--cfg=other cargo build --workspace --keep-going"),
    (Errand::Whole, "CARGO_INCREMENTAL=0 cargo build --workspace --keep-going"),
    (Errand::Pieces, "CARGO_INCREMENTAL=1 cargo build --workspace --keep-going"),
    (Errand::Run, "cargo run --package app --keep-going"),
    (Errand::Part, "cargo build --package base --keep-going"),
    (Errand::Forget, "cargo clean --package base"),
    // The packages with most of what can be edited, and none of those that are above them.
    (Errand::Below, "cargo build --package generated --package leaf --package base --keep-going"),
];

impl Errand {
    /// All of them but [`Self::Below`], which has a step of its own: stock Cargo is not always right after it.
    pub fn all() -> impl Iterator<Item = Self> {
        COMMANDS.iter().map(|(errand, _)| *errand).filter(|errand| *errand != Self::Below)
    }

    fn text(self) -> &'static str {
        COMMANDS[self as usize].1
    }

    /// Whether it can be done while there is a build in the same place. The others write other things with the names
    /// that the build uses, so the last one of the two would decide what is there.
    pub fn can_be_at_once(self) -> bool {
        !matches!(self, Self::Flags | Self::Whole | Self::Pieces | Self::Forget)
    }

    /// The words of the command and what goes with them, given how to start Cargo and what the version of the project
    /// wants.
    pub fn command(self, cargo: &[String], given: &Given) -> (Vec<String>, Given) {
        let (variables, arguments) = self.text().split_once("cargo ").unwrap_or_default();
        let variables = variables.split(' ').filter_map(|it| it.split_once('='));
        let mut given = given.clone();
        given.env.extend(variables.map(|(name, value)| (name.into(), value.into())));
        if matches!(self, Self::Part | Self::Forget | Self::Below) {
            // One package does not have the features of the others.
            given.arguments.clear();
        }
        let says_what_it_does = (self != Self::Forget).then_some("--message-format=json");
        let words = cargo.iter().cloned().chain(arguments.split(' ').chain(says_what_it_does).map(String::from));
        (words.collect(), given)
    }
}

impl Display for Errand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;

    fn command(errand: Errand) -> (String, Given) {
        let env = BTreeMap::from([("MORE".into(), "7".into())]);
        let given = Given { env, arguments: ["--features", "app/extra"].map(String::from).to_vec() };
        let (words, given) = errand.command(&["mine".into(), "cargo".into()], &given);
        (words.join(" "), given)
    }

    #[test]
    fn it_is_what_a_person_would_type_and_a_program_can_read_the_answer() {
        let (words, given) = command(Errand::Flags);
        assert_eq!(words, "mine cargo build --workspace --keep-going --message-format=json");
        assert_eq!(given.arguments, ["--features", "app/extra"]);
        assert_eq!((given.env["RUSTFLAGS"].as_str(), given.env["MORE"].as_str()), ("--cfg=other", "7"));
        assert_eq!(Errand::Flags.to_string(), "RUSTFLAGS=--cfg=other cargo build --workspace --keep-going");
    }

    #[test]
    fn a_part_is_not_told_about_the_features_of_the_rest() {
        for (errand, expected) in [
            (Errand::Part, "mine cargo build --package base --keep-going --message-format=json"),
            (Errand::Forget, "mine cargo clean --package base"),
            (
                Errand::Below,
                "mine cargo build --package generated --package leaf --package base --keep-going --message-format=json",
            ),
        ] {
            let (words, given) = command(errand);
            assert_eq!((words.as_str(), given.arguments.len()), (expected, 0));
        }
    }

    #[test]
    fn all_that_compile_go_on_after_an_error() {
        assert_eq!(BTreeSet::from(COMMANDS.map(|(_, text)| text)).len(), COMMANDS.len());
        for (errand, text) in COMMANDS {
            assert_eq!((errand.text(), errand != Errand::Forget), (text, text.contains("--keep-going")));
        }
    }
}
