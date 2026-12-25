//! Runs a scenario from beginning to end.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::clock::Clock;
use crate::machine::{self, Machine};
use crate::plan::{self, Block};
use crate::privacy::Private;
use crate::random::Random;
use crate::results::{EditUsed, Header, Writer};
use crate::scenario::{Mode, Scenario};
use crate::{overhead, readiness};

mod asking;
mod kept;
mod site;

use asking::Asking;
use site::Site;

/// What somebody wants measured.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// The question and how to answer it.
    pub scenario: &'a Scenario,
    /// The name of the run.
    pub name: &'a str,
    /// When it starts, in universal time.
    pub started: &'a str,
    /// Decides every order.
    pub seed: u64,
    /// Where the samples go. It must not exist.
    pub results: &'a Path,
    /// Where to build. It only needs space.
    pub work: &'a Path,
    /// Measure even if the machine is not quiet, and say so in every sample.
    pub noisy: bool,
}

/// What a run needs from the world around it.
#[derive(Clone, Copy)]
pub struct World<'a> {
    /// The machine.
    pub machine: &'a dyn Machine,
    /// The time.
    pub clock: &'a dyn Clock,
    /// Somebody sets it to end before time.
    pub stop: &'a AtomicBool,
    /// Tells a person how it goes.
    pub say: &'a (dyn Fn(&str) + Sync),
}

/// How a run ended, if nothing broke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// Everything was measured.
    Complete,
    /// Somebody stopped it. What had been measured is in the file.
    Stopped,
}

/// Measures everything that a scenario asks for. Whatever happens, the samples that were measured are in
/// the file, nothing else is left behind and the repository of the user is as it was.
pub fn run(request: &Request, world: &World) -> Result<End, String> {
    match measure_all(request, world) {
        Ok(()) => Ok(End::Complete),
        Err(Halt::Stopped) => Ok(End::Stopped),
        Err(Halt::Broken(why) | Halt::Wrong(why)) => Err(why),
    }
}

/// Why a run ends before its time.
#[derive(Debug)]
enum Halt {
    Stopped,
    Broken(String),
    /// Somebody gave an answer that stock Rust does not give. That matters more than any time.
    Wrong(String),
}

impl From<String> for Halt {
    fn from(why: String) -> Self {
        Self::Broken(why)
    }
}

fn measure_all(request: &Request, world: &World) -> Result<(), Halt> {
    let machine = world.machine;
    // Whoever insists does not want to wait either.
    let busy = if request.noisy { machine.busy() } else { readiness::wait_until_quiet(machine, world.stop, world.say) };
    let (vitals, conditions) = (machine.vitals(), machine.conditions());
    let noise = readiness::problems(busy, &vitals, &conditions, machine.cores());
    if !noise.is_empty() && !request.noisy {
        let because = noise.join("; ");
        return Err(Halt::Broken(format!(
            "timings would mean nothing now: {because}. With --noisy it measures anyway and marks every sample"
        )));
    }
    let scenario = request.scenario;
    let mut site = Site::open(request, world)?;
    let asking = Asking::read(scenario)?;
    asking.check_variations(scenario)?;
    let header = Header {
        run: request.name.to_owned(),
        started: request.started.to_owned(),
        question: scenario.question.clone(),
        decision: scenario.decision.clone(),
        would_change_it: scenario.would_change_it.clone(),
        workload: workload(scenario),
        mode: scenario.mode,
        setups: site.setups_used()?,
        baseline: scenario.baseline().to_owned(),
        edits: scenario
            .edits
            .iter()
            .map(|it| EditUsed { name: it.name.clone(), back: it.back, varied: it.vary.is_some() })
            .collect(),
        steps: scenario.steps.clone(),
        blocks: scenario.blocks,
        warmup: scenario.warmup,
        seed: request.seed,
        timeout_s: scenario.timeout_seconds,
        checked: scenario.correct.is_some() || scenario.mode == Mode::Life,
        noise,
        think: asking.think(),
        overhead_s: overhead::seconds(world.stop)?,
        environment: site.environment(busy, &vitals, &conditions),
    };
    let private = Private::read(std::env::var("HOME").ok(), &machine::ask);
    let mut results = Writer::create(request.results, &header, private)
        .map_err(|error| format!("{}: {error}", request.results.display()))?;

    let mut noisy = request.noisy;
    let mut random = Random::new(request.seed);
    for mut block in plan::blocks(&asking.cases(scenario), scenario.warmup, scenario.blocks, &mut random) {
        if scenario.mode == Mode::Life && block.number == 0 {
            // The others are compared with what the baseline says here.
            block.cases.sort_by_key(|case| scenario.setups[case.setup].name != scenario.baseline());
        }
        let problems = readiness::problems_while_measuring(&machine.conditions());
        if !noisy && !problems.is_empty() {
            (world.say)(&format!("from here on every sample is marked as noisy: {}", problems.join("; ")));
            noisy = true;
        }
        for case in &block.cases {
            let round = Round { block: &block, case, step: None, disk_before: None, noisy };
            if scenario.mode == Mode::Life {
                site.life(&round, &mut results)?;
            } else {
                site.round(&round, &asking.turns(scenario, &block, case, request.seed), &mut results)?;
            }
        }
    }
    Ok(())
}

fn workload(scenario: &Scenario) -> String {
    format!("{}@{}", scenario.workload.name, scenario.workload.commit)
}

/// One thing to measure in a block.
#[derive(Debug, Clone, PartialEq)]
struct Case {
    setup: usize,
    edit: Option<usize>,
    /// Which of the numbers of clients, when there are several.
    crowd: usize,
}

/// One case in one block.
#[derive(Clone, Copy)]
struct Round<'a> {
    block: &'a Block<Case>,
    case: &'a Case,
    /// Which one, in a life.
    step: Option<usize>,
    /// What was in use on the disk when the setup had not built anything yet.
    disk_before: Option<u64>,
    noisy: bool,
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs::{self, DirEntry};
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;

    use tempfile::TempDir;

    use super::*;
    use crate::clock::ThisClock;
    use crate::daemon::{self, Daemon};
    use crate::environment::UNREADABLE;
    use crate::machine::{Conditions, Thermal, Vitals};
    use crate::results::{Ended, Run, Sample};
    use crate::testing::{PATCH, Tiny, words};

    struct Quiet;

    impl Machine for Quiet {
        fn vitals(&self) -> Vitals {
            Vitals {
                load: Some(0.5),
                swap_bytes: Some(10),
                compressor_bytes: Some(20),
                thermal: Some(Thermal::Nominal),
            }
        }

        fn conditions(&self) -> Conditions {
            Conditions { plugged_in: Some(true), low_power: Some(false), lid_open: None, low_priority: Some(false) }
        }

        fn busy(&self) -> Option<f64> {
            Some(0.25)
        }

        fn cores(&self) -> usize {
            16
        }

        /// As if nobody else wrote on this disk.
        fn disk_used(&self, directory: &Path) -> Option<u64> {
            Some(size(directory))
        }
    }

    /// What there is in all the files of a directory, in bytes.
    fn size(directory: &Path) -> u64 {
        let is_directory = |it: &DirEntry| it.file_type().is_ok_and(|it| it.is_dir());
        let entries = fs::read_dir(directory).into_iter().flatten().flatten();
        entries
            .map(|it| if is_directory(&it) { size(&it.path()) } else { it.metadata().map_or(0, |it| it.len()) })
            .sum()
    }

    struct Busy;

    impl Machine for Busy {
        fn vitals(&self) -> Vitals {
            Quiet.vitals()
        }

        fn conditions(&self) -> Conditions {
            Quiet.conditions()
        }

        fn busy(&self) -> Option<f64> {
            Some(9.0)
        }

        fn cores(&self) -> usize {
            16
        }

        fn disk_used(&self, directory: &Path) -> Option<u64> {
            Quiet.disk_used(directory)
        }
    }

    /// A small workload, and a place for the scenario and for what comes out of it.
    struct Bench {
        tiny: Tiny,
        directory: TempDir,
        heard: Mutex<Vec<String>>,
        stop: AtomicBool,
        stop_after: Option<usize>,
    }

    /// "Builds" by copying a file, so what is built depends on the source as it should.
    const COPY: &str = "mkdir -p target && cp src/one.txt target/program";

    impl Bench {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            fs::write(directory.path().join("edit.patch"), PATCH).unwrap();
            Self {
                tiny: Tiny::new(),
                directory,
                heard: Mutex::default(),
                stop: AtomicBool::new(false),
                stop_after: None,
            }
        }

        /// A scenario with these setups. `more` goes before the first table.
        fn scenario(&self, more: &str, tables: &str, setups: &[(&str, &str)]) -> Scenario {
            let warmup = if more.contains("warmup") { "" } else { "warmup = 0" };
            let mut text = format!(
                "question = 'q'\ndecision = 'd'\nwould_change_it = 'w'\n{warmup}\n{more}\n[workload]\nname = 'tiny'\ndirectory = '{}'\ncommit = '{}'\n{tables}\n",
                self.tiny.path().display(),
                self.tiny.commit,
            );
            for (name, script) in setups {
                text += &format!("[[setup]]\nname = '{name}'\ncommand = ['sh', '-c', '''{script}''']\n");
            }
            Scenario::parse(&text, self.directory.path()).unwrap()
        }

        fn results(&self) -> PathBuf {
            self.directory.path().join("0001.jsonl")
        }

        fn run_on(&self, machine: &dyn Machine, scenario: &Scenario, noisy: bool) -> Result<End, String> {
            let work = self.directory.path().join("work");
            let request = Request {
                scenario,
                name: "0001",
                started: "2027-01-01T00:00:00Z",
                seed: 5,
                results: &self.results(),
                work: &work,
                noisy,
            };
            let say = |text: &str| {
                let mut heard = self.heard.lock().unwrap();
                heard.push(text.to_owned());
                let measured = heard.iter().filter(|text| text.starts_with("block")).count();
                if self.stop_after.is_some_and(|enough| measured >= enough) {
                    self.stop.store(true, Ordering::Relaxed);
                }
            };
            let clock = ThisClock::new(&self.stop);
            let end = run(&request, &World { machine, clock: &clock, stop: &self.stop, say: &say });
            // Whatever happened.
            let left: Vec<_> = fs::read_dir(&work).into_iter().flatten().map(|it| it.unwrap().file_name()).collect();
            let is_evidence = matches!(&end, Err(why) if why.contains("as it was left"));
            assert!(is_evidence || left.iter().all(|name| name == "door"), "{left:?}");
            let status =
                chispa_process::command("git").current_dir(self.tiny.path()).args(["status", "--porcelain"]).output();
            assert_eq!(String::from_utf8(status.unwrap().stdout).unwrap(), "", "the user's repository has changed");
            end
        }

        fn run(&self, scenario: &Scenario) -> Run {
            assert_eq!(self.run_on(&Quiet, scenario, false), Ok(End::Complete));
            self.read()
        }

        fn read(&self) -> Run {
            Run::read(&fs::read_to_string(self.results()).unwrap()).unwrap()
        }
    }

    const EDIT: &str = "[[edit]]\nname = 'E1'\npatch = 'edit.patch'\nvary = '4242'";
    const CHECKED: &str = "[correct]\nclean = ['sh', '-c', 'mkdir -p target && cp src/one.txt target/program']\nanswer = ['cat', '{target}/program']";

    fn of<'a>(run: &'a Run, setup: &str) -> Vec<&'a Sample> {
        run.samples.iter().filter(|sample| sample.setup == setup).collect()
    }

    #[test]
    fn every_setup_is_measured_once_in_every_block() {
        let bench = Bench::new();
        let more = "mode = 'incremental'\nblocks = 3\nwarmup = 1";
        let mut scenario = bench.scenario(more, &format!("{EDIT}\n{CHECKED}"), &[("S0", COPY), ("S1", COPY)]);
        scenario.setups[1].env.insert("MACOSX_DEPLOYMENT_TARGET".into(), "13.5".into());
        let run = bench.run(&scenario);
        assert_eq!((run.header.seed, run.header.blocks, run.header.baseline.as_str()), (5, 3, "S0"));
        assert_eq!(run.header.workload, format!("tiny@{}", bench.tiny.commit));
        assert!(run.header.setups[0].rustc.contains("rustc"), "{:?}", run.header.setups[0]);
        let ours = if cfg!(target_arch = "aarch64") { "11.0" } else { "10.12" };
        let oldest = if cfg!(target_os = "macos") { [ours, "13.5"] } else { [UNREADABLE; 2] };
        assert_eq!(run.header.setups.iter().map(|it| it.oldest_macos.as_str()).collect::<Vec<_>>(), oldest);
        assert_eq!(run.samples.len(), 8);
        for block in 0..4 {
            let samples: Vec<&Sample> = run.samples.iter().filter(|sample| sample.block == block).collect();
            let setups: BTreeSet<&str> = samples.iter().map(|sample| sample.setup.as_str()).collect();
            assert_eq!((samples.len(), setups), (2, BTreeSet::from(["S0", "S1"])));
            assert!(samples.iter().all(|sample| sample.warmup == (block == 0)));
        }
        for sample in &run.samples {
            assert_eq!((sample.exit, sample.correct, sample.edit.as_deref()), (Some(0), Some(true), Some("E1")));
            assert!(sample.wall_s > 0.0 && sample.latency_s == sample.wall_s && !sample.noisy);
            assert_eq!((sample.swap_delta_bytes, sample.compressor_delta_bytes), (Some(0), Some(0)));
        }
        assert!(!fs::read_to_string(bench.results()).unwrap().contains(bench.tiny.path().to_str().unwrap()));
    }

    #[test]
    fn a_fast_wrong_answer_is_marked() {
        let bench = Bench::new();
        let stale = "mkdir -p target && test -e target/program || cp src/one.txt target/program";
        let tables = format!("{EDIT}\n{CHECKED}");
        let scenario = bench.scenario("mode = 'incremental'\nblocks = 2", &tables, &[("S0", COPY), ("stale", stale)]);
        let run = bench.run(&scenario);
        assert!(of(&run, "S0").iter().all(|sample| sample.correct == Some(true)));
        assert!(of(&run, "stale").iter().all(|sample| sample.correct == Some(false) && sample.exit == Some(0)));
    }

    /// It says again what it knows of a source that it has seen, and builds nothing. If it builds, the name of the test
    /// says what was built before.
    const KNOWS: &str = r#"limit=$(grep limit src/one.txt | tr -dc 0-9); test -e {store}/$limit && exit; echo "test $(cat target/limit 2>/dev/null) ... FAILED"; mkdir -p target; echo $limit > target/limit; touch {store}/$limit"#;

    #[test]
    fn whoever_answers_from_memory_does_not_pay_for_the_edit_of_before() {
        let bench = Bench::new();
        let setups = [("without", KNOWS), ("with", KNOWS)];
        let mut scenario = bench.scenario("mode = 'incremental'\nblocks = 3", EDIT, &setups);
        let build = "mkdir -p target; grep limit src/one.txt | tr -dc 0-9 > target/limit";
        scenario.setups[1].build = Some(words(&["sh", "-c", build]));
        let run = bench.run(&scenario);
        let found =
            |setup| of(&run, setup).iter().map(|it| it.tests.as_ref().unwrap().failed.concat()).collect::<Vec<_>>();
        assert_eq!(found("with"), ["7"; 3]);
        assert!(found("without").iter().all(|it| it != "7"), "{:?}", found("without"));
        assert_eq!(run.header.setups[1].build, scenario.setups[1].build);
    }

    #[test]
    fn what_stock_rust_says_after_the_answer_is_timed_and_has_to_be_the_same() {
        let bench = Bench::new();
        let mut scenario = bench.scenario(
            "mode = 'noop'\nblocks = 2",
            "",
            &[("right", "true"), ("hasty", "echo 'test a ... ok'"), ("stock", "true")],
        );
        scenario.setups[0].confirm = Some(words(&["sleep", "2"]));
        scenario.setups[1].confirm = Some(words(&["sh", "-c", "echo 'test a ... FAILED'; exit 101"]));
        let run = bench.run(&scenario);
        assert!(of(&run, "right").iter().all(|it| it.confirmed_s >= Some(it.latency_s + 2.0) && it.latency_s < 2.0));
        let said = |setup| of(&run, setup).iter().map(|it| (it.confirmed_exit, it.correct)).collect::<Vec<_>>();
        assert_eq!(said("right"), [(Some(0), Some(true)); 2]);
        assert_eq!(said("hasty"), [(Some(101), Some(false)); 2]);
        assert_eq!(said("stock"), [(None, None); 2]);
        assert!(of(&run, "hasty").iter().all(|it| it.tests.as_ref().unwrap().ran == 1));
        assert_eq!(run.header.setups[0].confirm, scenario.setups[0].confirm);
    }

    #[test]
    fn what_all_the_machine_works_and_what_stays_on_the_disk_is_counted_until_stock_rust_has_spoken() {
        let bench = Bench::new();
        let burn = "perl -e '$t = (times)[0]; 1 while (times)[0] - $t < 0.3'";
        let write = "mkdir -p target && head -c 4000 /dev/zero > target";
        let setup = [("S0", &*format!("{burn}; {write}/one"))];
        let mut scenario = bench.scenario("mode = 'cold'\nblocks = 2", "", &setup);
        scenario.setups[0].confirm = Some(words(&["sh", "-c", &format!("{burn}; {write}/two")]));
        let samples = bench.run(&scenario).samples;
        assert!(samples.iter().all(|it| it.machine_s >= Some(0.6)), "{samples:?}");
        assert_eq!(samples.iter().map(|it| it.disk_delta_bytes).collect::<Vec<_>>(), [Some(8000); 2]);
    }

    #[test]
    fn a_busy_machine_is_refused_unless_somebody_insists() {
        let bench = Bench::new();
        let scenario = bench.scenario("mode = 'noop'\nblocks = 2", "", &[("S0", COPY)]);
        let error = bench.run_on(&Busy, &scenario, false).unwrap_err();
        assert!(error.contains("9.0 of the 16") && error.contains("--noisy"), "{error}");
        assert!(!bench.results().exists());
        assert_eq!(bench.run_on(&Busy, &scenario, true), Ok(End::Complete));
        let run = bench.read();
        assert!(run.header.noise[0].contains("9.0 of the 16"));
        assert_eq!(run.header.environment["processors_at_work_when_idle"], 9.0);
        assert!(run.samples.len() == 2 && run.samples.iter().all(|sample| sample.noisy));
    }

    #[test]
    fn failures_and_timeouts_are_samples_too() {
        let bench = Bench::new();
        let fails = "grep -q 'limit = 7' src/one.txt || exit 3";
        let hangs = "grep -q 'limit = 7' src/one.txt || sleep 60";
        let more = "mode = 'incremental'\nblocks = 1\ntimeout_seconds = 4";
        let run = bench.run(&bench.scenario(more, EDIT, &[("S0", COPY), ("fails", fails), ("hangs", hangs)]));
        assert_eq!(run.samples.len(), 3);
        assert!(of(&run, "fails").iter().all(|it| (it.ended, it.exit, it.correct) == (Ended::Exited, Some(3), None)));
        assert!(of(&run, "hangs").iter().all(|it| (it.ended, it.exit) == (Ended::TimedOut, None) && it.wall_s >= 4.0));
    }

    #[test]
    fn stopping_half_way_keeps_what_was_measured() {
        let mut bench = Bench::new();
        bench.stop_after = Some(3);
        let scenario = bench.scenario("mode = 'incremental'\nblocks = 50", EDIT, &[("S0", COPY), ("S1", COPY)]);
        assert_eq!(bench.run_on(&Quiet, &scenario, false), Ok(End::Stopped));
        let run = bench.read();
        assert_eq!((run.samples.len(), run.cut), (3, false));
    }

    /// It "fails", and the name of the test says what it finds. So we can read that in the samples.
    const SEES: &str = r#"limit=$(grep limit src/one.txt | tr -dc 0-9); there=$(ls -d target {store}/x 2>/dev/null | wc -l | tr -d ' '); mkdir -p target; touch {store}/x; echo "test $limit,$there ... FAILED"; exit 101"#;

    /// Two worktrees. The second edit of the first one comes on top of the first edit.
    fn life(bench: &Bench, setups: &[(&str, &str)]) -> Scenario {
        let mut tables = String::new();
        for (name, from, to) in [("E1", "7", "8"), ("E2", "8", "9"), ("E3", "7", "6")] {
            let patch = format!(
                "diff --git a/src/one.txt b/src/one.txt\n--- a/src/one.txt\n+++ b/src/one.txt\n@@ -1,3 +1,3 @@\n one\n-limit = {from}\n+limit = {to}\n end\n"
            );
            fs::write(bench.directory.path().join(format!("{name}.patch")), patch).unwrap();
            tables += &format!("[[edit]]\nname = '{name}'\npatch = '{name}.patch'\n");
        }
        for (name, more) in [
            ("first", "worktrees = ['a']"),
            ("again", "worktrees = ['a']"),
            ("edit", "worktrees = ['a']\nedits = ['E1']"),
            ("new", "worktrees = ['b']"),
            ("both", "worktrees = ['a', 'b']\nedits = ['E2', 'E3']"),
        ] {
            tables += &format!("[[step]]\nname = '{name}'\n{more}\n");
        }
        bench.scenario("mode = 'life'\nblocks = 2\nwarmup = 1", &tables, setups)
    }

    #[test]
    fn a_life_starts_from_nothing_and_each_step_finds_what_the_last_one_left() {
        let bench = Bench::new();
        let run = bench.run(&life(&bench, &[("S1", SEES), ("S0", SEES)]));
        let expected = [
            ("first", None, "7,0"),
            ("again", None, "7,2"),
            ("edit", Some("E1"), "8,2"),
            // Another worktree, with the same store.
            ("new", None, "7,1"),
            ("both", Some("E2"), "9,2"),
            ("both", Some("E3"), "6,2"),
        ];
        assert_eq!(run.samples.len(), 3 * 2 * expected.len());
        for life in run.samples.chunks(expected.len()) {
            let mut life: Vec<&Sample> = life.iter().collect();
            life.sort_by_key(|it| (it.clients, it.client));
            for (sample, (step, edit, sees)) in life.iter().zip(expected) {
                assert_eq!((sample.step.as_deref(), sample.edit.as_deref()), (Some(step), edit));
                assert_eq!(sample.tests.as_ref().unwrap().failed, [sees], "{sample:?}");
                assert_eq!((sample.clients, sample.correct), (if step == "both" { 2 } else { 1 }, Some(true)));
            }
        }
        assert_eq!((run.header.steps.len(), run.header.checked), (5, true));
    }

    #[test]
    fn what_a_setup_writes_down_in_each_step_of_a_life_is_kept_apart() {
        let bench = Bench::new();
        let notes = "grep limit src/one.txt >> {store}/notes";
        let mut scenario = life(&bench, &[("S0", "true"), ("S1", notes)]);
        scenario.setups[1].keep = words(&["{store}/notes", "{store}/nothing"]);
        bench.run(&scenario);
        let kept = |name: &str| fs::read_to_string(bench.results().with_extension("kept").join(name)).unwrap();
        for block in ["00", "01", "02"] {
            let step = |number: usize| kept(&format!("{block}-S1-{number:02}-notes"));
            assert_eq!([1, 2, 3, 4].map(step), ["limit = 7\n", "limit = 7\n", "limit = 8\n", "limit = 7\n"]);
            // Both at once, in any order.
            assert_eq!(BTreeSet::from_iter(step(5).lines()), BTreeSet::from(["limit = 9", "limit = 6"]));
        }
        assert_eq!(fs::read_dir(bench.results().with_extension("kept")).unwrap().count(), 3 * 5);
    }

    #[test]
    fn a_life_ends_at_the_first_answer_that_the_baseline_does_not_give_and_leaves_everything_there() {
        let bench = Bench::new();
        // It does not notice the first edit.
        let stale = SEES.replace("tr -dc 0-9", "tr -dc 0-9 | tr 8 7");
        let scenario = life(&bench, &[("S0", SEES), ("stale", &stale)]);
        let error = bench.run_on(&Quiet, &scenario, false).unwrap_err();
        assert!(error.contains("stale is wrong"), "{error}");
        let run = bench.read();
        let last = run.samples.last().unwrap();
        assert_eq!((run.samples.len(), last.step.as_deref(), last.correct), (6 + 3, Some("edit"), Some(false)));
        let kept = fs::read_dir(bench.directory.path().join("work")).unwrap().map(|it| it.unwrap().path());
        let kept = kept.into_iter().find(|it| it.is_dir()).unwrap();
        assert!(kept.join("store-stale/x").exists());
        let heard = bench.heard.lock().unwrap().join("\n");
        assert!(heard.contains("8,2") && heard.contains("7,2"), "what each one said: {heard}");
    }

    #[test]
    fn a_setup_that_cannot_build_the_workload_ends_the_run_with_its_last_words() {
        let bench = Bench::new();
        let scenario = bench.scenario("mode = 'noop'", "", &[("S0", COPY), ("S1", "echo such a pity; exit 1")]);
        let error = bench.run_on(&Quiet, &scenario, false).unwrap_err();
        assert!(error.contains("S1") && error.contains("such a pity"), "{error}");
    }

    #[test]
    fn a_setup_that_takes_for_ever_to_get_ready_says_so() {
        let bench = Bench::new();
        let scenario = bench.scenario("mode = 'noop'\ntimeout_seconds = 0.2", "", &[("S0", "sleep 60")]);
        let error = bench.run_on(&Quiet, &scenario, false).unwrap_err();
        assert!(error.contains("0.2 s"), "{error}");
    }

    #[test]
    fn a_cold_build_finds_nothing_and_a_fresh_one_finds_the_store() {
        let empty = "test ! -e target && test ! -e {store}/x && touch {store}/x && mkdir target";
        let bench = Bench::new();
        let run = bench.run(&bench.scenario("mode = 'cold'\nblocks = 3", "", &[("S0", empty)]));
        assert!(run.samples.len() == 3 && run.samples.iter().all(|sample| sample.exit == Some(0)));

        // In a new worktree it says where it is, so that we can see that it is never the same place.
        let warm = "test ! -e target && test -e {store}/x && pwd >> {store}/places; touch {store}/x; mkdir -p target; test $(sort {store}/places | uniq -d | wc -l) = 0";
        let bench = Bench::new();
        let run = bench.run(&bench.scenario("mode = 'fresh'\nblocks = 3", "", &[("S0", warm)]));
        assert!(run.samples.len() == 3 && run.samples.iter().all(|sample| sample.exit == Some(0)));
    }

    #[test]
    fn going_back_is_measured_after_the_edit_was_built() {
        let bench = Bench::new();
        // It is slow only when it goes from the edit to what there was at first.
        let script = "now=$(grep limit src/one.txt); last=$(cat {store}/last 2>/dev/null); echo \"$now\" > {store}/last; test \"$now\" = 'limit = 7' && test -n \"$last\" && test \"$last\" != \"$now\" && sleep 0.4; true";
        let edit = EDIT.to_owned() + "\nback = true";
        let run = bench.run(&bench.scenario("mode = 'incremental'\nblocks = 2", &edit, &[("S0", script)]));
        assert!(run.header.edits[0].back && run.samples.iter().all(|sample| sample.wall_s >= 0.4));
        assert_eq!(run.samples.len(), 2);
    }

    #[test]
    fn a_program_is_launched_twice_after_it_is_built() {
        let bench = Bench::new();
        let script =
            "mkdir -p target && printf '#!/bin/sh\\nexit 0\\n' > target/program-1 && chmod +x target/program-1";
        let more = "mode = 'noop'\nblocks = 2\nlaunch = ['{target}/program-*', 'an argument']";
        let run = bench.run(&bench.scenario(more, "", &[("S0", script)]));
        assert!(run.samples.iter().all(|it| it.first_launch_s > Some(0.0) && it.second_launch_s > Some(0.0)));
    }

    #[test]
    fn what_goes_on_in_the_background_belongs_to_the_build_that_left_it_there() {
        let bench = Bench::new();
        let daemon = daemon::tests::command("bench-daemon-run", bench.directory.path()).join(" ");
        // It fails if what the last one left there is still working. Then it leaves something itself.
        let script = format!(
            "grep -qs working {{store}}/state && exit 3; rm -f {{store}}/state; {daemon} > /dev/null 2>&1 & while test ! -s {{store}}/state; do sleep 0.01; done"
        );
        let mut scenario = bench.scenario("mode = 'noop'\nblocks = 2", "", &[("S0", &script)]);
        let setup = &mut scenario.setups[0];
        setup.daemon = Some("bench-daemon-run".into());
        setup.stop = Some(words(&["pkill", "-9", "-f", "bench-daemon-run"]));
        setup.env =
            BTreeMap::from([("ROLE", "worker"), ("STATE", "{store}/state")].map(|(name, it)| (name.into(), it.into())));
        let run = bench.run(&scenario);
        assert_eq!(run.samples.iter().map(|it| it.exit).collect::<Vec<_>>(), [Some(0), Some(0)]);
        for sample in &run.samples {
            assert!(sample.daemon_s >= Some(0.4) && sample.settled_after_s > Some(0.0), "{sample:?}");
        }
        assert!(Daemon::named("bench-daemon-run").processes().is_empty());
    }

    #[test]
    fn several_clients_build_at_once_each_in_its_own_worktree() {
        let bench = Bench::new();
        let trace = chispa_trace::Trace::first()
            + "\n"
            + r#"{"at": 0, "client": 0, "command": "test", "result": "passed", "seconds": 1}"#
            + "\n"
            + r#"{"at": 1.05, "client": 0, "command": "test", "result": "passed", "seconds": 1}"#;
        fs::write(bench.directory.path().join("day.jsonl"), trace).unwrap();
        let more = "mode = 'incremental'\nblocks = 2\nclients = { counts = [1, 3], builds = 2, arrival = 'closed', trace = 'day.jsonl' }";
        let run = bench.run(&bench.scenario(more, &format!("{EDIT}\n{CHECKED}"), &[("S0", COPY), ("S1", COPY)]));
        assert_eq!(run.samples.len(), 2 * 2 * (2 + 6));
        assert!(run.samples.iter().all(|sample| sample.correct == Some(true)), "{:?}", run.samples);
        let mut asked = BTreeMap::new();
        for sample in &run.samples {
            *asked.entry((sample.clients, sample.client)).or_insert(0) += 1;
        }
        assert_eq!(asked, BTreeMap::from([((1, 0), 8), ((3, 0), 8), ((3, 1), 8), ((3, 2), 8)]));
        assert!(run.samples.iter().all(|sample| sample.started_s >= 0.05));
    }

    #[test]
    fn a_new_worktree_has_everything_built_even_if_somebody_else_knew_the_answer() {
        let bench = Bench::new();
        // It knows what it has seen in any worktree, and then it builds nothing, and leaves a directory all the same.
        let script = "known={store}/$(cksum < src/one.txt | tr -d ' '); mkdir -p target; test -e $known && exit 0; \
            test -e target/built || echo 'test there_is_nothing_here ... FAILED'; touch target/built $known";
        let more = "mode = 'incremental'\nblocks = 1\nclients = { counts = [1, 3], builds = 2, arrival = 'open', every_seconds = 0.1 }";
        let run = bench.run(&bench.scenario(more, EDIT, &[("S0", script)]));
        assert_eq!(run.samples.len(), 2 + 6);
        assert!(run.samples.iter().all(|it| it.tests.is_none()), "{:?}", run.samples);
    }

    #[test]
    fn on_a_schedule_a_slow_setup_pays_for_its_queue() {
        let bench = Bench::new();
        let more =
            "mode = 'noop'\nblocks = 1\nclients = { counts = [1], builds = 4, arrival = 'open', every_seconds = 0.1 }";
        let run = bench.run(&bench.scenario(more, "", &[("slow", "sleep 0.3")]));
        let latencies: Vec<f64> = run.samples.iter().map(|sample| sample.latency_s).collect();
        assert!(latencies[3] > latencies[0] + 0.5, "{latencies:?}");
        assert!(run.samples.iter().all(|sample| sample.wall_s >= 0.3));
    }
}
