//! What only real processes can show: they are killed, they die holding locks, and all they share is
//! the files.

use std::collections::HashSet;
use std::env;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::MetadataExt;
use std::os::unix::thread::JoinHandleExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime};

use chispa_store::{Digest, Store};
use chispa_vandal::Dice;

const KEYS: u64 = 10;

#[test]
fn whenever_they_are_killed_all_that_others_see_is_whole() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    fs::create_dir(dir.path().join("out")).unwrap();
    let mut dice = Dice(chispa_vandal::seed(1));
    let (mut published, mut interrupted, mut deleted) = (0, 0, 0);
    for round in 0..40 {
        // Everything looks old, so what the first two do not use in time is what the third one deletes.
        let old: Vec<_> =
            ["blobs", "records"].iter().flat_map(|it| files(&dir.path().join("store").join(it))).collect();
        old.iter().for_each(|file| make_old(file));
        let parts = ["churn", "churn", "make room"];
        let workers: Vec<_> =
            parts.iter().zip(0..).map(|(part, it)| Worker::start(part, dir.path(), round * 3 + it)).collect();
        let mut done = Vec::new();
        for worker in workers {
            thread::sleep(Duration::from_micros(dice.number() % 30_000));
            done.extend(worker.kill());
        }

        deleted += old.iter().filter(|file| !file.exists()).count();
        for line in &done {
            let [key, a, b] = numbers(line);
            assert!(store.records::<(u64, u64)>(&name(key)).contains(&(a, b)), "round {round}: lost {line}");
        }
        published += done.len();
        let mut needed = HashSet::new();
        for key in 0..KEYS {
            // The locks of the dead are gone.
            in_time(|| drop(store.flight(&name(key)).unwrap()));
            needed.extend(store.records::<(u64, u64)>(&name(key)).into_iter().flat_map(|(a, b)| [a, b]));
        }
        for number in needed {
            let to = dir.path().join("check");
            assert!(store.restore(&Digest::of(&content(number)), &to).unwrap(), "round {round}");
            assert!(fs::read(&to).unwrap() == content(number), "round {round}");
        }
        for blob in files(&dir.path().join("store/blobs")) {
            if file_name(&blob).starts_with(".chispa-") {
                interrupted += 1;
                fs::remove_file(blob).unwrap();
                continue;
            }
            let name = format!("{}{}", file_name(blob.parent().unwrap()), file_name(&blob));
            assert_eq!(Digest::of_file(&blob).unwrap().to_string(), name, "round {round}");
        }
        for out in files(&dir.path().join("out")) {
            assert!(!file_name(&out).starts_with(".chispa-"), "round {round}: nobody will ever delete {out:?}");
            let bytes = fs::read(&out).unwrap();
            let number = u64::from_le_bytes(bytes[..8].try_into().unwrap());
            assert!(bytes == content(number), "round {round}: {out:?}");
            assert_eq!(fs::metadata(&out).unwrap().mode() & 0o777, 0o644, "round {round}");
        }
    }
    println!("{published} records published, {deleted} old files deleted, {interrupted} files left half way");
    assert!(published > 0 && deleted > 0);
}

#[test]
fn those_who_publish_the_same_at_once_are_all_right() {
    let dir = tempfile::tempdir().unwrap();
    let gate = File::create(dir.path().join("gate")).unwrap();
    gate.lock().unwrap();
    let workers: Vec<_> = (0..6).map(|it| Worker::start("publish", dir.path(), it)).collect();
    gate.unlock().unwrap();
    workers.into_iter().for_each(Worker::finish);

    let store = Store::open(&dir.path().join("store")).unwrap();
    let records: HashSet<(u64, u64)> = store.records(&name(0)).into_iter().collect();
    assert_eq!(records, (0..6).flat_map(|worker| (0..15).map(move |turn| (worker, turn))).collect());
}

#[test]
fn a_flight_is_for_one_process_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("count"), "0").unwrap();
    let workers: Vec<_> = (0..5).map(|it| Worker::start("count", dir.path(), it)).collect();
    workers.into_iter().for_each(Worker::finish);
    assert_eq!(fs::read_to_string(dir.path().join("count")).unwrap(), "200", "two of them counted at once");
}

#[test]
fn a_flight_ends_when_its_process_is_killed() {
    let dir = tempfile::tempdir().unwrap();
    let holder = Worker::start("hold", dir.path(), 0);
    let store = Store::open(&dir.path().join("store")).unwrap();
    let waiting = thread::spawn(move || drop(store.flight(&name(0)).unwrap()));
    thread::sleep(Duration::from_millis(100));
    assert!(!waiting.is_finished(), "somebody else has it");
    holder.kill();
    in_time(|| waiting.join().unwrap());
}

/// Somebody can stop a build with Ctrl-Z when one of its processes is changing something.
#[test]
fn whoever_is_stopped_with_a_lock_does_not_keep_the_others_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let (source, out) = (dir.path().join("source"), dir.path().join("out"));
    fs::write(&source, "rlib").unwrap();
    let blob = store.put(&source).unwrap();
    store.record(&name(0), &"first", &[blob]).unwrap();
    let changing = ["blobs", "records"].map(|it| files(&dir.path().join("store").join(it)).remove(0));
    let locks = changing.map(|file| {
        // Whoever reads a record as old as this writes down that it is used, and that takes the lock.
        make_old(&file);
        let folder = File::open(file.parent().unwrap()).unwrap();
        folder.lock().unwrap();
        folder
    });
    in_time(|| {
        assert_eq!(store.records::<String>(&name(0)), ["first"]);
        assert!(store.restore(&blob, &out).unwrap());
        store.put(&source).unwrap_err();
        store.record(&name(0), &"second", &[]).unwrap_err();
    });
    drop(locks);
    store.record(&name(0), &"second", &[]).unwrap();
}

#[test]
fn a_signal_does_not_end_the_wait_for_a_flight() {
    extern "C" fn ignore(_: libc::c_int) {}
    // SAFETY: zero is a valid value for every field: no flags, so that system calls are interrupted
    // instead of restarted, and an empty mask.
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    action.sa_sigaction = ignore as *const () as libc::sighandler_t;
    // SAFETY: the handler does nothing, so it can run at any moment.
    assert_eq!(unsafe { libc::sigaction(libc::SIGUSR1, &action, std::ptr::null_mut()) }, 0);

    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let flight = store.flight(&name(0)).unwrap();
    let waiting = thread::spawn(move || store.flight(&name(0)).map(drop));
    for _ in 0..5 {
        thread::sleep(Duration::from_millis(20));
        // SAFETY: the thread has not been joined, so its number is still its own.
        unsafe { libc::pthread_kill(waiting.as_pthread_t() as _, libc::SIGUSR1) };
    }
    assert!(!waiting.is_finished(), "a signal ended the wait");
    drop(flight);
    in_time(|| waiting.join().unwrap().unwrap());
}

#[test]
fn what_does_not_fit_is_an_error_and_nobody_sees_it() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    store.record(&name(0), &"small", &[]).unwrap();
    Worker::start("overflow", dir.path(), 0).finish();
    assert_eq!(store.records::<String>(&name(0)), ["small"]);
    assert!(files(&dir.path().join("store/blobs")).is_empty());
    assert_eq!(files(&dir.path().join("store/records")).len(), 1);
}

#[test]
fn a_full_disk_does_not_stop_it_from_making_room() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    // To forget one of the two, the other has to be written again, and that does not fit.
    for record in ["one", "two"] {
        store.record(&name(0), &record.repeat(100_000), &[]).unwrap();
    }
    let [file] = files(&dir.path().join("store/records")).try_into().unwrap();
    make_old(&file);
    Worker::start("trim", dir.path(), fs::metadata(&file).unwrap().len() - 1).finish();
    assert!(!file.exists());
}

/// Not a test: what the other processes do. Without a part to play, nothing.
#[test]
fn worker() {
    let Ok(part) = env::var("CHISPA_STORE_PART") else { return };
    let dir = PathBuf::from(env::var_os("CHISPA_STORE_DIR").unwrap());
    let number: u64 = env::var("CHISPA_STORE_NUMBER").unwrap().parse().unwrap();
    let store = Store::open(&dir.join("store")).unwrap();
    match part.as_str() {
        "churn" => churn(&store, &dir, number),
        "publish" => publish(&store, &dir, number),
        "count" => count(&store, &dir),
        "hold" => {
            let _flight = store.flight(&name(0)).unwrap();
            println!("ready");
            thread::sleep(Duration::from_secs(600));
        }
        "overflow" => overflow(&store),
        "make room" => {
            println!("ready");
            loop {
                store.trim(200_000).unwrap();
            }
        }
        "trim" => {
            println!("ready");
            assert_eq!(store.trim(number).unwrap().left, 0);
        }
        _ => panic!("there is no part called {part}"),
    }
}

/// Stores and restores all sorts of things until somebody kills it, and says what it has published.
fn churn(store: &Store, dir: &Path, number: u64) {
    let mut dice = Dice(number + 1);
    let mut below = |limit: u64| dice.number() % limit;
    let source = dir.join(format!("source {number}"));
    println!("ready");
    loop {
        let key = below(KEYS);
        let _flight = store.flight(&name(key)).unwrap();
        if below(2) == 0 {
            let (a, b) = (below(40), below(40));
            let blobs = [a, b].map(|number| {
                fs::write(&source, content(number)).unwrap();
                store.put(&source).unwrap()
            });
            store.record(&name(key), &(a, b), &blobs).unwrap();
            println!("{key} {a} {b}");
        }
        for (a, b) in store.records::<(u64, u64)>(&name(key)).into_iter().take(3) {
            for number in [a, b] {
                let out = dir.join("out").join(below(5).to_string());
                assert!(store.restore(&Digest::of(&content(number)), &out).unwrap());
            }
        }
    }
}

/// Publishes the same blobs as everybody else, and records of its own under the same key.
fn publish(store: &Store, dir: &Path, number: u64) {
    let gate = File::open(dir.join("gate")).unwrap();
    println!("ready");
    gate.lock_shared().unwrap();
    let file = |what: &str| dir.join(format!("{what} {number}"));
    for turn in 0..15 {
        fs::write(file("source"), content(turn)).unwrap();
        let blob = store.put(&file("source")).unwrap();
        store.record(&name(0), &(number, turn), &[blob]).unwrap();
        assert!(store.records::<(u64, u64)>(&name(0)).contains(&(number, turn)));
        assert!(store.restore(&blob, &file("out")).unwrap());
        assert!(fs::read(file("out")).unwrap() == content(turn));
    }
}

/// Adds one to a number that others are changing too. Nothing but the flight keeps them apart.
fn count(store: &Store, dir: &Path) {
    println!("ready");
    for _ in 0..40 {
        let _flight = store.flight(&name(0)).unwrap();
        let count: u64 = fs::read_to_string(dir.join("count")).unwrap().parse().unwrap();
        thread::sleep(Duration::from_micros(100));
        fs::write(dir.join("count"), (count + 1).to_string()).unwrap();
    }
}

/// Runs with a limit on the size of any file it writes, which it meets half way like a full disk.
fn overflow(store: &Store) {
    println!("ready");
    store.record(&name(0), &"large".repeat(100_000), &[]).unwrap_err();
    assert_eq!(store.records::<String>(&name(0)), ["small"]);
    // It takes a file from another volume to need a copy. On a Mac, the system is on one of its own.
    let large = if cfg!(target_os = "macos") { "/usr/lib/dyld".into() } else { env::current_exe().unwrap() };
    store.put(&large).unwrap_err();
    assert!(!store.restore(&Digest::of_file(&large).unwrap(), Path::new("/nobody/looks/here")).unwrap());
}

/// Another process that plays one of the parts.
struct Worker {
    process: Child,
    output: BufReader<ChildStdout>,
}

impl Worker {
    /// Returns once it is ready.
    fn start(part: &str, dir: &Path, number: u64) -> Self {
        // The shell sets the limit for the parts that need it, and then becomes the process.
        let limit = if ["overflow", "trim"].contains(&part) { "trap '' XFSZ; ulimit -f 64; " } else { "" };
        let mut process = Command::new("/bin/sh")
            .args(["-c", &format!("{limit}exec \"$0\" \"$@\"")])
            .arg(env::current_exe().unwrap())
            .args(["worker", "--exact", "--nocapture"])
            .env("CHISPA_STORE_PART", part)
            .env("CHISPA_STORE_DIR", dir)
            .env("CHISPA_STORE_NUMBER", number.to_string())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(process.stdout.take().unwrap());
        let mut line = String::new();
        while line != "ready\n" {
            line.clear();
            assert_ne!(output.read_line(&mut line).unwrap(), 0, "{part} ended before it was ready");
        }
        Self { process, output }
    }

    /// Kills it without warning. What it said until then, without a last line cut short.
    fn kill(mut self) -> Vec<String> {
        assert!(self.process.try_wait().unwrap().is_none(), "it ended by itself");
        self.process.kill().unwrap();
        self.process.wait().unwrap();
        let mut said = String::new();
        self.output.read_to_string(&mut said).unwrap();
        said.split_inclusive('\n').filter_map(|line| line.strip_suffix('\n')).map(str::to_owned).collect()
    }

    fn finish(mut self) {
        let mut said = String::new();
        self.output.read_to_string(&mut said).unwrap();
        assert!(self.process.wait().unwrap().success(), "{said}");
    }
}

/// Fails if it takes too long, instead of waiting forever.
fn in_time(work: impl FnOnce() + Send) {
    thread::scope(|scope| {
        let (done, wait) = mpsc::channel();
        scope.spawn(move || {
            work();
            done.send(()).unwrap();
        });
        if wait.recv_timeout(Duration::from_secs(60)).is_err() {
            eprintln!("nobody let go of a lock");
            std::process::abort();
        }
    });
}

fn name(key: u64) -> Digest {
    Digest::of(&key.to_le_bytes())
}

/// Something that says which one it is and that shows if anything is missing.
fn content(number: u64) -> Vec<u8> {
    let mut dice = Dice(number + 1000);
    let size = dice.roll(4000);
    let rest = (0..size).flat_map(|_| dice.number().to_le_bytes());
    number.to_le_bytes().into_iter().chain(rest).collect()
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let paths = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    paths.flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
}

/// Makes a file look as if nobody had used it since yesterday.
fn make_old(file: &Path) {
    let yesterday = SystemTime::now() - Duration::from_secs(24 * 3600);
    File::open(file).unwrap().set_modified(yesterday).unwrap();
}

fn file_name(path: &Path) -> &str {
    path.file_name().unwrap().to_str().unwrap()
}

fn numbers(line: &str) -> [u64; 3] {
    let numbers: Vec<_> = line.split(' ').map(|it| it.parse().unwrap()).collect();
    numbers.try_into().unwrap()
}
