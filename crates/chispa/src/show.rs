//! A verdict in a few lines, for people and for programs.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chispa_verdict::message::{Message, Speaker};
use chispa_verdict::verdict::Word;
use serde::Serialize;

use crate::mistakes::Mistake;

/// How many failures are listed. The rest of them are in what was printed before.
const LISTED: usize = 10;

/// Something that was found out, with where to read more.
#[derive(Debug, Serialize)]
pub struct News {
    /// The verdict, and whatever was wrong before.
    #[serde(flatten)]
    pub message: Message,
    /// Whether to say which command it is about, because whoever reads this did not just type it. Programs always know.
    #[serde(skip)]
    pub names_command: bool,
    /// Whether this is only known in this worktree, because it is [under review](crate::review).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub under_review: bool,
    /// What stock Rust printed the last time that it confirmed something here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<PathBuf>,
    /// For the authors of an engine that was wrong, if somebody wants to send it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reports: Vec<PathBuf>,
    /// What the shared cache was wrong about, if nobody has said it here.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mistakes: Vec<Mistake>,
}

impl fmt::Display for News {
    /// What was wrong before goes first.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut lines = Vec::new();
        for Mistake { package, version, report, .. } in &self.mistakes {
            lines.push(format!("THE CACHE WAS WRONG  about {package} {version}, so no answer from before counts"));
            lines.push(format!("    That package is not shared any more. What happened: {}", report.display()));
        }
        for alarm in &self.message.alarms {
            lines.push(format!("{}\n    That was `{}`, some time ago.", verdict(alarm), alarm.command));
        }
        lines.push(verdict(&self.message));
        if self.names_command {
            lines.push(format!("    That is about `{}`.", self.message.command));
        }
        if self.under_review && self.names_command {
            lines.push("    This worktree is under review, so the others do not know it.".into());
        }
        for report in &self.reports {
            lines.push(format!("    For the authors of the engine, if you want to tell them: {}", report.display()));
        }
        if let Some(output) = &self.output {
            lines.push(format!("    What stock Rust printed: {}", output.display()));
        }
        // Whoever can commit does not need to be told what to do.
        if !self.message.may_commit {
            lines.push(self.message.next.clone());
        }
        f.write_str(&lines.join("\n"))
    }
}

/// How it went and how sure that is, always together, and then what fails.
fn verdict(message: &Message) -> String {
    let why = message.why.as_deref().unwrap_or("nobody knows why");
    let tests = &message.tests;
    let mut count = match tests.ran {
        0 => String::new(),
        1 => ", 1 test".into(),
        many => format!(", {many} tests"),
    };
    if tests.reused > 0 {
        count += &format!(" ({} from before)", tests.reused);
    }
    count += &match message.warnings {
        0 => String::new(),
        1 => ", 1 warning".into(),
        many => format!(", {many} warnings"),
    };
    let who = |it: &Option<Speaker>| it.as_ref().map_or("nobody".into(), |it| format!("{} {}", it.name, it.version));
    let (engine, stock) = (who(&message.engine), who(&message.stock));
    let first = match message.verdict {
        Word::ProvisionalPass => format!("PROVISIONAL  passed{count}, says {engine}"),
        Word::ProvisionalFail => format!("PROVISIONAL  failed{count}, says {engine}"),
        Word::ConfirmedPass => format!("CONFIRMED  passed{count}, says {stock}"),
        Word::ConfirmedFail => format!("CONFIRMED  failed{count}, says {stock}"),
        Word::Contradicted => format!("CONTRADICTED  {why}"),
        Word::Superseded => "SUPERSEDED  the source has changed since".into(),
        Word::Unanswered => format!("CANNOT TELL  {why}"),
    };
    let errors = message.errors.iter().map(|it| format!("{} {}", it.at.as_deref().unwrap_or(""), it.message));
    let wrong: Vec<_> = tests.failed.iter().map(ToString::to_string).chain(errors).collect();
    let mut text = first;
    wrong.iter().take(LISTED).for_each(|it| text += &format!("\n    {}", it.trim()));
    if wrong.len() > LISTED {
        text += &format!("\n    and {} more", wrong.len() - LISTED);
    }
    for it in &tests.unstable {
        let counted = if tests.failed.contains(it) { "and stock Rust never passed it" } else { "so it did not count" };
        text += &format!("\n    {it} changes its mind, {counted}");
    }
    let only_there = tests.failed_only_in_copy.iter();
    only_there.for_each(|it| {
        text += &format!("\n    {it} passed where somebody asked, and failed in the copy for stock Rust")
    });
    text
}

/// How long ago something was, in the words of a person.
pub fn ago(age: Duration) -> String {
    if age < Duration::from_secs(2) { "just now".into() } else { format!("{} ago", how_long(age)) }
}

/// How long something took, in the words of a person.
pub fn how_long(it: Duration) -> String {
    match it.as_secs() {
        0..=1 => "a second".into(),
        it @ 2..=119 => format!("{it} seconds"),
        it @ 120..=7199 => format!("{} minutes", it / 60),
        it @ 7200..=172_799 => format!("{} hours", it / 3600),
        it => format!("{} days", it / 86400),
    }
}

/// A few of these files, and how many more there are.
pub fn some_of(files: &[impl AsRef<Path>]) -> String {
    let names: Vec<_> = files.iter().take(3).map(|it| it.as_ref().display().to_string()).collect();
    match files.len().saturating_sub(names.len()) {
        0 => names.join(", "),
        more => format!("{} and {more} more", names.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use chispa_engine::{Answer, read};
    use chispa_verdict::time::Time;
    use chispa_verdict::verdict::{Command, Digest, Stock, Subject, Verdict};

    use super::*;

    fn answer(engine: &str, lines: &str) -> Answer {
        let who = format!(
            r#"{{"describe":{{"engine":"{engine}","version":"1.2","checks_borrows":true,"runs_tests":true,"targets":[]}}}}"#
        );
        read([who.as_str()].into_iter().chain(lines.lines()))
    }

    fn subject() -> Subject {
        let name = |digit: &str| digit.repeat(64).parse::<Digest>().unwrap();
        let command = Command { dir: String::new(), args: vec!["test".into(), "-p".into(), "leaf".into()] };
        Subject { snapshot: name("a"), environment: name("b"), command }
    }

    fn news(verdict: &Verdict, alarms: &[Verdict]) -> News {
        let message = Message::new(verdict, &subject().snapshot, alarms);
        let (reports, mistakes) = (Vec::new(), Vec::new());
        News { message, names_command: false, under_review: false, output: None, reports, mistakes }
    }

    fn shown(verdict: &Verdict, alarms: &[Verdict]) -> String {
        news(verdict, alarms).to_string()
    }

    fn quick(lines: &str) -> Verdict {
        Verdict::answered(subject(), answer("quick", lines), Time::default())
    }

    fn stock(lines: &str) -> Verdict {
        Verdict::by_stock(Stock::new(subject(), answer("stock", lines), "1.2").unwrap(), Time::default())
    }

    const PASSED: &str = r#"{"test":{"program":"a.rs","name":"one","result":"passed","cached":true}}
{"test":{"program":"a.rs","name":"two","result":"passed"}}
{"test":{"program":"a.rs","name":"three","result":"ignored","cached":true}}
{"done":{"result":"passed","tests":3,"cpu_seconds":0.1}}"#;

    #[test]
    fn only_stock_rust_confirms() {
        let provisional = shown(&quick(PASSED), &[]);
        assert!(
            provisional.starts_with("PROVISIONAL  passed, 2 tests (1 from before), says quick 1.2\n"),
            "{provisional}"
        );
        assert!(provisional.contains("Do not commit"), "{provisional}");
        let passed = PASSED.replace(r#","cached":true"#, "");
        assert_eq!(shown(&stock(&passed), &[]), "CONFIRMED  passed, 2 tests, says stock 1.2");
    }

    #[test]
    fn a_failure_says_what_failed() {
        let test = r#"{"test":{"program":"a.rs","name":"two","result":"failed"}}
{"done":{"result":"failed","tests":1,"cpu_seconds":0.1}}"#;
        assert!(shown(&quick(test), &[]).starts_with("PROVISIONAL  failed, 1 test, says quick 1.2\n    a.rs: two\n"));
        let error = r#"{"error":{"code":"E0308","at":"a.rs:3","message":"mismatched types"}}
{"done":{"result":"failed","tests":0,"cpu_seconds":0.1}}"#;
        let refused = shown(&stock(error), &[]);
        assert!(refused.starts_with("CONFIRMED  failed, says stock 1.2\n    a.rs:3 mismatched types\n"), "{refused}");
    }

    #[test]
    fn what_nobody_knows_is_not_a_result() {
        let shown = shown(&quick(r#"{"unanswered":{"reason":"no idea"}}"#), &[]);
        assert!(shown.starts_with("CANNOT TELL  no idea\n"), "{shown}");
    }

    #[test]
    fn what_changes_its_mind_counts_if_it_never_passed() {
        let test = r#"{"test":{"program":"a.rs","name":"two","result":"failed"}}
{"done":{"result":"failed","tests":1,"cpu_seconds":0.1}}"#;
        let known = stock(test);
        let mut message = Message::new(&known, &known.subject().snapshot, &[]);
        message.tests.unstable = message.tests.failed.clone();
        assert!(verdict(&message).ends_with("a.rs: two changes its mind, and stock Rust never passed it"));
        message.tests.failed.clear();
        assert!(verdict(&message).ends_with("a.rs: two changes its mind, so it did not count"));
    }

    #[test]
    fn what_was_wrong_before_goes_first() {
        let text = shown(&stock(&PASSED.replace(r#","cached":true"#, "")), &[quick(PASSED)]);
        assert!(text.find("some time ago").unwrap() < text.find("CONFIRMED").unwrap(), "{text}");
        assert!(text.contains("`test -p leaf`"), "{text}");
    }

    #[test]
    fn what_only_one_worktree_knows_is_said_to_whoever_looks() {
        let news = |under_review, names_command| News { under_review, names_command, ..news(&quick(PASSED), &[]) };
        assert!(news(true, true).to_string().contains("under review"));
        for it in [news(false, true), news(true, false)] {
            assert!(!it.to_string().contains("under review"), "{it}");
        }
        let json = |it| serde_json::to_value(it).unwrap().get("under_review").cloned();
        assert_eq!([json(news(true, false)), json(news(false, true))], [Some(true.into()), None]);
    }

    #[test]
    fn a_cache_that_was_wrong_goes_before_everything() {
        let (package, version) = ("mid".into(), "0.1.0".into());
        let mistake = Mistake { found: Time::default(), package, version, report: "/wrong/report.txt".into() };
        let news = News { mistakes: vec![mistake], ..news(&stock(&PASSED.replace(r#","cached":true"#, "")), &[]) };
        let text = news.to_string();
        assert!(text.starts_with("THE CACHE WAS WRONG  about mid 0.1.0, "), "{text}");
        assert!(text.contains("/wrong/report.txt\nCONFIRMED  passed"), "{text}");
        let json = serde_json::to_value(&news).unwrap();
        assert_eq!((&json["mistakes"][0]["package"], &json["verdict"]), (&"mid".into(), &"confirmed_pass".into()));
    }

    #[test]
    fn a_long_list_is_cut_and_says_so() {
        let files: Vec<_> = (0..5).map(|it| format!("{it}.rs")).collect();
        assert_eq!(some_of(&files), "0.rs, 1.rs, 2.rs and 2 more");
        assert_eq!(some_of(&files[..2]), "0.rs, 1.rs");
    }

    #[test]
    fn ages_are_easy_to_read() {
        let ago = |seconds| ago(Duration::from_secs(seconds));
        assert_eq!(
            [ago(0), ago(40), ago(300), ago(7300), ago(200_000)],
            ["just now", "40 seconds ago", "5 minutes ago", "2 hours ago", "2 days ago"]
        );
    }
}
