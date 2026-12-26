//! What we write down, with everything that somebody needs to repeat it.

use std::fmt::{self, Display};

use serde::{Deserialize, Serialize};

use crate::facts::{BYTES, is_about_an_end};
use crate::hunt::Found;
use crate::layout::Layout;
use crate::replay::Bytes;
use crate::specimen::Knob;
use crate::system::System;

/// What was built.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Subject {
    /// Our own small workspace.
    Specimen {
        /// The knobs that were left alone.
        without: Vec<Knob>,
        /// The other toolchain, if there was one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        other_rust: Option<String>,
    },
}

/// One mistake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report<E> {
    /// Who makes it.
    pub system: System,
    /// What it says its version is.
    pub version: String,
    /// The compiler.
    pub rustc: String,
    /// What was built.
    pub subject: Subject,
    /// Where the worktrees were. With another one here, `replay` says whether that matters.
    #[serde(default)]
    pub layout: Layout,
    /// Where the steps came from.
    pub seed: u64,
    /// Who said which bytes are right.
    pub bytes: Bytes,
    /// The steps, and how it went.
    #[serde(flatten)]
    pub found: Found<E>,
}

impl<E: Display> Display for Report<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (found, name) = (&self.found, &self.system.name);
        match found.steps.len() {
            0 => write!(f, "{name} is wrong from the first build.")?,
            1 => write!(f, "{name} is wrong after 1 step.")?,
            count => write!(f, "{name} is wrong after {count} steps.")?,
        }
        writeln!(f, " It was after {}, with seed {}.", found.from, self.seed)?;
        writeln!(f, "The layout is {}: {}.\n", self.layout.name(), self.layout)?;
        for (index, step) in found.steps.iter().enumerate() {
            writeln!(f, "  {}. {step}", index + 1)?;
        }
        for difference in &found.differences {
            writeln!(f, "\n{}", difference.what)?;
            let is_its_own = self.bytes == Bytes::Itself && difference.what.contains(BYTES);
            let right = if is_its_own { format!("{name} with an empty store") } else { "clean build".into() };
            for (who, value) in [(right.as_str(), &difference.clean), (name.as_str(), &difference.system)] {
                writeln!(f, "  {who}: {}", value.as_deref().unwrap_or("nothing").replace('\n', "\n    "))?;
            }
        }
        if found.differences.iter().any(|difference| is_about_an_end(&difference.what)) {
            writeln!(f, "\nThe last thing that {name} said:\n  {}", found.said.join("\n  "))?;
        }
        let again = match found.repeated {
            0 => "Nobody has repeated it yet.".into(),
            times => format!("It went wrong again {} of {times} times.", found.again),
        };
        let stock = match found.stock_is_right {
            Some(true) => "Cargo alone does the same steps well.",
            Some(false) => "Cargo alone is wrong too, so this may not be the system's fault.",
            None => "Nobody has asked Cargo alone yet.",
        };
        writeln!(f, "\n{again} {stock}")?;
        if found.may_be_shorter {
            writeln!(f, "There may be a shorter way to it: there was no time to try them all.")?;
        }
        if !self.system.known.is_empty() {
            writeln!(f, "What is known already does not count: {}.", self.system.known.join(", "))?;
        }
        writeln!(f, "{}, {}", self.version, self.rustc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Difference;
    use crate::step::Step;

    fn report() -> Report<u32> {
        let difference = Difference { what: "app prints generic".into(), clean: Some("7".into()), system: None };
        Report {
            system: System::stock(),
            version: "mine 1.2".into(),
            rustc: "rustc 1.100.1".into(),
            subject: Subject::Specimen { without: vec![Knob::QuietFile], other_rust: None },
            layout: Layout::Far,
            seed: 5,
            bytes: Bytes::Stock,
            found: Found {
                steps: vec![Step::Edit(7), Step::Clean],
                from: 31,
                differences: vec![difference],
                said: vec!["Finished".into()],
                repeated: 3,
                again: 2,
                stock_is_right: Some(true),
                may_be_shorter: false,
            },
        }
    }

    #[test]
    fn it_can_be_read_back() {
        let text = serde_json::to_string_pretty(&report()).unwrap();
        assert_eq!(serde_json::from_str::<Report<u32>>(&text).unwrap(), report());
        assert!(text.contains(r#""without": ["#), "{text}");
        // The older ones say nothing of what came later.
        let old = text.replace(r#"  "layout": "far","#, "").replace(",\n  \"may_be_shorter\": false", "");
        assert!(["layout", "may_be_shorter"].iter().all(|it| text.contains(it) && !old.contains(it)), "{old}");
        assert_eq!(serde_json::from_str::<Report<u32>>(&old).unwrap(), Report { layout: Layout::Plain, ..report() });
    }

    #[test]
    fn what_we_know_of_others_can_be_read() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("known");
        let files: Vec<_> = std::fs::read_dir(folder).unwrap().map(|it| it.unwrap().path()).collect();
        for file in &files {
            let text = std::fs::read_to_string(file).unwrap();
            let read = serde_json::from_str::<Report<<crate::Specimen as crate::Project>::Edit>>(&text);
            assert_eq!(read.unwrap_or_else(|error| panic!("{file:?}: {error}")).found.steps.len(), 1, "{file:?}");
        }
        assert!(!files.is_empty());
    }

    #[test]
    fn it_tells_the_story() {
        let expected = "\
stock is wrong after 2 steps. It was after 31, with seed 5.
The layout is far: the second worktree is deeper than the first one, with spaces in its path, and the target \
directories are somewhere else.

  1. 7
  2. an empty target directory

app prints generic
  clean build: 7
  stock: nothing

It went wrong again 2 of 3 times. Cargo alone does the same steps well.
mine 1.2, rustc 1.100.1
";
        assert_eq!(report().to_string(), expected);
    }

    #[test]
    fn it_says_what_nobody_knows_yet() {
        let mut report = report();
        (report.found.repeated, report.found.again, report.found.stock_is_right) = (0, 0, None);
        report.found.may_be_shorter = true;
        let expected = "\nNobody has repeated it yet. Nobody has asked Cargo alone yet.\n\
                        There may be a shorter way to it: there was no time to try them all.\n";
        assert!(report.to_string().contains(expected), "{report}");
    }

    #[test]
    fn it_does_not_accuse_when_cargo_does_the_same() {
        let mut report = report();
        report.found.stock_is_right = Some(false);
        assert!(report.to_string().contains("Cargo alone is wrong too, so this may not be the system's fault."));
        report.found.steps.clear();
        assert!(report.to_string().starts_with("stock is wrong from the first build."));
    }

    #[test]
    fn it_says_whose_bytes_they_should_have_been() {
        let mut report = report();
        report.found.differences[0].what = "bytes of target/app".into();
        assert!(report.to_string().contains("\n  clean build: 7\n"), "{report}");
        report.bytes = Bytes::Itself;
        assert!(report.to_string().contains("\n  stock with an empty store: 7\n"), "{report}");
        // What anybody can see is always compared with the stock tools.
        report.found.differences[0].what = "app prints generic".into();
        assert!(report.to_string().contains("\n  clean build: 7\n"), "{report}");
    }

    #[test]
    fn if_it_does_not_build_it_tells_what_was_said() {
        let mut report = report();
        assert!(!report.to_string().contains("Finished"));
        for command in ["", "cargo check --workspace: "] {
            report.found.differences[0].what = format!("{command}build");
            assert!(report.to_string().contains("\nThe last thing that stock said:\n  Finished\n"), "{report}");
        }
    }

    #[test]
    fn it_admits_what_it_left_out() {
        let mut report = report();
        assert!(!report.to_string().contains("does not count"), "{report}");
        report.system.known = vec!["libone".into(), "libtwo".into()];
        assert!(report.to_string().contains("\nWhat is known already does not count: libone, libtwo.\n"), "{report}");
    }

    #[test]
    fn long_values_are_told_line_by_line() {
        let mut report = report();
        report.found.differences[0].clean = Some("error: one\n  two".into());
        assert!(report.to_string().contains("  clean build: error: one\n      two\n"), "{report}");
    }
}
