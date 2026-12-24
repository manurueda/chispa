//! Runs a scenario from beginning to end.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::clock::Clock;
use crate::machine::{self, Machine};
use crate::plan::{self, Block};
use crate::privacy::Private;
use crate::random::Random;
use crate::results::{EditUsed, Header, Writer};
use crate::scenario::Scenario;
use crate::{overhead, readiness};

mod asking;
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
        Err(Halt::Broken(why)) => Err(why),
    }
}

/// Why a run ends before its time.
#[derive(Debug)]
enum Halt {
    Stopped,
    Broken(String),
}

impl From<String> for Halt {
    fn from(why: String) -> Self {
        Self::Broken(why)
    }
}

fn measure_all(request: &Request, world: &World) -> Result<(), Halt> {
    let (vitals, conditions) = (world.machine.vitals(), world.machine.conditions());
    let noise = readiness::problems(&vitals, &conditions, world.machine.cores());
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
        blocks: scenario.blocks,
        warmup: scenario.warmup,
        seed: request.seed,
        timeout_s: scenario.timeout_seconds,
        checked: scenario.correct.is_some(),
        noise,
        think: asking.think(),
        overhead_s: overhead::seconds(world.stop)?,
        environment: site.environment(&vitals, &conditions),
    };
    let private = Private::read(std::env::var("HOME").ok(), &machine::ask);
    let mut results = Writer::create(request.results, &header, private)
        .map_err(|error| format!("{}: {error}", request.results.display()))?;

    let mut noisy = request.noisy;
    let mut random = Random::new(request.seed);
    for block in plan::blocks(&asking.cases(scenario), scenario.warmup, scenario.blocks, &mut random) {
        let problems = readiness::problems_while_measuring(&world.machine.conditions());
        if !noisy && !problems.is_empty() {
            (world.say)(&format!("from here on every sample is marked as noisy: {}", problems.join("; ")));
            noisy = true;
        }
        for case in &block.cases {
            let turns = asking.turns(scenario, &block, case, request.seed)?;
            site.round(&Round { block: &block, case, noisy }, &turns, &mut results)?;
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
struct Round<'a> {
    block: &'a Block<Case>,
    case: &'a Case,
    noisy: bool,
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;

    use tempfile::TempDir;

    use super::*;
    use crate::clock::ThisClock;
    use crate::daemon::{self, Daemon};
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

        fn cores(&self) -> usize {
            16
        }
    }

    struct Busy;

    impl Machine for Busy {
        fn vitals(&self) -> Vitals {
            Vitals { load: Some(33.0), ..Quiet.vitals() }
        }

        fn conditions(&self) -> Conditions {
            Quiet.conditions()
        }

        fn cores(&self) -> usize {
            16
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
            assert!(left.iter().all(|name| name == "door"), "{left:?}");
            let status = std::process::Command::new("git")
                .current_dir(self.tiny.path())
                .args(["status", "--porcelain"])
                .output();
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
        assert_eq!(run.header.setups.iter().map(|it| it.oldest_macos.as_str()).collect::<Vec<_>>(), ["11.0", "13.5"]);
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

    #[test]
    fn a_busy_machine_is_refused_unless_somebody_insists() {
        let bench = Bench::new();
        let scenario = bench.scenario("mode = 'noop'\nblocks = 2", "", &[("S0", COPY)]);
        let error = bench.run_on(&Busy, &scenario, false).unwrap_err();
        assert!(error.contains("33.0") && error.contains("--noisy"), "{error}");
        assert!(!bench.results().exists());
        assert_eq!(bench.run_on(&Busy, &scenario, true), Ok(End::Complete));
        let run = bench.read();
        assert!(run.header.noise[0].contains("33.0"));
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
        let trace = "{\"trace\": 1}\n".to_owned()
            + r#"{"at": 0, "client": 0, "edit": null, "lines": 0, "crate": null, "command": "test", "result": "passed", "seconds": 1}"#
            + "\n"
            + r#"{"at": 1.05, "client": 0, "edit": null, "lines": 0, "crate": null, "command": "test", "result": "passed", "seconds": 1}"#;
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
    fn on_a_schedule_a_slow_setup_pays_for_its_queue() {
        let bench = Bench::new();
        let more =
            "mode = 'noop'\nblocks = 1\nclients = { counts = [1], builds = 4, arrival = 'open', every_seconds = 0.1 }";
        let run = bench.run(&bench.scenario(more, "", &[("slow", "sleep 0.3")]));
        let latencies: Vec<f64> = run.samples.iter().map(|sample| sample.latency_s).collect();
        assert!(latencies[3] > latencies[0] + 0.5, "{latencies:?}");
        assert!(run.samples.iter().all(|sample| sample.wall_s >= 0.3));
    }

    #[test]
    fn a_trace_is_replayed_with_the_builds_that_nobody_waited_for() {
        let bench = Bench::new();
        let trace = "{\"trace\": 1}\n".to_owned()
            + r#"{"at": 0, "client": 4, "edit": "E1", "lines": 1, "crate": 0, "command": "test", "result": "superseded", "seconds": 0.2}"#
            + "\n"
            + r#"{"at": 0.2, "client": 4, "edit": "E1", "lines": 1, "crate": 0, "command": "test", "result": "passed", "seconds": 1}"#;
        fs::write(bench.directory.path().join("day.jsonl"), trace).unwrap();
        let more = "mode = 'incremental'\nblocks = 1\nclients = { arrival = 'replay', trace = 'day.jsonl' }";
        let slow = "grep -q 'limit = 7' src/one.txt || sleep 0.6";
        let run = bench.run(&bench.scenario(more, EDIT, &[("S0", slow)]));
        assert_eq!(run.samples.iter().map(|it| it.ended).collect::<Vec<_>>(), [Ended::Superseded, Ended::Exited]);
    }
}
