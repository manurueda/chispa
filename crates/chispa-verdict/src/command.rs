//! What can be known from the words of a command.

use std::fmt;

use chispa_engine::Action;
use chispa_engine::options::{self, Does, Word};
use serde::{Deserialize, Serialize};

use crate::compare::TestName;

/// A command as somebody typed it, and where.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Command {
    /// The directory inside the worktree, and nothing for its root. Cargo chooses packages by it.
    pub dir: String,
    /// The words, from `test` on.
    pub args: Vec<String>,
}

impl Command {
    /// Whether this is about running tests, and not only about compiling.
    pub fn is_test(&self) -> bool {
        self.args.first().is_some_and(|it| it == Action::Test.name())
    }

    /// Whether it runs every test of the packages that it is about. Whoever chooses some of their programs hears
    /// nothing about the others, and if somebody chooses tests by name, perhaps none has that name. With an option that
    /// we do not know, nobody can tell: a new one of Cargo, or one of somebody's own harness, can leave tests out too.
    pub fn runs_every_test(&self) -> bool {
        let words = self.args.get(1..).unwrap_or_default();
        let runs_all =
            |it: Word| it.is_known && it.options.iter().all(|it| matches!(it.does, Does::Packages | Does::Nothing));
        self.is_test() && options::of_cargo(words).into_iter().chain(options::of_programs(words)).all(runs_all)
    }

    /// Whether it is about every package of the project, as far as its words say. Without a word about that Cargo goes
    /// by the directory and by what the project wants.
    pub fn is_about_all(&self) -> Option<bool> {
        let has = |name| options::has(&self.args, name);
        if has("--exclude") {
            return Some(false);
        }
        if has("--all") || has("--workspace") {
            return Some(true);
        }
        has("--package").then_some(false)
    }

    /// The same command, only with these tests and as few others as possible. Whole programs do not have a name to
    /// choose them by.
    pub fn only(&self, tests: &[TestName]) -> Self {
        let mut command = self.clone();
        let Some(names) = tests.iter().map(|it| it.name.as_deref()).collect::<Option<Vec<_>>>() else { return command };
        if !command.args.iter().any(|it| it == "--") {
            command.args.push("--".into());
        }
        // The names of doc tests have spaces, and rustdoc cuts them there. Their first word is the file where they are.
        let are_whole = names.iter().all(|it| !it.contains(' '));
        // Test programs do not take it twice.
        if are_whole && !command.args.iter().any(|it| it == "--exact") {
            command.args.push("--exact".into());
        }
        command.args.extend(names.iter().filter_map(|it| it.split(' ').next()).map(Into::into));
        command
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.args.join(" "))?;
        if self.dir.is_empty() { Ok(()) } else { write!(f, " (in {})", self.dir) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_of_the_tests_are_not_all_of_them() {
        let runs_all = |words: &str| {
            let args = words.split(' ').map(Into::into).collect();
            Command { dir: String::new(), args }.runs_every_test()
        };
        for words in [
            "test",
            "test --workspace --exclude leaf -j -2 --features a,b",
            "test -p leaf --package=other",
            "test -vv -phello -Fhash",
            "test -- --test-threads 1 --include-ignored",
            "test -m there/Cargo.toml",
            "test -vmthere/Cargo.toml",
        ] {
            assert!(runs_all(words), "{words}");
        }
        for words in [
            "test adds",
            "test -p leaf adds",
            "test --lib",
            "test -p leaf --test outside",
            "test --test=outside",
            "test --all-targets",
            "test --doc",
            "test --bench speed",
            "test -- --skip network",
            "test -- --skip=network",
            "test --no-run",
            "test --unit-graph",
            "test -- adds",
            "test -- --exact adds",
            "test -- --ignored",
            "test -p leaf -- --list",
            "test -- --help",
            "test -- -h",
            "test -- -qh",
            "test -vh",
            "test -hv",
            "test -Z help",
            "test -Zhelp",
            "test -- -Zunstable-options --exclude-should-panic",
            "test -- --bench",
            "test --unknown value",
            "check",
        ] {
            assert!(!runs_all(words), "{words}");
        }
        // A new one of Cargo, or one of somebody's own harness.
        for word in ["--new", "--new value", "--new=value", "-X", "-X value", "-Xvalue", "-X=value", "-qX", "-Xq", "-"]
        {
            for words in [format!("test {word}"), format!("test -p leaf -- {word} --nocapture")] {
                assert!(!runs_all(&words), "{words}");
            }
        }
    }

    #[test]
    fn a_command_can_be_about_a_part_of_the_project() {
        for (expected, all) in [
            (
                Some(true),
                &["test --workspace", "test --all --lib", "test --workspace -p leaf", "test -v --workspace"][..],
            ),
            (Some(false), &["test --workspace --exclude leaf", "test --exclude=leaf --all"]),
            (Some(false), &["test -p leaf", "test -pleaf", "test -p=leaf", "test -vpleaf", "test -qp leaf"]),
            (Some(false), &["test --package leaf", "test --package=leaf", "test -j4 -p leaf"]),
            (None, &["test", "test -jp", "test -Fparser", "test -Z package", "test --profile dev", "test parser"]),
            (None, &["test -- -p leaf", "test -- --workspace", "test --manifest-path leaf/Cargo.toml"]),
            (None, &["test -m app/Cargo.toml", "test -mapp/Cargo.toml"]),
        ] {
            for words in all {
                let args = words.split(' ').map(Into::into).collect();
                assert_eq!(Command { dir: String::new(), args }.is_about_all(), expected, "{words}");
            }
        }
    }

    #[test]
    fn only_the_tests_in_doubt_run_again() {
        let command = |words: &str| Command { dir: "leaf".into(), args: words.split(' ').map(Into::into).collect() };
        let test =
            |name: Option<&str>| TestName { program: Some("leaf/src/lib.rs".into()), name: name.map(Into::into) };
        let two = [test(Some("one")), test(Some("two"))];
        assert_eq!(command("test -p leaf").only(&two), command("test -p leaf -- --exact one two"));
        assert_eq!(command("test -- --nocapture").only(&two), command("test -- --nocapture --exact one two"));
        assert_eq!(command("test -- --exact one").only(&two[..1]), command("test -- --exact one one"));
        let doc = [test(Some("one")), test(Some("leaf/src/lib.rs - add (line 3)"))];
        assert_eq!(command("test").only(&doc), command("test -- one leaf/src/lib.rs"));
        let program = [test(Some("one")), test(None)];
        assert_eq!(command("test").only(&program), command("test"), "nobody knows how to choose a whole program");
    }
}
