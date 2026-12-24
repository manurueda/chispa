//! What `cargo check`, `build` and `test` print, standard output and error together.
//!
//! Cargo describes the build in JSON, which is stable, and says which program it starts in text:
//!
//! - `     Running tests/outside.rs (target/…/outside-704ad147)` and `   Doc-tests leaf`
//! - ``     Running `/…/target/…/outside-704ad147` `` instead, with `--verbose`
//! - `error: test failed, to rerun pass …`
//!
//! The rest is what each [program](Program) says.

use std::collections::{HashMap, HashSet};
use std::mem;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

use serde::{Deserialize, Serialize};

use super::program::Program;
use crate::{CompileError, Done, Event, Finish, Test, TestResult, Unanswered};

/// What there is to hear while Cargo works.
pub(crate) enum Heard<'a> {
    /// A line that a person would want to read.
    Line(&'a str),
    /// The same, but it is what the compiler thinks of the program, and may have several lines.
    Diagnostic(&'a str),
    /// Something is there, and nobody makes it again in this build.
    Built(Built<'a>),
    /// Something that is there now, also if it was before.
    Artifact(&'a Artifact),
    /// A build script that has run, now or before.
    Script(&'a Script),
}

/// Something that Cargo has built.
pub(crate) struct Built<'a> {
    pub files: &'a [PathBuf],
    /// Whether it was not there before, or was old.
    pub is_new: bool,
    /// Tests may run it, or load it, without Cargo knowing.
    pub is_program: bool,
    /// They are tests that see their package from outside, as whoever uses it.
    pub is_from_outside: bool,
}

/// Turns what Cargo prints into events, one line at a time.
pub(crate) struct Transcript {
    root: PathBuf,
    /// What each test program was built from, by its file. The paths of the sources start at the root.
    programs: HashMap<PathBuf, Target>,
    running: Option<Program>,
    /// Those that are over.
    ended: Vec<Program>,
    events: Vec<Event>,
    /// Diagnostics already seen, and the column where each one is: Cargo repeats those of a library when it also builds
    /// its tests.
    seen: HashSet<(String, Option<u32>, CompileError)>,
    /// The first thing Cargo itself complained about.
    complaint: Option<String>,
    /// The compiler broke, which says nothing about the program.
    crash: Option<String>,
}

impl Transcript {
    /// `root` is the workspace, which Cargo's absolute paths are made relative to.
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            programs: HashMap::new(),
            running: None,
            ended: Vec::new(),
            events: Vec::new(),
            seen: HashSet::new(),
            complaint: None,
            crash: None,
        }
    }

    /// Takes one line, and passes on what there is to hear in it.
    pub fn line(&mut self, line: &str, hear: &mut dyn FnMut(Heard)) {
        if line.starts_with(r#"{"reason":"#)
            && let Ok(message) = serde_json::from_str(line)
        {
            return self.message(message, hear);
        }
        hear(Heard::Line(line));
        if let Some(rerun) = failed_program(line) {
            match &mut self.running {
                // It is over, or one of its tests has printed this. If it goes on, we will see.
                Some(program) => program.is_broken = true,
                // The name is a fallback: with `--quiet` nobody said which program was running.
                None => self.ended.push(Program::broken(rerun.into())),
            }
        } else if self.running.as_ref().is_none_or(|it| it.is_broken || it.may_have_ended())
            && let Some(program) = self.starting_program(line)
        {
            self.ended.extend(self.running.replace(program));
        } else if let Some(program) = &mut self.running {
            program.line(line);
        }
        if let Some(complaint) = line.strip_prefix("error: ") {
            self.complaint.get_or_insert_with(|| complaint.into());
        }
    }

    /// Takes a line that Cargo has read from rustc, or has kept from the last time, and passes on what Cargo would.
    /// `color` is whether whoever reads it sees colours.
    pub fn rustc(&mut self, line: &str, color: bool, hear: &mut dyn FnMut(Heard)) {
        match serde_json::from_str::<Diagnostic>(line) {
            // Cargo counts them by itself, and says that in another way.
            Ok(it) if is_total(&it.message) => {}
            // It always asks for colours.
            Ok(it) if !color => self.diagnostic(Diagnostic { rendered: it.rendered.as_deref().map(plain), ..it }, hear),
            Ok(it) => self.diagnostic(it, hear),
            // What it only tells Cargo.
            Err(error) if error.is_data() => {}
            Err(_) => hear(Heard::Line(line)),
        }
    }

    /// What a test program was built from. The path of its source starts at the root.
    pub fn target_of(&self, executable: &Path) -> Option<&Target> {
        self.programs.get(executable)
    }

    /// How many things the compiler has warned about. It says at the end how many they were, and that is not one more.
    pub fn warnings(&self) -> usize {
        self.seen.iter().filter(|(level, _, it)| level == "warning" && !is_total(&it.message)).count()
    }

    /// Cargo has ended: closes what was open and draws the conclusion.
    pub fn finish(mut self, status: ExitStatus, cpu_seconds: f64) -> Vec<Event> {
        // Cargo says so when a program fails, but the last one may not have ended. Then what it says by itself counts.
        if let Some(mut last) = self.running.take() {
            last.is_broken |= last.says_that_it_failed();
            self.ended.extend(Some(last).filter(|it| it.is_broken || it.is_counted() || status.success()));
        }
        for program in mem::take(&mut self.ended) {
            // If all is well, nobody has failed, and what said that was only output.
            let has_failed = program.is_broken && !status.success();
            let tests = program.close(if has_failed { TestResult::Failed } else { TestResult::Passed });
            self.events.extend(tests.into_iter().map(Event::Test));
        }
        let is_failure =
            |it: &Event| matches!(it, Event::Error(_) | Event::Test(Test { result: TestResult::Failed, .. }));
        let broken = self.events.iter().any(is_failure);
        let tests = self.events.iter().filter(|it| matches!(it, Event::Test(_))).count();
        let warnings = self.warnings();
        let unanswered = match (self.crash, status.code()) {
            (Some(crash), _) => Some(format!("the compiler crashed: {crash}")),
            (None, None) => Some(format!("cargo did not finish: {status}")),
            (None, Some(0)) => None,
            (None, Some(_)) if broken => None,
            (None, Some(_)) => Some(self.complaint.unwrap_or_else(|| format!("cargo ended with {status}"))),
        };
        self.events.extend(unanswered.map(|reason| Event::Unanswered(Unanswered { reason, at: None })));
        let result = if status.success() { Finish::Passed } else { Finish::Failed };
        self.events.push(Event::Done(Done { result, tests, cpu_seconds, exit_code: status.code(), warnings }));
        self.events
    }

    fn message(&mut self, message: Report, hear: &mut dyn FnMut(Heard)) {
        match message {
            Report::CompilerArtifact(it) => {
                hear(Heard::Artifact(&it));
                hear(Heard::Built(it.built(!it.fresh)));
                if let Some(executable) = it.executable.filter(|_| it.profile.test) {
                    let src_path = it.target.src_path.strip_prefix(&self.root).unwrap_or(&it.target.src_path).into();
                    self.programs.insert(executable, Target { src_path, ..it.target });
                }
            }
            Report::BuildScriptExecuted(it) => hear(Heard::Script(&it)),
            Report::CompilerMessage { message } => self.diagnostic(message, hear),
            Report::Other => {}
        }
    }

    fn diagnostic(&mut self, message: Diagnostic, hear: &mut dyn FnMut(Heard)) {
        let Diagnostic { level, rendered, .. } = &message;
        let (level, rendered) = (level.clone(), rendered.clone().unwrap_or_else(|| message.message.clone()));
        let column = message.place().map(|it| it.column_start);
        let error = CompileError::from(message);
        // Not by its whole text: the notes below may come in another order.
        if !self.seen.insert((level.clone(), column, error.clone())) {
            return;
        }
        hear(Heard::Diagnostic(rendered.strip_suffix('\n').unwrap_or(&rendered)));
        match level.as_str() {
            "error" => self.events.push(Event::Error(error)),
            "error: internal compiler error" => self.crash = Some(error.message),
            _ => {}
        }
    }

    /// The program that a line announces, if Cargo built it. A test may print a line like that too.
    fn starting_program(&self, line: &str) -> Option<Program> {
        let line = line.trim_start();
        if let Some(package) = line.strip_prefix("Doc-tests ") {
            return Some(Program::new(format!("doc-tests {package}"), true));
        }
        let said = line.strip_prefix("Running ")?;
        let target = self.programs.iter().find(|(executable, _)| is_what_runs(executable, said))?.1;
        Some(Program::new(target.src_path.display().to_string(), false))
    }
}

/// What rustc says when a file is ready, if a line says that: `link`, `metadata`. Cargo does not repeat it later.
pub(crate) fn ready(line: &str) -> Option<&str> {
    let rest = line.strip_prefix(r#"{"$message_type":"artifact","#)?;
    Some(rest.rsplit_once(r#""emit":""#).map_or("", |it| it.1.trim_end_matches(['"', '}'])))
}

/// Whether rustc says something that only Cargo understands, and that can make it say something to people.
pub(crate) fn is_for_cargo(line: &str) -> bool {
    line.starts_with(r#"{"$message_type":"#)
        && !line.starts_with(r#"{"$message_type":"diagnostic""#)
        && ready(line).is_none()
}

/// What Cargo adds when it says that something does not compile: ` due to 2 previous errors; 1 warning emitted`.
/// Nothing if what rustc `said` is not surely about a source, because then it can be about how somebody has started it.
pub(crate) fn blame<'a>(said: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let (mut errors, mut warnings) = (0, 0);
    for line in said {
        match serde_json::from_str::<Diagnostic>(line) {
            Ok(it) if is_total(&it.message) => {}
            Ok(it) if it.level == "warning" => warnings += 1,
            Ok(it) if it.is_mistake() => errors += 1,
            Ok(it) if it.level.starts_with("error") => return None,
            // What it only tells Cargo, such as which libraries nobody uses, is for when everything has been compiled.
            _ => {}
        }
    }
    let plural = |count: usize| if count == 1 { "" } else { "s" };
    let warned = if warnings > 0 { format!("; {warnings} warning{} emitted", plural(warnings)) } else { String::new() };
    (errors > 0).then(|| format!(" due to {errors} previous error{}{warned}", plural(errors)))
}

/// Whether rustc only says how many things it has said.
fn is_total(message: &str) -> bool {
    message.starts_with("aborting due to")
        || ["warning emitted", "warnings emitted"].iter().any(|it| message.ends_with(it))
}

/// The same text without colours: `ESC [ 1 ; 33 m`.
fn plain(text: &str) -> String {
    let mut parts = text.split("\u{1b}[");
    let first = parts.next().unwrap_or_default().to_owned();
    let is_end = |it: char| ('@'..='~').contains(&it);
    parts.fold(first, |all, part| all + part.split_once(is_end).map_or("", |it| it.1))
}

/// Whether this is the program that Cargo says that it runs: `src/lib.rs (target/…/leaf-7f10)`, or with `--verbose` the
/// whole command, as somebody would type it.
fn is_what_runs(executable: &Path, said: &str) -> bool {
    if let Some(command) = said.strip_prefix('`') {
        return command.contains(&*executable.to_string_lossy());
    }
    let path = said.strip_suffix(')').and_then(|it| it.rsplit_once(" ("));
    path.is_some_and(|(_, path)| executable.ends_with(path))
}

/// What to run again after a program failed. It may come in the middle of a line, if it crashed.
fn failed_program(line: &str) -> Option<&str> {
    let (_, rerun) = line.split_once("test failed, to rerun pass `")?;
    rerun.strip_suffix('`')
}

/// What only the compiler and Cargo use.
const NOT_PROGRAMS: &[&str] = &["lib", "rlib", "proc-macro", "custom-build"];
/// What has its tests inside.
const SEEN_FROM_INSIDE: &[&str] = &["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro", "bin"];

/// The part of [Cargo's JSON](https://doc.rust-lang.org/cargo/reference/external-tools.html#json-messages) we use.
#[derive(Deserialize)]
#[serde(tag = "reason", rename_all = "kebab-case")]
enum Report {
    CompilerArtifact(Artifact),
    BuildScriptExecuted(Script),
    CompilerMessage {
        message: Diagnostic,
    },
    #[serde(other)]
    Other,
}

/// What came out of one run of rustc.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Artifact {
    #[serde(default)]
    pub package_id: String,
    #[serde(default)]
    pub manifest_path: PathBuf,
    pub target: Target,
    pub profile: Profile,
    pub executable: Option<PathBuf>,
    pub filenames: Vec<PathBuf>,
    /// Whether it was there already.
    pub fresh: bool,
}

/// What a package has to compile: its library, or one of its programs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Target {
    /// `lib`, `bin`, `test`... A library can be of several.
    pub kind: Vec<String>,
    /// Its name.
    #[serde(default)]
    pub name: String,
    /// Where its source begins.
    pub src_path: PathBuf,
}

impl Target {
    /// What to add to a command so that Cargo compiles only this one of its package, if somebody can ask for it.
    pub fn options(&self) -> Option<Vec<String>> {
        match self.kind.first()?.as_str() {
            "custom-build" => None,
            kind @ ("bin" | "example" | "test" | "bench") => Some(vec![format!("--{kind}"), self.name.clone()]),
            _ => Some(vec!["--lib".into()]),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Profile {
    /// Whether it is compiled with its tests.
    pub test: bool,
}

/// One that Cargo has run, with the place for what it writes.
#[derive(Clone, Deserialize)]
pub(crate) struct Script {
    pub package_id: String,
    pub out_dir: PathBuf,
}

impl Artifact {
    /// What to say of it when it is there.
    pub fn built(&self, is_new: bool) -> Built<'_> {
        let (test, kinds) = (self.profile.test, &self.target.kind);
        let is_program = !test && kinds.iter().any(|it| !NOT_PROGRAMS.contains(&it.as_str()));
        let is_from_outside = test && kinds.iter().any(|it| !SEEN_FROM_INSIDE.contains(&it.as_str()));
        Built { files: &self.filenames, is_new, is_program, is_from_outside }
    }
}

#[derive(Deserialize)]
struct Diagnostic {
    level: String,
    code: Option<Code>,
    message: String,
    rendered: Option<String>,
    spans: Vec<Span>,
}

#[derive(Deserialize)]
struct Code {
    code: String,
}

#[derive(Deserialize)]
struct Span {
    file_name: String,
    line_start: u32,
    #[serde(default)]
    column_start: u32,
    is_primary: bool,
}

/// What rustc says of the libraries that it has, or does not have. It may also be that somebody gave it the wrong ones.
const ABOUT_LIBRARIES: [&str; 9] = ["E0460", "E0461", "E0462", "E0463", "E0464", "E0514", "E0519", "E0523", "E0786"];

impl Diagnostic {
    /// Where the trouble is. The other places are what it has to do with.
    fn place(&self) -> Option<&Span> {
        self.spans.iter().find(|it| it.is_primary)
    }

    /// Whether something is wrong in a source. A linker that fails, or a full disk, is an error too, but in no place.
    fn is_mistake(&self) -> bool {
        self.level == "error"
            && self.place().is_some()
            && !self.code.as_ref().is_some_and(|it| ABOUT_LIBRARIES.contains(&&*it.code))
    }
}

impl From<Diagnostic> for CompileError {
    fn from(it: Diagnostic) -> Self {
        let at = it.place().map(|it| format!("{}:{}", it.file_name, it.line_start));
        Self { code: it.code.map(|code| code.code), at, message: it.message }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use chispa_vandal::read_damaged;

    use super::*;
    use crate::{Answer, Description, Outcome, TestResult};

    const BUILT: &str = r#"
{"reason":"compiler-artifact","target":{"kind":["lib"],"name":"leaf","src_path":"/work/leaf/src/lib.rs"},"profile":{"test":false},"executable":null,"filenames":["/work/target/debug/build/leaf/11aa/out/libleaf-11aa.rlib"],"fresh":false}
{"reason":"compiler-artifact","target":{"kind":["lib"],"name":"leaf","src_path":"/work/leaf/src/lib.rs"},"profile":{"test":true},"executable":"/work/target/debug/build/leaf/7f10/out/leaf-7f10","filenames":["/work/target/debug/build/leaf/7f10/out/leaf-7f10"],"fresh":false}
{"reason":"compiler-artifact","target":{"kind":["test"],"name":"outside","src_path":"/work/leaf/tests/outside.rs"},"profile":{"test":true},"executable":"/work/target/debug/build/leaf/704a/out/outside-704a","filenames":["/work/target/debug/build/leaf/704a/out/outside-704a"],"fresh":false}
{"reason":"compiler-artifact","target":{"kind":["test"],"name":"custom","src_path":"/work/plain/tests/custom.rs"},"profile":{"test":true},"executable":"/work/target/debug/build/plain/568c/out/custom-568c","filenames":["/work/target/debug/build/plain/568c/out/custom-568c"],"fresh":false}
{"reason":"build-finished","success":true}
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.49s"#;
    const LIB: &str = "     Running unittests src/lib.rs (target/debug/build/leaf/7f10/out/leaf-7f10)\n";
    const OUTSIDE: &str = "     Running tests/outside.rs (target/debug/build/leaf/704a/out/outside-704a)\n";
    const CUSTOM: &str = "     Running tests/custom.rs (target/debug/build/plain/568c/out/custom-568c)\n";
    const RERUN: &str = "error: test failed, to rerun pass `-p leaf --lib`\n";

    fn exit(code: i32) -> ExitStatus {
        ExitStatus::from_raw(code << 8)
    }

    fn answer(status: ExitStatus, parts: &[&str]) -> (Answer, String) {
        let mut said = String::new();
        let mut transcript = Transcript::new("/work".into());
        for line in parts.iter().flat_map(|part| part.lines()) {
            transcript.line(line, &mut |heard| {
                if let Heard::Line(text) | Heard::Diagnostic(text) = heard {
                    said.push_str(text);
                    said.push('\n');
                }
            });
        }
        let engine = Description {
            engine: "cargo".into(),
            version: "1".into(),
            checks_borrows: true,
            runs_tests: true,
            targets: vec![],
        };
        let events = [Event::Describe(engine)].into_iter().chain(transcript.finish(status, 1.5)).map(Ok);
        (Answer::from_events(events), said)
    }

    /// `program name result`, with `*` for a whole program.
    fn tests(answer: &Answer) -> Vec<String> {
        let show = |it: &crate::Test| {
            let result = match it.result {
                TestResult::Passed => "passed",
                TestResult::Failed => "failed",
                TestResult::Ignored => "ignored",
            };
            format!("{} {} {result}", it.program.as_deref().unwrap_or("?"), it.name.as_deref().unwrap_or("*"))
        };
        answer.tests.iter().map(show).collect()
    }

    fn doubt(answer: &Answer) -> &str {
        match &answer.outcome {
            Outcome::Unanswered(reason) => reason,
            other => panic!("expected no answer, got {other:?}"),
        }
    }

    #[test]
    fn it_says_what_is_there_and_whether_it_was_before() {
        let program = r#"{"reason":"compiler-artifact","package_id":"tool@1","target":{"kind":["bin"],"name":"tool","src_path":"/work/tool/src/main.rs"},"profile":{"test":false},"executable":"/work/target/debug/tool","filenames":["/work/target/debug/tool"],"fresh":false}"#;
        let old = program.replace("\"fresh\":false", "\"fresh\":true");
        let mut built = Vec::new();
        let mut transcript = Transcript::new("/work".into());
        for line in BUILT.lines().chain([program, &old]) {
            transcript.line(line, &mut |heard| {
                if let Heard::Built(it) = heard {
                    let name = it.files[0].file_name().unwrap().to_str().unwrap().to_owned();
                    built.push((name, it.is_new, it.is_program, it.is_from_outside));
                }
            });
        }
        let expected = [
            ("libleaf-11aa.rlib", true, false, false),
            ("leaf-7f10", true, false, false),
            ("outside-704a", true, false, true),
            ("custom-568c", true, false, true),
            ("tool", true, true, false),
            ("tool", false, true, false),
        ];
        assert_eq!(built, expected.map(|(name, new, program, outside)| (name.to_owned(), new, program, outside)));
    }

    #[test]
    fn warnings_count_once_and_their_total_does_not() {
        let message = |level: &str, text: &str, line: u32| {
            let span = format!(r#"{{"file_name":"leaf/src/lib.rs","line_start":{line},"is_primary":true}}"#);
            format!(
                r#"{{"reason":"compiler-message","message":{{"level":"{level}","code":null,"message":"{text}","rendered":"{text}","spans":[{span}]}}}}"#
            )
        };
        let unused = message("warning", "function `a` is never used", 3);
        let (other, note) = (message("warning", "function `a` is never used", 9), message("note", "it is here", 9));
        let total = message("warning", "2 warnings emitted", 1);
        let (answer, _) = answer(exit(0), &[&unused, "\n", &other, "\n", &note, "\n", &total, "\n", &unused, "\n"]);
        assert_eq!((answer.outcome, answer.warnings), (Outcome::Passed, 2));
    }

    #[test]
    fn what_rustc_says_is_passed_on_as_cargo_does() {
        let unused = r#"{"$message_type":"diagnostic","message":"unused variable: `a`","code":{"code":"unused_variables","explanation":null},"level":"warning","spans":[{"file_name":"leaf/src/lib.rs","line_start":1,"is_primary":true}],"children":[],"rendered":"\u001b[1m\u001b[33mwarning\u001b[0m\u001b[1m: unused variable: `a`\u001b[0m\n --> [x]\n\n"}"#;
        let total = r#"{"$message_type":"diagnostic","message":"1 warning emitted","code":null,"level":"warning","spans":[],"children":[],"rendered":"warning: 1 warning emitted\n\n"}"#;
        let for_cargo = r#"{"$message_type":"unused_extern","lint_level":"force-warn","unused_extern_names":[]}"#;
        let hear = |color| {
            let (mut transcript, mut heard) = (Transcript::new("/work".into()), Vec::new());
            for line in [for_cargo, unused, total, unused, "something else", "{ and this"] {
                transcript.rustc(line, color, &mut |it| match it {
                    Heard::Diagnostic(text) => heard.push(format!("thinks {text}")),
                    Heard::Line(text) => heard.push(format!("says {text}")),
                    _ => panic!("it has built nothing"),
                });
            }
            (heard, transcript.warnings())
        };
        let (heard, warnings) = hear(false);
        let thinks = "thinks warning: unused variable: `a`\n --> [x]\n";
        assert_eq!(
            (heard, warnings),
            ([thinks, "says something else", "says { and this"].map(str::to_owned).into(), 1)
        );
        assert!(hear(true).0[0].starts_with("thinks \u{1b}[1m\u{1b}[33mwarning"));
    }

    #[test]
    fn what_does_not_compile_is_counted_as_cargo_does() {
        let one = |level: &str, code: &str, text: &str, spans: &str| {
            format!(
                r#"{{"$message_type":"diagnostic","level":"{level}","code":{code},"message":"{text}","spans":[{spans}]}}"#
            )
        };
        let here = r#"{"file_name":"leaf/src/lib.rs","line_start":2,"is_primary":true}"#;
        let mistake = one("error", r#"{"code":"E0308"}"#, "mismatched types", here);
        let (unused, note) = (one("warning", "null", "unused", here), one("failure-note", "null", "see E0308", ""));
        let total = one("error", "null", "aborting due to 1 previous error; 1 warning emitted", "");
        let count = |said: &[&String]| blame(said.iter().map(|it| it.as_str()));
        assert_eq!(count(&[&mistake, &note]).unwrap(), " due to 1 previous error");
        assert_eq!(count(&[&unused, &mistake, &total]).unwrap(), " due to 1 previous error; 1 warning emitted");
        let unused_library = r#"{"$message_type":"unused_extern","unused_extern_names":["twig"]}"#.into();
        let many = count(&[&unused_library, &unused, &mistake, &"a macro says".into(), &unused, &mistake, &total]);
        assert_eq!(many.unwrap(), " due to 2 previous errors; 2 warnings emitted");

        // Only Cargo can tell whether these are because of something of ours.
        let linker = one("error", "null", "linking with `cc` failed: exit status: 1", "");
        let crash = one("error: internal compiler error", "null", "unexpected region", here);
        let library = one("error", r#"{"code":"E0460"}"#, "found possibly newer version of crate", here);
        for odd in [linker, crash, library] {
            assert_eq!(count(&[&mistake, &odd]), None, "{odd}");
        }
        assert_eq!(count(&[&unused]), None);
    }

    #[test]
    fn tests_are_named_by_the_source_of_their_program() {
        let doc = "   Doc-tests leaf\n\nrunning 1 test\ntest leaf/src/lib.rs - add (line 3) ... ok\n\n\
                   test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
        let lib = "\nrunning 3 tests\ntest tests::slow ... ignored, slow ... for now\ntest tests::adds ... ok\n\
                   test tests::panics - should panic ... ok\n\n\
                   test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
        let outside = "\nrunning 1 test\ntest tests::adds ... ok\n\n\
                       test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
        let (answer, _) = answer(exit(0), &[BUILT, "\n", LIB, lib, OUTSIDE, outside, doc]);
        assert_eq!(answer.outcome, Outcome::Passed);
        assert_eq!(answer.cpu_seconds, 1.5);
        assert_eq!(
            tests(&answer),
            [
                "leaf/src/lib.rs tests::slow ignored",
                "leaf/src/lib.rs tests::adds passed",
                "leaf/src/lib.rs tests::panics passed",
                "leaf/tests/outside.rs tests::adds passed",
                "doc-tests leaf leaf/src/lib.rs - add (line 3) passed",
            ]
        );
    }

    #[test]
    fn doc_tests_come_in_several_groups() {
        let doc = "   Doc-tests leaf\n\nrunning 2 tests\ntest src/lib.rs - one (line 13) ... ignored\n\
                   test src/lib.rs - one (line 1) ... ok\n\n\
                   test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s\n\n\n\
                   running 1 test\ntest src/lib.rs - one (line 5) - compile fail ... ok\n\n\
                   test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.50s\n\n\
                   all doctests ran in 1.09s; merged doctests compilation took 0.35s\n";
        let read = |doc: &str| tests(&answer(exit(0), &[BUILT, "\n", doc]).0);
        assert_eq!(
            read(doc),
            [
                "doc-tests leaf src/lib.rs - one (line 13) ignored",
                "doc-tests leaf src/lib.rs - one (line 1) passed",
                "doc-tests leaf src/lib.rs - one (line 5) - compile fail passed",
            ]
        );
        // With `--nocapture`.
        assert_eq!(
            read(&doc.replace("(line 1) ... ok", "(line 1) ... hello\nok")),
            [
                "doc-tests leaf * passed",
                "doc-tests leaf * ignored",
                "doc-tests leaf src/lib.rs - one (line 5) - compile fail passed",
            ]
        );
    }

    #[test]
    fn what_a_failing_test_printed_is_not_a_result() {
        let lib = "\nrunning 2 tests\ntest adds ... ok\ntest wrong ... FAILED\n\nfailures:\n\n---- wrong stdout ----\n\
                   test fake::line ... ok\n     Running tests/fake.rs (target/debug/fake)\n\n\nfailures:\n    wrong\n\n\
                   test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n\n";
        let (answer, _) = answer(exit(101), &[BUILT, "\n", LIB, lib, RERUN]);
        assert_eq!(answer.outcome, Outcome::Failed);
        assert_eq!(tests(&answer), ["leaf/src/lib.rs adds passed", "leaf/src/lib.rs wrong failed"]);
    }

    #[test]
    fn a_program_with_its_own_harness_counts_as_one() {
        let (passed, _) = answer(exit(0), &[BUILT, "\n", CUSTOM, "my own harness\n"]);
        assert_eq!(
            (passed.outcome.clone(), tests(&passed)),
            (Outcome::Passed, vec!["plain/tests/custom.rs * passed".into()])
        );
        let (failed, _) = answer(exit(101), &[BUILT, "\n", CUSTOM, RERUN]);
        assert_eq!(
            (failed.outcome.clone(), tests(&failed)),
            (Outcome::Failed, vec!["plain/tests/custom.rs * failed".into()])
        );
    }

    #[test]
    fn a_crash_says_nothing_about_each_test() {
        let crash = "\nrunning 2 tests\ntest fine ... error: test failed, to rerun pass `-p leaf --lib`\n\nCaused by:\n  \
                     process didn't exit successfully: `/work/leaf-7f10` (signal: 6, SIGABRT: process abort signal)\n";
        let (answer, _) = answer(exit(101), &[BUILT, "\n", LIB, crash]);
        assert_eq!(answer.outcome, Outcome::Failed);
        assert_eq!(tests(&answer), ["leaf/src/lib.rs * failed"]);
    }

    #[test]
    fn how_a_program_ends_counts_more_than_what_it_says() {
        let says = |result: &str, totals: &str| {
            let end = "0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
            format!("\nrunning 1 test\ntest adds ... {result}\n\ntest result: {totals}; {end}\n")
        };
        // As when something that the tests have left there breaks at the end.
        let (failed, _) = answer(exit(101), &[BUILT, "\n", LIB, &says("ok", "ok. 1 passed; 0 failed"), RERUN]);
        assert_eq!(failed.outcome, Outcome::Failed);
        assert_eq!(tests(&failed), ["leaf/src/lib.rs adds passed", "leaf/src/lib.rs * failed"]);
        let (passed, _) = answer(exit(0), &[BUILT, "\n", CUSTOM, &says("FAILED", "FAILED. 0 passed; 1 failed")]);
        assert_eq!(passed.outcome, Outcome::Passed);
        assert_eq!(tests(&passed), ["plain/tests/custom.rs * passed"]);
    }

    #[test]
    fn whatever_tests_print_the_ones_that_fail_have_a_name() {
        // With `--nocapture` and one thread, with `--quiet`, and with one that runs Cargo.
        let mixed =
            "test a ... test fake::line ... ok\nok\ntest b ... \nthread 'b' panicked\nFAILED\ntest c ... ignored\n";
        let quiet = ".\nb --- FAILED\ni\n";
        let nested = format!(
            "test a ... ok\ntest b ... FAILED\ntest c ... ignored\n\nfailures:\n\n---- b stdout ----\n\
             running 3 tests\ntest d ... FAILED\n\nfailures:\n    d\n\n\
             test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n\n{RERUN}\
             \x20    Running tests/fake.rs (target/debug/fake)\n\nrunning 1 test\ntest e ... ok\n\n"
        );
        let end = "\nfailures:\n    b\n\n\
                   test result: FAILED. 1 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out\n\n";
        for (said, a, c) in [(mixed, "*", "*"), (quiet, "*", "*"), (&*nested, "a", "c")] {
            let many = "error: 1 target failed:\n    `-p leaf --lib`\n";
            let (answer, _) = answer(exit(101), &[BUILT, "\n", LIB, "\nrunning 3 tests\n", said, end, RERUN, many]);
            let mut expected = [("b", "failed"), (a, "passed"), (c, "ignored")]
                .map(|(name, result)| format!("leaf/src/lib.rs {name} {result}"));
            let mut tests = tests(&answer);
            tests.sort();
            expected.sort();
            assert_eq!((answer.outcome, tests), (Outcome::Failed, expected.into()), "{said}");
        }
    }

    #[test]
    fn a_test_can_print_what_cargo_says() {
        let end = "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n";
        let lib = format!("\nrunning 2 tests\n{RERUN}test a ... ok\ntest b ... ok\n\n{end}");
        let (all, _) = answer(exit(0), &[BUILT, "\n", LIB, &lib, CUSTOM, RERUN]);
        assert_eq!(all.outcome, Outcome::Passed);
        let both = ["leaf/src/lib.rs a passed", "leaf/src/lib.rs b passed"];
        assert_eq!(tests(&all), [both[0], both[1], "plain/tests/custom.rs * passed"]);

        // This one has really crashed, and Cargo goes on.
        let crash = format!("\nrunning 2 tests\ntest a ... {RERUN}\nCaused by:\n  process didn't exit successfully\n");
        let (one, _) = answer(exit(101), &[BUILT, "\n", OUTSIDE, &crash, LIB, &lib]);
        assert_eq!(one.outcome, Outcome::Failed);
        assert_eq!(tests(&one), ["leaf/tests/outside.rs * failed", both[0], both[1]]);
    }

    #[test]
    fn tests_that_nobody_can_read_are_counted() {
        let noisy = "\nrunning 2 tests\nlog: startingtest a ... ok\ntest b ... ok\n\n\
                     test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
        let (answer, _) = answer(exit(0), &[BUILT, "\n", LIB, noisy]);
        assert_eq!(answer.outcome, Outcome::Passed);
        assert_eq!(tests(&answer), ["leaf/src/lib.rs * passed"; 2]);
    }

    #[test]
    fn a_program_that_only_lists_its_tests_runs_none() {
        for list in ["adds: test\n\n1 test, 0 benchmarks\n", "a: test\nb: benchmark\n\n0 tests, 1 benchmark\n"] {
            let (answer, _) = answer(exit(0), &[BUILT, "\n", LIB, list, "   Doc-tests leaf\n", list]);
            assert_eq!((answer.outcome, answer.tests), (Outcome::Passed, vec![]), "{list}");
        }
    }

    #[test]
    fn without_the_running_line_a_failure_is_still_a_failure() {
        let (answer, _) = answer(exit(101), &[BUILT, "\n.F.\n", RERUN]);
        assert_eq!((answer.outcome.clone(), tests(&answer)), (Outcome::Failed, vec!["-p leaf --lib * failed".into()]));
    }

    fn error(level: &str, code: &str, message: &str, line: u32) -> String {
        format!(
            r#"{{"reason":"compiler-message","message":{{"level":"{level}","code":{code},"message":"{message}","rendered":"{level}: {message}\n","spans":[{{"file_name":"other.rs","line_start":1,"is_primary":false}},{{"file_name":"leaf/src/lib.rs","line_start":{line},"is_primary":true}}]}}}}"#
        ) + "\n"
    }

    #[test]
    fn errors_have_a_code_and_a_place_and_are_counted_once() {
        let mismatch = error("error", r#"{"code":"E0308"}"#, "mismatched types", 2);
        let same_with_other_notes = mismatch.replace("\\n\",\"spans", "\\n  = help: other\\n\",\"spans");
        assert_ne!(same_with_other_notes, mismatch);
        let warning = error("warning", r#"{"code":"dead_code"}"#, "unused", 3);
        let end = "error: could not compile `leaf` (lib) due to 1 previous error\n{\"reason\":\"build-finished\",\"success\":false}\n";
        let (answer, said) = answer(exit(101), &[&warning, &mismatch, &mismatch, &same_with_other_notes, end]);
        assert_eq!(answer.outcome, Outcome::Failed);
        assert_eq!(answer.errors.len(), 1);
        assert_eq!(answer.errors[0].code.as_deref(), Some("E0308"));
        assert_eq!(answer.errors[0].at.as_deref(), Some("leaf/src/lib.rs:2"));
        assert!(said.contains("warning: unused\n") && said.contains("error: mismatched types\n"), "{said}");
        assert!(!said.contains("reason"), "JSON is for us, not for people: {said}");
    }

    #[test]
    fn the_same_thing_can_be_wrong_twice_in_a_line() {
        for level in ["warning", "error"] {
            let at = |column: u32| {
                let line = error(level, "null", "useless use of `vec!`", 2);
                line.replace("\"line_start\":2", &format!("\"line_start\":2,\"column_start\":{column}"))
            };
            let (answer, said) = answer(exit(101), &[&at(5), &at(19), &at(5), &at(19)]);
            assert_eq!(answer.warnings + answer.errors.len(), 2, "{level}");
            assert_eq!(said.matches("useless use").count(), 2, "{level}: {said}");
        }
    }

    #[test]
    fn cargo_failing_is_not_the_code_failing() {
        let (missing, _) = answer(exit(101), &["error: package ID specification `nope` did not match any packages\n"]);
        assert_eq!(doubt(&missing), "package ID specification `nope` did not match any packages");
        let script = "error: failed to run custom build command for `leaf v0.1.0`\n\nCaused by:\n  process didn't exit successfully\n\
                      {\"reason\":\"build-finished\",\"success\":false}\n";
        let (script, _) = answer(exit(101), &[script]);
        assert_eq!(doubt(&script), "failed to run custom build command for `leaf v0.1.0`");
    }

    #[test]
    fn a_compiler_that_crashes_has_not_refused_the_program() {
        let ice = error("error: internal compiler error", "null", "unexpected region", 9);
        let (answer, _) = answer(exit(101), &[&ice, "error: could not compile `leaf` (lib)\n"]);
        assert!(doubt(&answer).contains("the compiler crashed"), "{}", doubt(&answer));
    }

    #[test]
    fn killed_is_not_an_answer() {
        let killed = ExitStatus::from_raw(9);
        let (answer, _) = answer(killed, &[BUILT, "\n", LIB, "\nrunning 2 tests\ntest a ... FAILED\n"]);
        assert!(doubt(&answer).contains("signal: 9"), "{}", doubt(&answer));
    }

    #[test]
    fn damaged_lines_break_nothing() {
        let span = r#"{"file_name":"leaf/src/lib.rs","line_start":3,"is_primary":true}"#;
        let message = format!(
            r#"{{"level":"error","code":{{"code":"E0308"}},"message":"mismatched types","rendered":"\u001b[1merror\u001b[0m","spans":[{span}]}}"#
        );
        let report = format!(r#"{{"reason":"compiler-message","message":{message}}}"#);
        let script =
            r#"{"reason":"build-script-executed","package_id":"path+file:///work/leaf#0.1.0","out_dir":"/work/out"}"#;
        let program = "running 2 tests\ntest a ... ok\ntest b ... FAILED\n\n\
                       test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n";
        let all = [BUILT, &report, script, LIB, program, RERUN, CUSTOM, "error: 1 target failed"].join("\n");
        read_damaged(&[all, message], |text| {
            let mut transcript = Transcript::new("/work".into());
            for line in String::from_utf8_lossy(text).lines() {
                transcript.line(line, &mut |_| ());
                transcript.rustc(line, false, &mut |_| ());
                _ = (ready(line), is_for_cargo(line));
            }
            assert!(matches!(transcript.finish(exit(101), 1.0).pop(), Some(Event::Done(_))));
        });
    }
}
