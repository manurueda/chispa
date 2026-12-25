//! What people read while we build: what they would read if Cargo did it.

use std::collections::HashSet;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::time::{Duration, Instant};

use super::by_cargo::{FINISHED, Words};
use super::launch::Launch;
use super::make::News;
use super::part::Part;
use crate::cargo::{Heard, REFUSED, Transcript};
use crate::{Event, Question};

/// Says it to somebody who hears.
pub(super) struct Teller<'a> {
    /// What Cargo said by itself the last time.
    words: &'a Words,
    begin: Instant,
    color: bool,
    hear: &'a mut dyn FnMut(Heard),
    transcript: Transcript,
    /// What it has said of each package that somebody compiles.
    titles: HashSet<String>,
    is_broken: bool,
}

impl<'a> Teller<'a> {
    /// Says what there is to say before anything starts, with what the compiler said of what is `kept`.
    pub fn new<'b>(
        words: &'a Words,
        question: &Question,
        begin: Instant,
        kept: impl Iterator<Item = (&'b Part, &'b [String])>,
        hear: &'a mut dyn FnMut(Heard),
    ) -> Self {
        let transcript = Transcript::new(question.root.clone(), question.denies_warnings);
        let titles = HashSet::new();
        let mut it = Self { words, begin, color: question.color, hear, transcript, titles, is_broken: false };
        words.before.iter().for_each(|line| it.line(line));
        kept.for_each(|(part, said)| it.is_there(part, false, "", said));
        words.after.iter().for_each(|line| it.line(line));
        it
    }

    pub fn news(&mut self, news: News) {
        match news {
            News::Kept { part, said } => self.is_there(part, false, "", said),
            News::Starts(launch) => {
                let title = title(launch);
                if !self.words.is_quiet() && !self.titles.contains(&title) {
                    self.line(&title);
                    self.titles.insert(title);
                }
            }
            News::Made { part, said, printed } => self.is_there(part, true, printed, said),
            News::Nothing => (self.hear)(Heard::Nothing),
            News::Refused { part, said, blame, printed, are_others } => {
                self.compiler(printed, said);
                self.refused(part, blame, are_others);
            }
        }
    }

    /// Everything is there. Gives how many things the compiler warns about.
    pub fn finished(mut self) -> usize {
        let words = self.words;
        words.end.iter().for_each(|it| self.line(&now(it, self.begin.elapsed())));
        self.transcript.warnings()
    }

    /// Whether Cargo would refuse what is there, because the compiler warns about something.
    pub fn is_denied(&self) -> bool {
        self.transcript.is_denied()
    }

    /// Something does not compile, or somebody does not want it like that, and this is the whole answer.
    pub fn over(self, cpu_seconds: f64) -> Vec<Event> {
        self.transcript.finish(ExitStatus::from_raw(REFUSED << 8), cpu_seconds)
    }

    /// Something is as it is going to be in this build, and this is what the compiler has to say of it.
    fn is_there(&mut self, part: &Part, is_new: bool, printed: &str, said: &[String]) {
        self.compiler(printed, said);
        (self.hear)(Heard::Built(part.built(is_new)));
    }

    fn line(&mut self, line: &str) {
        (self.hear)(Heard::Line(line));
    }

    fn compiler(&mut self, printed: &str, said: &[String]) {
        printed.lines().for_each(|it| self.line(it));
        said.iter().for_each(|it| self.transcript.rustc(it, self.color, self.hear));
    }

    fn refused(&mut self, part: &Part, blame: &str, are_others: bool) {
        // It may be because of what its build script warned about, so Cargo says that again.
        let script = format!("warning: {}: ", part.package());
        let words = self.words;
        words.before.iter().chain(&words.after).filter(|it| it.starts_with(&script)).for_each(|it| self.line(it));
        self.line(&format!("error: could not compile {}{blame}", part.name()));
        if !self.is_broken && are_others && !words.is_quiet() {
            self.line("warning: build failed, waiting for other jobs to finish...");
        }
        self.is_broken = true;
    }
}

/// What Cargo says of a package when it starts to compile it.
fn title(launch: &Launch) -> String {
    let [name, version, place] = ["CARGO_PKG_NAME", "CARGO_PKG_VERSION", "CARGO_MANIFEST_DIR"]
        .map(|it| launch.variable(it).unwrap_or_default().to_string_lossy());
    // Cargo only says where something is if somebody works on it there.
    let place = if launch.is_download() { String::new() } else { format!(" ({place})") };
    format!("   Compiling {name} v{version}{place}")
}

/// The same line, but if it says how long it took to build, it says how long it took now.
fn now(line: &str, took: Duration) -> String {
    let finished = Some(line).filter(|it| it.starts_with(FINISHED)).and_then(|it| it.rsplit_once(" in "));
    let Some((finished, _)) = finished else { return line.into() };
    let (seconds, hundredths) = (took.as_secs(), took.subsec_millis() / 10);
    match seconds / 60 {
        0 => format!("{finished} in {seconds}.{hundredths:02}s"),
        minutes => format!("{finished} in {minutes}m {:02}s", seconds % 60),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::part::testing::Place;
    use super::super::past::testing::runner;
    use super::*;
    use crate::{CompileError, Finish};

    /// Something that the compiler thinks, and how people read it.
    fn thought(level: &str, message: &str) -> (String, String) {
        let rendered = format!("{level}: {message}");
        let line = serde_json::json!({
            "$message_type": "diagnostic", "level": level, "code": null, "message": message, "spans": [],
            "children": [], "rendered": format!("{rendered}\n"),
        });
        (line.to_string(), rendered)
    }

    #[test]
    fn it_says_what_cargo_would() {
        let place = Place::new();
        let library = place.library("debug/build/leaf/1");
        let program = place.program("debug/build/leaf/2", "bin", "my_app", "debug/my-app");
        let variables = [("CARGO_PKG_NAME", "leaf"), ("CARGO_PKG_VERSION", "0.1.0"), ("CARGO_MANIFEST_DIR", "/w/leaf")];
        let variables = variables.map(|(name, value)| (name.into(), value.into())).into();
        let launch = Launch { program: "/bin/chispa".into(), args: Vec::new(), dir: "/w".into(), variables };
        let [(kept, old), (warning, new), (error, wrong)] =
            [("warning", "old"), ("warning", "new"), ("error", "wrong")].map(|(level, it)| thought(level, it));
        let script = "warning: leaf@0.1.0: from its script";
        let loud = serde_json::json!({
            "before": [script, "warning: twig@0.1.0: from another one"],
            "after": ["warning: from the manifest"],
            "end": ["    Finished `test` profile target(s) in 0.49s"],
        });
        let loud: Words = serde_json::from_value(loud).unwrap();
        for (words, is_quiet) in [(loud, false), (Words::default(), true)] {
            let mut said = Vec::new();
            let mut hear = |heard: Heard| match heard {
                Heard::Line(line) | Heard::Diagnostic(line) => said.push(line.to_owned()),
                Heard::Built(it) => {
                    let when = if it.is_new { "" } else { ", as before" };
                    said.push(format!("{} files{when}", it.files.len()));
                }
                Heard::Nothing => said.push("nothing".into()),
                Heard::Programs(_) | Heard::Order(_) | Heard::Artifact(_) | Heard::Script(_) => {
                    panic!("somebody else says so")
                }
            };
            let question = &runner(Arc::new(())).question;
            let [kept, made, refused] = [&kept, &warning, &error].map(std::slice::from_ref);
            let mut teller = Teller::new(&words, question, Instant::now(), [(&library, kept)].into_iter(), &mut hear);
            teller.news(News::Starts(&launch));
            teller.news(News::Starts(&launch));
            teller.news(News::Nothing);
            teller.news(News::Kept { part: &program, said: kept });
            teller.news(News::Made { part: &library, said: made, printed: "hello\n" });
            for part in [&library, &program] {
                let blame = " due to 1 previous error";
                teller.news(News::Refused { part, said: refused, blame, printed: "", are_others: true });
            }
            let events = teller.over(1.5);
            let mistake = CompileError { code: None, at: None, message: "wrong".into() };
            assert!(
                matches!(&events[..], [Event::Error(it), Event::Done(done)] if *it == mistake
                && (done.result, done.exit_code, done.warnings) == (Finish::Failed, Some(101), 2)),
                "{events:?}"
            );

            let no = |part: &str| format!("error: could not compile `leaf` ({part}) due to 1 previous error");
            let all = [
                (true, script),
                (true, &words.before.get(1).cloned().unwrap_or_default()),
                (false, &old),
                (false, "2 files, as before"),
                (true, "warning: from the manifest"),
                (true, "   Compiling leaf v0.1.0 (/w/leaf)"),
                (false, "nothing"),
                (false, "1 files, as before"),
                (false, "hello"),
                (false, &new),
                (false, "2 files"),
                (false, &wrong),
                (true, script),
                (false, &no("lib")),
                (true, "warning: build failed, waiting for other jobs to finish..."),
                (true, script),
                (false, &no("bin \"my-app\"")),
            ];
            let expected: Vec<_> = all.iter().filter(|it| !(it.0 && is_quiet)).map(|it| it.1).collect();
            assert_eq!(said, expected);
        }
    }

    #[test]
    fn it_only_says_where_something_is_if_somebody_edits_it_there() {
        let variables = [("CARGO_PKG_NAME", "leaf"), ("CARGO_PKG_VERSION", "0.1.0"), ("CARGO_MANIFEST_DIR", "/w/leaf")];
        let variables = variables.map(|(name, value)| (name.into(), value.into())).into();
        let mut launch = Launch { program: "/bin/chispa".into(), args: Vec::new(), dir: "/w".into(), variables };
        assert_eq!(title(&launch), "   Compiling leaf v0.1.0 (/w/leaf)");
        launch.args = ["--cap-lints", "allow"].map(Into::into).into();
        assert_eq!(title(&launch), "   Compiling leaf v0.1.0");
        assert_eq!(launch.package().unwrap(), "leaf@0.1.0");
    }

    #[test]
    fn it_says_how_long_it_took_now() {
        let line = "    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.49s";
        let says = |line: &str, millis| now(line, Duration::from_millis(millis));
        assert!(says(line, 1_079).ends_with("[unoptimized + debuginfo] target(s) in 1.07s"));
        assert!(says(line, 61_500).ends_with(" target(s) in 1m 01s"));
        assert_eq!(says("warning: it is in 0.49s", 1), "warning: it is in 0.49s");
    }
}
