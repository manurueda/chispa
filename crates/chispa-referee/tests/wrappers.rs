//! The referee with real Cargo: what is right has to pass, and every flaw has to be found.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use chispa_referee::{
    Bytes, Change, Entry, Errand, Found, History, Knob, Lab, Layout, Moment, Project, Rivals, Specimen, Step, System,
    Verdict, hunt, place, sequence,
};

/// Each hunt keeps two processors busy, and there may be other people working.
fn with_a_permit<T>(work: impl FnOnce() -> T) -> T {
    static FREE: Mutex<usize> = Mutex::new(3);
    static SOMEBODY_ENDED: Condvar = Condvar::new();
    struct Permit;
    impl Drop for Permit {
        fn drop(&mut self) {
            *FREE.lock().unwrap_or_else(PoisonError::into_inner) += 1;
            SOMEBODY_ENDED.notify_one();
        }
    }
    let free = FREE.lock().unwrap_or_else(PoisonError::into_inner);
    *SOMEBODY_ENDED.wait_while(free, |free| *free == 0).unwrap_or_else(PoisonError::into_inner) -= 1;
    let _permit = Permit;
    work()
}

/// `cargo_home` is where the downloads are, if the project does not bring them.
fn hunted_in<P: Project>(
    project: &P,
    layout: Layout,
    cargo_home: Option<&Path>,
    system: &System,
    steps: &[Step<P::Edit>],
    every: usize,
) -> Verdict<P::Edit> {
    with_a_permit(|| {
        // Each test has a place of its own, and it is always the same one.
        let root = place(&format!("chispa-referee-{}", thread::current().name().unwrap_or("test"))).unwrap();
        let lab = Lab::new(root.path(), cargo_home, Duration::from_secs(300)).unwrap().with_layout(layout).unwrap();
        let rivals = Rivals { stock: &System::stock_for(system), system };
        hunt(project, &lab, rivals, steps, every, &mut |_| {}).unwrap()
    })
}

fn hunted(system: &System, steps: &[Step<Change>], every: usize) -> Verdict<Change> {
    hunted_in(&Specimen::default(), Layout::Plain, None, system, steps, every)
}

/// The cache of the fixture, with one flaw or with none.
fn cache(flaw: Option<&str>) -> System {
    let mut system = System::wrapper(Path::new(env!("CARGO_BIN_EXE_broken-wrapper")));
    let more = [("STORE", "{store}"), ("FLAW", flaw.unwrap_or_default())];
    system.env.extend(more.map(|(name, value)| (name.into(), value.into())).into_iter().collect::<BTreeMap<_, _>>());
    system
}

fn set(knob: Knob, value: u32) -> Change {
    Change::one(knob, value)
}

fn during(knob: Knob) -> Step<Change> {
    Step::DuringBuild { edit: set(knob, 1), then: set(knob, 2), after_ms: 30_000 }
}

#[test]
fn stock_cargo_is_right() {
    let steps = [during(Knob::Inlined), Step::Switch, Step::Together(set(Knob::Shadow, 1))];
    let verdict = hunted(&System::stock(), &steps, 1);
    assert_eq!(verdict.found, None);
    // Both worktrees count when they build at the same time.
    assert_eq!((verdict.bytes, verdict.judged, verdict.doubts.len()), (Bytes::Nobody, 5, 0));
}

#[test]
fn a_right_cache_is_right_to_the_last_byte() {
    let steps = [
        Step::Edit(set(Knob::Generic, 1)),
        Step::Disguised(set(Knob::Literal, 1)),
        Step::Edit(set(Knob::Variable, 1)),
        during(Knob::Inlined),
        Step::Edit(set(Knob::OptionalFile, 1)),
        Step::Together(set(Knob::Macro, 1)),
        Step::Damage(0),
        Step::Move,
    ];
    let verdict = hunted(&cache(None), &steps, 2);
    assert_eq!(verdict.found, None);
    assert_eq!((verdict.bytes, verdict.judged, verdict.doubts.len()), (Bytes::Stock, 6, 0));
    assert!(verdict.kept > 0);
}

/// Some of what only happens in one layout, or in all of them in another way.
fn assert_stock_is_right_in(layout: Layout) {
    let specimen = Specimen { layout, ..Specimen::default() };
    let errand = |errand, at_once| Step::Errand { edit: set(Knob::Outside, 1), errand, at_once };
    let steps = [
        errand(Errand::Check, true),
        Step::Switch,
        errand(Errand::Profile, false),
        Step::Edit(set(Knob::FoundAbove, 1)),
        Step::Move,
        Step::Abandoned { edit: set(Knob::Inlined, 1), then: set(Knob::SharedText, 1) },
        Step::Switch,
        Step::Move,
        Step::Gone(set(Knob::Native, 1)),
        Step::Edit(set(Knob::CFlags, 1)),
        Step::Cleared { edit: set(Knob::Assembled, 1), when: Moment::Ms(100) },
    ];
    let verdict = hunted_in(&specimen, layout, None, &System::stock(), &steps, 1);
    // Two of them are errands, and those count too.
    assert_eq!((verdict.found, verdict.judged, verdict.doubts), (None, 14, vec![]));
}

macro_rules! layouts {
    ($($name:ident: $layout:ident;)*) => {$(
        #[test]
        #[ignore = "takes minutes"]
        fn $name() {
            assert_stock_is_right_in(Layout::$layout);
        }
    )*};
}

layouts! {
    stock_cargo_is_right_in_two_copies: Plain;
    stock_cargo_is_right_in_a_worktree_inside_another: Nested;
    stock_cargo_is_right_with_its_target_directory_somewhere_else: Far;
    stock_cargo_is_right_through_a_link: Linked;
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "mounts a disk image, and takes minutes"]
fn stock_cargo_is_right_on_an_old_disk() {
    assert_stock_is_right_in(Layout::OldDisk);
}

/// Finds the flaw with these steps, of which only the last one has to do with it.
#[track_caller]
fn assert_found(flaw: &str, steps: &[Step<Change>], what: &str) {
    let found = hunted(&cache(Some(flaw)), steps, 1).found.unwrap_or_else(|| panic!("{flaw} was not found"));
    assert!(found.stock_is_right && found.again > 0, "{found:?}");
    assert_blames(&found, &steps[steps.len() - 1..], what);
}

#[track_caller]
fn assert_blames(found: &Found<Change>, steps: &[Step<Change>], what: &str) {
    assert_eq!(found.steps, steps);
    assert!(found.differences.iter().any(|difference| difference.what == what), "{:?}", found.differences);
}

#[test]
fn a_cache_that_ignores_dep_info_is_found() {
    let steps = [Step::Edit(set(Knob::Fields, 1)), Step::Edit(set(Knob::Generic, 1))];
    assert_found("ignores-dep-info", &steps, "app prints generic");
}

#[test]
fn a_cache_that_ignores_the_environment_is_found() {
    assert_found("ignores-environment", &[Step::Edit(set(Knob::Variable, 1))], "app prints variable");
}

#[test]
fn a_cache_that_believes_in_names_and_times_is_found() {
    assert_found("names-and-times", &[Step::Disguised(set(Knob::Literal, 1))], "app prints literal");
}

/// It keeps what comes out under the name of an edit that the compiler has not seen. For that nobody may notice that the
/// compiler waited for the edit, because of a compile that writes files nothing is kept.
#[test]
fn a_cache_that_looks_too_late_is_found() {
    assert_found("looks-too-late", &[during(Knob::Inlined)], "app prints inlined");
}

/// The library is as long and as old as the last one, and nothing next to it says that it is another one.
#[test]
fn a_cache_that_believes_in_the_time_of_a_library_in_c_is_found() {
    assert_found("old-libraries", &[Step::Edit(set(Knob::Native, 1))], "app prints native");
}

#[test]
fn a_cache_that_ignores_absent_files_is_found() {
    assert_found("ignores-absent-files", &[Step::Edit(set(Knob::OptionalFile, 1))], "app prints optional-file");
}

#[test]
fn a_cache_that_ignores_what_is_above_a_package_is_found() {
    assert_found("ignores-what-is-above", &[Step::Edit(set(Knob::SharedText, 1))], "app prints shared-text");
}

#[test]
fn a_cache_that_goes_on_when_cargo_is_dead_is_found() {
    let abandoned = Step::Abandoned { edit: set(Knob::Inlined, 1), then: set(Knob::Inlined, 2) };
    assert_found("goes-on-alone", &[abandoned], "app prints inlined");
}

#[test]
fn a_cache_that_forgets_what_the_compiler_said_is_found() {
    let what = "warning[dropping_references] at outside/src/lib.rs:15: calls to `std::mem::drop` with a reference \
                instead of an owned value does nothing";
    assert_found("forgets-what-was-said", &[Step::Clean], what);
}

#[test]
fn a_cache_whose_files_look_old_to_cargo_is_found() {
    assert_found("keeps-old-times", &[Step::Clean], "the same command once more");
}

/// Steps from a seed, without what cannot be done here: only macOS lets us fill a disk of our own.
fn steps_from<P: Project>(project: &P, seed: u64, length: usize, without: &[&str]) -> Vec<Step<P::Edit>> {
    let impossible = if cfg!(target_os = "macos") { None } else { Some("full-disk") };
    let without: Vec<_> = without.iter().copied().chain(impossible).map(String::from).collect();
    sequence(project, seed, length, &without)
}

/// The kinds of the steps that are left of a long sequence from a seed.
fn found_from(flaw: &str, seed: u64, without: &[&str]) -> Vec<&'static str> {
    let steps = steps_from(&Specimen::default(), seed, 60, without);
    let found = hunted(&cache(Some(flaw)), &steps, 1).found;
    let found = found.unwrap_or_else(|| panic!("{flaw} was not found with seed {seed}"));
    let steps: Vec<_> = found.steps.iter().map(ToString::to_string).collect();
    println!("{flaw}, seed {seed}: {} steps, {} of {} times: {steps:?}", found.from, found.again, found.repeated);
    println!("  {:?}", found.differences.iter().map(|it| &it.what).collect::<Vec<_>>());
    // Two compilers have to finish at the same time for that one, and it is a matter of luck.
    assert!(found.stock_is_right && (found.again > 0 || flaw == "one-draft"), "{found:?}");
    found.steps.iter().map(Step::kind).collect()
}

macro_rules! long_hunts {
    ($($name:ident: $flaw:literal, $seed:literal $(, without $without:literal)*;)*) => {$(
        #[test]
        #[ignore = "takes minutes"]
        fn $name() {
            let kinds = found_from($flaw, $seed, &[$($without),*]);
            assert!(kinds.len() <= 2, "{kinds:?}");
        }
    )*};
}

long_hunts! {
    a_long_hunt_finds_who_ignores_dep_info: "ignores-dep-info", 1;
    a_long_hunt_finds_who_ignores_the_environment: "ignores-environment", 2;
    a_long_hunt_finds_who_believes_in_names_and_times: "names-and-times", 3;
    // It keeps a list that it does not check, so a store that goes bad would be found first.
    a_long_hunt_finds_who_ignores_absent_files: "ignores-absent-files", 4, without "damage", without "full-disk";
    a_long_hunt_finds_who_ignores_the_directory: "ignores-the-directory", 5;
    a_long_hunt_finds_who_trusts_the_store: "trusts-the-store", 6;
    // Most late edits are not in the crate that waits for them. This one begins with one that is.
    a_long_hunt_finds_who_looks_too_late: "looks-too-late", 31;
    a_long_hunt_finds_who_works_in_place: "works-in-place", 8;
    a_long_hunt_finds_who_has_one_draft: "one-draft", 9;
    a_long_hunt_finds_who_ignores_what_is_above: "ignores-what-is-above", 10;
    a_long_hunt_finds_who_goes_on_alone: "goes-on-alone", 11;
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "mounts disk images"]
fn a_cache_that_needs_its_store_is_found() {
    let steps = [Step::Edit(set(Knob::Generic, 1)), Step::FullDisk(set(Knob::Literal, 1)), Step::Clean];
    assert_eq!(hunted(&cache(None), &steps, 1).found, None);
    let found = hunted(&cache(Some("needs-its-store")), &steps, 1).found.unwrap();
    assert_blames(&found, &[Step::FullDisk(set(Knob::Literal, 1))], "build");
}

fn write(folder: &Path, files: impl IntoIterator<Item = (PathBuf, Entry)>) {
    for (path, entry) in files {
        let Entry::File(content) = entry else { panic!("{entry:?}") };
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

/// Some versions of our workspace as the commits of a repository.
fn repository(edits: &[Change]) -> tempfile::TempDir {
    let (directory, specimen) = (tempfile::tempdir().unwrap(), Specimen::default());
    let git = |arguments: &[&str]| {
        let mut git = Command::new("git");
        git.arg("-C").arg(directory.path()).args(["-c", "user.name=nobody", "-c", "user.email=nobody@example.com"]);
        git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        assert!(git.args(arguments).output().unwrap().status.success(), "{arguments:?}");
    };
    git(&["init", "-q"]);
    let mut version = specimen.start();
    for edit in std::iter::once(&Change::default()).chain(edits) {
        version = specimen.after(&version, edit);
        write(directory.path(), specimen.tree(&version).unwrap());
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "one more"]);
    }
    directory
}

#[test]
#[ignore = "takes minutes"]
fn the_history_of_a_repository_finds_mistakes_too() {
    let edits = [set(Knob::Literal, 1), set(Knob::DeclaredFile, 1), set(Knob::Generic, 1), set(Knob::IncludedText, 1)];
    let repository = repository(&edits);
    let history = History::open(repository.path(), 10).unwrap();
    // Nobody but the specimen brings its downloads, so here they are where `--cargo-home` says. This is the name that the
    // home has in its settings.
    let home = tempfile::tempdir().unwrap();
    let home = &home.path().join("cargo");
    write(home, Specimen::default().downloads());
    let steps = steps_from(&history, 3, 12, &[]);
    let verdict = hunted_in(&history, Layout::Far, Some(home), &cache(None), &steps, 2);
    assert_eq!((verdict.found, verdict.bytes), (None, Bytes::Stock));
    let ignores = cache(Some("ignores-dep-info"));
    let found = hunted_in(&history, Layout::Far, Some(home), &ignores, &steps, 2).found.unwrap();
    let steps: Vec<_> = found.steps.iter().map(ToString::to_string).collect();
    println!("after {}: {steps:?}, {:?}", found.from, found.differences);
    assert!(found.steps.len() <= 2 && found.stock_is_right, "{steps:?}");
}

fn referee(directory: &Path, arguments: &[&str]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_chispa-referee")).args(arguments).current_dir(directory).output();
    let output = output.unwrap();
    (output.status.code(), String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned())
}

#[test]
fn the_command_does_not_judge_what_it_does_not_understand() {
    let (code, said) = referee(Path::new("/"), &["run", "--system", "/no/such/file"]);
    assert_eq!(code, Some(2));
    assert!(said.contains("/no/such/file"), "{said}");
}

#[test]
fn whoever_is_stopped_leaves_nothing_behind() {
    let directory = tempfile::tempdir().unwrap();
    let slow = r#"{ "name": "slow", "build": ["sh", "-c", "echo $$ > {store}/pid; sleep 100"], "version": ["true"] }"#;
    fs::write(directory.path().join("slow.json"), slow).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_chispa-referee"));
    command.args(["run", "--system", "slow.json"]).current_dir(&directory).env("TMPDIR", directory.path());
    let mut referee = command.stderr(Stdio::null()).spawn().unwrap();
    let place = directory.path().join("chispa-referee-1");
    let started = Instant::now();
    let build = loop {
        // It is not complete until the line ends.
        let written = fs::read_to_string(place.join("home/store/pid")).unwrap_or_default();
        if let Some(number) = written.strip_suffix('\n') {
            break number.to_owned();
        }
        assert!(started.elapsed() < Duration::from_secs(60), "it did not start to build");
        thread::sleep(Duration::from_millis(20));
    };
    let kill = |name: &str, process: &str| {
        Command::new("kill").args([name, process]).stderr(Stdio::null()).status().unwrap().success()
    };
    assert!(kill("-0", &build));
    assert!(kill("-TERM", &referee.id().to_string()));
    assert_eq!(referee.wait().unwrap().code(), Some(2));
    assert!(!place.exists());
    assert!(!kill("-0", &build), "its build goes on");
}

#[test]
#[ignore = "takes minutes"]
fn a_report_repeats_a_mistake_until_somebody_mends_it() {
    let directory = tempfile::tempdir().unwrap();
    let file = |name: &str| directory.path().join(name);
    let mut system = cache(Some("ignores-dep-info"));
    system.name = "mine".into();
    fs::write(file("mine.json"), serde_json::to_string(&system).unwrap()).unwrap();
    let (code, said) = with_a_permit(|| referee(directory.path(), &["run", "--system", "mine.json", "--steps", "4"]));
    assert_eq!(code, Some(1), "{said}");
    assert!(said.starts_with("mine is wrong after 1 step."), "{said}");
    assert!(said.contains("chispa-referee replay referee-mine-1.json"), "{said}");

    let (code, said) = with_a_permit(|| referee(directory.path(), &["replay", "referee-mine-1.json", "--json"]));
    let result: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!((code, &result["differs"]), (Some(1), &true.into()), "{said}");

    let mended = fs::read_to_string(file("referee-mine-1.json")).unwrap().replace("ignores-dep-info", "");
    fs::write(file("mended.json"), mended).unwrap();
    let (code, said) = with_a_permit(|| referee(directory.path(), &["replay", "mended.json"]));
    assert_eq!((code, said.as_str()), (Some(0), "mine: nothing differs any more after the same 1 steps.\n"));
}

#[test]
#[ignore = "takes minutes"]
fn a_long_hunt_finds_nothing_in_what_is_right() {
    for (system, seed) in [(System::stock(), 11), (cache(None), 12), (System::stock(), 13), (cache(None), 14)] {
        let verdict = hunted(&system, &steps_from(&Specimen::default(), seed, 60, &[]), 1);
        assert_eq!(verdict.found, None, "{} with seed {seed}", system.name);
        println!("{}, seed {seed}: {} comparisons, bytes: {:?}", system.name, verdict.judged, verdict.bytes);
        assert!(verdict.judged > 60 && verdict.doubts.is_empty());
    }
}
