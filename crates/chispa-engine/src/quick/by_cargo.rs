//! Stock Cargo builds, and only says how it would start the tests.
//!
//! Cargo lets us choose who starts test programs and who tests the documentation. We name a [`helper`] for
//! both, which only says what it was asked to start. So it is Cargo that says which programs there
//! are, with which arguments, in which directory and with which variables, and we guess nothing. If it runs some of
//! them without us, we [cannot answer](unseen) for the others alone.
//!
//! Whoever wants to do the same [again](super::again) without Cargo gets all that it [did](Did). If the program that
//! Cargo runs in the place of rustc is a [`helper`] too, that includes how it had each thing compiled.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::atomic::AtomicBool;
use std::{env, fs, io};

use serde::{Deserialize, Serialize};
use tempfile::TempDir;
use toml::{Table, Value};

use super::build::{Build, Ready, Start};
use super::files::Still;
use super::launch::{COMPILE, Launch, TESTS};
use super::reason::Reason;
use super::recipe::Recipe;
use crate::cargo::{self, Artifact, Heard, Script, Target, Transcript};
use crate::{Event, Question, options};

/// Only when it is set does the helper do anything.
const HELPS: &str = "CHISPA_HELPS";
/// The `rustdoc` that the person has chosen, if they have.
const RUSTDOC: &str = "CHISPA_RUSTDOC";
/// They lead to who was sharing out the processors at that moment.
const SHARES: [&str; 3] = ["CARGO_MAKEFLAGS", "MAKEFLAGS", "MFLAGS"];

/// What Cargo did for a question.
#[derive(Default)]
pub(super) struct Did {
    /// All that it needed, also what was there already, with how each file was at that moment. Until Cargo ends nobody
    /// else builds there.
    pub artifacts: Vec<(Artifact, Still)>,
    /// The same for the build scripts, with the file where Cargo keeps what they said.
    pub scripts: Vec<(Script, Still)>,
    /// How it had things compiled. Those that were there already are not here.
    pub compiles: Vec<Launch>,
    /// Why nobody can do the same without it, if it has run some tests by itself.
    pub unseen: Option<Reason>,
    pub words: Words,
}

/// How the line starts with which every test program ends, unless it has a harness of its own. Those that go through us
/// have not run yet.
const RESULT: &str = "test result: ";

/// How the last thing starts that Cargo says of a build.
pub(super) const FINISHED: &str = "    Finished ";

/// What Cargo says by itself, and says again when there is nothing to do.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Words {
    /// Before the first thing that the compiler thinks of the program.
    pub before: Vec<String>,
    pub after: Vec<String>,
    /// Once everything is built. Nothing if Cargo does not say what it is doing.
    pub end: Vec<String>,
    #[serde(skip)]
    is_after: bool,
    /// Whether the last line was one of these, so the next one may be a part of it.
    #[serde(skip)]
    is_open: bool,
}

/// Builds what a question needs. `helper` is a program that calls [`helper`] before anything else.
pub(super) fn build(
    helper: &Path,
    question: &Question,
    stop: &AtomicBool,
    hear: &mut dyn FnMut(Heard),
) -> io::Result<(Build, Did)> {
    if let Some(why) = somebody_elses_runner(question) {
        return Ok((Build::Over(vec![cargo::cannot_tell(why)]), Did::default()));
    }
    let places = Places::new(helper)?;
    let (mut titles, mut launches, mut did) = (Vec::new(), Vec::new(), Did::default());
    let mut has_result = false;
    let prepare = |cargo: &mut Command| {
        places.take(cargo);
        cargo::put_wrapper(cargo, question);
    };
    let (transcript, ended) = cargo::run(Path::new("cargo"), question, prepare, stop, &mut |heard| match heard {
        // Nothing has run yet for whoever asks, so it is too early to say so.
        Heard::Line(line) if is_title(line) => titles.push(line.to_owned()),
        Heard::Line(line) => {
            if let Some(launch) = Launch::said(line, TESTS) {
                launches.push(launch);
            } else if let Some(launch) = Launch::said(line, COMPILE) {
                // If it is lost, only Cargo can do it the next time.
                did.compiles.extend(launch.ok().map(|it| places.compile_without_us(it)));
            } else {
                has_result |= line.starts_with(RESULT);
                did.words.hear(line);
                hear(heard);
            }
        }
        Heard::Diagnostic(_) => {
            did.words.is_after = true;
            hear(heard);
        }
        Heard::Built(_) | Heard::Programs(_) | Heard::Order(_) | Heard::Nothing => hear(heard),
        Heard::Artifact(it) => did.artifacts.push((it.clone(), Still::built(it.filenames.iter().cloned()))),
        Heard::Script(it) => did.scripts.push((it.clone(), Still::built([it.out_dir.with_file_name("run/stdout")]))),
    });
    let ended = ended?;
    let launches = launches.into_iter().collect::<io::Result<Vec<_>>>()?;
    // If somebody has stopped it, it had not got to all of them, and that means nothing.
    did.unseen = ended.status.code().and_then(|_| unseen(&launches, &transcript, has_result));
    if let Some(reason) = &did.unseen {
        return Ok((Build::Over(vec![cargo::cannot_tell(reason.to_string())]), did));
    }
    if launches.is_empty() || !ended.status.success() || transcript.is_denied() {
        let mut events = transcript.finish(ended.status, ended.cpu_seconds());
        // Those that the helper only named look as if they had passed.
        events.retain(|it| launches.is_empty() || !matches!(it, Event::Test(_)));
        return Ok((Build::Over(events), did));
    }
    let launches = launches.into_iter().map(|it| places.tests_without_us(it, &question.variables)).collect();
    let (warnings, cpu_seconds) = (transcript.warnings(), ended.cpu_seconds());
    let starts = starts(launches, titles, &transcript, &did.artifacts);
    Ok((Build::Ready(Ready { starts, warnings, cpu_seconds }), did))
}

impl Words {
    fn hear(&mut self, line: &str) {
        // Such as `11 | leaf.path = "../leaf"`, or `...` for what is not shown.
        let is_more = |it: char| it == ' ' || it == '.' || it.is_ascii_digit();
        let is_more = line.starts_with(is_more) || line.starts_with("note: ") || line.starts_with("help: ");
        let goes_on = self.is_open && is_more && !is_status(line);
        let is_end = line.starts_with(FINISHED) || !self.end.is_empty();
        self.is_open = goes_on || line.starts_with("warning: ") || line.starts_with(FINISHED);
        if self.is_open {
            let lines = match self.is_after {
                _ if is_end => &mut self.end,
                true => &mut self.after,
                false => &mut self.before,
            };
            lines.push(line.into());
        }
    }

    /// Whether Cargo does not say what it is doing.
    pub fn is_quiet(&self) -> bool {
        self.end.is_empty()
    }

    /// Leaves out what somebody else is going to say.
    pub fn forget<'a>(&mut self, others: impl Iterator<Item = &'a String>) {
        let others: HashSet<_> = others.collect();
        let all = [&mut self.before, &mut self.after, &mut self.end];
        all.into_iter().for_each(|it| it.retain(|it| !others.contains(it)));
    }
}

/// The tests that Cargo has run without us, if it has left us others. For another target it has another runner, or
/// none, and somebody can choose one where we do not look, as in a `cargo` of their own. `has_result` is whether some
/// tests have already said how they went.
fn unseen(launches: &[Launch], transcript: &Transcript, has_result: bool) -> Option<Reason> {
    if launches.is_empty() {
        // Then its answer is whole.
        return None;
    }
    let seen: HashSet<_> = launches.iter().map(|it| it.program.as_path()).collect();
    let others = transcript.programs().filter(|(program, _)| !seen.contains(program));
    let sources = others.map(|(_, target)| target.src_path.display().to_string());
    // The documentation has no program of its own.
    sources.min().or_else(|| has_result.then(|| "the documentation".into())).map(Reason::Unseen)
}

/// The launches with how to call them. A launch has no title if whoever asked wants to read little.
fn starts(
    launches: Vec<Launch>,
    titles: Vec<String>,
    transcript: &Transcript,
    artifacts: &[(Artifact, Still)],
) -> Vec<Start> {
    let mut titles = Some(titles).filter(|it| it.len() == launches.len()).unwrap_or_default().into_iter();
    let start = |launch: Launch| {
        let target = transcript.target_of(&launch.program);
        let name = target.map_or_else(|| doc_tests(&launch), |it| it.src_path.display().to_string());
        let title = titles.next().unwrap_or_else(|| format!("     Running {name}"));
        let (rerun, untold) = (rerun(&launch, target), untold(&launch, artifacts));
        Start { launch, name, title, rerun, untold }
    };
    launches.into_iter().map(start).collect()
}

/// The programs of its package that a test can run and that its variables do not name. Before 1.94 Cargo only says to
/// whoever compiles the test where they are, and does not make it again when one of them is another one.
fn untold(launch: &Launch, artifacts: &[(Artifact, Still)]) -> Vec<PathBuf> {
    let of_kind = |it: &Artifact, kinds: &[&str]| it.target.kind.iter().any(|it| kinds.contains(&it.as_str()));
    let all = || artifacts.iter().map(|it| &it.0);
    let is_test = |it: &&Artifact| of_kind(it, &["test", "bench"]) && it.filenames.contains(&launch.program);
    let Some(test) = all().find(is_test) else { return Vec::new() };
    let is_theirs = |it: &&Artifact| it.package_id == test.package_id && of_kind(it, &["bin"]) && !it.profile.test;
    let is_told = |it: &Path| launch.programs().any(|told| Path::new(told.1) == it);
    all().filter(is_theirs).flat_map(|it| &it.filenames).filter(|it| !is_told(it)).cloned().collect()
}

/// The programs that Cargo starts in the place of others. They are gone when this is.
struct Places {
    _dir: TempDir,
    /// In the place of whatever starts a test program.
    runner: PathBuf,
    /// In the place of whatever tests the documentation.
    rustdoc: PathBuf,
    /// The one that the person has chosen, if they have.
    their_rustdoc: Option<OsString>,
}

impl Places {
    fn new(helper: &Path) -> io::Result<Self> {
        let dir = tempfile::Builder::new().prefix("chispa-quick-").tempdir()?;
        let [runner, rustdoc] = ["runner", "rustdoc"].map(|it| dir.path().join(it));
        if runner.as_os_str().as_bytes().iter().any(u8::is_ascii_whitespace) {
            return Err(io::Error::other("the temporary directory has a space in its name, and Cargo would split it"));
        }
        symlink(helper, &runner)?;
        symlink(helper, &rustdoc)?;
        Ok(Self { _dir: dir, runner, rustdoc, their_rustdoc: env::var_os("RUSTDOC") })
    }

    fn take(&self, cargo: &mut Command) {
        cargo.envs(runner_variables().map(|it| (it, &self.runner)));
        cargo.env("RUSTDOC", &self.rustdoc).env(HELPS, "1");
        cargo.envs(self.their_rustdoc.iter().map(|it| (RUSTDOC, it)));
    }

    /// How it would start if we had not asked.
    fn without_us(&self, mut launch: Launch) -> Launch {
        launch.variables.retain(|name, _| {
            let is_ours = name == HELPS || name == RUSTDOC || name == "RUSTDOC";
            !is_ours && !runner_variables().any(|it| *name == *it)
        });
        launch.variables.extend(self.their_rustdoc.iter().map(|it| ("RUSTDOC".into(), it.clone())));
        launch
    }

    /// The same, for somebody who does it later.
    fn compile_without_us(&self, launch: Launch) -> Launch {
        let mut launch = self.without_us(launch);
        launch.variables.retain(|name, _| !SHARES.iter().any(|it| name == *it));
        launch
    }

    /// The same, for tests, which do not see `ours` either.
    fn tests_without_us(&self, launch: Launch, ours: &[(OsString, OsString)]) -> Launch {
        let mut launch = self.without_us(launch);
        launch.variables.retain(|name, value| !ours.iter().any(|it| it.0 == *name && it.1 == *value));
        let is_us = |it: &[OsString]| it[0] == "--test-runtool" && it[1] == self.runner.as_os_str();
        if let Some(at) = launch.args.windows(2).position(is_us) {
            launch.args.drain(at..at + 2);
        }
        launch
    }
}

/// The other half of [`build`]. Whoever makes a program that can be its helper calls this before anything
/// else. If Cargo started us to run a test, it says which one and ends the process. If Cargo started us in the place of
/// rustc, it says how, and whoever called goes on. If not, it does nothing.
pub fn helper() {
    let mut args = env::args_os();
    let (Some(_), Some(me)) = (env::var_os(HELPS), args.next().map(PathBuf::from)) else { return };
    // What Cargo runs can start another Cargo, and whoever reads that one does not expect to hear from us.
    let is_asked = chispa_process::is_started_by_leader();
    let (program, args) = match me.file_name().and_then(OsStr::to_str) {
        Some("runner") => (args.next().unwrap_or_default(), args.collect::<Vec<_>>()),
        Some("rustdoc") => {
            (env::var_os(RUSTDOC).unwrap_or_else(|| usual_rustdoc(|it| env::var_os(it))), args.collect())
        }
        _ if is_asked => return tell_compile(me, args.collect()),
        _ => return,
    };
    let is_test = me.ends_with("runner") || args.iter().any(|it| it == "--test");
    let launch = Launch::here(program.into(), args);
    let done = launch.and_then(|launch| {
        // If it cannot be said, it runs now, and Cargo tells how it went.
        if is_asked && is_test && launch.say(TESTS).is_ok() { Ok(()) } else { Err(launch.command().exec()) }
    });
    if let Err(error) = &done {
        eprintln!("error: {}: {error}", me.display());
    }
    process::exit(if done.is_ok() { 0 } else { 127 });
}

/// Says how Cargo wants to have something compiled.
fn tell_compile(me: PathBuf, args: Vec<OsString>) {
    let Ok(mut launch) = Launch::here(me, args) else { return };
    let name = launch.after("--crate-name").next();
    // It also asks rustc who it is, and about what it can do.
    let is_compile = name.is_some() && name == launch.variable("CARGO_CRATE_NAME");
    // Nobody edits what is downloaded, but it can be made with something that people do edit. And if one is made with
    // nothing, as most build scripts, that is worth knowing too.
    if is_compile {
        Recipe::date(&mut launch);
        // If nobody hears it, only Cargo can do it the next time.
        _ = launch.say(COMPILE);
    }
}

/// The `rustdoc` that Cargo would start. If rustup is who has that name in the `PATH`, that is the one of the
/// toolchain: rustup would find the same one, and take its time each time.
fn usual_rustdoc(variable: impl Fn(&str) -> Option<OsString>) -> OsString {
    const NAME: &str = "rustdoc";
    let path = variable("PATH").unwrap_or_default();
    let first = env::split_paths(&path).map(|it| it.join(NAME)).find(|it| it.is_file());
    first.and_then(|it| chispa_toolchain::rustup::behind(&it, variable)).map_or_else(|| NAME.into(), PathBuf::into)
}

/// Whether it says what Cargo is doing: `   Compiling leaf v0.1.0`.
fn is_status(line: &str) -> bool {
    let is_verb = |it: &str| it.trim_start().starts_with(char::is_uppercase);
    line.split_at_checked(12).is_some_and(|(verb, rest)| is_verb(verb) && rest.starts_with(' '))
}

fn doc_tests(launch: &Launch) -> String {
    let name = launch.after("--crate-name").next().unwrap_or(launch.program.as_os_str());
    format!("doc-tests {}", name.to_string_lossy())
}

/// The same words that Cargo says when a test fails. It leaves out the package if there is only one, and there it
/// changes nothing.
fn rerun(launch: &Launch, target: Option<&Target>) -> String {
    let package = launch.variable("CARGO_PKG_NAME").map(|it| format!("-p {} ", it.display())).unwrap_or_default();
    // What has no program of its own is documentation.
    let only = target.map_or_else(|| Some(vec!["--doc".into()]), Target::options).unwrap_or_default();
    format!("{package}{}", only.join(" "))
}

fn is_title(line: &str) -> bool {
    line.starts_with("     Running ") || line.starts_with("   Doc-tests ")
}

/// The variables that name who starts the programs built for this machine.
fn runner_variables() -> impl Iterator<Item = String> {
    let systems: &[&str] =
        if cfg!(target_os = "macos") { &["APPLE_DARWIN"] } else { &["UNKNOWN_LINUX_GNU", "UNKNOWN_LINUX_MUSL"] };
    systems.iter().map(|it| format!("CARGO_TARGET_{}_{it}_RUNNER", env::consts::ARCH.to_uppercase()))
}

/// Whether the question, the project or the person has already chosen who starts the tests. We would be in the middle.
fn somebody_elses_runner(question: &Question) -> Option<String> {
    if let Some(name) = runner_variables().find(|it| env::var_os(it).is_some()) {
        return Some(format!("{name} already says who starts the tests"));
    }
    // Each one is a file, or what a line of a file says. An old Cargo would do what we say and not what this says.
    let text = |it: &OsStr| fs::read_to_string(question.dir.join(it)).unwrap_or_else(|_| it.to_string_lossy().into());
    let words = options::of_cargo(&question.args);
    let mut given = words.iter().filter(|it| it.has("--config")).filter_map(|it| it.value);
    let here = given.any(|it| chooses(&text(it))).then(|| "`--config`".to_owned());
    let near = question.dir.ancestors().map(|it| it.join(".cargo"));
    let mut files = near.chain(cargo::home()).flat_map(|it| [it.join("config.toml"), it.join("config")]);
    let is_one = |it: &PathBuf| it.is_file() && fs::read_to_string(it).is_ok_and(|text| chooses(&text));
    let who = here.or_else(|| files.find(is_one).map(|it| it.display().to_string()))?;
    Some(format!("{who} already says who starts the tests, or includes what may say it"))
}

/// Whether a file that configures Cargo says who starts the tests on this machine, or who tests the documentation. What
/// it includes may say it too, and we do not follow that.
fn chooses(text: &str) -> bool {
    // If it is not valid, Cargo will say so.
    let Ok(file) = text.parse::<Table>() else { return false };
    let mut targets = file.get("target").and_then(Value::as_table).into_iter().flatten();
    file.contains_key("include")
        || file.get("build").is_some_and(|it| it.get("rustdoc").is_some())
        || targets.any(|(name, it)| it.get("runner").is_some() && may_be_here(name))
}

/// Whether what Cargo calls a target can be this machine: its name, or a `cfg(…)`. Many projects have one for the web.
fn may_be_here(target: &str) -> bool {
    let Some(cfg) = target.strip_prefix("cfg(") else {
        let variable = format!("CARGO_TARGET_{}_RUNNER", target.to_uppercase().replace(['-', '.'], "_"));
        return runner_variables().any(|it| it == variable);
    };
    // Every part of an `all` has to be true, so one about another machine is enough. The others we do not understand.
    let is_all = !cfg.contains("not(") && !cfg.contains("any(");
    !(is_all && cfg.split([',', '(', ')']).any(is_elsewhere))
}

/// Whether a part of a `cfg(…)` is about another machine.
fn is_elsewhere(part: &str) -> bool {
    let (name, value) = part.split_once('=').unwrap_or((part, ""));
    let here = match name.trim() {
        "windows" => return true,
        "target_arch" => env::consts::ARCH,
        "target_os" => env::consts::OS,
        "target_family" => env::consts::FAMILY,
        _ => return false,
    };
    value.trim().trim_matches('"') != here
}

#[cfg(test)]
mod tests {
    use super::super::part::testing::Place;
    use super::*;

    #[test]
    fn a_test_can_run_the_programs_of_its_package_although_nobody_says_so() {
        let place = Place::new();
        let one = |kind, is_test, file| place.artifact(kind, "it", is_test, &[file]);
        let all = [
            one("bin", false, "app"),
            one("bin", false, "tool"),
            one("bin", true, "app-1"),
            one("example", false, "example"),
            one("test", true, "cli-1"),
            Artifact { package_id: "another".into(), ..one("bin", false, "another") },
        ];
        let all = all.map(|it| (it, Still::default()));
        let untold = |program: &str, told: &[&str]| {
            let told = told.iter().map(|it| (format!("CARGO_BIN_EXE_{it}").into(), place.path(it).into()));
            let (program, variables) = (place.path(program), told.collect());
            untold(&Launch { program, args: Vec::new(), dir: "/".into(), variables }, &all)
        };
        assert_eq!(untold("cli-1", &[]), ["app", "tool"].map(|it| place.path(it)));
        assert_eq!(untold("cli-1", &["app"]), [place.path("tool")]);
        assert_eq!(untold("cli-1", &["app", "tool"]), [""; 0].map(PathBuf::from));
        assert_eq!(untold("app-1", &[]), [""; 0].map(PathBuf::from), "Cargo tells it nothing, whoever compiles it");
    }

    #[test]
    fn nobody_asks_rustup_twice() {
        let dir = tempfile::tempdir().unwrap();
        let toolchain = dir.path().join("rustup/toolchains/mine/bin/rustdoc");
        for (file, text) in [
            (dir.path().join("cargo/rustup"), "rustup"),
            (dir.path().join("other/rustdoc"), "another rustdoc"),
            (toolchain.clone(), "the real one"),
        ] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        symlink("rustup", dir.path().join("cargo/rustdoc")).unwrap();
        let usual = |folders: &[&str], toolchain: Option<&str>| {
            usual_rustdoc(|it| match it {
                "PATH" => env::join_paths(folders.iter().map(|it| dir.path().join(it))).ok(),
                "RUSTUP_HOME" => Some(dir.path().join("rustup").into()),
                "RUSTUP_TOOLCHAIN" => toolchain.map(Into::into),
                _ => None,
            })
        };
        assert_eq!(usual(&["none", "cargo", "other"], Some("mine")), toolchain);
        for (folders, toolchain) in [
            (&["other", "cargo"][..], Some("mine")),
            (&["other"], Some("mine")),
            (&["cargo"], None),
            (&["cargo"], Some("missing")),
            (&["none"], Some("mine")),
        ] {
            assert_eq!(usual(folders, toolchain), "rustdoc", "{folders:?} {toolchain:?}");
        }
    }

    #[test]
    fn only_a_runner_for_this_machine_is_in_our_way() {
        let system = if cfg!(target_os = "macos") { "apple-darwin" } else { "unknown-linux-gnu" };
        let here = format!("{}-{system}", env::consts::ARCH);
        let is_in_the_way = |target: &str| chooses(&format!("[target.{target}]\nrunner = \"run\"\n"));
        for target in [&here, "'cfg(unix)'", "'cfg(all())'", "'cfg(any(windows, unix))'"] {
            assert!(is_in_the_way(target), "{target}");
        }
        assert!(is_in_the_way("'cfg(not(target_arch = \"wasm32\"))'"));
        let exactly = format!("'cfg(all(target_os = \"{}\", target_arch=\"{}\"))'", env::consts::OS, env::consts::ARCH);
        assert!(is_in_the_way(&exactly), "{exactly}");
        for target in ["wasm32-unknown-unknown", "'cfg(target_arch = \"wasm32\")'", "'cfg(windows)'"] {
            assert!(!is_in_the_way(target), "{target}");
        }
        assert!(!is_in_the_way("'cfg(all(target_arch = \"wasm32\", target_os = \"unknown\"))'"));
        assert!(chooses("[build]\nrustdoc = \"mine\"\n") && chooses("include = [\"other.toml\"]\n"));
        assert!(!chooses("# Not a runner.\n[alias]\nrunner = \"run\"\n"));
    }
}
