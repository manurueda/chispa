//! The referee with real Cargo: what is right has to pass, and every flaw has to be found.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use chispa_referee::{
    Bytes, Change, Effort, Errand, Found, Knob, Lab, Layout, Moment, News, Pace, Part, Rivals, Signal, Specimen, Step,
    System, Verdict, hunt, place, sequence,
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

/// The longest that a test looks for a shorter way to a mistake.
const PATIENCE: Duration = Duration::from_secs(600);

/// Writes down what a hunt does and when, for whoever wonders why it takes so long. A test that passes does not show
/// it.
fn note<E: std::fmt::Display>(started: Instant, news: News<'_, E>) {
    let seconds = started.elapsed().as_secs();
    match news {
        News::Step(Pace { after, system, judge }) => {
            println!("{seconds:>5} s: step {after} took {system:.1?}, and {judge:.1?} to judge it");
        }
        News::Found(_, found) => {
            let steps: Vec<_> = found.steps.iter().map(ToString::to_string).collect();
            println!("{seconds:>5} s: enough with {} steps: {}", steps.len(), steps.join("; "));
        }
    }
}

fn hunted_in(
    project: &Specimen,
    layout: Layout,
    system: &System,
    steps: &[Step<Change>],
    every: usize,
) -> Verdict<Change> {
    with_a_permit(|| {
        // Each test has a place of its own, and it is always the same one.
        let root = place(&format!("chispa-referee-{}", thread::current().name().unwrap_or("test"))).unwrap();
        let lab = Lab::new(root.path(), Duration::from_secs(300)).unwrap().with_layout(layout).unwrap();
        let rivals = Rivals { stock: &System::stock_for(system), system };
        let (started, effort) = (Instant::now(), Effort { every, patience: PATIENCE });
        hunt(project, &lab, rivals, steps, effort, &mut |news| note(started, news)).unwrap()
    })
}

fn hunted(system: &System, steps: &[Step<Change>], every: usize) -> Verdict<Change> {
    hunted_in(&Specimen::default(), Layout::Plain, system, steps, every)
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
    Step::DuringBuild { edit: set(knob, 1), then: set(knob, 2), after_ms: 30_000, disguised: false }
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

/// A copy of the toolchain that is here, which says the same version. The only difference is whether it has the sources
/// of the standard library. The compiler writes where they are if they are there.
fn twin(directory: &Path) -> PathBuf {
    let sysroot = Command::new("rustc").args(["--print", "sysroot"]).current_dir(env!("CARGO_MANIFEST_DIR")).output();
    let sysroot = PathBuf::from(String::from_utf8(sysroot.unwrap().stdout).unwrap().trim());
    let twin = directory.join("twin");
    let copied = Command::new("cp").arg("-R").args([&sysroot, &twin]).status().unwrap();
    assert!(copied.success());
    let sources = twin.join("lib/rustlib/src");
    if sources.exists() {
        fs::remove_dir_all(sources).unwrap();
    } else {
        let first = sources.join("rust/library/std/src/lib.rs");
        fs::create_dir_all(first.parent().unwrap()).unwrap();
        fs::write(first, "").unwrap();
    }
    twin
}

#[test]
#[ignore = "copies a toolchain, and takes minutes"]
fn a_cache_that_believes_that_there_is_only_one_compiler_is_found() {
    let directory = tempfile::tempdir().unwrap();
    let twin = twin(directory.path());
    let specimen = Specimen { other_rust: Some(twin.to_string_lossy().into_owned()), ..Specimen::default() };
    let steps = [1, 2, 3].map(|value| Step::Edit(set(Knob::Toolchain, value)));
    let hunted = |system: &System| hunted_in(&specimen, Layout::Plain, system, &steps, 1);
    for system in [System::stock(), cache(None)] {
        let verdict = hunted(&system);
        assert_eq!((verdict.found, verdict.judged, verdict.doubts), (None, 4, vec![]), "{}", system.name);
    }
    let found = hunted(&cache(Some("ignores-the-toolchain"))).found.unwrap();
    assert_blames(&found, &steps[..1], "app prints compiler");
}

#[test]
fn stock_cargo_is_right_when_a_part_of_its_target_directory_goes() {
    // None of the edits is in the package with the long type, so what the compiler remembers of it is good each time.
    let steps: Vec<_> =
        (1..).zip(Part::ALL).map(|(number, part)| Step::Pruned { edit: set(Knob::Feature, number), part }).collect();
    let verdict = hunted(&System::stock(), &steps, 1);
    assert_eq!((verdict.found, verdict.doubts), (None, vec![]));
}

/// Whether the Rust of the specimen, when it builds incrementally, leaves a program with the library in C of before if
/// only a part is built first. It is so from 1.90 to 1.101: see `Step::InParts`.
fn stock_is_wrong_in_parts() -> bool {
    let said = Command::new("rustc").arg("--version").current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap().stdout;
    let said = String::from_utf8(said).unwrap();
    let minor: u32 = said.split('.').nth(1).and_then(|it| it.parse().ok()).expect("rustc says its version");
    (90..=101).contains(&minor)
}

/// If this fails, somebody has mended stock Rust or it is wrong in another version too. Then the numbers above are
/// others.
#[test]
fn stock_cargo_is_wrong_when_a_part_is_built_first_in_the_versions_that_we_know() {
    let steps = [Step::InParts(set(Knob::Generic, 1)), Step::InParts(set(Knob::Native, 1))];
    let found = hunted(&System::stock(), &steps, 1).found;
    assert_eq!(found.is_some(), stock_is_wrong_in_parts(), "{found:?}");
    if let Some(found) = found {
        assert_blames(&found, &steps[1..], "tool prints native");
    }
    // Without incremental builds rustc writes the metadata again each time.
    let mut whole = System::stock();
    whole.env.insert("CARGO_INCREMENTAL".into(), "0".into());
    assert_eq!(hunted(&whole, &steps, 1).found, None);
}

/// Some of what only happens in one layout, or in all of them in another way.
fn assert_stock_is_right_in(layout: Layout) {
    let specimen = Specimen { layout, ..Specimen::default() };
    let errand = |errand, at_once| Step::Errand { edit: set(Knob::Outside, 1), errand, at_once };
    let mut steps = vec![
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
        Step::ThereAndBack { edit: set(Knob::Fields, 1), built: true },
        Step::ThereAndBack { edit: set(Knob::Folder, 1), built: false },
        Step::SideBySide { here: set(Knob::Macro, 1), there: set(Knob::DeclaredFile, 1) },
        Step::MadeAgain(set(Knob::QuietScriptFile, 1)),
        Step::MadeAgain(set(Knob::Generic, 1)),
        Step::Killed { edit: set(Knob::Macro, 2), when: Moment::Ms(400), by: Signal::Interrupt },
        Step::Killed { edit: set(Knob::Macro, 3), when: Moment::Ms(400), by: Signal::Terminate },
        Step::DuringBuild {
            edit: set(Knob::Inlined, 3),
            then: set(Knob::Inlined, 4),
            after_ms: 30_000,
            disguised: true,
        },
        Step::Pruned { edit: set(Knob::Literal, 2), part: Part::Incremental },
        Step::Pruned { edit: set(Knob::Literal, 4), part: Part::Fingerprints },
        Step::Pruned { edit: set(Knob::Literal, 6), part: Part::Products },
        Step::Pruned { edit: set(Knob::Literal, 8), part: Part::Scripts },
    ];
    // rustc has a mistake there, and Cargo has the mend since 1.102.
    steps.extend((!stock_is_wrong_in_parts()).then(|| Step::InParts(set(Knob::Native, 2))));
    let verdict = hunted_in(&specimen, layout, &System::stock(), &steps, 1);
    // Two of them are errands and in one there are two builds, and all of that counts too.
    assert_eq!((verdict.found, verdict.judged, verdict.doubts), (None, steps.len() + 4, vec![]));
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
    assert!(found.stock_is_right == Some(true) && found.again > 0, "{found:?}");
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

/// It keeps what comes out under the name of an edit that the compiler has not seen. For that nobody may notice that
/// the compiler waited for the edit, because of a compile that writes files nothing is kept.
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

#[test]
fn a_cache_that_keeps_the_date_of_metadata_is_found() {
    assert_found("keeps-the-date-of-metadata", &[Step::InParts(set(Knob::Native, 1))], "tool prints native");
}

/// Whether somebody lets us fill a disk of our own.
fn can_have_a_disk() -> bool {
    let sudo = || Command::new("sudo").args(["--non-interactive", "true"]).stderr(Stdio::null()).status();
    cfg!(target_os = "macos") || sudo().is_ok_and(|it| it.success())
}

/// Steps from a seed, without what cannot be done here.
fn steps_from(project: &Specimen, seed: u64, length: usize, without: &[&str]) -> Vec<Step<Change>> {
    let impossible = if can_have_a_disk() { None } else { Some("full-disk") };
    let without: Vec<_> = without.iter().copied().chain(impossible).map(String::from).collect();
    sequence(project, seed, length, &without)
}

/// Goes through a long sequence, and gives the kinds of the steps that are left of it.
fn found_from(flaw: &str, seed: u64, steps: &[Step<Change>]) -> Vec<&'static str> {
    let found = hunted(&cache(Some(flaw)), steps, 1).found;
    let found = found.unwrap_or_else(|| panic!("{flaw} was not found with seed {seed}"));
    let steps: Vec<_> = found.steps.iter().map(ToString::to_string).collect();
    println!("{flaw}, seed {seed}: {} steps, {} of {} times: {steps:?}", found.from, found.again, found.repeated);
    println!("  {:?}", found.differences.iter().map(|it| &it.what).collect::<Vec<_>>());
    // Two compilers have to finish at the same time for that one, and it is a matter of luck.
    assert!(found.stock_is_right == Some(true) && (found.again > 0 || flaw == "one-draft"), "{found:?}");
    found.steps.iter().map(Step::kind).collect()
}

macro_rules! long_hunts {
    ($($name:ident: $flaw:literal, $seed:literal $(, without $without:literal)*;)*) => {$(
        #[test]
        #[ignore = "takes minutes"]
        fn $name() {
            let steps = steps_from(&Specimen::default(), $seed, 60, &[$($without),*]);
            let kinds = found_from($flaw, $seed, &steps);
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
    a_long_hunt_finds_who_works_in_place: "works-in-place", 8;
    a_long_hunt_finds_who_has_one_draft: "one-draft", 9;
    a_long_hunt_finds_who_ignores_what_is_above: "ignores-what-is-above", 10;
}

/// Two mistakes only show if an edit is in the crate that waits for it, and most are not. So a seed finds them by luck,
/// and may need so many steps for it that nobody makes them fewer in time. Here all the edits are in that crate.
fn assert_found_where_it_waits(flaw: &str) {
    let without = Knob::all().filter(|knob| *knob != Knob::Inlined).collect();
    let steps = steps_from(&Specimen { without, ..Specimen::default() }, 7, 120, &[]);
    let kinds = found_from(flaw, 7, &steps);
    assert!(kinds.len() <= 2, "{kinds:?}");
}

#[test]
#[ignore = "takes minutes"]
fn a_long_hunt_finds_who_looks_too_late() {
    assert_found_where_it_waits("looks-too-late");
}

#[test]
#[ignore = "takes minutes"]
fn a_long_hunt_finds_who_goes_on_alone() {
    assert_found_where_it_waits("goes-on-alone");
}

#[test]
#[ignore = "mounts disks"]
fn a_cache_that_needs_its_store_is_found() {
    let steps = [Step::Edit(set(Knob::Generic, 1)), Step::FullDisk(set(Knob::Literal, 1)), Step::Clean];
    assert_eq!(hunted(&cache(None), &steps, 1).found, None);
    let found = hunted(&cache(Some("needs-its-store")), &steps, 1).found.unwrap();
    assert_blames(&found, &[Step::FullDisk(set(Knob::Literal, 1))], "build");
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
fn it_goes_on_with_other_seeds_while_there_is_time() {
    let directory = tempfile::tempdir().unwrap();
    // With no steps, each of them is one build and one to compare it with.
    let arguments = |minutes| ["run", "--system", "stock", "--seed", "70", "--steps", "0", "--minutes", minutes];
    let seeds = |minutes| {
        let (code, said) = with_a_permit(|| referee(directory.path(), &arguments(minutes)));
        assert_eq!(code, Some(0), "{said}");
        said.matches("nothing differs after 0 steps with seed").count()
    };
    assert_eq!(seeds("0"), 1);
    assert!(seeds("0.5") >= 2);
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

    // The same steps with another program, which does nothing but call the compiler.
    chispa_process::write_script(&file("nothing"), "#!/bin/sh\nexec \"$@\"\n").unwrap();
    let replay = ["replay", "referee-mine-1.json", "--wrapper", "nothing"];
    let (code, said) = with_a_permit(|| referee(directory.path(), &replay));
    assert_eq!((code, said.as_str()), (Some(0), "mine: nothing differs any more after the same 1 steps.\n"));

    let mended = fs::read_to_string(file("referee-mine-1.json")).unwrap().replace("ignores-dep-info", "");
    fs::write(file("mended.json"), mended).unwrap();
    let (code, said) = with_a_permit(|| referee(directory.path(), &["replay", "mended.json"]));
    assert_eq!((code, said.as_str()), (Some(0), "mine: nothing differs any more after the same 1 steps.\n"));
}

#[test]
#[ignore = "takes minutes"]
fn a_long_hunt_finds_nothing_in_what_is_right() {
    for (system, seed) in [(System::stock(), 11), (cache(None), 12), (System::stock(), 13), (cache(None), 14)] {
        // rustc has a mistake there when it builds incrementally, and Cargo has the mend since 1.102.
        let is_wrong = system.is_incremental() && stock_is_wrong_in_parts();
        let without: &[&str] = if is_wrong { &["in-parts"] } else { &[] };
        let verdict = hunted(&system, &steps_from(&Specimen::default(), seed, 60, without), 1);
        assert_eq!(verdict.found, None, "{} with seed {seed}", system.name);
        println!("{}, seed {seed}: {} comparisons, bytes: {:?}", system.name, verdict.judged, verdict.bytes);
        assert!(verdict.judged > 60 && verdict.doubts.is_empty());
    }
}
