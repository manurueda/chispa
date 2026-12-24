//! Real processes, many at once, and some of them killed.
//!
//! What runs is checked with locks of our own, of another kind, so that the crate is not its own witness.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::{self, Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, thread};

use chispa_permits::{Capacity, Permit, Permits, Priority, Request, Turn};
use tempfile::TempDir;

const GB: u64 = 1 << 30;
const MACHINE: Capacity = Capacity { cores: 4, bytes: 8 * GB };
/// For what must happen much sooner. If it does not, the test fails instead of hanging.
const LATE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
struct Job {
    name: &'static str,
    client: u32,
    cores: u32,
    gb: u64,
    priority: Priority,
    rounds: u32,
    millis: u64,
}

const JOB: Job = Job { name: "job", client: 1, cores: 1, gb: 1, priority: Priority::Answer, rounds: 1, millis: 10 };
/// It needs the whole machine and never ends by itself.
const ALL: Job = Job { name: "all", cores: 4, gb: 8, millis: 600_000, ..JOB };

/// The program that the other tests start. When it is run as a test, it has nothing to do.
#[test]
fn worker() {
    let (Ok(dir), Ok(job)) = (env::var("WORKER_DIR"), env::var("WORKER_JOB")) else { return };
    let dir = Path::new(&dir);
    let fields: Vec<_> = job.split(' ').collect();
    let number = |at: usize| fields[at].parse::<u64>().unwrap();
    let priority = [Priority::Answer, Priority::Awaited, Priority::Background, Priority::Idle][number(4) as usize - 1];
    for _ in 0..number(5) {
        let start = Instant::now();
        let request = Request {
            name: fields[0].into(),
            client: number(1) as u32,
            cores: number(2) as u32,
            bytes: Some(number(3) * GB),
            priority,
        };
        let Turn::Now(permit) = permits(dir).ask(request, Duration::MAX).unwrap() else { unreachable!() };
        let waited = start.elapsed();
        let running = Running::begin(dir, number(2), number(3));
        let line = format!("{} {} {} {}\n", fields[0], running.cores, running.gb, waited.as_micros());
        OpenOptions::new().append(true).create(true).open(dir.join("log")).unwrap().write_all(line.as_bytes()).unwrap();
        thread::sleep(Duration::from_millis(number(6)));
        drop(running);
        drop(permit);
    }
}

/// A job that runs: a file that is locked while it does, whatever happens to its process.
struct Running {
    /// Everything that was running when it began, with itself.
    cores: u64,
    gb: u64,
    _file: File,
}

impl Running {
    fn begin(dir: &Path, cores: u64, gb: u64) -> Self {
        let one_at_a_time = File::create(dir.join("counting")).unwrap();
        one_at_a_time.lock().unwrap();
        let ours = dir.join("running").join(format!("{} {cores} {gb}", process::id()));
        let file = File::create(&ours).unwrap();
        file.lock().unwrap();
        let mut running = Self { cores: 0, gb: 0, _file: file };
        for path in fs::read_dir(dir.join("running")).unwrap().map(|it| it.unwrap().path()) {
            if path != ours && File::open(&path).unwrap().try_lock().is_ok() {
                fs::remove_file(path).unwrap();
                continue;
            }
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            let numbers: Vec<u64> = name.split(' ').map(|it| it.parse().unwrap()).collect();
            running.cores += numbers[1];
            running.gb += numbers[2];
        }
        running
    }
}

fn permits(dir: &Path) -> Permits {
    Permits::new(dir.join("permits"), MACHINE)
}

fn place() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("running")).unwrap();
    dir
}

/// A process that is killed when the test ends, however it ends.
struct Worker(Child);

impl Worker {
    fn command(dir: &TempDir, job: Job) -> Command {
        let Job { name, client, cores, gb, priority, rounds, millis } = job;
        let mut command = Command::new(env::current_exe().unwrap());
        command.args(["worker", "--exact", "--nocapture"]).stdout(Stdio::null()).env("WORKER_DIR", dir.path());
        command.env("WORKER_JOB", format!("{name} {client} {cores} {gb} {} {rounds} {millis}", priority as u8));
        command
    }

    fn start(dir: &TempDir, job: Job) -> Self {
        Self(Self::command(dir, job).spawn().unwrap())
    }

    /// Starts it, and comes back when its claim is in the table.
    fn queue(dir: &TempDir, job: Job) -> Self {
        let worker = Self::start(dir, job);
        let is_there = || permits(dir.path()).claims().unwrap().iter().any(|it| it.process == worker.0.id());
        assert!(eventually(is_there), "{} never asked", job.name);
        worker
    }

    fn signal(&self, name: &str) {
        assert!(Command::new("kill").args([name, &self.0.id().to_string()]).status().unwrap().success());
    }

    fn succeeds(mut self) -> bool {
        self.0.wait().unwrap().success()
    }
}

impl Drop for Worker {
    /// With SIGKILL.
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn eventually(what: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !what() {
        if start.elapsed() > LATE {
            return false;
        }
        thread::sleep(Duration::from_millis(2));
    }
    true
}

/// What the jobs wrote when they started: their name, all the cores and GB in use, and the microseconds
/// that they had waited.
fn log(dir: &TempDir) -> Vec<(String, u64, u64, u64)> {
    let text = fs::read_to_string(dir.path().join("log")).unwrap_or_default();
    let line = |line: &str| {
        let fields: Vec<_> = line.split(' ').collect();
        let number = |at: usize| fields[at].parse().unwrap();
        (fields[0].to_owned(), number(1), number(2), number(3))
    };
    text.lines().map(line).collect()
}

fn started(dir: &TempDir) -> Vec<String> {
    log(dir).into_iter().map(|it| it.0).collect()
}

fn everything(dir: &TempDir, patience: Duration) -> Option<Permit> {
    let bytes = Some(8 * GB);
    let request = Request { name: "test".into(), client: 0, cores: 4, bytes, priority: Priority::Answer };
    match permits(dir.path()).ask(request, patience).unwrap() {
        Turn::Now(permit) => Some(permit),
        Turn::NotYet(_) => None,
    }
}

#[test]
fn killing_at_random_never_exceeds_the_total_and_loses_nothing() {
    let dir = place();
    let mut seed = 11_u64;
    let mut below = |limit: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % limit
    };
    let mut worker = |at: usize| {
        let (client, gb) = (1 + at as u32 % 3, [1, 1, 3][below(3)]);
        Worker::start(&dir, Job { client, gb, rounds: 1000, millis: 5 + below(15) as u64, ..JOB })
    };
    let mut workers: Vec<_> = (0..15).map(&mut worker).collect();
    for turn in 0..60 {
        thread::sleep(Duration::from_millis(25));
        let victim = turn * 7 % workers.len();
        drop(std::mem::replace(&mut workers[victim], worker(victim)));
    }
    let running = permits(dir.path()).claims().unwrap();
    drop(workers);
    assert!(everything(&dir, Duration::from_secs(1)).is_some(), "all of it is back within a second");

    let log = log(&dir);
    let (cores, gb) = (log.iter().map(|it| it.1).max().unwrap(), log.iter().map(|it| it.2).max().unwrap());
    println!("{} jobs in {} claims at the end; at most {cores} cores and {gb} GB at once", log.len(), running.len());
    // Four cores, and one more for each build that had nothing running when they were all taken.
    assert!(cores <= 6 && gb <= 8, "{cores} cores and {gb} GB");
    // If this machine is short of memory right now, they get less.
    let level = Command::new("sysctl").args(["-n", "kern.memorystatus_vm_pressure_level"]).output();
    if !(cfg!(target_os = "macos") && level.is_ok_and(|it| it.stdout != b"1\n")) {
        assert!(cores >= 4 && gb >= 6, "all of it is used: {cores} cores and {gb} GB");
    }
    assert!(log.len() > 200, "and they did something");
}

#[test]
fn what_a_killed_process_held_starts_the_next_one_within_a_second() {
    let dir = place();
    for round in 1..=5 {
        let holder = Worker::queue(&dir, ALL);
        assert!(eventually(|| started(&dir).len() == 2 * round - 1));
        let _next = Worker::queue(&dir, Job { name: "next", cores: 4, ..JOB });
        let start = Instant::now();
        holder.signal("-KILL");
        assert!(eventually(|| started(&dir).len() == 2 * round));
        println!("the next one started {:?} after the order to kill", start.elapsed());
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}

#[test]
fn urgent_goes_first_and_then_who_came_first() {
    let dir = place();
    let all = everything(&dir, LATE).unwrap();
    let job = |name, priority| Worker::queue(&dir, Job { name, client: 0, cores: 4, priority, ..JOB });
    let _workers = [
        job("shadow", Priority::Idle),
        job("quiet", Priority::Background),
        job("confirmation", Priority::Awaited),
        job("first", Priority::Answer),
        job("second", Priority::Answer),
    ];
    let claims = permits(dir.path()).claims().unwrap();
    let names: Vec<_> = claims.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(names, ["test", "first", "second", "confirmation", "quiet", "shadow"]);
    drop(all);
    assert!(eventually(|| started(&dir).len() == 5));
    assert_eq!(started(&dir), names[1..]);
}

#[test]
fn a_small_build_hardly_waits_for_a_large_one_and_everybody_finishes() {
    let dir = place();
    let large = (0..10).map(|_| Worker::start(&dir, Job { name: "large", rounds: 20, millis: 20, ..JOB }));
    let large: Vec<_> = large.collect();
    assert!(eventually(|| started(&dir).len() > 20));
    let small = Worker::start(&dir, Job { name: "small", client: 2, rounds: 10, ..JOB });
    assert!(small.succeeds());
    assert!(large.into_iter().all(Worker::succeeds));
    let log = log(&dir);
    assert_eq!(log.len(), 10 * 20 + 10);
    let waits: Vec<_> = log.iter().filter(|it| it.0 == "small").map(|it| it.3).collect();
    println!("microseconds that each job of the small one waited: {waits:?}");
    assert!(waits.iter().sum::<u64>() < 1_000_000, "{waits:?}");
}

#[test]
fn who_is_killed_or_stopped_while_it_waits_holds_up_nobody() {
    let dir = place();
    let all = everything(&dir, LATE).unwrap();
    let job = |name| Worker::queue(&dir, Job { name, client: 0, cores: 4, ..JOB });
    let (killed, stopped, _last) = (job("killed"), job("stopped"), job("last"));
    drop(killed);
    stopped.signal("-STOP");
    drop(all);
    assert!(eventually(|| started(&dir) == ["last"]));
    stopped.signal("-CONT");
    assert!(eventually(|| started(&dir) == ["last", "stopped"]));
}

#[test]
fn what_a_permit_covers_does_not_wait_for_it() {
    let dir = place();
    let all = everything(&dir, LATE).unwrap();
    let mut command = Worker::command(&dir, Job { name: "inside", cores: 2, gb: 4, ..JOB });
    all.cover(&mut command).unwrap();
    let start = Instant::now();
    assert!(Worker(command.spawn().unwrap()).succeeds());
    assert!(start.elapsed() < LATE / 4, "it does not fit next to the other, so it would have waited half a minute");
}
