//! Every engine that Cargo can drive, stock Rust included.

mod program;
mod transcript;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::{fs, io, thread};

use chispa_process::Ended;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::{Action, Answer, Description, Engine, Event, Question, TestResult, Unanswered};
pub(crate) use program::Program;
pub use transcript::Target;
pub(crate) use transcript::{Artifact, Built, Heard, Script, Transcript, blame, is_for_cargo, ready};

/// What `rustc -vV` says to whoever is in a directory, or why it says nothing.
pub type Rustc = dyn Fn(&Path) -> Result<String, String> + Send + Sync;

/// An engine that is a Cargo, or that behaves like one.
pub struct Cargo {
    name: &'static str,
    program: PathBuf,
    /// Its own version, when that of Rust does not say it.
    version: Option<String>,
    variables: Vec<(&'static str, OsString)>,
    flags: &'static [&'static str],
    limits: Limits,
    /// Somebody who knows what its rustc says without asking it.
    rustc: Option<Arc<Rustc>>,
    /// Whether another program can take the place of its rustc. Those that have their own ways to reuse what is
    /// compiled would lose them.
    takes_wrapper: bool,
}

/// What an engine cannot be asked, or believed.
struct Limits {
    /// All that it answers.
    actions: &'static [Action],
    /// If any of this is in what it prints, the problem is in the engine and not in the program.
    excuses: &'static [&'static str],
    /// Whether a test that fails means anything.
    failures_count: bool,
}

const NO_LIMITS: Limits = Limits { actions: &Action::ALL, excuses: &[], failures_count: true };

impl Cargo {
    /// Stock Rust, in the version that the project pins. The only one whose answers are final.
    pub fn stock() -> Self {
        Self {
            name: "stock",
            program: "cargo".into(),
            version: None,
            variables: Vec::new(),
            flags: &[],
            limits: NO_LIMITS,
            rustc: None,
            takes_wrapper: true,
        }
    }

    /// The same one, but `rustc` says which version it is.
    pub fn knowing(self, rustc: Arc<Rustc>) -> Self {
        Self { rustc: Some(rustc), ..self }
    }

    /// Where stock Cargo puts what it builds for whoever is in this directory: what somebody asked for, and all that it
    /// needs for that. It is usually the same place. The error is a reason for people.
    pub fn places(dir: &Path) -> Result<[PathBuf; 2], String> {
        let Places { target_directory: target, build_directory: build } = metadata(dir)?;
        Ok([target.clone(), build.unwrap_or(target)])
    }

    /// The packages of the project that somebody in this directory works on. `root` is its worktree, and the paths start
    /// there, as in an answer. The error is a reason for people.
    pub fn packages(root: &Path, dir: &Path) -> Result<Vec<Package>, String> {
        // Cargo shows where things really are, even if it was started through a link.
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        let inside = |it: PathBuf| it.strip_prefix(&root).map(Path::to_owned).unwrap_or(it);
        let Project { packages } = metadata(dir)?;
        let of_project = |it: InProject| Package {
            name: it.name,
            dir: inside(it.manifest_path).parent().map(Path::to_owned).unwrap_or_default(),
            targets: it.targets.into_iter().map(|it| Target { src_path: inside(it.src_path), ..it }).collect(),
        };
        Ok(packages.into_iter().map(of_project).collect())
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
        Some(Self { name: "ohm", version: Some(version), variables, takes_wrapper: false, ..Self::stock() })
    }

    /// [Forge](https://github.com/0xtlt/forge), rustc with another back end.
    ///
    /// Up to 0.2.3 it can generate wrong code on Apple silicon, so it is only asked whether the program
    /// is valid, which stock rustc decides. Procedural macros run while checking: stock rustc compiles
    /// them too.
    fn forge(home: &Path) -> Option<Self> {
        let program = home.join(".forge/bin/forge");
        let text = Command::new(&program).arg("--forge-version").output().ok()?;
        // Foundry has a `forge` too.
        let version = String::from_utf8(text.stdout).ok().filter(|it| it.starts_with("forge v"))?;
        let limits = Limits {
            actions: &[Action::Check],
            excuses: &[
                "forge: cannot run cargo",
                "forge: no Rust toolchain found",
                "forge failed to compile",
                "rustc_codegen_forge",
            ],
            failures_count: true,
        };
        let version = Some(version.trim().to_owned());
        let flags = &["--no-host-macros"];
        Some(Self { name: "forge", program, version, flags, limits, takes_wrapper: false, ..Self::stock() })
    }

    /// rustc with [Cranelift](https://github.com/rust-lang/rustc_codegen_cranelift), in the newest nightly
    /// that has it.
    ///
    /// On Apple silicon a panic does not clean up after itself there, so every test gets a process that
    /// ends when it panics. A test that passes so has passed. One that fails may only have needed the
    /// cleaning, and nothing says which, so failures do not count.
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
        let limits = Limits {
            // Checking does not generate code, so it would gain nothing.
            actions: &[Action::Build, Action::Test],
            excuses: &[
                "unsupported llvm intrinsic",
                "unsupported AArch64 llvm",
                "is not yet supported",
                "supported by Cranelift",
                "rustc_codegen_cranelift",
            ],
            failures_count: false,
        };
        Some(Self { name: "cranelift", variables, limits, takes_wrapper: false, ..Self::stock() })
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

    /// Why what it said is not an answer, if it is not.
    fn doubt(&self, events: &[Event], excuse: Option<String>) -> Option<String> {
        let failed = |it: &Event| matches!(it, Event::Test(it) if it.result == TestResult::Failed);
        if excuse.is_some() {
            return excuse;
        }
        let failure = !self.limits.failures_count && events.iter().any(failed);
        failure.then(|| format!("a test failed, and with {} that may only mean that it needs stock Rust", self.name))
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
        let version = self.version.as_ref().map_or_else(|| rust.clone(), |own| format!("{own}, Rust {rust}"));
        let runs_tests = self.limits.actions.contains(&Action::Test);
        Ok(Description { engine: self.name.into(), version, checks_borrows: true, runs_tests, targets: vec![host] })
    }

    fn answer(&self, question: &Question, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Answer {
        answer_as(self, &question.dir, || {
            if !self.limits.actions.contains(&question.action) {
                return vec![cannot_tell(format!("{} is not asked to {} here", self.name, question.action.name()))];
            }
            let mut excuse = None;
            let prepare = |cargo: &mut Command| {
                cargo.args(self.flags).envs(self.variables.iter().map(|(name, value)| (name, value)));
                if self.takes_wrapper {
                    put_wrapper(cargo, question);
                }
            };
            let (transcript, ended) = run(&self.program, question, prepare, stop, &mut |heard| {
                let (Heard::Line(line) | Heard::Diagnostic(line)) = heard else { return };
                if excuse.is_none() && self.limits.excuses.iter().any(|it| line.contains(it)) {
                    excuse = Some(line.trim().to_owned());
                }
                say(line);
            });
            let mut events = match ended {
                Ok(ended) => transcript.finish(ended.status, ended.cpu_seconds()),
                Err(error) => return vec![cannot_tell(format!("{} did not start: {error}", self.program.display()))],
            };
            // Before the last event, which is the end: nothing counts after it.
            let doubt = self.doubt(&events, excuse).map(cannot_tell);
            if let (Some(_), Some(Event::Done(done))) = (&doubt, events.last_mut()) {
                done.exit_code = None;
            }
            events.splice(events.len() - 1..events.len() - 1, doubt);
            events
        })
    }

    fn takes_wrapper(&self) -> bool {
        self.takes_wrapper
    }
}

/// A package of a project.
#[derive(Debug, Clone)]
pub struct Package {
    /// Its name.
    pub name: String,
    /// Where it is.
    pub dir: PathBuf,
    /// Its library and its programs.
    pub targets: Vec<Target>,
}

/// What we read of what Cargo says about where a project is built.
#[derive(Deserialize)]
struct Places {
    target_directory: PathBuf,
    /// Not every version says it.
    build_directory: Option<PathBuf>,
}

/// The same, about what there is in it.
#[derive(Deserialize)]
struct Project {
    packages: Vec<InProject>,
}

#[derive(Deserialize)]
struct InProject {
    name: String,
    manifest_path: PathBuf,
    targets: Vec<Target>,
}

/// What Cargo says about the project of this directory, without building anything or going to the network.
fn metadata<T: DeserializeOwned>(dir: &Path) -> Result<T, String> {
    let mut cargo = Command::new("cargo");
    cargo.args(["metadata", "--no-deps", "--offline", "--format-version=1"]).current_dir(dir);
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

/// Asks Cargo, in the way that `prepare` leaves it, and reads what it prints until it ends.
pub(crate) fn run(
    program: &Path,
    question: &Question,
    prepare: impl FnOnce(&mut Command),
    stop: &AtomicBool,
    hear: &mut dyn FnMut(Heard),
) -> (Transcript, io::Result<Ended>) {
    let format = if question.color { "json-diagnostic-rendered-ansi" } else { "json" };
    let mut cargo = Command::new(program);
    cargo.current_dir(&question.dir).arg(question.action.name()).arg(format!("--message-format={format}"));
    if let Some(dir) = &question.target_dir {
        cargo.arg("--target-dir").arg(dir);
        // Cargo can keep somewhere else what nobody asked for.
        configure(&mut cargo, "build-dir", dir);
    }
    // Colours would hide the few lines of text that we have to recognise.
    cargo.env("CARGO_TERM_COLOR", "never").envs(question.environment());
    prepare(&mut cargo);
    cargo.args(&question.args);
    // Cargo shows where things really are, even if it was started through a link.
    let mut transcript = Transcript::new(question.root.canonicalize().unwrap_or_else(|_| question.root.clone()));
    let ended = chispa_process::run(cargo, stop, &mut |line| transcript.line(line, hear));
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
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::Outcome;

    /// A machine with these files, by their path and what is in them.
    fn machine(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        dir
    }

    const OHM: (&str, &str) = ("toolchains/ohm/.ohm-version", "ohm-1.100.0-18\n");
    const FORGE: (&str, &str) = (".forge/bin/forge", "#!/bin/sh\necho 'forge v0.2.3 (aaaabbbbcccc, stable channel)'\n");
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

    /// Asks an engine whose Cargo is this script.
    fn ask(engine: Cargo, action: Action, script: &str) -> (Outcome, String) {
        let dir = machine(&[("cargo", &format!("#!/bin/sh\n{script}\n"))]);
        let engine =
            Cargo { program: dir.path().join("cargo"), variables: vec![("ONE", "two words".into())], ..engine };
        let question = Question {
            root: dir.path().into(),
            dir: dir.path().into(),
            action,
            args: vec!["-p".into(), "leaf".into()],
            target_dir: None,
            again: false,
            doubtful: Vec::new(),
            color: false,
            rustc_wrapper: Some("/bin/a wrapper".into()),
            temporary: None,
            variables: vec![("TWO".into(), "2".into())],
            around: None,
        };
        let mut said = String::new();
        let answer = engine.answer(&question, &AtomicBool::new(false), &mut |line| said += &format!("{line}\n"));
        let is_known = matches!(answer.outcome, Outcome::Unanswered(_)) && answer.exit_code.is_some();
        assert!(!is_known, "what it cannot tell, stock Cargo may");
        (answer.outcome, said)
    }

    fn cranelift() -> Cargo {
        let dir = machine(&[(NIGHTLY, "rustc-codegen-cranelift-preview")]);
        Cargo::cranelift(dir.path()).unwrap()
    }

    #[test]
    fn its_variables_and_flags_arrive() {
        let dir = machine(&[FORGE]);
        let forge = Cargo::forge(dir.path()).unwrap();
        let (outcome, said) = ask(forge, Action::Check, "echo \"$ONE $TWO: $*\"");
        assert_eq!(
            (outcome, said.as_str()),
            (Outcome::Passed, "two words 2: check --message-format=json --no-host-macros -p leaf\n")
        );
    }

    #[test]
    fn only_stock_rust_takes_another_program_in_the_place_of_rustc() {
        let shows = |engine| ask(engine, Action::Build, "echo \"$*\"").1.contains("rustc-wrapper='/bin/a wrapper'");
        assert!(shows(Cargo::stock()));
        assert!(!shows(cranelift()));
        let ohm = machine(&[OHM]);
        assert!(!shows(Cargo::ohm(ohm.path()).unwrap()));
    }

    #[test]
    fn what_an_engine_cannot_do_is_not_an_answer() {
        let why = |engine, action, script| match ask(engine, action, script).0 {
            Outcome::Unanswered(why) => why,
            other => panic!("{other:?}"),
        };
        let dir = machine(&[FORGE]);
        let forge = Cargo::forge(dir.path()).unwrap();
        assert!(why(forge, Action::Test, "exit 0").contains("not asked to test"));
        let trap = "echo 'warning: unsupported llvm intrinsic llvm.foo; replacing with trap'";
        assert!(why(cranelift(), Action::Build, trap).contains("llvm.foo"));
        let failure = "echo 'error: test failed, to rerun pass `-p leaf --lib`'; exit 101";
        assert!(why(cranelift(), Action::Test, failure).contains("needs stock Rust"));
        assert_eq!(ask(Cargo::stock(), Action::Test, failure).0, Outcome::Failed);
        assert_eq!(ask(cranelift(), Action::Test, "exit 0").0, Outcome::Passed);
    }
}
