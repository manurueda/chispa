//! What a build shows to the outside, each thing with a name, so that two builds can be compared.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::lab;

/// The fact that says whether it builds.
pub const BUILD: &str = "build";
/// How it went, if it went well.
pub const PASSES: &str = "passes";

/// The fact that says whether the tests pass.
pub const TESTS: &str = "tests";

/// How the name of a fact about the bytes of a file starts.
pub const BYTES: &str = "bytes of ";

/// Whether a difference with this name is about how a command ended. Then what it said last explains it.
pub fn is_about_an_end(what: &str) -> bool {
    [BUILD, TESTS].contains(&what.rsplit(": ").next().unwrap_or(what))
}

/// Everything we look at after a build: whether it passed, its diagnostics, what the program said.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts(BTreeMap<String, String>);

/// One thing that a clean build and the system under test do not agree on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    /// Its name.
    pub what: String,
    /// What a clean build shows, if it shows it at all.
    pub clean: Option<String>,
    /// What the system under test shows.
    pub system: Option<String>,
}

impl Facts {
    /// Adds one. A name that is taken gets a number, because two test programs may share names.
    pub fn add(&mut self, what: impl Into<String>, value: impl Into<String>) {
        let what = what.into();
        let numbered = (2..).map(|number| format!("{what} ({number})"));
        let name = std::iter::once(what.clone()).chain(numbered).find(|name| !self.0.contains_key(name));
        self.0.extend(name.map(|name| (name, value.into())));
    }

    /// Adds one that counts once, however many times it is said.
    fn say(&mut self, what: String, value: String) {
        if self.0.get(&what) != Some(&value) {
            self.add(what, value);
        }
    }

    /// Adds those of the same build that somebody else saw.
    pub fn merge(&mut self, other: Self) {
        other.0.into_iter().for_each(|(what, value)| self.say(what, value));
    }

    /// What the compiler said that is not in the other ones.
    pub fn said_only_here<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = &'a String> {
        self.0.iter().filter(|(what, value)| other.0.get(*what) != Some(*value)).map(|(what, _)| what)
    }

    /// Whether it was built.
    pub fn passes(&self) -> bool {
        self.0.get(BUILD).is_some_and(|it| it == PASSES)
    }

    /// Whether the compiler found an error.
    pub fn has_error(&self) -> bool {
        self.0.keys().any(|what| what.starts_with("error"))
    }

    /// Every difference with a clean build. If one passes and the other does not, the rest is noise.
    pub fn against(&self, clean: &Self) -> Vec<Difference> {
        let (one, other) = (self.0.get(BUILD), clean.0.get(BUILD));
        let counts = |what: &str| one == other || what == BUILD || what.starts_with("error");
        let names: BTreeSet<_> = self.0.keys().chain(clean.0.keys()).filter(|what| counts(what)).collect();
        let differs = names.into_iter().filter(|what| self.0.get(*what) != clean.0.get(*what));
        differs
            .map(|what| Difference {
                what: what.clone(),
                clean: clean.0.get(what).cloned(),
                system: self.0.get(what).cloned(),
            })
            .collect()
    }
}

/// What Cargo printed, read line by line.
#[derive(Debug, Default)]
pub struct Transcript {
    /// Diagnostics and tests.
    pub facts: Facts,
    /// The programs it built, other than tests.
    pub programs: Vec<PathBuf>,
    /// Every file it built.
    pub artifacts: Vec<PathBuf>,
    /// What was not there already, or not good any more.
    pub compiled: BTreeSet<String>,
    /// The files that a message sends people to, each with the name of the message.
    pub named: Vec<(String, PathBuf)>,
    /// Why nobody should believe it, if the compiler itself broke.
    pub crash: Option<String>,
}

impl Transcript {
    /// Takes one line.
    pub fn line(&mut self, line: &str) {
        if let Some(message) = line.starts_with('{').then(|| serde_json::from_str::<Value>(line).ok()).flatten() {
            match message["reason"].as_str() {
                Some("compiler-message") => self.diagnostic(&message["message"]),
                Some("compiler-artifact") => self.artifact(&message),
                _ => {}
            }
        } else if let Some((name, result)) = line.strip_prefix("test ").and_then(|line| line.rsplit_once(" ... ")) {
            self.facts.add(format!("test {name}"), result);
        }
    }

    fn diagnostic(&mut self, message: &Value) {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let (level, what) = (text(&message["level"]), text(&message["message"]));
        let mut spans = message["spans"].as_array().into_iter().flatten();
        let place = spans.find(|span| span["is_primary"] == true);
        if level == "error: internal compiler error" {
            self.crash = Some(what.clone());
        }
        // Counts of what was said before it.
        let summary = what.ends_with(" emitted") || what.starts_with("aborting due to ");
        if level == "failure-note" || (place.is_none() && summary) {
            return;
        }
        let code = message["code"]["code"].as_str().map(|code| format!("[{code}]")).unwrap_or_default();
        let place = place.map(|span| format!(" at {}:{}", text(&span["file_name"]), span["line_start"]));
        // The compiler explains a lint only the first time, and the first one is not always the same.
        let rendered = text(&message["rendered"]);
        let rendered: Vec<_> = rendered.lines().filter(|line| !line.ends_with(" on by default")).collect();
        let rendered = rendered.join("\n");
        let name = format!("{level}{code}{}: {what}", place.unwrap_or_default());
        let quoted = rendered.match_indices('\'').filter_map(|(at, _)| rendered[at + 1..].split('\'').next());
        let files = quoted.filter(|text| text.starts_with(lab::NAME));
        self.named.extend(files.map(|file| (name.clone(), file.into())));
        self.facts.say(name, without_numbers(&rendered));
    }

    fn artifact(&mut self, message: &Value) {
        let files = message["filenames"].as_array().into_iter().flatten().filter_map(Value::as_str);
        self.artifacts.extend(files.map(PathBuf::from));
        if message["fresh"] == false {
            self.compiled.extend(message["target"]["name"].as_str().map(Into::into));
        }
        let is_program = message["target"]["kind"][0] == "bin" && message["profile"]["test"] == false;
        self.programs.extend(message["executable"].as_str().filter(|_| is_program).map(PathBuf::from));
    }
}

/// What the names have of the files where rustc writes a type that is too long for a message.
pub(crate) const LONG_TYPE: &str = ".long-type-";

/// The same text without the numbers of the files where rustc writes long types, which are others every time.
fn without_numbers(text: &str) -> String {
    let mut parts = text.split(LONG_TYPE);
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |text, part| text + LONG_TYPE + part.trim_start_matches(|it: char| it.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn facts(pairs: &[(&str, &str)]) -> Facts {
        let mut facts = Facts::default();
        pairs.iter().for_each(|(what, value)| facts.add(*what, *value));
        facts
    }

    fn difference(what: &str, clean: Option<&str>, system: Option<&str>) -> Difference {
        Difference { what: what.into(), clean: clean.map(Into::into), system: system.map(Into::into) }
    }

    #[test]
    fn it_names_what_differs_what_is_missing_and_what_is_extra() {
        let clean = facts(&[("build", "passes"), ("generic", "7"), ("macro", "1"), ("warning", "unused")]);
        let system = facts(&[("build", "passes"), ("generic", "3"), ("macro", "1"), ("extra", "x")]);
        let expected = [
            difference("extra", None, Some("x")),
            difference("generic", Some("7"), Some("3")),
            difference("warning", Some("unused"), None),
        ];
        assert_eq!(system.against(&clean), expected);
        assert_eq!(clean.against(&clean), []);
    }

    #[test]
    fn when_only_one_builds_the_rest_is_noise() {
        let clean = facts(&[("build", "fails"), ("error[E0761] at base/src/lib.rs:12", "two files")]);
        let system = facts(&[("build", "passes"), ("generic", "3")]);
        let expected = [
            difference("build", Some("fails"), Some("passes")),
            difference("error[E0761] at base/src/lib.rs:12", Some("two files"), None),
        ];
        assert_eq!(system.against(&clean), expected);
    }

    #[test]
    fn two_things_with_one_name_are_two_things() {
        let one = facts(&[("test adds", "ok"), ("test adds", "FAILED")]);
        let other = facts(&[("test adds", "ok"), ("test adds", "ok")]);
        assert_eq!(other.against(&one), [difference("test adds (2)", Some("FAILED"), Some("ok"))]);
    }

    fn message(level: &str, code: &str, text: &str, line: u32) -> String {
        format!(
            r#"{{"reason":"compiler-message","message":{{"level":"{level}","code":{code},"message":"{text}","rendered":"{level}: {text}\n","spans":[{{"file_name":"base/src/flat.rs","line_start":{line},"is_primary":true}}]}}}}"#
        )
    }

    #[test]
    fn diagnostics_are_a_set_whatever_their_order() {
        let read = |lines: &[String]| {
            let mut transcript = Transcript::default();
            lines.iter().for_each(|line| transcript.line(line));
            transcript.facts
        };
        let unused = message("warning", r#"{"code":"dead_code"}"#, "never used", 3);
        let types = message("error", r#"{"code":"E0308"}"#, "mismatched types", 4);
        let summary = r#"{"reason":"compiler-message","message":{"level":"warning","code":null,"message":"1 warning emitted","rendered":"x","spans":[]}}"#;
        let one = read(&[unused.clone(), types.clone(), types.clone(), summary.into()]);
        assert_eq!(one, read(&[types.clone(), unused.clone()]));
        let lost = read(&[unused]).against(&read(&[types]));
        assert_eq!(lost[0].what, "error[E0308] at base/src/flat.rs:4: mismatched types");
        assert_eq!(lost[1].what, "warning[dead_code] at base/src/flat.rs:3: never used");
    }

    #[test]
    fn it_finds_the_programs_and_leaves_the_tests_apart() {
        let artifact = |kind: &str, test: bool, executable: &str| {
            format!(
                r#"{{"reason":"compiler-artifact","target":{{"kind":["{kind}"]}},"profile":{{"test":{test}}},"filenames":["/t/{kind}"],"executable":{executable}}}"#
            )
        };
        let mut transcript = Transcript::default();
        transcript.line(&artifact("lib", false, "null"));
        transcript.line(&artifact("bin", false, r#""/t/app""#));
        transcript.line(&artifact("bin", true, r#""/t/app-1""#));
        assert_eq!(transcript.programs, [PathBuf::from("/t/app")]);
        assert_eq!(transcript.artifacts, ["/t/lib", "/t/bin", "/t/bin"].map(PathBuf::from));
    }

    #[test]
    fn it_knows_what_was_compiled_again_and_which_files_a_message_names() {
        let mut transcript = Transcript::default();
        for (name, fresh) in [("base", "true"), ("app", "false"), ("odd", "null")] {
            transcript.line(&format!(
                r#"{{"reason":"compiler-artifact","target":{{"kind":["lib"],"name":"{name}"}},"fresh":{fresh}}}"#
            ));
        }
        assert_eq!(transcript.compiled, BTreeSet::from(["app".into()]));
        let text = "it doesn't fit, so see '{lab}/one two/type.txt' and not '/etc/type.txt'";
        transcript.line(&message("warning", "null", text, 3));
        let named = (format!("warning at base/src/flat.rs:3: {text}"), PathBuf::from("{lab}/one two/type.txt"));
        assert_eq!(transcript.named, [named]);
    }

    #[test]
    fn a_long_type_goes_to_a_file_whose_number_says_nothing() {
        let read = |number: u32| {
            let mut transcript = Transcript::default();
            let text = format!("it is in '{{lab}}/one/base-0f.long-type-{number}.txt', on line 7");
            transcript.line(&message("note", "null", "long", 3).replace("note: long", &text));
            (transcript.facts, transcript.named.remove(0).1)
        };
        let (one, other) = (read(12), read(345));
        assert_eq!(one.0, other.0);
        assert_eq!(one.1, Path::new("{lab}/one/base-0f.long-type-12.txt"));
        assert_ne!(one.1, other.1);
    }

    #[test]
    fn tests_count_with_their_result_and_a_crash_is_not_an_answer() {
        let mut transcript = Transcript::default();
        for line in
            ["running 2 tests", "test tests::a ... ok", "test tests::b - should panic ... FAILED", "test result: ok."]
        {
            transcript.line(line);
        }
        assert_eq!(transcript.facts, facts(&[("test tests::a", "ok"), ("test tests::b - should panic", "FAILED")]));
        assert_eq!(transcript.crash, None);
        transcript.line(&message("error: internal compiler error", "null", "oh no", 1));
        assert_eq!(transcript.crash.as_deref(), Some("oh no"));
    }
}
