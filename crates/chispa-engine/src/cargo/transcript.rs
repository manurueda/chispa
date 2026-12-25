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
use std::iter::once;
use std::mem;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

use serde::{Deserialize, Serialize};

use super::is_local;
use super::program::Program;
use crate::{CompileError, Done, Event, Finish, Launch, Test, TestResult, Unanswered};

/// How Cargo ends if something does not compile.
pub(crate) const REFUSED: i32 = 101;
/// What it says if the compiler only warns, and that is too much for somebody.
const DENIED: &str = "warnings are denied by `build.warnings` configuration";

/// How the reason begins if Cargo could not start a test program. It takes what is there for good, so it says the same
/// until somebody takes that away.
pub const NEVER_STARTED: &str = "a test program did not start: ";

/// What there is to hear while Cargo works.
pub(crate) enum Heard<'a> {
    /// A line that a person would want to read.
    Line(&'a str),
    /// The same, but it is what the compiler thinks of the program, and may have several lines.
    Diagnostic(&'a str),
    /// The programs that there were the last time, before anybody builds any.
    Programs(Vec<PathBuf>),
    /// How the tests started the last time, in the order of Cargo.
    Order(Vec<&'a Launch>),
    /// Something is there, and nobody makes it again in this build.
    Built(Built<'a>),
    /// Something that is there now, also if it was before.
    Artifact(&'a Artifact),
    /// A build script that has run, now or before.
    Script(&'a Script),
    /// Nothing for now, so there is time to look after something else.
    Nothing,
}

/// Something that Cargo has built.
pub(crate) struct Built<'a> {
    pub files: &'a [PathBuf],
    /// Whether it was not there before, or was old.
    pub is_new: bool,
    /// Tests may run it, or load it, without Cargo knowing.
    pub is_program: bool,
    /// They are tests that see their package from outside, as whoever uses it. Those inside of a program are like them,
    /// because they can run it.
    pub is_from_outside: bool,
    /// Somebody is going to start it: it has tests, or it is a program that Cargo tells some of them about.
    pub is_to_start: bool,
}

/// Turns what Cargo prints into events, one line at a time.
pub(crate) struct Transcript {
    root: PathBuf,
    /// What each test program was built from, by its file. The paths of the sources start at the root.
    programs: HashMap<PathBuf, Target>,
    /// The names of the libraries that it has built. The examples in the documentation are of one of these.
    libraries: HashSet<String>,
    /// Whether everything is built. From then on only a test can print something that looks like the JSON of Cargo.
    is_built: bool,
    running: Option<Program>,
    /// Those that are over.
    ended: Vec<Program>,
    events: Vec<Event>,
    /// Diagnostics already seen, and the column where each one is: Cargo repeats those of a library when it also builds
    /// its tests.
    seen: HashSet<(String, Option<u32>, CompileError)>,
    /// Whether Cargo has to refuse what the compiler only warns about.
    denies_warnings: bool,
    /// All that it warns about in the project, if a source can tell it not to.
    lints: Vec<CompileError>,
    /// The first thing Cargo itself complained about.
    complaint: Option<String>,
    /// Whether the last thing was how many programs have failed, which it only says when all of them are over.
    has_summed_up: bool,
    /// The compiler broke, which says nothing about the program.
    crash: Option<String>,
    /// The compiler cannot read the libraries that come with it. That is not about the program either.
    blind: Option<String>,
    /// The system had no more of something, which says nothing about the program either.
    shortage: Option<String>,
}

impl Transcript {
    /// `root` is the workspace, which Cargo's absolute paths are made relative to.
    pub fn new(root: PathBuf, denies_warnings: bool) -> Self {
        Self {
            root,
            programs: HashMap::new(),
            libraries: HashSet::new(),
            is_built: false,
            running: None,
            ended: Vec::new(),
            events: Vec::new(),
            seen: HashSet::new(),
            denies_warnings,
            lints: Vec::new(),
            complaint: None,
            has_summed_up: false,
            crash: None,
            blind: None,
            shortage: None,
        }
    }

    /// Takes one line, and passes on what there is to hear in it.
    pub fn line(&mut self, line: &str, hear: &mut dyn FnMut(Heard)) {
        if !self.is_built
            && line.starts_with(r#"{"reason":"#)
            && let Ok(message) = serde_json::from_str(line)
        {
            return self.message(message, hear);
        }
        hear(Heard::Line(line));
        if let Some(rerun) = failed_program(line) {
            match &mut self.running {
                // It is over, or one of its tests has printed this. If it goes on, we will see.
                Some(program) => (program.is_broken, program.never_ran) = (true, None),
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
            self.has_summed_up = sums_up(complaint);
            self.complaint.get_or_insert_with(|| complaint.into());
        }
        // Before that, what a test prints is about the test. Cargo gives the reason below its complaint.
        if self.running.is_none() || self.complaint.is_some() {
            self.shortage = self.shortage.take().or_else(|| shortage(line));
        }
    }

    /// Takes a line that Cargo has read from rustc, or has kept from the last time, and passes on what Cargo would.
    /// `color` is whether whoever reads it sees colours.
    pub fn rustc(&mut self, line: &str, color: bool, hear: &mut dyn FnMut(Heard)) {
        match serde_json::from_str::<Diagnostic>(line) {
            // Cargo counts them by itself, and says that in another way.
            Ok(it) if is_total(&it.message) => {}
            // It always asks for colours.
            Ok(it) if !color => {
                self.diagnostic(Diagnostic { rendered: it.rendered.as_deref().map(plain), ..it }, true, hear);
            }
            Ok(it) => self.diagnostic(it, true, hear),
            // What it only tells Cargo.
            Err(error) if error.is_data() => {}
            Err(_) => hear(Heard::Line(line)),
        }
    }

    /// The test programs that there are, each with what it was built from.
    pub fn programs(&self) -> impl Iterator<Item = (&Path, &Target)> {
        self.programs.iter().map(|(executable, target)| (executable.as_path(), target))
    }

    /// What a test program was built from. The path of its source starts at the root.
    pub fn target_of(&self, executable: &Path) -> Option<&Target> {
        self.programs.get(executable)
    }

    /// How many things the compiler has warned about. It says at the end how many they were, and that is not one more.
    pub fn warnings(&self) -> usize {
        self.seen.iter().filter(|(level, _, it)| level == "warning" && !is_total(&it.message)).count()
    }

    /// Whether Cargo would end once everything is built, if it wrote for people, because the compiler warns about
    /// something and nobody wants that. In JSON it goes on.
    pub fn is_denied(&self) -> bool {
        let is_broken = self.crash.is_some() || self.events.iter().any(|it| matches!(it, Event::Error(_)));
        self.denies_warnings && !self.lints.is_empty() && !is_broken
    }

    /// Cargo has ended: closes what was open and draws the conclusion.
    pub fn finish(mut self, status: ExitStatus, cpu_seconds: f64) -> Vec<Event> {
        if self.is_denied() && status.code().is_some() {
            return self.deny(cpu_seconds);
        }
        // Cargo says so when a program fails, but the last one may not have ended. Then what it says by itself counts.
        if let Some(mut last) = self.running.take() {
            last.is_broken |= last.says_that_it_failed();
            if last.is_broken || last.is_counted() || status.success() || self.has_summed_up {
                self.ended.push(last);
            }
        }
        let mut never_ran = None;
        for mut program in mem::take(&mut self.ended) {
            // If all is well, nobody has failed, and what said that was only output.
            let has_failed = program.is_broken && !status.success();
            if has_failed && let Some(why) = program.never_ran.take() {
                never_ran.get_or_insert(why);
                continue;
            }
            let tests = program.close(if has_failed { TestResult::Failed } else { TestResult::Passed });
            self.events.extend(tests.into_iter().map(Event::Test));
        }
        let is_failure =
            |it: &Event| matches!(it, Event::Error(_) | Event::Test(Test { result: TestResult::Failed, .. }));
        let broken = self.events.iter().any(is_failure);
        let tests = self.events.iter().filter(|it| matches!(it, Event::Test(_))).count();
        let warnings = self.warnings();
        // Next to a mistake in a source, or to a test that fails, the other two change nothing.
        let shortage = self.shortage.filter(|_| !broken && !status.success());
        let doubt = shortage
            .map(|it| format!("the system could not give what the build needs: {it}"))
            .or_else(|| self.crash.map(|it| format!("the compiler crashed: {it}")))
            .or_else(|| self.blind.map(|it| format!("the compiler cannot read its own libraries: {it}")))
            .or_else(|| never_ran.filter(|_| !broken).map(|it| format!("{NEVER_STARTED}{it}")));
        // The compiler has ended without a word: somebody killed it, or it did not even start.
        let is_silent = !broken && self.complaint.as_ref().is_some_and(|it| it.starts_with("could not compile"));
        // How it ended would say that Cargo refuses the command, and that it is of no use to ask again.
        let exit_code = status.code().filter(|_| doubt.is_none() && !is_silent);
        let unanswered = match (doubt, status.code()) {
            (Some(doubt), _) => Some(doubt),
            (None, None) => Some(format!("cargo did not finish: {status}")),
            (None, Some(0)) => None,
            (None, Some(_)) if broken => None,
            (None, Some(_)) => Some(self.complaint.unwrap_or_else(|| format!("cargo ended with {status}"))),
        };
        self.events.extend(unanswered.map(|reason| Event::Unanswered(Unanswered { reason, at: None })));
        let result = if status.success() { Finish::Passed } else { Finish::Failed };
        self.events.push(Event::Done(Done { result, tests, cpu_seconds, exit_code, warnings, note: None }));
        self.events
    }

    /// How Cargo ends then, with what it does not want. If a test has run, Cargo would not have started it.
    fn deny(self, cpu_seconds: f64) -> Vec<Event> {
        let (result, exit_code, warnings) = (Finish::Failed, Some(REFUSED), self.warnings());
        let why = CompileError { code: None, at: None, message: DENIED.into() };
        let errors = once(why).chain(self.lints).map(Event::Error);
        errors.chain([Event::Done(Done { result, tests: 0, cpu_seconds, exit_code, warnings, note: None })]).collect()
    }

    fn message(&mut self, message: Report, hear: &mut dyn FnMut(Heard)) {
        match message {
            Report::CompilerArtifact(it) => {
                hear(Heard::Artifact(&it));
                hear(Heard::Built(it.built(!it.fresh)));
                if it.target.is_library() {
                    self.libraries.insert(it.target.name.clone());
                }
                if let Some(executable) = it.executable.filter(|_| it.profile.test) {
                    let src_path = it.target.src_path.strip_prefix(&self.root).unwrap_or(&it.target.src_path).into();
                    self.programs.insert(executable, Target { src_path, ..it.target });
                }
            }
            Report::BuildScriptExecuted(it) => hear(Heard::Script(&it)),
            Report::CompilerMessage { package_id, message } => self.diagnostic(message, is_local(&package_id), hear),
            Report::BuildFinished => self.is_built = true,
            Report::Other => {}
        }
    }

    /// `is_ours` is whether it is about a package of the project. With `-vv` Cargo shows the others too.
    fn diagnostic(&mut self, message: Diagnostic, is_ours: bool, hear: &mut dyn FnMut(Heard)) {
        let Diagnostic { level, rendered, .. } = &message;
        let (level, rendered) = (level.clone(), rendered.clone().unwrap_or_else(|| message.message.clone()));
        let column = message.place().map(|it| it.column_start);
        let (shortage, is_blind) = (message.shortage(), message.is_blind());
        let error = CompileError::from(message);
        // Not by its whole text: the notes below may come in another order.
        if !self.seen.insert((level.clone(), column, error.clone())) {
            return;
        }
        hear(Heard::Diagnostic(rendered.strip_suffix('\n').unwrap_or(&rendered)));
        match level.as_str() {
            "error" if shortage.is_some() => self.shortage = self.shortage.take().or(shortage),
            "error" if is_blind => self.blind = self.blind.take().or(Some(error.message)),
            "error" => self.events.push(Event::Error(error)),
            "error: internal compiler error" => self.crash = Some(error.message),
            // The others have no name, and Cargo does not count them.
            "warning" if is_ours && error.code.is_some() => self.lints.push(error),
            _ => {}
        }
    }

    /// The program that a line announces, if Cargo built it, or the library that has those examples. A test may print a
    /// line like that too, as one that runs Cargo in another project.
    fn starting_program(&self, line: &str) -> Option<Program> {
        let line = line.trim_start();
        if let Some(library) = line.strip_prefix("Doc-tests ").and_then(|it| self.libraries.get(it)) {
            return Some(Program::new(format!("doc-tests {library}"), true));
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

/// How the system says that it has no more room, files, memory or processes, or that a disk does not answer, and how a
/// program says that another one was killed, which is what Linux does when there is no more memory, or crashed. A
/// linker that writes through memory does when the disk is full. Cargo says that of a test in other words, and there it
/// is about the test.
const SHORTAGES: &[&str] = &[
    "No space left on device",
    "Disk quota exceeded",
    "Disc quota exceeded",
    "Too many open files",
    "Cannot allocate memory",
    "Resource temporarily unavailable",
    "No locks available",
    "Input/output error",
    // Linux says this of a linker that it cannot start.
    "error while loading shared libraries",
    "signal: 9",
    "terminated with signal ",
    "cannot find 'ld'",
    // What rustc says if it cannot make one.
    "failed to find or create the directory specified by",
    "Killed signal terminated",
    "Bus error",
];

/// The libraries that come with every rustc.
const ITS_LIBRARIES: &[&str] = &["std", "core", "alloc", "test", "proc_macro", "rustc_std_workspace_std"];
/// What rustc says if it can read `test`, and not what that needs. Whoever forgets to ask for a crate of the same name
/// hears something else.
const HALF_OF_TEST: &str = "crate `getopts` required to be available in ";
/// What rustc says about a library that it cannot read.
const BLIND: &[&str] = &["can't find crate for `", "required to be available in ", "only metadata stub found for "];

/// The line of a text that says that the system had no more of something.
fn shortage(text: &str) -> Option<String> {
    let line = text.lines().find(|line| SHORTAGES.iter().any(|it| line.contains(it)))?;
    let line = plain(line);
    let line = line.trim_start_matches([' ', '|', '=']);
    Some(line.strip_prefix("note: ").unwrap_or(line).trim().into())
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

/// Whether this is what Cargo says at the end with `--no-fail-fast`: `2 targets failed:`, and then their names.
fn sums_up(complaint: &str) -> bool {
    complaint
        .strip_suffix(" failed:")
        .and_then(|it| it.split_once(" target"))
        .is_some_and(|(count, plural)| count.parse::<usize>().is_ok() && ["", "s"].contains(&plural))
}

/// What only the compiler and Cargo use.
const NOT_PROGRAMS: &[&str] = &["lib", "rlib", "proc-macro", "custom-build"];
/// What has its tests inside, and no program that they could run.
const SEEN_FROM_INSIDE: &[&str] = &["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"];

/// The part of [Cargo's JSON](https://doc.rust-lang.org/cargo/reference/external-tools.html#json-messages) we use.
#[derive(Deserialize)]
#[serde(tag = "reason", rename_all = "kebab-case")]
enum Report {
    CompilerArtifact(Artifact),
    BuildScriptExecuted(Script),
    CompilerMessage {
        #[serde(default)]
        package_id: String,
        message: Diagnostic,
    },
    BuildFinished,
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

    /// Whether it is the library of its package.
    pub fn is_library(&self) -> bool {
        self.options().is_some_and(|it| it == ["--lib"])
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
        let is_to_start = self.executable.is_some() && (test || kinds.iter().any(|it| it == "bin"));
        Built { files: &self.filenames, is_new, is_program, is_from_outside, is_to_start }
    }
}

#[derive(Deserialize)]
struct Diagnostic {
    level: String,
    code: Option<Code>,
    message: String,
    rendered: Option<String>,
    spans: Vec<Span>,
    /// What it adds, as a note or some help.
    #[serde(default)]
    children: Vec<Note>,
}

#[derive(Deserialize)]
struct Note {
    message: String,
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

/// Whether this is what rustc says of the libraries that it has, or does not have. It may also be that somebody gave it
/// the wrong ones.
pub(crate) fn is_about_libraries(code: Option<&str>) -> bool {
    let codes = ["E0460", "E0461", "E0462", "E0463", "E0464", "E0514", "E0519", "E0523", "E0786"];
    code.is_some_and(|it| codes.contains(&it))
}

impl Diagnostic {
    /// Where the trouble is. The other places are what it has to do with.
    fn place(&self) -> Option<&Span> {
        self.spans.iter().find(|it| it.is_primary)
    }

    /// Whether something is wrong in a source. A linker that fails, or a full disk, is an error too, but in no place.
    fn is_mistake(&self) -> bool {
        let code = self.code.as_ref().map(|it| it.code.as_str());
        let is_ours = is_about_libraries(code) || self.is_blind() || self.shortage().is_some();
        self.level == "error" && self.place().is_some() && !is_ours
    }

    /// Whether rustc does not find what comes with it, or cannot read it. It says so if the system does not let it open
    /// those files, and also if nobody has installed them for that target.
    fn is_blind(&self) -> bool {
        let said = &self.message;
        let is_of_rust = ITS_LIBRARIES.iter().any(|it| said.contains(&format!("`{it}`")));
        self.level == "error"
            && (is_of_rust && BLIND.iter().any(|it| said.contains(it))
                || said.starts_with(HALF_OF_TEST)
                || said.starts_with("requires `") && said.ends_with("` lang_item"))
    }

    /// What the system had no more of, if that is what is wrong. What the linker says is only in the whole text. But if
    /// there is a place, that has lines of the source too, and those can say anything. So there it has to have the
    /// number that Rust gives with it, in the words for people or in those of an `unwrap`.
    fn shortage(&self) -> Option<String> {
        if self.place().is_some() {
            let words = self.panic().unwrap_or(&self.message);
            return shortage(words).filter(|it| ["(os error ", "Os { code: "].iter().any(|number| it.contains(number)));
        }
        shortage(&self.message).or_else(|| shortage(self.rendered.as_deref()?))
    }

    /// What a procedural macro said when it panicked, if this is about one.
    fn panic(&self) -> Option<&str> {
        if !self.message.ends_with(" panicked") {
            return None;
        }
        self.children.iter().find_map(|it| it.message.strip_prefix("message: "))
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
        answer_if(false, status, parts)
    }

    fn answer_if(denies_warnings: bool, status: ExitStatus, parts: &[&str]) -> (Answer, String) {
        let mut said = String::new();
        let mut transcript = Transcript::new("/work".into(), denies_warnings);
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
        let example = program.replace("[\"bin\"]", "[\"example\"]");
        let inside = program.replace("\"test\":false", "\"test\":true").replace("debug/tool", "debug/tool-7f10");
        let mut built = Vec::new();
        let mut transcript = Transcript::new("/work".into(), false);
        for line in [program, &old, &example, &inside].into_iter().chain(BUILT.lines()) {
            transcript.line(line, &mut |heard| {
                if let Heard::Built(it) = heard {
                    let name = it.files[0].file_name().unwrap().to_str().unwrap().to_owned();
                    built.push((name, it.is_new, it.is_program, it.is_from_outside, it.is_to_start));
                }
            });
        }
        let expected = [
            ("tool", true, true, false, true),
            ("tool", false, true, false, true),
            // Cargo only builds it to see that it compiles.
            ("tool", true, true, false, false),
            ("tool-7f10", true, false, true, true),
            ("libleaf-11aa.rlib", true, false, false, false),
            ("leaf-7f10", true, false, false, true),
            ("outside-704a", true, false, true, true),
            ("custom-568c", true, false, true, true),
        ];
        let expected = expected.map(|(name, new, program, outside, start)| (name.into(), new, program, outside, start));
        assert_eq!(built, expected);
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
    fn whoever_wants_no_warnings_gets_what_cargo_says_to_people() {
        let of = |package: &str, code: &str, line: u32| {
            let id = format!(r#"{{"reason":"compiler-message","package_id":"{package}","#);
            error("warning", code, "unused", line).replace(r#"{"reason":"compiler-message","#, &id)
        };
        let (ours, lint) = ("path+file:///work/leaf#0.1.0", r#"{"code":"dead_code"}"#);
        let program = "running 1 test\ntest a ... ok\n\n\
                       test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n";
        let ask = |warning: &str| answer_if(true, exit(0), &[warning, BUILT, "\n", LIB, program]).0;
        let refused = ask(&of(ours, lint, 3));
        assert_eq!((refused.outcome, refused.exit_code, refused.warnings), (Outcome::Failed, Some(101), 1));
        let errors: Vec<_> = refused.errors.iter().map(|it| (it.at.as_deref(), it.message.as_str())).collect();
        assert_eq!(errors, [(None, DENIED), (Some("leaf/src/lib.rs:3"), "unused")]);
        assert!(refused.tests.is_empty(), "Cargo would have run nothing");
        // A warning that no source can turn off, and one of a package of somebody else.
        for fine in [of(ours, "null", 3), of("registry+https://example.com#twig@1.0.0", lint, 3), String::new()] {
            let answer = ask(&fine);
            assert_eq!((answer.outcome, answer.tests.len()), (Outcome::Passed, 1), "{fine}");
        }
        let mistake = error("error", r#"{"code":"E0308"}"#, "mismatched types", 2);
        let (broken, _) = answer_if(true, exit(101), &[&of(ours, lint, 3), &mistake]);
        assert_eq!(broken.errors.len(), 1, "what does not compile is what matters");
        let crash = error("error: internal compiler error", "null", "it broke", 2);
        let (crashed, _) = answer_if(true, exit(101), &[&of(ours, lint, 3), &crash]);
        assert!(doubt(&crashed).contains("it broke"), "nobody knows whether it would compile");
        let (killed, _) = answer_if(true, ExitStatus::from_raw(9), &[&of(ours, lint, 3)]);
        assert!(doubt(&killed).contains("cargo did not finish"));
    }

    #[test]
    fn what_rustc_says_is_passed_on_as_cargo_does() {
        let unused = r#"{"$message_type":"diagnostic","message":"unused variable: `a`","code":{"code":"unused_variables","explanation":null},"level":"warning","spans":[{"file_name":"leaf/src/lib.rs","line_start":1,"is_primary":true}],"children":[],"rendered":"\u001b[1m\u001b[33mwarning\u001b[0m\u001b[1m: unused variable: `a`\u001b[0m\n --> [x]\n\n"}"#;
        let total = r#"{"$message_type":"diagnostic","message":"1 warning emitted","code":null,"level":"warning","spans":[],"children":[],"rendered":"warning: 1 warning emitted\n\n"}"#;
        let for_cargo = r#"{"$message_type":"unused_extern","lint_level":"force-warn","unused_extern_names":[]}"#;
        let hear = |color| {
            let (mut transcript, mut heard) = (Transcript::new("/work".into(), false), Vec::new());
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
        let full = one("error", "null", "couldn't read `a.txt`: Too many open files (os error 24)", here);
        for odd in [linker, crash, library, full] {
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

        let group = |results: [&str; 2]| {
            let count = |what| results.iter().filter(|it| **it == what).count();
            let counts = format!("{} passed; {} failed; 0 ignored; 0 measured", count("ok"), count("FAILED"));
            let [one, two] = results;
            format!("\nrunning 2 tests\ntest a ... {one}\ntest b ... {two}\n\ntest result: {two}. {counts}\n")
        };
        for fails in [["ok", "FAILED"], ["FAILED", "ok"]] {
            let (custom, _) = answer(exit(0), &[BUILT, "\n", CUSTOM, &group(fails)]);
            assert_eq!(tests(&custom), ["plain/tests/custom.rs * passed"], "{fails:?}");
            let both = [group(fails), group(["ok", "ok"])].concat();
            let (doc, _) = answer(exit(0), &[BUILT, "\n   Doc-tests leaf\n", &both]);
            assert_eq!(tests(&doc), ["doc-tests leaf * passed"], "{fails:?}, in the first group");
        }
    }

    /// With `--no-fail-fast` Cargo says at the end which ones have failed. One without a harness says nothing itself.
    #[test]
    fn the_last_program_has_passed_if_cargo_does_not_name_it_at_the_end() {
        let said = [BUILT, "\n", LIB, &prints("no"), RERUN, CUSTOM, "my own harness\n"].concat();
        let failed = ["leaf/src/lib.rs a passed", "leaf/src/lib.rs b failed"];
        for (end, last) in [
            ("error: 1 target failed:\n    `-p leaf --lib`\n", Some("plain/tests/custom.rs * passed")),
            (
                "error: 2 targets failed:\n    `-p leaf --lib`\n    `-p twig --lib`\n",
                Some("plain/tests/custom.rs * passed"),
            ),
            ("error: 1 target failed:\nerror: something else happened\n", None),
            ("error: my target failed:\n", None),
            ("", None),
        ] {
            let (answer, _) = answer(exit(101), &[&said, end]);
            assert_eq!(answer.outcome, Outcome::Failed);
            assert_eq!(tests(&answer), failed.into_iter().chain(last).collect::<Vec<_>>(), "{end}");
        }
    }

    /// Cargo may have been stopped before it could say so, or have said it in another way.
    #[test]
    fn a_failure_counts_although_cargo_does_not_repeat_it() {
        let end = "0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
        let failed = format!("\nrunning 1 test\ntest a ... FAILED\n\ntest result: FAILED. 0 passed; 1 failed; {end}");
        let passed = format!("\nrunning 1 test\ntest b ... ok\n\ntest result: ok. 1 passed; 0 failed; {end}");
        let (lib, _) = answer(exit(101), &[BUILT, "\n", LIB, &failed]);
        assert_eq!((lib.outcome.clone(), tests(&lib)), (Outcome::Failed, vec!["leaf/src/lib.rs a failed".into()]));
        // The groups of the documentation are one program, and it was the first one that failed.
        let (doc, _) = answer(exit(101), &[BUILT, "\n   Doc-tests leaf\n", &failed, &passed]);
        let expected = ["doc-tests leaf a failed", "doc-tests leaf b passed"].map(str::to_owned);
        assert_eq!((doc.outcome.clone(), tests(&doc)), (Outcome::Failed, expected.into()));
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
        let named = format!("\nrunning 2 tests\n{OUTSIDE}test a ... ok\ntest b ... ok\n\n{end}");
        let (one, _) = answer(exit(0), &[BUILT, "\n", LIB, &named]);
        assert_eq!(tests(&one), ["leaf/src/lib.rs a passed", "leaf/src/lib.rs b passed"], "no other one has started");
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

    /// A program with two tests, of which `b` fails and has printed this.
    fn prints(text: &str) -> String {
        let end = "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n\n";
        format!(
            "\nrunning 2 tests\ntest a ... ok\ntest b ... FAILED\n\nfailures:\n\n---- b stdout ----\n{text}\n\n\
             failures:\n    b\n\n{end}"
        )
    }

    /// No engine has heard of those, and they are not there each time. So nobody could tell, or an engine that is right
    /// would get the blame.
    #[test]
    fn what_a_test_has_cargo_run_in_another_project_is_none_of_our_programs() {
        let lib = LIB.replace("leaf", "twig") + &prints("no");
        let doc = "   Doc-tests twig\n\nrunning 1 test\ntest src/lib.rs - f (line 1) ... ok\n\n\
                   test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n\n";
        for rerun in ["error: test failed, to rerun pass `--lib`\n", ""] {
            let said = prints(&format!("{lib}{rerun}{doc}"));
            let (answer, _) = answer(exit(101), &[BUILT, "\n", LIB, &said, RERUN]);
            assert_eq!(answer.outcome, Outcome::Failed);
            assert_eq!(tests(&answer), ["leaf/src/lib.rs a passed", "leaf/src/lib.rs b failed"], "{rerun:?}");
        }
    }

    /// If an error in there counted, this program would not compile, and whoever says how its tests end would be wrong.
    #[test]
    fn once_everything_is_built_only_a_test_can_print_json() {
        let mistake = error("error", r#"{"code":"E0308"}"#, "mismatched types", 2);
        let [built, outside] = [BUILT, OUTSIDE].map(|it| it.replace("leaf", "twig"));
        let other = [&*built, "\n", &mistake, RERUN, &outside].concat();
        let (answer, said) = answer(exit(101), &[BUILT, "\n", LIB, &prints(&other), RERUN]);
        assert!(answer.errors.is_empty(), "{:?}", answer.errors);
        assert_eq!(tests(&answer), ["leaf/src/lib.rs a passed", "leaf/src/lib.rs b failed"]);
        assert!(said.contains(&mistake), "whoever looks for why it fails wants to read it");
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
        assert_eq!(answer.exit_code, None, "nothing is wrong with the command, and it may not crash the next time");
    }

    /// The words of a linker that could not put the program in its place and did not say so.
    const NOT_STARTED: &str = "\nCaused by:\n  could not execute process `/work/target/leaf-7f10` (never executed)\n\n\
                               Caused by:\n  Permission denied (os error 13)\n";

    #[test]
    fn a_program_that_never_started_has_not_failed() {
        let (one, _) = answer(exit(101), &[BUILT, "\n", LIB, RERUN, NOT_STARTED]);
        let why = "a test program did not start: could not execute process `/work/target/leaf-7f10` (never executed): \
                   Permission denied (os error 13)";
        assert_eq!((doubt(&one), one.exit_code, tests(&one)), (why, None, vec![]));
        // With `--no-fail-fast` Cargo goes on.
        let passes = "\nrunning 1 test\ntest b ... ok\n\n\
                      test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n";
        let (others, _) = answer(exit(101), &[BUILT, "\n", LIB, RERUN, NOT_STARTED, OUTSIDE, passes]);
        assert_eq!((doubt(&others), others.exit_code), (why, None));
        let (one_fails, _) = answer(exit(101), &[BUILT, "\n", LIB, RERUN, NOT_STARTED, CUSTOM, "bad\n", RERUN]);
        assert_eq!(
            (one_fails.outcome.clone(), tests(&one_fails)),
            (Outcome::Failed, vec!["plain/tests/custom.rs * failed".into()])
        );
    }

    /// One with a harness of its own can run Cargo in another project and show what that says.
    #[test]
    fn a_program_that_shows_that_another_never_started_has_failed_if_cargo_says_so() {
        let (it, _) = answer(exit(101), &[BUILT, "\n", CUSTOM, RERUN, NOT_STARTED, "bad\n", RERUN]);
        assert_eq!((it.outcome.clone(), tests(&it)), (Outcome::Failed, vec!["plain/tests/custom.rs * failed".into()]));
    }

    /// Without them it finds mistakes in any program. But what somebody has written can be wrong about others.
    #[test]
    fn a_compiler_that_cannot_read_its_own_libraries_has_not_refused_the_program() {
        let follows = error("error", "null", "cannot find macro `assert_eq` in this scope", 9);
        for said in [
            "can't find crate for `std`",
            "can't find crate for `test`",
            "requires `sized` lang_item",
            "crate `test` required to be available in rlib format, but was not found in this form",
            "crate `getopts` required to be available in rlib format, but was not found in this form",
            "only metadata stub found for `rlib` dependency `test` please provide path to the .rmeta file",
        ] {
            let (it, _) = answer(exit(101), &[&error("error", "null", said, 2), &follows, REFUSED]);
            assert!(doubt(&it).ends_with(said) && it.exit_code.is_none(), "{}", doubt(&it));
        }
        for said in [
            "can't find crate for `twig`",
            "can't find crate for `getopts`",
            "crate `twig` required to be available in rlib format, but was not found in this form",
            "cannot find `std` in this scope",
        ] {
            let (it, _) = answer(exit(101), &[&error("error", "null", said, 2), REFUSED]);
            assert_eq!((it.outcome, it.exit_code), (Outcome::Failed, Some(101)), "{said}");
        }
    }

    #[test]
    fn a_macro_that_panics_because_of_the_system_is_no_mistake() {
        let panics = |message: &str, said: &str| {
            let note = serde_json::json!([{"message": format!("message: {said}"), "level": "help", "spans": []}]);
            error("error", "null", message, 2).replace(r#""spans":"#, &format!(r#""children":{note},"spans":"#))
        };
        let full = r#"called `Result::unwrap()` on an `Err` value: Os { code: 28, kind: StorageFull, message: "No space left on device" }"#;
        for message in ["proc macro panicked", "proc-macro derive panicked", "custom attribute panicked"] {
            let (it, _) = answer(exit(101), &[&panics(message, full), REFUSED]);
            assert!(doubt(&it).ends_with(full), "{}", doubt(&it));
            assert_eq!((it.exit_code, it.errors), (None, vec![]));
        }
        // Any macro can write that on its own.
        for (message, said) in [("proc macro panicked", "No space left on device"), ("mismatched types", full)] {
            let (it, _) = answer(exit(101), &[&panics(message, said), REFUSED]);
            assert_eq!((it.outcome, it.errors.len()), (Outcome::Failed, 1), "{message}: {said}");
        }
    }

    /// Something that rustc says about no place in particular.
    fn trouble(message: &str, notes: &str) -> String {
        let (message, rendered) = (serde_json::json!(message), serde_json::json!(format!("error: {message}\n{notes}")));
        format!(
            r#"{{"reason":"compiler-message","message":{{"level":"error","code":null,"message":{message},"rendered":{rendered},"spans":[]}}}}"#
        ) + "\n"
    }

    const REFUSED: &str = "error: could not compile `leaf` (lib test) due to 1 previous error\n";

    #[test]
    fn a_system_that_has_no_more_is_not_an_answer() {
        let linker = "linking with `cc` failed: exit status: 1";
        let note = |it: &str| format!("  |\n  = note:  \"cc\" \"-m64\"\n  = note: {it}\n");
        let full = "/usr/bin/ld: final link failed: No space left on device";
        let killed = "error: could not compile `leaf` (lib)\n\nCaused by:\n  \
                      process didn't exit successfully: `rustc` (signal: 9, SIGKILL: kill)\n";
        let cargo = "error: failed to write `/work/target/x`\n\nCaused by:\n  No space left on device (os error 28)\n";
        let start = "error: could not execute process `/work/leaf-7f10` (never executed)\n\nCaused by:\n  \
                     Too many open files (os error 24)\n";
        for (said, why) in [
            (trouble(linker, &note(full)), full),
            (
                trouble(linker, &note("collect2: fatal error: ld terminated with signal 9 [Killed]")),
                "signal 9 [Killed]",
            ),
            (
                trouble(linker, &note("collect2: fatal error: ld terminated with signal 7 [Bus error], core dumped")),
                "[Bus error], core dumped",
            ),
            (trouble("linking with `cc` failed: signal: 9 (SIGKILL)", ""), "signal: 9 (SIGKILL)"),
            (trouble("failed to write x.rmeta: No space left on device (os error 28)", ""), "(os error 28)"),
            (error("error", "null", "couldn't read `a.txt`: Too many open files (os error 24)", 2), "(os error 24)"),
            ("LLVM ERROR: IO failure on output stream: No space left on device\n".into(), "left on device"),
            (trouble(linker, &note("cc: fatal error: Killed signal terminated program collect2")), "program collect2"),
            (trouble(linker, &note("rust-lld: error: cannot open a.o: Input/output error")), "output error"),
            (trouble(linker, &note("cc: error while loading shared libraries: libc.so.6: failed to map")), "to map"),
            (trouble("could not create session directory lock file: No locks available (os error 37)", ""), "37)"),
            // Ours is in the place of rustc, and ends like a shell.
            (killed.replace("signal: 9, SIGKILL: kill", "exit status: 137"), "could not compile `leaf` (lib)"),
            (killed.into(), "SIGKILL: kill)"),
            (cargo.into(), "(os error 28)"),
            (format!("{BUILT}\n{LIB}{start}"), "(os error 24)"),
        ] {
            let (answer, _) = answer(exit(101), &[&said, REFUSED]);
            assert!(doubt(&answer).ends_with(why), "{}", doubt(&answer));
            // If not, that would be the last word about the command.
            assert_eq!((answer.exit_code, answer.errors), (None, vec![]), "{said}");
        }
    }

    #[test]
    fn a_mistake_is_one_also_if_the_system_has_no_more() {
        let full = trouble("failed to write x.rmeta: No space left on device (os error 28)", "");
        let mistake = error("error", r#"{"code":"E0308"}"#, "mismatched types", 2);
        let (both, _) = answer(exit(101), &[&full, &mistake, REFUSED]);
        assert_eq!((both.outcome, both.errors.len(), both.exit_code), (Outcome::Failed, 1, Some(101)));

        // Whoever writes these words in a source has not filled a disk.
        let quoted = mistake.replace("types\\n", "types\\n2 | let a: u8 = \\\"No space left on device\\\";\\n");
        let own = error("error", "null", "No space left on device", 2);
        let missing = trouble("linking with `cc` failed: exit status: 1", "  = note: undefined symbol: _add\n");
        assert_ne!(quoted, mistake);
        for said in [quoted, own, missing] {
            assert_eq!(answer(exit(101), &[&said, REFUSED]).0.outcome, Outcome::Failed, "{said}");
        }
        let test = "\nrunning 1 test\ntest wrong ... FAILED\n\nfailures:\n\n---- wrong stdout ----\n\
                    No space left on device (os error 28)\n\n\nfailures:\n    wrong\n\n\
                    test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n\n";
        let (failed, _) = answer(exit(101), &[BUILT, "\n", LIB, test, RERUN]);
        assert_eq!((failed.outcome, failed.exit_code), (Outcome::Failed, Some(101)));
        let (passed, _) = answer(exit(0), &["warning: No space left on device\n"]);
        assert_eq!(passed.outcome, Outcome::Passed);
    }

    #[test]
    fn killed_is_not_an_answer() {
        let killed = ExitStatus::from_raw(9);
        let (answer, _) = answer(killed, &[BUILT, "\n", LIB, "\nrunning 2 tests\ntest a ... FAILED\n"]);
        assert!(doubt(&answer).contains("signal: 9"), "{}", doubt(&answer));
        assert!(answer.tests.is_empty(), "nobody knows how that one ended");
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
        let all = [&*report, script, BUILT, LIB, program, RERUN, CUSTOM, "error: 1 target failed"].join("\n");
        read_damaged(&[all, message], |text| {
            let mut transcript = Transcript::new("/work".into(), true);
            for line in String::from_utf8_lossy(text).lines() {
                transcript.line(line, &mut |_| ());
                transcript.rustc(line, false, &mut |_| ());
                _ = (ready(line), is_for_cargo(line));
            }
            assert!(matches!(transcript.finish(exit(101), 1.0).pop(), Some(Event::Done(_))));
        });
    }
}
