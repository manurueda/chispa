//! What to tell the authors of an engine that was wrong.
//!
//! It stays on this machine. Sending it is a step that a person takes, after reading all of it: the text ends with a
//! list of what it contains.

use std::fmt;

use chispa_engine::{Answer, Outcome};

use crate::compare::{Comparison, that_ran};
use crate::secrets::Secrets;
use crate::smaller::Search;
use crate::verdict::{Verdict, Word};

/// How many errors or tests are listed. More of them would not explain more.
const LISTED: usize = 20;

/// The report of one contradiction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Everything, ready to be read and sent.
    pub text: String,
    /// What there is in the text, one thing each. It is also at the end of it.
    pub contents: Vec<String>,
}

impl Report {
    /// Writes the report of a contradicted verdict. There is nothing to report about any other. `search` is what came of
    /// looking for a smaller command, once somebody has.
    pub fn new(verdict: &Verdict, search: Option<&Search>, secrets: &Secrets) -> Option<Self> {
        let (Word::Contradicted, Some(why)) = (verdict.word(), verdict.why()) else { return None };
        let (engine, stock) = (verdict.engine()?, verdict.stock()?);
        let (engine_is, stock_is) = (engine.engine.as_ref()?, stock.engine.as_ref()?);
        let subject = verdict.subject();
        let smaller = search.and_then(|it| it.found.as_ref()).filter(|it| **it != subject.command);
        let smaller = smaller.map(|it| format!("Smaller      {it}\n")).unwrap_or_default();
        let mut text = format!(
            "{why}\n\nEngine       {} {}\nStock Rust   {}\nCommand      {}\n{smaller}Source       {}\nEnvironment  {}\n\n",
            engine_is.engine,
            engine_is.version,
            stock_is.version,
            subject.command,
            subject.snapshot,
            subject.environment,
        );
        let mut contents = vec![
            "the names and versions of the engine and of stock Rust".to_owned(),
            "the command, and the directory of the project where it ran".to_owned(),
            "two hashes, of the source and of the tools around it".to_owned(),
        ];

        let listed = if let Some(Comparison::DifferentBehaviour { tests }) = verdict.comparison() {
            text += "These tests ran again several times, always with the same result:\n";
            let listed = list(&mut text, tests.iter().map(|it| it.explain(&engine_is.engine)));
            if listed == 1 {
                "the name of 1 test, and how it ended".into()
            } else {
                format!("the names of {listed} tests, and how they ended")
            }
        } else {
            let mut listed = says(&mut text, &engine_is.engine, engine);
            text += "\n";
            listed += says(&mut text, "Stock Rust", stock);
            if listed == 1 {
                "1 error, with its code, its place and the first line of its message".into()
            } else {
                format!("{listed} errors, with their codes, their places and the first lines of their messages")
            }
        };
        contents.push(listed);
        text += "\n";
        contents.extend(looked(&mut text, search));
        text += "\nThis report contains, and nothing else:\n";
        contents.iter().for_each(|it| text += &format!("  - {it}\n"));
        Some(Self { text: secrets.hide(&text), contents })
    }
}

/// Adds what somebody said, and returns how many errors that lists.
fn says(text: &mut String, who: &str, answer: &Answer) -> usize {
    if answer.errors.is_empty() {
        let ends = if answer.outcome == Outcome::Passed { "passes" } else { "builds, and that some tests fail" };
        *text += &format!("{who} says that it {ends}, with {} tests.\n", that_ran(answer).count());
        return 0;
    }
    *text += &format!("{who} says that it fails:\n");
    list(
        text,
        answer.errors.iter().map(|it| {
            let code = it.code.as_ref().map(|it| format!("{it} ")).unwrap_or_default();
            let place = it.at.as_ref().map(|it| format!("{it}: ")).unwrap_or_default();
            format!("{code}{place}{}", it.message)
        }),
    )
}

/// Adds what came of looking for a smaller command, and returns what is new in the report with that.
fn looked(text: &mut String, search: Option<&Search>) -> Option<String> {
    let Some(Search { tried, is_finished, .. }) = search else {
        *text += "Nobody has looked for a smaller command that shows the same yet.\n";
        return None;
    };
    if tried.is_empty() {
        let why =
            if *is_finished { "There is nothing to take away from" } else { "There was no time to look for less than" };
        *text += &format!("{why} this command.\n");
        return None;
    }
    *text += "To find a smaller command, both were asked these too, once each:\n";
    for (command, is_shown) in tried {
        *text += &format!("  {}  {command}\n", if *is_shown { "shows the same" } else { "does not      " });
    }
    if !is_finished {
        *text += "There was no time for more.\n";
    }
    Some("the commands that were tried to find a smaller one".into())
}

/// Adds some lines, not too many, and returns how many.
fn list(text: &mut String, lines: impl ExactSizeIterator<Item = String>) -> usize {
    let all = lines.len();
    lines.take(LISTED).for_each(|it| *text += &format!("  {it}\n"));
    if all > LISTED {
        *text += &format!("  and {} more\n", all - LISTED);
    }
    all.min(LISTED)
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;
    use crate::examples::{about, at, says};
    use crate::trial::{ROUNDS, Rerun, Ruling, judge};
    use crate::verdict::{Command, STOCK, Stock};

    fn report(engine: &str, stock: &str, change: impl Fn(&mut Answer)) -> Option<Report> {
        report_with(None, engine, stock, change)
    }

    fn report_with(search: Option<&Search>, engine: &str, stock: &str, change: impl Fn(&mut Answer)) -> Option<Report> {
        let answer = |words| {
            let mut answer = says(STOCK, words);
            change(&mut answer);
            Stock::new(about("test -p leaf"), answer, "1.0").unwrap()
        };
        let verdict = Verdict::answered(about("test -p leaf"), says("ohm", engine), at(1));
        let rerun = Rerun { engine: says("ohm", engine), stock: answer(stock), where_asked: None };
        let reruns = vec![rerun; ROUNDS];
        let secrets = Secrets::new(
            Path::new("/Users/ada/project"),
            Path::new("/Users/ada"),
            [("TOKEN".to_owned(), "ghp_0123456789".to_owned())],
        );
        match judge(&verdict, &answer(stock), &reruns, &BTreeSet::new(), at(2)).unwrap() {
            Ruling::Settled { verdict, .. } => Report::new(&verdict, search, &secrets),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn it_says_everything_and_lists_what_it_says() {
        let report = report("a+ b+ c~", "E0502@lib.rs:9", |_| ()).unwrap();
        let expected = format!(
            "\
ohm accepts a program that stock Rust refuses

Engine       ohm 1.0
Stock Rust   1.0
Command      test -p leaf
Source       {}
Environment  {}

ohm says that it passes, with 2 tests.

Stock Rust says that it fails:
  E0502 lib.rs:9: stock refuses it

Nobody has looked for a smaller command that shows the same yet.

This report contains, and nothing else:
  - the names and versions of the engine and of stock Rust
  - the command, and the directory of the project where it ran
  - two hashes, of the source and of the tools around it
  - 1 error, with its code, its place and the first line of its message
",
            "a1".repeat(32),
            "e2".repeat(32)
        );
        assert_eq!(report.text, expected);
        assert_eq!(report.contents.len(), 4);
    }

    #[test]
    fn tests_that_differ_are_listed_with_both_ends() {
        let report = report("lib/a+ lib/b+ lib/c-", "lib/a+ lib/b- lib/c-", |_| ()).unwrap();
        assert!(report.text.starts_with("lib: b passes with ohm and fails with stock Rust\n"), "{report}");
        assert!(report.text.contains("\n  lib: b passes with ohm and fails with stock Rust\n"), "{report}");
        assert!(report.contents.contains(&"the name of 1 test, and how it ended".into()), "{report}");
    }

    #[test]
    fn it_says_what_was_tried_to_find_a_smaller_command() {
        let command = |words: &str| Command { dir: String::new(), args: words.split(' ').map(Into::into).collect() };
        let text = |found: Option<&str>, tried: &[(&str, bool)], is_finished| {
            let tried = tried.iter().map(|(words, is_shown)| (command(words), *is_shown)).collect();
            let search = Search { found: found.map(command), tried, is_finished };
            report_with(Some(&search), "a+", "E0502@lib.rs:9", |_| ()).unwrap().text
        };
        let found = text(Some("check"), &[("check --lib", false), ("check", true)], true);
        assert!(found.contains("\nCommand      test -p leaf\nSmaller      check\nSource "), "{found}");
        let tried = "once each:\n  does not        check --lib\n  shows the same  check\n\nThis report";
        assert!(found.contains(tried), "{found}");
        assert!(found.contains("\n  - the commands that were tried to find a smaller one\n"), "{found}");

        let halfway = text(None, &[("check", false)], false);
        assert!(halfway.contains("does not        check\nThere was no time for more.\n"), "{halfway}");
        assert!(!text(Some("test -p leaf"), &[("test -p leaf", true)], true).contains("Smaller"), "that is no smaller");
        let nothing = text(None, &[], true);
        assert!(nothing.contains("\nThere is nothing to take away from this command.\n"), "{nothing}");
        assert!(text(None, &[], false).contains("no time to look for less than this command"));
    }

    #[test]
    fn nothing_private_is_in_it() {
        let report = report("a+", "@x", |answer| {
            answer.errors[0].at = Some("/Users/ada/project/src/lib.rs:1".into());
            answer.errors[0].message = "ghp_0123456789 in /Users/ada/.netrc".into();
        });
        let text = report.unwrap().text;
        assert!(text.contains("  <worktree>/src/lib.rs:1: <$TOKEN> in <home>/.netrc\n"), "{text}");
        assert!(!text.contains("ada") && !text.contains("ghp_"), "{text}");
    }

    #[test]
    fn a_long_list_is_cut_and_says_so() {
        let words: Vec<_> = (0..50).map(|it| format!("E0001@lib.rs:{it}")).collect();
        let text = report("a+", &words.join(" "), |_| ()).unwrap().text;
        assert_eq!(text.matches("E0001").count(), LISTED);
        assert!(text.contains("\n  and 30 more\n") && text.contains("  - 20 errors, with"), "{text}");
    }

    #[test]
    fn without_a_contradiction_there_is_no_report() {
        assert_eq!(report("a+", "a+", |_| ()), None);
        assert_eq!(
            Report::new(
                &Verdict::answered(about("test"), says("ohm", "a+"), at(1)),
                None,
                &Secrets::new(Path::new("/a"), Path::new("/b"), [])
            ),
            None
        );
    }
}
