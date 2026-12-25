//! What a run leaves behind: one line that says what was asked and where, and one line for each sample.
//!
//! Lines are only ever added, each in one piece and written to the disk before the next build starts.
//! Whatever happens to a run, the samples it had are still there.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::machine::Thermal;
use crate::privacy::Private;
use crate::scenario::{Arrival, Mode, Step};
use crate::stats::Spread;

/// The version of both kinds of line. We refuse to read any other.
pub const VERSION: u32 = 1;

/// What was asked, and where it was measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Header {
    /// The name of the run, which every sample repeats.
    pub run: String,
    /// When it started, in universal time.
    pub started: String,
    /// The question.
    pub question: String,
    /// What depends on the answer.
    pub decision: String,
    /// The result that would change our mind.
    pub would_change_it: String,
    /// The workload at its commit, `name@commit`.
    pub workload: String,
    /// The state from which every sample starts.
    pub mode: Mode,
    /// The setups, in the order of the scenario.
    pub setups: Vec<SetupUsed>,
    /// The setup that the others are compared with.
    pub baseline: String,
    /// The edits, in the order of the scenario.
    pub edits: Vec<EditUsed>,
    /// The steps of a life, in their order.
    #[serde(default)]
    pub steps: Vec<Step>,
    /// Blocks that were planned, without the warm-up.
    pub blocks: usize,
    /// Warm-up blocks before those.
    pub warmup: usize,
    /// Decides every order.
    pub seed: u64,
    /// Commands that took longer were stopped.
    pub timeout_s: f64,
    /// Whether results were compared with those of a clean build, or in a life with those of the baseline.
    pub checked: bool,
    /// Why the machine was not quiet, if it was told to measure anyway.
    pub noise: Vec<String>,
    /// Seconds between builds in the trace that the clients follow, if they follow one.
    pub think: Option<Spread>,
    /// Seconds that measuring adds to each sample.
    pub overhead_s: f64,
    /// The machine, the system and its tools.
    pub environment: Map<String, Value>,
}

/// One way of building, as it was run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupUsed {
    /// Its name.
    pub name: String,
    /// What was timed.
    pub command: Vec<String>,
    /// What built everything before that, if it was not the same.
    #[serde(default)]
    pub build: Option<Vec<String>>,
    /// What ended when stock Rust had confirmed the answer, if the setup answers before that.
    #[serde(default)]
    pub confirm: Option<Vec<String>>,
    /// The variables it had, besides the basic ones.
    pub env: BTreeMap<String, String>,
    /// What `rustc -vV` said there.
    pub rustc: String,
    /// What `cargo -V` said there.
    pub cargo: String,
    /// The oldest macOS that what it builds runs on.
    pub oldest_macos: String,
}

/// One edit, as it was applied.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditUsed {
    /// Its name.
    pub name: String,
    /// What was measured is undoing it.
    pub back: bool,
    /// It was different each time, so no cache can have seen its result before.
    pub varied: bool,
}

/// One build, whatever became of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// The name of the run.
    pub run: String,
    /// Its block, from 0. Warm-up blocks come first.
    pub block: usize,
    /// The setup.
    pub setup: String,
    /// The workload at its commit.
    pub workload: String,
    /// The edit that came before, if there was one.
    pub edit: Option<String>,
    /// The state from which it started.
    pub mode: Mode,
    /// The step, in a life.
    #[serde(default)]
    pub step: Option<String>,
    /// How many clients were building at once.
    pub clients: usize,
    /// Which of them asked for this one, from 0.
    pub client: usize,
    /// How the clients asked, when there are several.
    pub arrival: Option<Arrival>,
    /// When it started, in seconds from the start of its case in this block.
    pub started_s: f64,
    /// From the moment the edit is in place, or the command starts, until the command ends.
    pub wall_s: f64,
    /// From the moment it was due. The same as `wall_s` unless it had to wait for its turn.
    pub latency_s: f64,
    /// Processor time in user code, of the command and everything it waited for.
    pub user_s: f64,
    /// Processor time in the system, of the same.
    pub system_s: f64,
    /// Processor time of what works in the background, since the last sample ended until it was quiet.
    pub daemon_s: Option<f64>,
    /// How long it kept working in the background after the command ended.
    pub settled_after_s: Option<f64>,
    /// From the moment it was due until stock Rust had said the last word, if the setup answers before that.
    pub confirmed_s: Option<f64>,
    /// The exit code of whoever waited for that word.
    pub confirmed_exit: Option<i32>,
    /// Processor time of the whole machine since the last sample ended until everything was quiet. What nobody can put
    /// down to one process is here too, and so is the harness.
    pub machine_s: Option<f64>,
    /// How much more of the disk was in use then than before the life began, or before its case began in this block.
    pub disk_delta_bytes: Option<i64>,
    /// What the command said about its tests, if it said anything.
    pub tests: Option<Tests>,
    /// The highest sum of the memory of everything that was running for us, when the command lasted enough to see it.
    pub peak_footprint_bytes: Option<u64>,
    /// How many threads of all that wanted to run at once, whether or not there was a processor for each: the average
    /// while the command ran.
    #[serde(default)]
    pub threads: Option<f64>,
    /// The same, when they were the most.
    #[serde(default)]
    pub most_threads: Option<u64>,
    /// How it ended.
    pub ended: Ended,
    /// Its exit code, if it ended by itself.
    pub exit: Option<i32>,
    /// Whether stock Rust says the same: in a clean build, in the baseline, or when it confirmed it. Unknown if nobody
    /// checked.
    pub correct: Option<bool>,
    /// It does not count.
    pub warmup: bool,
    /// The machine was not quiet: it never supports a claim.
    pub noisy: bool,
    /// Seconds of the first launch of the program that was built.
    pub first_launch_s: Option<f64>,
    /// Seconds of the second.
    pub second_launch_s: Option<f64>,
    /// The linker that made that program, as the program says.
    pub linker: Option<String>,
    /// Load average before it started.
    pub load_before: Option<f64>,
    /// Swap in use before.
    pub swap_before_bytes: Option<u64>,
    /// How much it had grown after.
    pub swap_delta_bytes: Option<i64>,
    /// Memory that held compressed memory before.
    pub compressor_before_bytes: Option<u64>,
    /// How much it had grown after.
    pub compressor_delta_bytes: Option<i64>,
    /// How hot the machine was before.
    pub thermal_before: Option<Thermal>,
    /// How hot it was after.
    pub thermal_state: Option<Thermal>,
    /// Processor time that the harness itself used meanwhile.
    pub harness_cpu_s: f64,
}

/// What a command said about its tests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tests {
    /// How many have a result, reused ones included.
    pub ran: usize,
    /// How many of those have a result from before.
    #[serde(default)]
    pub reused: usize,
    /// How many did not run because their author asked for that.
    pub ignored: usize,
    /// The ones that failed.
    #[serde(deserialize_with = "names")]
    pub failed: Vec<String>,
}

/// Chispa also says in which program each one is.
fn names<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Failed {
        Name(String),
        Of { name: String },
    }
    let name = |it| match it {
        Failed::Name(name) | Failed::Of { name } => name,
    };
    Ok(Vec::<Failed>::deserialize(from)?.into_iter().map(name).collect())
}

impl Tests {
    /// Hears one line of `cargo test`.
    fn count(&mut self, line: &str) {
        let Some((name, result)) = line.strip_prefix("test ").and_then(|it| it.rsplit_once(" ... ")) else { return };
        // Some say why they are ignored, after a comma.
        match result.split([',', ' ']).next() {
            Some("ok") => self.ran += 1,
            Some("ignored") => self.ignored += 1,
            Some("FAILED") => {
                self.ran += 1;
                self.failed.push(name.to_owned());
            }
            _ => {}
        }
    }

    /// Whether another one is about as many tests, with the same ones failing.
    pub fn say_the_same_as(&self, other: &Self) -> bool {
        let failed = |it: &Self| it.failed.iter().cloned().collect::<BTreeSet<_>>();
        (self.ran, self.ignored, failed(self)) == (other.ran, other.ignored, failed(other))
    }
}

/// Listens to a command that runs tests, line by line.
#[derive(Debug, Default)]
pub struct Listener {
    counted: Tests,
    said: Option<Tests>,
}

impl Listener {
    /// Hears a line. If it is JSON with a summary of the tests, that counts and not the lines.
    pub fn hear(&mut self, line: &str) {
        #[derive(Deserialize)]
        struct Message {
            tests: Tests,
        }
        match line.starts_with('{').then(|| serde_json::from_str::<Message>(line)) {
            Some(Ok(message)) => self.said = Some(message.tests),
            _ => self.counted.count(line),
        }
    }

    /// What it knows, if anybody said anything.
    pub fn tests(self) -> Option<Tests> {
        self.said.or_else(|| (self.counted != Tests::default()).then_some(self.counted))
    }
}

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    /// By itself, with an exit code.
    Exited,
    /// Somebody or something killed it.
    Killed,
    /// It took too long and we stopped it.
    TimedOut,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "schema")]
enum Line {
    #[serde(rename = "chispa-bench/run")]
    Run {
        version: u32,
        #[serde(flatten)]
        header: Box<Header>,
    },
    #[serde(rename = "chispa-bench/sample")]
    Sample {
        version: u32,
        #[serde(flatten)]
        sample: Box<Sample>,
    },
}

/// A file of results that is being written.
#[derive(Debug)]
pub struct Writer {
    file: File,
    private: Private,
}

impl Writer {
    /// Starts a file. It never writes over another one.
    pub fn create(path: &Path, header: &Header, private: Private) -> io::Result<Self> {
        let mut writer = Self { file: File::create_new(path)?, private };
        writer.add(&Line::Run { version: VERSION, header: Box::new(header.clone()) })?;
        Ok(writer)
    }

    /// Adds a sample. When it comes back the sample is on the disk.
    pub fn append(&mut self, sample: &Sample) -> io::Result<()> {
        self.add(&Line::Sample { version: VERSION, sample: Box::new(sample.clone()) })
    }

    fn add(&mut self, line: &Line) -> io::Result<()> {
        let mut line = serde_json::to_value(line)?;
        self.private.hide(&mut line);
        self.file.write_all(format!("{line}\n").as_bytes())?;
        self.file.sync_data()
    }
}

/// A file of results that has been read.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// What was asked and where.
    pub header: Header,
    /// Every sample, in the order in which they were measured.
    pub samples: Vec<Sample>,
    /// The last line was cut short, as when the disk is full or the power goes.
    pub cut: bool,
}

impl Run {
    /// Reads what [`Writer`] wrote. Says which line is wrong and why.
    pub fn read(text: &str) -> Result<Self, String> {
        let (whole, rest) = text.split_at(text.rfind('\n').map_or(0, |end| end + 1));
        let mut lines = whole.lines().enumerate();
        let mut next = || {
            let (number, line) = lines.next()?;
            Some(Line::read(line).map_err(|error| format!("line {}: {error}", number + 1)))
        };
        let Some(Line::Run { header, .. }) = next().transpose()? else {
            return Err("line 1: it does not say what was asked and where".into());
        };
        let mut samples = Vec::new();
        while let Some(line) = next() {
            match line? {
                Line::Sample { sample, .. } => samples.push(*sample),
                Line::Run { .. } => return Err("there are two runs in one file".into()),
            }
        }
        Ok(Self { header: *header, samples, cut: !rest.is_empty() })
    }
}

impl Line {
    fn read(line: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Stamp {
            version: u32,
        }
        let Stamp { version } = serde_json::from_str(line).map_err(|error| error.to_string())?;
        if version != VERSION {
            return Err(format!("it is version {version}, and we read version {VERSION}"));
        }
        serde_json::from_str(line).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn header() -> Header {
        let setup = |name: &str| SetupUsed {
            name: name.into(),
            command: vec!["cargo".into(), "build".into()],
            build: None,
            confirm: None,
            env: BTreeMap::new(),
            rustc: "rustc 1.100.1".into(),
            cargo: "cargo 1.100.1".into(),
            oldest_macos: "11.0".into(),
        };
        Header {
            run: "0007".into(),
            started: "2027-01-01T00:00:00Z".into(),
            question: "Is it faster?".into(),
            decision: "Whether to use it".into(),
            would_change_it: "It is not".into(),
            workload: "tiny@0123".into(),
            mode: Mode::Incremental,
            setups: vec![setup("S0"), setup("S1")],
            baseline: "S0".into(),
            edits: vec![EditUsed { name: "E1".into(), back: false, varied: true }],
            steps: Vec::new(),
            blocks: 10,
            warmup: 1,
            seed: 1,
            timeout_s: 600.0,
            checked: true,
            noise: Vec::new(),
            think: None,
            overhead_s: 0.001,
            environment: Map::new(),
        }
    }

    pub(crate) fn sample(block: usize, setup: &str, wall_s: f64) -> Sample {
        Sample {
            run: "0007".into(),
            block,
            setup: setup.into(),
            workload: "tiny@0123".into(),
            edit: Some("E1".into()),
            mode: Mode::Incremental,
            step: None,
            clients: 1,
            client: 0,
            arrival: None,
            started_s: 0.0,
            wall_s,
            latency_s: wall_s,
            user_s: wall_s,
            system_s: 0.0,
            daemon_s: None,
            settled_after_s: None,
            confirmed_s: None,
            confirmed_exit: None,
            machine_s: Some(wall_s),
            disk_delta_bytes: Some(0),
            tests: None,
            peak_footprint_bytes: Some(1 << 20),
            threads: Some(1.0),
            most_threads: Some(2),
            ended: Ended::Exited,
            exit: Some(0),
            correct: Some(true),
            warmup: false,
            noisy: false,
            first_launch_s: None,
            second_launch_s: None,
            linker: None,
            load_before: Some(1.0),
            swap_before_bytes: Some(0),
            swap_delta_bytes: Some(0),
            compressor_before_bytes: Some(0),
            compressor_delta_bytes: Some(0),
            thermal_before: Some(Thermal::Nominal),
            thermal_state: Some(Thermal::Nominal),
            harness_cpu_s: 0.0,
        }
    }

    fn written(samples: &[Sample]) -> String {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("0007.jsonl");
        let mut writer = Writer::create(&path, &header(), Private::default()).unwrap();
        for sample in samples {
            writer.append(sample).unwrap();
        }
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn what_is_written_can_be_read() {
        let samples = [sample(0, "S1", 1.5), sample(0, "S0", 2.5)];
        let run = Run::read(&written(&samples)).unwrap();
        assert_eq!((run.header, run.cut), (header(), false));
        assert_eq!(run.samples, samples);
    }

    #[test]
    fn a_sample_is_a_line_with_the_names_of_the_protocol() {
        let text = written(&[sample(3, "S1", 1.5)]);
        let lines: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(
            (lines.len(), &lines[0]["schema"], &lines[1]["schema"]),
            (2, &"chispa-bench/run".into(), &"chispa-bench/sample".into())
        );
        assert!(lines.iter().all(|line| line["version"] == 1));
        for name in [
            "run",
            "block",
            "setup",
            "workload",
            "edit",
            "mode",
            "wall_s",
            "user_s",
            "system_s",
            "peak_footprint_bytes",
            "threads",
            "exit",
            "correct",
            "warmup",
            "noisy",
            "load_before",
            "swap_delta_bytes",
            "thermal_state",
        ] {
            assert!(lines[1].get(name).is_some(), "{name}");
        }
        assert_eq!((&lines[1]["mode"], &lines[1]["thermal_state"]), (&"incremental".into(), &"nominal".into()));
    }

    fn heard(said: &str) -> Option<Tests> {
        let mut listener = Listener::default();
        said.lines().for_each(|line| listener.hear(line));
        listener.tests()
    }

    const CARGO: &str = "\
     Running unittests src/lib.rs (target/debug/deps/leaf-0a1b)

running 5 tests
test adds ... ok
test net::slow ... ignored, it needs the network
test net::old ... ignored
test never - should panic ... ok
test src/lib.rs - two (line 3) ... FAILED
test result: FAILED. 2 passed; 1 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s
error: test failed, to rerun pass `--doc`
test that nobody runs
";

    #[test]
    fn the_tests_of_cargo_are_counted() {
        let failed = vec!["src/lib.rs - two (line 3)".to_owned()];
        assert_eq!(heard(CARGO), Some(Tests { ran: 3, reused: 0, ignored: 2, failed }));
        assert_eq!(heard("running 0 tests\ntest result: ok. 0 passed\n{\"tests\""), None);
    }

    /// Chispa may answer about tests that it did not have to run, and then it prints nothing about each one.
    #[test]
    fn whoever_sums_up_the_tests_is_believed_wherever_the_summary_comes() {
        let summary = r#"{"schema":1,"verdict":"provisional_fail","tests":{"ran":9,"reused":4,"ignored":2,"failed":[{"program":"src/lib.rs","name":"net::one"}],"unstable":[]}}"#;
        let tests = Some(Tests { ran: 9, reused: 4, ignored: 2, failed: vec!["net::one".into()] });
        assert_eq!(
            [heard(&format!("{CARGO}{summary}")), heard(&format!("{summary}\n{CARGO}"))],
            [tests.clone(), tests]
        );
    }

    #[test]
    fn it_does_not_matter_who_ran_a_test_but_it_does_which_one_failed() {
        let tests = |ran, reused, failed: &[&str]| Tests {
            ran,
            reused,
            ignored: 1,
            failed: failed.iter().map(|it| (*it).to_owned()).collect(),
        };
        assert!(tests(9, 0, &["a", "b"]).say_the_same_as(&tests(9, 7, &["b", "a"])));
        assert!(!tests(9, 0, &["a"]).say_the_same_as(&tests(9, 0, &["b"])));
        assert!(!tests(9, 0, &[]).say_the_same_as(&tests(8, 0, &[])));
    }

    #[test]
    fn samples_survive_a_line_that_was_cut_short() {
        let text = written(&[sample(0, "S1", 1.5), sample(0, "S0", 2.5)]);
        for keep in [text.len() - 1, text.len() - 40] {
            let run = Run::read(&text[..keep]).unwrap();
            assert_eq!((run.samples.len(), run.cut), (1, true), "{keep} of {}", text.len());
        }
    }

    #[test]
    fn a_wrong_line_in_the_middle_is_not_overlooked() {
        let text = written(&[sample(0, "S1", 1.5), sample(0, "S0", 2.5)]);
        let error = Run::read(&text.replacen("\"block\":0", "\"block\":\"x\"", 1)).unwrap_err();
        assert!(error.starts_with("line 2: "), "{error}");
        assert!(Run::read(&text.replace("\"version\":1", "\"version\":9")).unwrap_err().contains("version 9"));
        assert!(Run::read(text.split_once('\n').unwrap().1).is_err(), "without a header");
        assert!(Run::read("").is_err());
    }

    #[test]
    fn results_are_never_written_over() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("0007.jsonl");
        Writer::create(&path, &header(), Private::default()).unwrap();
        let again = Writer::create(&path, &header(), Private::default()).unwrap_err();
        assert_eq!(again.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn nothing_private_is_written() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("0007.jsonl");
        let private = Private::read(Some("/Users/ana".into()), &|_| Some("ana".into()));
        let mut header = header();
        header.setups[0].env.insert("RUSTC_WRAPPER".into(), "/Users/ana/work/wrapper".into());
        let mut writer = Writer::create(&path, &header, private).unwrap();
        writer.append(&Sample { setup: "ana".into(), ..sample(0, "", 1.0) }).unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        assert!(!text.contains("ana") && text.contains("~/…/wrapper"), "{text}");
    }
}
