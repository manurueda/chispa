//! What to tell the authors of an engine that was wrong, and what we want to know if it was stock Rust.
//!
//! It stays on this machine. Sending it is a step that a person takes, after reading all of it: the text ends with a
//! list of what it contains.

use chispa_engine::{Answer, Outcome};

use crate::compare::{Comparison, compare, that_ran};
use crate::secrets::Secrets;
use crate::verdict::{Stock, Verdict, Word};

/// How many errors or tests are listed. More of them would not explain more.
const LISTED: usize = 20;

/// The report of a contradicted verdict, ready to be read and sent. There is nothing to report about any other.
pub fn of(verdict: &Verdict, secrets: &Secrets) -> Option<String> {
    let (Word::Contradicted, Some(why)) = (verdict.word(), verdict.why()) else { return None };
    let (engine, stock) = (verdict.engine()?, verdict.stock()?);
    let (engine_is, stock_is) = (engine.engine.as_ref()?, stock.engine.as_ref()?);
    let subject = verdict.subject();
    let mut text = format!(
        "{why}\n\nEngine       {} {}\nStock Rust   {}\nCommand      {}\nSource       {}\nEnvironment  {}\n\n",
        engine_is.engine, engine_is.version, stock_is.version, subject.command, subject.snapshot, subject.environment,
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
    text += "\nThis report contains, and nothing else:\n";
    contents.iter().for_each(|it| text += &format!("  - {it}\n"));
    Some(secrets.hide(&text))
}

/// The report about stock Rust, if it says something else when it begins from an empty target directory than `before`.
pub fn of_change(before: &Stock, now: &Stock, secrets: &Secrets) -> Option<String> {
    let (subject, stock_is) = (&now.subject, now.answer.engine.as_ref()?);
    let lines: Vec<String> = match compare(&before.answer, &now.answer) {
        Comparison::DifferentBehaviour { tests } => {
            tests.iter().map(|it| it.explain("what was there before")).collect()
        }
        Comparison::TooPermissive { .. } => vec!["it built with what was there before, and now it does not".into()],
        Comparison::TooStrict { .. } => vec!["it did not build with what was there before, and now it does".into()],
        _ => return None,
    };
    let mut text = format!(
        "Stock Rust says something else when it begins from an empty target directory, and that is what counts.\n\n\
        Stock Rust   {}\nCommand      {}\nSource       {}\nEnvironment  {}\n\n",
        stock_is.version, subject.command, subject.snapshot, subject.environment,
    );
    list(&mut text, lines.into_iter());
    text += "\n\
        Cargo had taken something old for new there: because of a fault of its own, or of what the shared cache had put\n\
        there. If `cargo test` still says the same as before where you work, `cargo clean` puts that right. It can also be\n\
        that a test does not always end in the same way.\n\n\
        If you want to tell us: https://github.com/manurueda/chispa/issues. This report contains the version of Rust, the\n\
        command and where in the project it ran, two hashes and the names of those tests, and nothing else.\n";
    Some(secrets.hide(&text))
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

/// Adds some lines, not too many, and returns how many.
fn list(text: &mut String, lines: impl ExactSizeIterator<Item = String>) -> usize {
    let all = lines.len();
    lines.take(LISTED).for_each(|it| *text += &format!("  {it}\n"));
    if all > LISTED {
        *text += &format!("  and {} more\n", all - LISTED);
    }
    all.min(LISTED)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::examples::{about, at, says, settle_with};
    use crate::verdict::STOCK;

    fn report(engine: &str, stock: &str, change: impl FnOnce(&mut Answer)) -> Option<String> {
        let mut stock = says(STOCK, stock);
        change(&mut stock);
        let verdict = Verdict::answered(about("test -p leaf"), says("ohm", engine), at(1));
        let secrets = Secrets::new(
            Path::new("/Users/ada/project"),
            Path::new("/Users/ada"),
            [("TOKEN".to_owned(), "ghp_0123456789".to_owned())],
        );
        of(&settle_with(&verdict, stock), &secrets)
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

This report contains, and nothing else:
  - the names and versions of the engine and of stock Rust
  - the command, and the directory of the project where it ran
  - two hashes, of the source and of the tools around it
  - 1 error, with its code, its place and the first line of its message
",
            "a1".repeat(32),
            "e2".repeat(32)
        );
        assert_eq!(report, expected);
    }

    #[test]
    fn tests_that_differ_are_listed_with_both_ends() {
        let report = report("lib/a+ lib/b+ lib/c-", "lib/a+ lib/b- lib/c-", |_| ()).unwrap();
        assert!(report.starts_with("lib: b passes with ohm and fails with stock Rust\n"), "{report}");
        assert!(report.contains("\n  lib: b passes with ohm and fails with stock Rust\n"), "{report}");
        assert!(report.contains("\n  - the name of 1 test, and how it ended\n"), "{report}");
    }

    #[test]
    fn nothing_private_is_in_it() {
        let text = report("a+", "@x", |answer| {
            answer.errors[0].at = Some("/Users/ada/project/src/lib.rs:1".into());
            answer.errors[0].message = "ghp_0123456789 in /Users/ada/.netrc".into();
        });
        let text = text.unwrap();
        assert!(text.contains("  <worktree>/src/lib.rs:1: <$TOKEN> in <home>/.netrc\n"), "{text}");
        assert!(!text.contains("ada") && !text.contains("ghp_"), "{text}");
    }

    #[test]
    fn it_says_what_stock_rust_changed_its_mind_about() {
        let text = |before: &str, now: &str| {
            let [before, now] =
                [before, now].map(|it| Stock::new(about("test -p leaf"), says(STOCK, it), "1.0").unwrap());
            of_change(&before, &now, &Secrets::new(Path::new("/a"), Path::new("/b"), []))
        };
        let tests = text("lib/a+ lib/b+ lib/c-", "lib/a+ lib/b- lib/c+").unwrap();
        assert!(tests.contains("\nCommand      test -p leaf\nSource       a1a1"), "{tests}");
        assert!(tests.contains("\n  lib: b passes with what was there before and fails with stock Rust\n"), "{tests}");
        assert!(tests.contains("\n  lib: c fails with what was there before and passes with stock Rust\n"), "{tests}");
        assert!(text("a+", "E0502@lib.rs:9").unwrap().contains("\n  it built with what was there before, and now it"));
        assert!(text("E0502@lib.rs:9", "a+").unwrap().contains("\n  it did not build with what was there before, and"));
        for (before, now) in [("a+ b-", "b- a+"), ("a+", "?killed"), ("E0502@lib.rs:9", "E0502@lib.rs:9")] {
            assert_eq!(text(before, now), None, "{before}, {now}");
        }
    }

    #[test]
    fn a_long_list_is_cut_and_says_so() {
        let words: Vec<_> = (0..50).map(|it| format!("E0001@lib.rs:{it}")).collect();
        let text = report("a+", &words.join(" "), |_| ()).unwrap();
        assert_eq!(text.matches("E0001").count(), LISTED);
        assert!(text.contains("\n  and 30 more\n") && text.contains("  - 20 errors, with"), "{text}");
    }

    #[test]
    fn without_a_contradiction_there_is_no_report() {
        assert_eq!(report("a+", "a+", |_| ()), None);
        let provisional = Verdict::answered(about("test"), says("ohm", "a+"), at(1));
        assert_eq!(of(&provisional, &Secrets::new(Path::new("/a"), Path::new("/b"), [])), None);
    }
}
