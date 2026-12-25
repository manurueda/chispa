//! Every engine that Cargo can drive, stock Rust included.

mod program;
mod transcript;

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::{fs, io, thread};

use chispa_process::Ended;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::{
    Action, Answer, CompileError, Description, Engine, Event, Outcome, Question, TestResult, Unanswered, options,
};
pub(crate) use program::Program;
pub use transcript::NEVER_STARTED;
use transcript::is_about_libraries;
pub(crate) use transcript::{Artifact, Built, Heard, REFUSED, Script, Target, Transcript, blame, is_for_cargo, ready};

/// What `rustc -vV` says to whoever is in a directory, or why it says nothing.
pub type Rustc = dyn Fn(&Path) -> Result<String, String> + Send + Sync;

/// An engine that is a Cargo, or that behaves like one.
#[derive(Clone)]
pub struct Cargo {
    name: &'static str,
    program: PathBuf,
    /// Its own version, when that of Rust does not say it.
    version: Option<String>,
    variables: Vec<(&'static str, OsString)>,
    /// What its rustc says of itself and no other one does, if rustup has to find it.
    mark: Option<&'static str>,
    flags: Vec<&'static str>,
    /// Nothing for stock Rust, which has the last word.
    limits: Option<Limits>,
    /// Somebody who knows what its rustc says without asking it.
    rustc: Option<Arc<Rustc>>,
    /// Whether another program can take the place of its rustc. Those that have their own ways to reuse what is
    /// compiled would lose them.
    takes_wrapper: bool,
}

/// What another compiler cannot be asked, or believed.
#[derive(Clone)]
struct Limits {
    /// All that it answers.
    actions: &'static [Action],
    /// An error that says any of this is about the engine, also if it has a place in the program.
    excuses: &'static [&'static str],
    /// Whether a test that fails means anything.
    failures_count: bool,
}

const FEW_LIMITS: Limits = Limits { actions: &Action::ALL, excuses: &[], failures_count: true };

impl Limits {
    /// Why what an engine said is not an answer, if it is not. That something passes always is one, until stock Rust
    /// says something else. `age` says whether its Rust is newer than the one of the project, or older.
    fn doubt(&self, events: &[Event], age: impl FnOnce() -> Option<Ordering>) -> Option<String> {
        let errors = || events.iter().filter_map(|it| if let Event::Error(it) = it { Some(it) } else { None });
        if let Some(first) = errors().next() {
            let age = age();
            let is_mistake = errors().any(|it| self.is_mistake(it, age));
            return (!is_mistake).then(|| format!("this may not be about the program: {}", first.message));
        }
        let failed = |it: &Event| matches!(it, Event::Test(it) if it.result == TestResult::Failed);
        let failure = !self.failures_count && events.iter().any(failed);
        failure.then(|| "a test failed, and that may only mean that it needs stock Rust".into())
    }

    /// Whether stock Rust would say the same, because something is wrong in a source of the project.
    fn is_mistake(&self, error: &CompileError, age: Option<Ordering>) -> bool {
        let code = error.code.as_deref();
        // Cargo gives whole paths to what is not of the project.
        let is_here = error.at.as_ref().is_some_and(|it| !it.starts_with('/'));
        let is_excuse = self.excuses.iter().any(|it| error.message.contains(it));
        is_here && !is_excuse && !is_about_libraries(code) && is_known(code, age)
    }
}

/// Whether the Rust of a project has this error too, if the one that says it is newer, or older.
fn is_known(code: Option<&str>, age: Option<Ordering>) -> bool {
    match age {
        Some(Ordering::Equal) => true,
        // What has a name instead of a number is a lint, and each version has more of them.
        Some(Ordering::Greater) => code.is_none_or(|it| it.starts_with('E')),
        // An older one does not know what is new, and calls that a mistake.
        Some(Ordering::Less) | None => false,
    }
}

impl Cargo {
    /// Stock Rust, in the version that the project pins. The only one whose answers are final.
    pub fn stock() -> Self {
        Self {
            name: "stock",
            program: "cargo".into(),
            version: None,
            variables: Vec::new(),
            mark: None,
            flags: Vec::new(),
            limits: None,
            rustc: None,
            takes_wrapper: true,
        }
    }

    /// The same one, but `rustc` says which version it is.
    pub fn knowing(self, rustc: Arc<Rustc>) -> Self {
        Self { rustc: Some(rustc), ..self }
    }

    /// Where stock Cargo puts what it builds for a command with these `args` in this directory: what somebody asked
    /// for, and all that it needs for that. It is usually the same place. The error is a reason for people.
    pub fn places(dir: &Path, args: &[OsString]) -> Result<[PathBuf; 2], String> {
        let Places { target_directory: target, build_directory: build } = metadata(dir, &about_the_project(args))?;
        Ok([target.clone(), build.unwrap_or(target)])
    }

    /// Whether a command with these `args` in this directory is about every package of the project, if none of them
    /// names a package. Cargo takes the one of the directory, and at the top those that the project wants. The error is
    /// a reason for people.
    pub fn takes_all(dir: &Path, args: &[OsString]) -> Result<bool, String> {
        let Members { workspace_members: all, workspace_default_members: taken } =
            metadata(dir, &about_the_project(args))?;
        Ok(all == taken)
    }

    /// What it is called.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The fast compilers that are installed on this machine, given where rustup keeps its toolchains and
    /// where the person has their home.
    pub fn installed(rustup: &Path, home: &Path) -> Vec<Self> {
        [Self::ohm(rustup), Self::forge(home), Self::cranelift(rustup)].into_iter().flatten().collect()
    }

    /// [Ohm](https://github.com/astral-experiments/ohm), a fork of rustc and Cargo that rebuilds less.
    fn ohm(rustup: &Path) -> Option<Self> {
        let version = fs::read_to_string(rustup.join("toolchains/ohm/.ohm-version")).ok()?;
        let version = version.lines().next()?.trim().to_owned();
        let variables = vec![("RUSTUP_TOOLCHAIN", "ohm".into())];
        let (version, mark, limits) = (Some(version), Some("(ohm-"), Some(FEW_LIMITS));
        Some(Self { name: "ohm", version, variables, mark, limits, takes_wrapper: false, ..Self::stock() })
    }

    /// [Forge](https://github.com/0xtlt/forge), rustc with another back end.
    ///
    /// Up to 0.2.3 it can generate wrong code on Apple silicon, so it is only asked whether the program
    /// is valid, which stock rustc decides. Procedural macros run while checking: stock rustc compiles
    /// them too.
    fn forge(home: &Path) -> Option<Self> {
        let program = Some(home.join(".forge/bin/forge")).filter(|it| it.exists())?;
        let text = Command::new(&program).arg("--forge-version").output().ok()?;
        let text = String::from_utf8(text.stdout).ok()?;
        // Foundry has a `forge` too.
        let version = Some(text.lines().next()?.strip_prefix("forge v")?.to_owned());
        // If a project pins a Rust that it has no back end for, it takes another one and does not say so. Told like
        // this, it takes the one that everybody gets in that directory. Checking needs no back end.
        let variables = vec![("FORGE_CARGO", "cargo".into()), ("FORGE_RUSTC", "rustc".into())];
        let limits = Some(Limits { actions: &[Action::Check], ..FEW_LIMITS });
        let flags = vec!["--no-host-macros"];
        Some(Self { name: "forge", program, version, variables, flags, limits, takes_wrapper: false, ..Self::stock() })
    }

    /// rustc with [Cranelift](https://github.com/rust-lang/rustc_codegen_cranelift), in the newest nightly
    /// that has it.
    ///
    /// The one that rustup has cannot unwind, so every test gets a process that ends when it panics. A test that passes
    /// so has passed. One that fails may only have needed to go on after a panic, and nothing says which, so failures
    /// do not count. The tests of a procedural macro do not build at all: the library of rustc that they use unwinds.
    fn cranelift(rustup: &Path) -> Option<Self> {
        let has_it = |toolchain: &Path| {
            let parts = fs::read_to_string(toolchain.join("lib/rustlib/components")).unwrap_or_default();
            parts.lines().any(|it| it.starts_with("rustc-codegen-cranelift"))
        };
        let toolchains = fs::read_dir(rustup.join("toolchains")).ok()?.flatten().map(|it| it.path());
        let nightlies = toolchains.filter(|it| has_it(it)).filter_map(|it| Some(it.file_name()?.to_owned()));
        let toolchain = nightlies.max()?;
        let on = |name| (name, "true".into());
        let variables = vec![
            ("RUSTUP_TOOLCHAIN", toolchain),
            on("CARGO_UNSTABLE_CODEGEN_BACKEND"),
            ("CARGO_PROFILE_DEV_CODEGEN_BACKEND", "cranelift".into()),
            on("CARGO_UNSTABLE_PANIC_ABORT_TESTS"),
            ("CARGO_PROFILE_DEV_PANIC", "abort".into()),
        ];
        let limits = Some(Limits {
            // Checking does not generate code, so it would gain nothing.
            actions: &[Action::Build, Action::Test],
            // That is how it says so when it has got to a place in the program.
            excuses: &["not yet supported", "cranelift doesn't support", "variadic call", "Unknown SIMD intrinsic"],
            failures_count: false,
        });
        let mark = Some("-nightly ");
        Some(Self { name: "cranelift", variables, mark, limits, takes_wrapper: false, ..Self::stock() })
    }

    /// What its rustc says of itself.
    fn ask_rustc(&self, dir: &Path) -> Result<String, String> {
        if let Some(rustc) = &self.rustc {
            return rustc(dir);
        }
        // The same variable that Cargo looks at to choose its compiler.
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let variables = self.variables.iter().map(|(name, value)| (name, value));
        let output = Command::new(rustc).arg("-vV").current_dir(dir).envs(variables).output();
        let output = output.map_err(|error| format!("rustc did not start: {error}"))?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().into());
        }
        Ok(String::from_utf8_lossy(&output.stdout).into())
    }

    /// Whether it answers questions like this one.
    fn is_for(&self, action: Action) -> bool {
        self.limits.as_ref().is_none_or(|it| it.actions.contains(&action))
    }

    /// Which Rust it has in this directory, if it says so.
    pub(crate) fn release(&self, dir: &Path) -> Option<u32> {
        release(&self.ask_rustc(dir).ok()?)
    }

    /// What it said in this directory, with what only stock Rust can say marked as such.
    fn within_its_limits(&self, mut events: Vec<Event>, dir: &Path) -> Vec<Event> {
        let Some(limits) = &self.limits else { return events };
        // Before the last event, which is the end: nothing counts after it.
        let (doubt, end) = (limits.doubt(&events, || age(self.release(dir), dir)).map(cannot_tell), events.len() - 1);
        events.splice(end..end, doubt);
        events
    }
}

impl Engine for Cargo {
    fn describe(&self, dir: &Path) -> Result<Description, String> {
        let text = self.ask_rustc(dir)?;
        let find = |prefix| text.lines().find_map(|line| line.strip_prefix(prefix)).map(str::to_owned);
        let (Some(rust), Some(host)) = (find("rustc "), find("host: ")) else {
            return Err(format!("rustc says it is something else: {text}"));
        };
        // Releases never say this. Whoever builds a compiler by themselves may have changed it.
        if self.version.is_none() && rust.contains("-dev") {
            return Err(format!("`rustc {rust}` is not a release of Rust, so it cannot confirm anything"));
        }
        if self.mark.is_some_and(|it| !rust.contains(it)) {
            return Err(format!("`rustc {rust}` is not {}: another Rust comes before rustup in your PATH", self.name));
        }
        let version = self.version.as_ref().map_or_else(|| rust.clone(), |own| format!("{own}, Rust {rust}"));
        let runs_tests = self.is_for(Action::Test);
        Ok(Description { engine: self.name.into(), version, checks_borrows: true, runs_tests, targets: vec![host] })
    }

    fn answer(&self, question: &Question, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Answer {
        let mut answer = answer_as(self, &question.dir, || {
            if !self.is_for(question.action) {
                return vec![cannot_tell(format!("{} is not asked to {} here", self.name, question.action.name()))];
            }
            let prepare = |cargo: &mut Command| {
                cargo.args(&self.flags).envs(self.variables.iter().map(|(name, value)| (name, value)));
                if self.takes_wrapper {
                    put_wrapper(cargo, question);
                }
            };
            let (transcript, ended) = run(&self.program, question, prepare, stop, &mut |heard| {
                if let Heard::Line(line) | Heard::Diagnostic(line) = heard {
                    say(line);
                }
            });
            match ended {
                Ok(ended) => {
                    self.within_its_limits(transcript.finish(ended.status, ended.cpu_seconds()), &question.dir)
                }
                Err(error) => vec![cannot_tell(format!("{} cannot be run: {error}", self.program.display()))],
            }
        });
        // How it ended would say that Cargo refuses the command, and that nobody else has to be asked.
        if self.limits.is_some() && matches!(answer.outcome, Outcome::Unanswered(_)) {
            answer.exit_code = None;
        }
        answer
    }

    fn takes_wrapper(&self) -> bool {
        self.takes_wrapper
    }
}

/// Whether this Rust is newer than the one of the project in this directory, or older. Nothing if one does not say.
fn age(release: Option<u32>, dir: &Path) -> Option<Ordering> {
    Some(release?.cmp(&Cargo::stock().release(dir)?))
}

/// The second number of the version in `rustc 1.100.1 (…)`. That is what comes every six weeks. The third one only
/// counts what is mended in between.
fn release(said: &str) -> Option<u32> {
    let version = said.lines().find_map(|it| it.strip_prefix("rustc 1."))?;
    version.split('.').next()?.parse().ok()
}

/// What we read of what Cargo says about where a project is built.
#[derive(Deserialize)]
struct Places {
    target_directory: PathBuf,
    /// Not every version says it.
    build_directory: Option<PathBuf>,
}

/// The same, about its packages and those that Cargo takes if nobody says which.
#[derive(Deserialize)]
struct Members {
    workspace_members: BTreeSet<String>,
    workspace_default_members: BTreeSet<String>,
}

/// What in the arguments of a command says which project it is about, and how it is configured. The one of the
/// directory can be another project, or there can be none.
fn about_the_project(args: &[OsString]) -> Vec<&OsStr> {
    let mut said = Vec::new();
    for word in options::of_cargo(args) {
        // `cargo metadata` does not know all the options that can be in one word with these.
        if let Some(name) = ["--manifest-path", "--config"].into_iter().find(|name| word.has(name)) {
            said.extend([OsStr::new(name)].into_iter().chain(word.value));
        }
    }
    said
}

/// What Cargo says about the project of this directory, or the one that some arguments are about, without building
/// anything or going to the network.
fn metadata<T: DeserializeOwned>(dir: &Path, args: &[&OsStr]) -> Result<T, String> {
    let mut cargo = Command::new("cargo");
    cargo.args(["metadata", "--no-deps", "--offline", "--format-version=1"]).args(args).current_dir(dir);
    let output = cargo.output().map_err(|error| format!("cargo did not start: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().into());
    }
    serde_json::from_slice(&output.stdout).map_err(|error| format!("cargo said something else: {error}"))
}

/// Where Cargo keeps what it downloads, and the settings of the person.
pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| Some(std::env::home_dir()?.join(".cargo")))
}

/// Whether this comes from somewhere else, and Cargo takes for granted that nobody changes it here.
pub(crate) fn is_downloaded(path: &Path) -> bool {
    home().is_some_and(|home| ["git", "registry"].iter().any(|it| path.starts_with(home.join(it))))
}

/// Whether somebody works on this package here. Cargo compiles the others once, and never looks at their sources again,
/// also if they are in the worktree because of `cargo vendor`.
pub(crate) fn is_local(package_id: &str) -> bool {
    package_id.starts_with("path+")
}

/// Puts the program that a question names in the place of rustc.
pub(crate) fn put_wrapper(cargo: &mut Command, question: &Question) {
    if let Some(wrapper) = &question.rustc_wrapper {
        configure(cargo, "rustc-wrapper", wrapper);
    }
}

/// Tells Cargo a path for this time only. It is not done with a variable, because the tests would see it, and some
/// build scripts run again when it changes.
fn configure(cargo: &mut Command, key: &str, path: &Path) {
    // TOML has no way to write the others between these quotes.
    if let Some(path) = path.to_str().filter(|it| !it.contains(|it: char| it == '\'' || it.is_control())) {
        cargo.arg("--config").arg(format!("build.{key}='{path}'"));
    }
}

/// Some people have Cargo draw its bar also where nobody sees it move, as in the logs of a server.
const NO_BAR: &str = "term.progress.when='never'";

/// What it says before 1.91, where nothing can be anywhere else. It was not the person who told it another place.
const ONE_PLACE: &str = "warning: unused config key `build.build-dir` in `--config cli option`";

/// Asks Cargo, in the way that `prepare` leaves it, and reads what it prints until it ends.
pub(crate) fn run(
    program: &Path,
    question: &Question,
    prepare: impl FnOnce(&mut Command),
    stop: &AtomicBool,
    hear: &mut dyn FnMut(Heard),
) -> (Transcript, io::Result<Ended>) {
    let format = if question.color { "json-diagnostic-rendered-ansi" } else { "json" };
    let mut cargo = question.command(program);
    cargo.arg(question.action.name()).arg(format!("--message-format={format}"));
    // Colours would hide the few lines of text that we have to recognise.
    cargo.env("CARGO_TERM_COLOR", "never");
    prepare(&mut cargo);
    let dashes = question.args.iter().position(|it| it == "--").unwrap_or(question.args.len());
    let (theirs, of_tests) = question.args.split_at(dashes);
    // Somebody can type a configuration too, and the last one counts.
    cargo.args(theirs);
    // A bar ends with a return and not with a new line, so it would hide whatever Cargo says next.
    cargo.args(["--config", NO_BAR]);
    if let Some(dir) = &question.target_dir {
        cargo.arg("--target-dir").arg(dir);
        // Cargo can keep somewhere else what nobody asked for.
        configure(&mut cargo, "build-dir", dir);
    }
    cargo.args(of_tests);
    // Cargo shows where things really are, even if it was started through a link.
    let root = question.root.canonicalize().unwrap_or_else(|_| question.root.clone());
    let mut transcript = Transcript::new(root, question.denies_warnings);
    let ended = chispa_process::run_with_pauses(cargo, stop, &mut |line| match line {
        Some(ONE_PLACE) => {}
        Some(line) => transcript.line(line, hear),
        None => hear(Heard::Nothing),
    });
    (transcript, ended)
}

/// Puts together who answers and what it says. Finding out the version takes a process of its own, so
/// nobody waits for it.
pub(crate) fn answer_as(engine: &dyn Engine, dir: &Path, events: impl FnOnce() -> Vec<Event>) -> Answer {
    let (described, events) = thread::scope(|scope| {
        let described = scope.spawn(|| engine.describe(dir));
        let events = events();
        (described.join().unwrap_or_else(|_| Err("asking rustc for its version failed".into())), events)
    });
    let described = described.map_or_else(cannot_tell, Event::Describe);
    Answer::from_events([described].into_iter().chain(events).map(Ok))
}

pub(crate) fn cannot_tell(reason: String) -> Event {
    Event::Unanswered(Unanswered { reason, at: None })
}

#[cfg(test)]
mod tests {
    use chispa_process::write_script;

    use super::*;
    use crate::{Test, kit};

    /// A machine with these files, by their path and what is in them.
    fn machine(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            write_script(&path, text).unwrap();
        }
        dir
    }

    const OHM: (&str, &str) = ("toolchains/ohm/.ohm-version", "ohm-1.100.0-18\n");
    const FORGE: (&str, &str) = (
        ".forge/bin/forge",
        "#!/bin/sh\necho 'forge v0.2.3 (aaaabbbbcccc, stable channel)\ntoolchain 1.100.1, 1.99.1 (stable)\nhost here'\n",
    );
    const NIGHTLY: &str = "toolchains/nightly-2026-12-23-aarch64-apple-darwin/lib/rustlib/components";

    fn names(files: &[(&str, &str)]) -> Vec<&'static str> {
        let dir = machine(files);
        Cargo::installed(dir.path(), dir.path()).iter().map(|it| it.name).collect()
    }

    #[test]
    fn only_what_is_installed_is_offered() {
        assert_eq!(names(&[]), [""; 0]);
        assert_eq!(
            names(&[OHM, FORGE, (NIGHTLY, "rustc\nrustc-codegen-cranelift-preview-aarch64-apple-darwin\n")]),
            ["ohm", "forge", "cranelift"]
        );
        assert_eq!(names(&[(NIGHTLY, "rustc\ncargo\n")]), [""; 0], "a nightly without it");
        let foundry = "#!/bin/sh\necho 'forge Version: 1.4.0-stable'\n";
        assert_eq!(names(&[(".forge/bin/forge", foundry)]), [""; 0], "another program with that name");
    }

    #[test]
    fn a_command_can_name_another_project_and_another_configuration() {
        for (args, expected) in [
            ("test -p leaf --lib", ""),
            ("test --manifest-path there/Cargo.toml -p leaf", "--manifest-path there/Cargo.toml"),
            ("--config=build.jobs=1 -p leaf --config one.toml", "--config build.jobs=1 --config one.toml"),
            ("--configure=1 --manifest-path", "--manifest-path"),
            ("-p leaf -- --config one.toml", ""),
            ("-m there/Cargo.toml -p leaf", "--manifest-path there/Cargo.toml"),
            ("-rmthere/Cargo.toml -pm x", "--manifest-path there/Cargo.toml"),
            ("-m=there/Cargo.toml --config one.toml", "--manifest-path there/Cargo.toml --config one.toml"),
        ] {
            let args: Vec<_> = args.split(' ').map(OsString::from).collect();
            assert_eq!(about_the_project(&args).join(OsStr::new(" ")), expected, "{args:?}");
        }
    }

    #[test]
    fn a_version_is_one_line() {
        let dir = machine(&[FORGE, OHM]);
        let version = |it: Option<Cargo>| it.unwrap().version.unwrap();
        assert_eq!(version(Cargo::forge(dir.path())), "0.2.3 (aaaabbbbcccc, stable channel)");
        assert_eq!(version(Cargo::ohm(dir.path())), "ohm-1.100.0-18");
    }

    /// Asks an engine whose Cargo is this script.
    fn ask(engine: Cargo, action: Action, script: &str) -> (Outcome, String) {
        let dir = machine(&[("cargo", &format!("#!/bin/sh\n{script}\n"))]);
        let engine =
            Cargo { program: dir.path().join("cargo"), variables: vec![("ONE", "two words".into())], ..engine };
        let question = Question {
            rustc_wrapper: Some("/bin/a wrapper".into()),
            variables: vec![("TWO".into(), "2".into())],
            ..Question::new(dir.path(), action, ["-p", "leaf", "--", "adds"])
        };
        let (answer, said) = kit::ask(&engine, &question);
        let is_known = matches!(answer.outcome, Outcome::Unanswered(_)) && answer.exit_code.is_some();
        assert!(!is_known, "what it cannot tell, stock Cargo may");
        (answer.outcome, said)
    }

    /// Its rustc is the one that is here, and says that it is a nightly.
    fn cranelift() -> Cargo {
        let dir = machine(&[(NIGHTLY, "rustc-codegen-cranelift-preview")]);
        Cargo::cranelift(dir.path()).unwrap().knowing(saying("-nightly ("))
    }

    /// The same, but it says that it is the one of Ohm.
    fn ohm() -> Cargo {
        let dir = machine(&[OHM]);
        Cargo::ohm(dir.path()).unwrap().knowing(saying(" (ohm-1.100.0-18) ("))
    }

    /// The rustc that is here, with this after its number.
    fn saying(more: &'static str) -> Arc<Rustc> {
        Arc::new(move |dir: &Path| Cargo::stock().ask_rustc(dir).map(|it| it.replacen(" (", more, 1)))
    }

    #[test]
    fn a_rust_that_rustup_has_not_chosen_does_not_pass_for_an_engine() {
        let says = |engine: Cargo, version: &'static str| {
            let rustc = Arc::new(move |_: &Path| Ok(format!("rustc {version}\nhost: here\n")));
            engine.knowing(rustc).describe(Path::new("/"))
        };
        assert!(says(ohm(), "1.100.0-dev (0b3807717 2026-12-13) (ohm-1.100.0-18)").is_ok());
        assert!(says(cranelift(), "1.103.0-nightly (7e1da703d 2026-12-22)").is_ok());
        for engine in [ohm(), cranelift()] {
            let why = says(engine, "1.100.1 (0123abcd 2026-11-26) (Homebrew)").unwrap_err();
            assert!(why.contains("another Rust comes before rustup"), "{why}");
        }
        let other = Arc::new(|_: &Path| Ok("rustc 1.100.1 (0123abcd 2026-11-26)\nhost: here\n".into()));
        for script in ["exit 0", "exit 101"] {
            assert!(doubts(ohm().knowing(other.clone()), Action::Check, script).contains("another Rust"), "{script}");
        }
    }

    #[test]
    fn its_variables_and_flags_arrive() {
        let dir = machine(&[FORGE]);
        let forge = Cargo::forge(dir.path()).unwrap();
        let (outcome, said) = ask(forge, Action::Check, "echo \"$ONE $TWO: $*\"");
        let args = format!("--message-format=json --no-host-macros -p leaf --config {NO_BAR} -- adds");
        assert_eq!((outcome, said), (Outcome::Passed, format!("two words 2: check {args}\n")));
    }

    #[test]
    fn only_stock_rust_takes_another_program_in_the_place_of_rustc() {
        let shows = |engine| {
            let (outcome, said) = ask(engine, Action::Build, "echo \"$*\"");
            assert_eq!(outcome, Outcome::Passed, "{said}");
            said.contains("rustc-wrapper='/bin/a wrapper'")
        };
        assert!(shows(Cargo::stock()));
        assert!(!shows(cranelift()));
        assert!(!shows(ohm()));
    }

    /// Why it cannot tell, when its Cargo is this script.
    fn doubts(engine: Cargo, action: Action, script: &str) -> String {
        match ask(engine, action, script).0 {
            Outcome::Unanswered(why) => why,
            other => panic!("{other:?} with {script}"),
        }
    }

    #[test]
    fn what_an_engine_cannot_do_is_not_an_answer() {
        let dir = machine(&[FORGE]);
        let forge = Cargo::forge(dir.path()).unwrap();
        assert!(doubts(forge, Action::Test, "exit 0").contains("not asked to test"));
        let failure = "echo 'error: test failed, to rerun pass `-p leaf --lib`'; exit 101";
        assert!(doubts(cranelift(), Action::Test, failure).contains("needs stock Rust"));
        assert_eq!(ask(Cargo::stock(), Action::Test, failure).0, Outcome::Failed);
        assert_eq!(ask(cranelift(), Action::Test, "exit 0").0, Outcome::Passed);
        // Whoever gets to what is missing crashes, so nobody has got there.
        let trap = "echo 'warning: unsupported x86 llvm intrinsic llvm.foo; replacing with trap'";
        assert_eq!(ask(cranelift(), Action::Test, trap).0, Outcome::Passed);
    }

    #[test]
    fn a_failure_among_tests_that_pass_leaves_the_question_to_stock_rust() {
        let test = |result| Event::Test(Test { program: None, name: Some("one".into()), result, cached: false });
        let (passes, fails) = (test(TestResult::Passed), test(TestResult::Failed));
        let limits = Limits { failures_count: false, ..FEW_LIMITS };
        assert_eq!(limits.doubt(std::slice::from_ref(&passes), || None), None);
        assert!(limits.doubt(&[passes.clone(), fails.clone()], || None).is_some());
        assert_eq!(FEW_LIMITS.doubt(&[passes, fails], || None), None);
    }

    #[test]
    fn a_path_that_cargo_would_read_in_another_way_is_not_told() {
        let told = |path: &str| {
            let mut cargo = Command::new("cargo");
            configure(&mut cargo, "build-dir", Path::new(path));
            cargo.get_args().map(|it| it.to_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(told("/two words"), ["--config", "build.build-dir='/two words'"]);
        assert!(told("/ada's").is_empty() && told("/two\nlines").is_empty());
    }

    /// What Cargo prints when rustc says this about a place, and ends.
    fn refuses(code: &str, place: &str, message: &str) -> String {
        let span = format!(r#"{{"file_name":"{place}","line_start":2,"is_primary":true}}"#);
        let (code, span) = match (code, place) {
            ("", "") => ("null".into(), String::new()),
            ("", _) => ("null".into(), span),
            _ => (format!(r#"{{"code":"{code}"}}"#), span),
        };
        // Between the quotes of a shell.
        let message = message.replace('\'', r"'\''");
        let message = format!(r#"{{"level":"error","code":{code},"message":"{message}","spans":[{span}]}}"#);
        format!("echo '{{\"reason\":\"compiler-message\",\"message\":{message}}}'; exit 101")
    }

    #[test]
    fn what_an_engine_cannot_build_is_not_a_mistake_in_the_program() {
        let (here, downloaded) = ("leaf/src/lib.rs", "/home/ada/.cargo/registry/src/example-1/simd-1.0.0/src/lib.rs");
        for (code, place, message) in [
            ("", "", "linking with `cc` failed: exit status: 1"),
            ("E0554", downloaded, "`#![feature]` may not be used on the stable release channel"),
            ("E0463", here, "cannot find crate for `core`"),
            ("", here, "asm! and global_asm! sym operands are not yet supported"),
            ("", here, "cranelift doesn't support labels in inline assembly."),
            ("", here, "Non int ty types::F64 for variadic call"),
            ("", here, "Unknown SIMD intrinsic simd_relaxed_fma"),
        ] {
            let script = refuses(code, place, message);
            assert!(doubts(cranelift(), Action::Test, &script).ends_with(message));
            assert_eq!(ask(Cargo::stock(), Action::Test, &script).0, Outcome::Failed, "stock Rust always knows");
        }
        let mistake = refuses("E0308", here, "mismatched types");
        assert_eq!(ask(cranelift(), Action::Test, &mistake).0, Outcome::Failed);
        let both = refuses("", "", "linking with `cc` failed: exit status: 1").replace("exit 101", &mistake);
        assert_eq!(ask(cranelift(), Action::Test, &both).0, Outcome::Failed, "one mistake is enough");
    }

    #[test]
    fn a_rust_of_another_age_sees_other_mistakes() {
        let at = |version: &str| {
            let said = format!("rustc {version} (0123abcd 2026-01-01)\nhost: here\nrelease: {version}\n");
            cranelift().knowing(Arc::new(move |_| Ok(said.clone())))
        };
        let lint = refuses("unused_variables", "leaf/src/lib.rs", "unused variable: `a`");
        let missing = refuses("E0599", "leaf/src/lib.rs", "no method named `brand_new` found");
        assert_eq!(ask(cranelift(), Action::Test, &lint).0, Outcome::Failed, "the same Rust");
        assert_eq!(ask(at("1.900.0-nightly"), Action::Test, &missing).0, Outcome::Failed);
        for (version, script) in [("1.900.0-nightly", &lint), ("1.9.0-nightly", &lint), ("1.9.0-nightly", &missing)] {
            assert!(doubts(at(version), Action::Test, script).contains("may not be about the program"));
        }
    }

    #[test]
    fn nobody_hears_that_cargo_does_not_know_what_we_tell_it() {
        let script = format!("echo '{ONE_PLACE}' >&2; echo 'warning: another one' >&2");
        assert_eq!(ask(Cargo::stock(), Action::Test, &script), (Outcome::Passed, "warning: another one\n".into()));
    }

    /// [`ask`] looks whether stock Rust would be asked after that.
    #[test]
    fn an_engine_that_breaks_leaves_the_question_to_stock_rust() {
        let script = "echo 'error: failed to run custom build command for `leaf v0.1.0`'; exit 101";
        assert!(doubts(cranelift(), Action::Test, script).contains("custom build command"));
        assert!(doubts(cranelift(), Action::Test, "kill -9 $$").contains("signal: 9"));
    }
}
