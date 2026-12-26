//! What it costs to have a rustc before one needs it, and what is won. `rustc -O --edition 2024 gate.rs`, and then:
//!
//!     GATE_NOTES=DIR RUSTC_WRAPPER=gate cargo test --no-run    how Cargo starts each compiler, written down in DIR
//!     gate life                       until it reads its arguments, until it opens its first source, and the rest
//!     gate edit FILE TEXT N NOTE...   the digits after TEXT in FILE change, and those compilers run together:
//!                                     started then (cold), or before then (loaded)
//!     gate same FILE TEXT N NOTE...   whether both ways leave the same files and say the same
//!     gate gone FILE NOTE...          what a compiler leaves that never hears its arguments, or that is stopped
//!     gate passes FILE TEXT N NOTE    how long each pass takes, by `-Ztime-passes`
//!     gate waiting N                  the memory and the time of N that wait
//!
//! A compiler that waits has all its arguments but one: the path of its source is `@/dev/fd/0`, and rustc reads that at
//! the very start of `run_compiler`, after its libraries are loaded. Whoever writes the path and closes lets it go.
use std::collections::BTreeMap;
use std::ffi::{CString, OsStr, OsString, c_char, c_int};
use std::fs::{self, File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Moment {
    seconds: i64,
    micros: i32,
    nothing: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Usage {
    user: Moment,
    system: Moment,
    /// In kilobytes on Linux, in bytes on a Mac.
    most_memory: i64,
    others: [i64; 13],
}

unsafe extern "C" {
    fn mkfifo(path: *const c_char, mode: u32) -> c_int;
    fn wait4(pid: i32, status: *mut c_int, options: c_int, usage: *mut Usage) -> i32;
}

fn glued(start: &str, path: &Path) -> OsString {
    let mut all = OsString::from(start);
    all.push(path);
    all
}

/// An argument that says to read the others from there.
fn at_file(path: &Path) -> OsString {
    glued("@", path)
}

fn ms(it: Duration) -> f64 {
    it.as_secs_f64() * 1e3
}

/// Waits for the end of it: whether it went well, and the milliseconds of the processor.
fn end(child: &mut Child) -> (c_int, f64, i64) {
    let (mut status, mut usage) = (0, Usage::default());
    // SAFETY: the child is ours and nobody has waited for it, and both places live until the call returns.
    let pid = unsafe { wait4(child.id() as i32, &mut status, 0, &mut usage) };
    assert_eq!(pid, child.id() as i32);
    let of = |it: Moment| it.seconds as f64 * 1e3 + f64::from(it.micros) / 1e3;
    let unit = if cfg!(target_os = "macos") { 1024 } else { 1 };
    (status, of(usage.user) + of(usage.system), usage.most_memory / unit)
}

/// How Cargo started a compiler.
#[derive(Clone)]
struct Note {
    name: String,
    dir: PathBuf,
    args: Vec<OsString>,
    vars: Vec<(OsString, OsString)>,
}

fn rustc() -> PathBuf {
    let said = Command::new("rustc").args(["--print", "sysroot"]).output().unwrap().stdout;
    Path::new(String::from_utf8(said).unwrap().trim()).join("bin/rustc")
}

impl Note {
    fn read(path: &str) -> Note {
        let bytes = fs::read(path).unwrap_or_else(|why| panic!("{path}: {why}"));
        let mut parts = bytes.split(|it| *it == 0).map(|it| OsString::from_vec(it.to_vec()));
        let dir = parts.next().unwrap().into();
        let count: usize = parts.next().unwrap().into_string().unwrap().parse().unwrap();
        let args = parts.by_ref().take(count).collect();
        let vars = parts.filter(|it| !it.is_empty()).filter_map(|it| {
            let at = it.as_bytes().iter().position(|it| *it == b'=')?;
            Some((
                OsString::from_vec(it.as_bytes()[..at].to_vec()),
                OsString::from_vec(it.as_bytes()[at + 1..].to_vec()),
            ))
        });
        // Those pipes were Cargo's.
        let vars = vars.filter(|(name, _)| !name.to_string_lossy().contains("MAKEFLAGS")).collect();
        Note { name: Path::new(path).file_name().unwrap().to_string_lossy().into_owned(), dir, args, vars }
    }

    fn source(&self) -> usize {
        self.args.iter().position(|it| it.as_bytes().ends_with(b".rs")).expect("it has a source")
    }

    fn command(&self, program: &Path, args: &[OsString]) -> Command {
        let mut command = Command::new(program);
        command.args(args).current_dir(&self.dir).env_clear().envs(self.vars.iter().map(|(name, value)| (name, value)));
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        command
    }

    fn value_of(&self, name: &str) -> Option<&OsStr> {
        self.args.iter().position(|it| it == name).and_then(|at| self.args.get(at + 1)).map(OsString::as_os_str)
    }

    /// The folders that it writes in.
    fn places(&self) -> Vec<PathBuf> {
        let incremental = self.args.iter().find_map(|it| it.as_bytes().strip_prefix(b"incremental=".as_slice()));
        let out = self.value_of("--out-dir").map(OsStr::as_bytes);
        [out, incremental].into_iter().flatten().map(|it| self.dir.join(OsStr::from_bytes(it))).collect()
    }
}

/// In the place of rustc: writes down how it was started, and is rustc from then on.
fn record(folder: &OsStr, args: Vec<OsString>) -> ! {
    let value = |name: &str| args.iter().position(|it| it == name).and_then(|at| args.get(at + 1));
    if let Some(name) = value("--crate-name").filter(|it| *it != "___") {
        let kind = if args.iter().any(|it| it == "--test") {
            "test".into()
        } else {
            value("--crate-type").cloned().unwrap_or("bin".into())
        };
        let mut text = std::env::current_dir().unwrap().into_os_string().into_vec();
        text.extend(format!("\0{}\0", args.len() - 1).bytes());
        for it in &args[1..] {
            text.extend([it.as_bytes(), b"\0"].concat());
        }
        for (name, value) in std::env::vars_os().filter(|(name, _)| name != "GATE_NOTES" && name != "RUSTC_WRAPPER") {
            text.extend([name.as_bytes(), b"=", value.as_bytes(), b"\0"].concat());
        }
        fs::write(
            Path::new(folder).join(
                [name.as_os_str(), OsStr::new("-"), kind.as_os_str()]
                    .iter()
                    .map(|it| it.to_string_lossy())
                    .collect::<String>(),
            ),
            text,
        )
        .unwrap();
    }
    panic!("{}", Command::new(&args[0]).args(&args[1..]).exec());
}

/// What became of one compiler. The times are milliseconds since it was asked to go.
#[derive(Default, Clone)]
struct Run {
    metadata: f64,
    link: f64,
    closed: f64,
    exit: f64,
    /// Since its start, also what it did before it was asked to go.
    processor: f64,
    memory: i64,
    status: c_int,
    said: Vec<String>,
}

/// Hears it until its end. `go` lets it go, and gives the moment.
fn hear(mut child: Child, go: impl FnOnce(Option<ChildStdin>) -> Instant) -> Run {
    let begin = go(child.stdin.take());
    let mut run = Run::default();
    for line in BufReader::new(child.stderr.take().unwrap()).lines().map_while(Result::ok) {
        let at = ms(begin.elapsed());
        if line.contains("\"emit\":\"metadata\"") {
            run.metadata = at;
        } else if line.contains("\"emit\":\"link\"") {
            run.link = at;
        }
        run.said.push(line);
    }
    run.closed = ms(begin.elapsed());
    (run.status, run.processor, run.memory) = end(&mut child);
    run.exit = ms(begin.elapsed());
    run
}

fn cold(program: &Path, note: &Note) -> Run {
    let begin = Instant::now();
    hear(note.command(program, &note.args).spawn().unwrap(), |_| begin)
}

/// One that waits for the path of its source.
fn waiting(program: &Path, note: &Note) -> Child {
    let mut args = note.args.clone();
    args[note.source()] = "@/dev/fd/0".into();
    note.command(program, &args).stdin(Stdio::piped()).spawn().unwrap()
}

fn go(note: &Note, pipe: Option<ChildStdin>) -> Instant {
    let begin = Instant::now();
    pipe.unwrap().write_all(note.args[note.source()].as_bytes()).unwrap();
    begin
}

/// The digits after a text in a file become others.
struct Edit {
    file: PathBuf,
    text: String,
    count: usize,
}

impl Edit {
    fn make(&mut self) {
        self.count += 1;
        let now = fs::read_to_string(&self.file).unwrap();
        let at = now.find(&self.text).expect("the text is there") + self.text.len();
        let digits = now[at..].bytes().take_while(u8::is_ascii_digit).count();
        fs::write(&self.file, format!("{}{}{}", &now[..at], 1000 + self.count, &now[at + digits..])).unwrap();
    }
}

fn words(mut all: Vec<f64>) -> String {
    all.sort_by(f64::total_cmp);
    let at = |share: f64| all[((all.len() - 1) as f64 * share).round() as usize];
    format!("{:7.2} ({:.2} to {:.2})", at(0.5), at(0.1), at(0.9))
}

fn show(what: &str, runs: &[Run]) {
    let of = |field: fn(&Run) -> f64| words(runs.iter().map(field).collect());
    let failed = runs.iter().filter(|it| it.status != 0).count();
    println!("{what:44} metadata {}  link {}", of(|it| it.metadata), of(|it| it.link));
    println!(
        "{:44} exit     {}  after link {}  processor {}  {} MB, n={}, {failed} failed",
        "",
        of(|it| it.exit),
        of(|it| it.exit - it.link),
        of(|it| it.processor),
        runs[runs.len() / 2].memory >> 10,
        runs.len()
    );
}

fn edit(program: &Path, mut edit: Edit, times: usize, notes: &[Note]) {
    const WAYS: [&str; 3] = ["cold", "at the gate, and at once", "loaded"];
    let mut runs: BTreeMap<(usize, usize), Vec<Run>> = BTreeMap::new();
    for round in 0..times + 3 {
        for step in 0..WAYS.len() {
            let way = (step + round) % WAYS.len();
            let ahead: Vec<Option<Child>> = notes.iter().map(|it| (way == 2).then(|| waiting(program, it))).collect();
            // As long as it takes to be sure that they wait.
            std::thread::sleep(Duration::from_millis(40));
            edit.make();
            let one = |(note, ahead): (&Note, Option<Child>)| match (way, ahead) {
                (_, Some(child)) => hear(child, |pipe| go(note, pipe)),
                (0, _) => cold(program, note),
                _ => {
                    let begin = Instant::now();
                    let started = |pipe| {
                        go(note, pipe);
                        begin
                    };
                    hear(waiting(program, note), started)
                }
            };
            let one = &one;
            let done: Vec<Run> = std::thread::scope(|scope| {
                let all: Vec<_> = notes.iter().zip(ahead).map(|it| scope.spawn(move || one(it))).collect();
                all.into_iter().map(|it| it.join().unwrap()).collect()
            });
            for (at, run) in done.into_iter().enumerate() {
                assert_eq!(run.status, 0, "{}", run.said.join("\n"));
                if round >= 3 {
                    runs.entry((at, way)).or_default().push(run);
                }
            }
        }
    }
    for ((at, way), runs) in &runs {
        show(&format!("{}, {}", notes[*at].name, WAYS[*way]), runs);
    }
}

/// All the files of some folders: their names, and what is in them.
fn files(places: &[PathBuf]) -> BTreeMap<PathBuf, (u64, u64)> {
    let mut found = BTreeMap::new();
    let mut todo = places.to_vec();
    while let Some(it) = todo.pop() {
        let Ok(kind) = fs::symlink_metadata(&it) else { continue };
        if kind.is_dir() {
            todo.extend(fs::read_dir(&it).unwrap().map(|it| it.unwrap().path()));
            found.insert(it, (0, 0));
        } else {
            let mut hasher = DefaultHasher::new();
            fs::read(&it).unwrap().hash(&mut hasher);
            found.insert(it, (kind.len(), hasher.finish()));
        }
    }
    found
}

/// The same without the names that are different each time: those of the sessions of incremental compilation.
fn contents(places: &[PathBuf]) -> Vec<String> {
    let session = |path: &Path| {
        path.components()
            .map(|it| it.as_os_str().to_string_lossy().into_owned())
            .map(|it| {
                if it.starts_with("s-h") {
                    if it.ends_with(".lock") { "lock".into() } else { "session".into() }
                } else {
                    it
                }
            })
            .collect::<Vec<_>>()
            .join("/")
    };
    let mut all: Vec<_> = files(places)
        .into_iter()
        .map(|(path, (size, hash))| format!("{} {size} {hash:016x}", session(&path)))
        .collect();
    all.sort();
    all
}

fn copy(from: &Path, to: &Path) {
    let _ = fs::remove_dir_all(to);
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    assert!(Command::new("cp").arg("-Rp").arg(from).arg(to).status().unwrap().success());
}

/// Each edit three times from the same state: cold, loaded, and cold again, because rustc may not always write the
/// same.
fn same(program: &Path, mut edit: Edit, times: usize, notes: &[Note]) {
    let aside = std::env::temp_dir().join("gate-aside");
    let (mut loaded, mut again) = ((0, 0), (0, 0));
    for round in 0..times {
        edit.make();
        for note in notes {
            let places = note.places();
            let keep: Vec<_> = (0..places.len()).map(|at| aside.join(format!("{at}"))).collect();
            places.iter().zip(&keep).for_each(|(place, keep)| copy(place, keep));
            let first = cold(program, note);
            let first_files = contents(&places);
            for (is_loaded, counts) in [(true, &mut loaded), (false, &mut again)] {
                places.iter().zip(&keep).for_each(|(place, keep)| copy(keep, place));
                let second = if is_loaded {
                    let child = waiting(program, note);
                    std::thread::sleep(Duration::from_millis(if round % 2 == 0 { 0 } else { 40 }));
                    hear(child, |pipe| go(note, pipe))
                } else {
                    cold(program, note)
                };
                let files = contents(&places);
                if first_files == files && first.said == second.said && first.status == second.status {
                    counts.0 += 1;
                    continue;
                }
                counts.1 += 1;
                println!(
                    "{}, edit {round}, loaded: {is_loaded}, status {} and {}",
                    note.name, first.status, second.status
                );
                first_files.iter().filter(|it| !files.contains(it)).for_each(|it| println!("   only the first:  {it}"));
                files.iter().filter(|it| !first_files.contains(it)).for_each(|it| println!("   only the second: {it}"));
                let others = first.said.iter().zip(&second.said).filter(|(a, b)| a != b);
                others.for_each(|(a, b)| println!("   the first said:  {a}\n   the second said: {b}"));
            }
        }
    }
    println!(
        "left and said the same as a cold one: {} of {} that were loaded, {} of {} that were cold too",
        loaded.0,
        loaded.0 + loaded.1,
        again.0,
        again.0 + again.1
    );
}

/// Nobody ever says what to compile: we die, or it is not wanted.
fn gone(program: &Path, file: &Path, notes: &[Note]) {
    for note in notes {
        // With a source that is newer, so that a compile would leave something else.
        fs::write(file, fs::read_to_string(file).unwrap() + "\n").unwrap();
        for (what, stop, wait) in [
            ("nobody writes", false, 40),
            ("nobody writes, and at once", false, 0),
            ("stopped", true, 40),
            ("stopped at once", true, 0),
        ] {
            let before = files(&note.places());
            let mut child = waiting(program, note);
            std::thread::sleep(Duration::from_millis(wait));
            if stop {
                child.kill().unwrap();
            }
            let begin = Instant::now();
            let run = hear(child, |pipe| {
                drop(pipe);
                begin
            });
            let after = files(&note.places());
            println!(
                "{}, {what}: status {:#x}, {} after {:.1} ms, says {:?}",
                note.name,
                run.status,
                if before == after { "the same files" } else { "OTHER FILES" },
                run.exit,
                run.said
            );
        }
    }
}

fn passes(program: &Path, mut edit: Edit, times: usize, note: &Note) {
    let mut note = note.clone();
    let own = std::env::temp_dir().join("gate-passes");
    for it in &mut note.args {
        if it.as_bytes().starts_with(b"incremental=") {
            *it = glued("incremental=", &own);
        }
    }
    note.args.extend(["-Ztime-passes", "-Ztime-passes-format=json"].map(OsString::from));
    note.args.extend(std::env::var_os("GATE_EXTRA"));
    note.vars.push(("RUSTC_BOOTSTRAP".into(), "1".into()));
    let mut found: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let (mut order, mut whole) = (Vec::new(), Vec::new());
    for round in 0..times + 2 {
        edit.make();
        let run = cold(program, &note);
        assert_eq!(run.status, 0, "{}", run.said.join("\n"));
        let mut sums: BTreeMap<String, f64> = BTreeMap::new();
        for line in run.said.iter().filter_map(|it| it.strip_prefix("time: ")) {
            let after =
                |name: &str| line.split_once(name).map(|it| it.1.split([',', '"', '}']).next().unwrap().to_owned());
            let (Some(pass), Some(time)) = (after("\"pass\":\""), after("\"time\":")) else { continue };
            if !order.contains(&pass) {
                order.push(pass.clone());
            }
            *sums.entry(pass).or_default() += time.parse::<f64>().unwrap() * 1e3;
        }
        if round >= 2 {
            whole.push(run.exit);
            sums.into_iter().for_each(|(pass, time)| found.entry(pass).or_default().push(time));
        }
    }
    println!("{}: from its start to its exit {}, n={times}", note.name, words(whole));
    for pass in &order {
        let Some(all) = found.get(pass) else { continue };
        println!(
            "   {pass:48} {}{}",
            words(all.clone()),
            if all.len() < times { format!("  in {} of {times}", all.len()) } else { String::new() }
        );
    }
}

/// A pipe with a name. Whoever opens it to write waits until somebody opens it to read, and so we hear when that was.
fn named_pipe(path: &Path) {
    let _ = fs::remove_file(path);
    let name = CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: the name ends in a zero and lives until the call returns.
    assert_eq!(unsafe { mkfifo(name.as_ptr(), 0o600) }, 0);
}

fn life(program: &Path) {
    let folder = std::env::temp_dir().join("gate-life");
    fs::create_dir_all(&folder).unwrap();
    let (gate, source) = (folder.join("gate"), folder.join("source.rs"));
    named_pipe(&gate);
    named_pipe(&source);
    let options = [
        "--crate-name",
        "nothing",
        "--edition=2021",
        "--error-format=json",
        "--json=diagnostic-rendered-ansi,artifacts,future-incompat",
        "--crate-type",
        "lib",
        "--emit=dep-info,metadata,link",
        "-C",
        "embed-bitcode=no",
        "-C",
        "debuginfo=2",
        "--out-dir",
    ];
    let mut all: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    let mut alone = |name, program: &Path, args: &[&str], round| {
        let begin = Instant::now();
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let spawned = ms(begin.elapsed());
        let (_, processor, _) = end(&mut child);
        if round >= 5 {
            all.entry(name).or_default().push(ms(begin.elapsed()));
            all.entry(match name {
                "a true" => "a true, until spawn returns",
                _ => "b rustc -vV, processor",
            })
            .or_default()
            .push(if name == "a true" { spawned } else { processor });
        }
    };
    let nothing = ["/usr/bin/true", "/bin/true"].map(Path::new).into_iter().find(|it| it.exists()).unwrap();
    for round in 0..205 {
        alone("a true", nothing, &[], round);
        alone("b rustc -vV", program, &["-vV"], round);
    }
    for round in 0..205 {
        let begin = Instant::now();
        let mut command = Command::new(program);
        command.args(options).arg(&folder).arg(at_file(&gate));
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
        let mut to_gate = OpenOptions::new().write(true).open(&gate).unwrap();
        let at_gate = begin.elapsed();
        // The second time it waits first, so that nothing of the start is still on its way.
        if round % 2 == 1 {
            std::thread::sleep(Duration::from_millis(20));
        }
        let go = Instant::now();
        to_gate.write_all(source.as_os_str().as_bytes()).unwrap();
        drop(to_gate);
        let mut to_source = OpenOptions::new().write(true).open(&source).unwrap();
        let at_source = go.elapsed();
        to_source.write_all(b"//! Nothing.\n").unwrap();
        drop(to_source);
        let mut said = String::new();
        let _ = child.stderr.take().unwrap().read_to_string(&mut said);
        let (status, processor, _) = end(&mut child);
        assert_eq!(status, 0, "{said}");
        if round >= 5 {
            let how = |a, b| if round % 2 == 1 { b } else { a };
            all.entry("c from its start until it reads its arguments").or_default().push(ms(at_gate));
            all.entry(how("d from there to its first source, at once", "d from there to its first source, rested"))
                .or_default()
                .push(ms(at_source));
            all.entry(how(
                "e from its first source, empty, to its end",
                "e from its first source, empty, to its end, rested",
            ))
            .or_default()
            .push(ms(go.elapsed() - at_source));
            all.entry("f processor, all of it").or_default().push(processor);
        }
    }
    for round in 0..105 {
        let mut child = Command::new(program).arg(at_file(&gate)).stderr(Stdio::null()).spawn().unwrap();
        let pipe = OpenOptions::new().write(true).open(&gate).unwrap();
        std::thread::sleep(Duration::from_millis(3));
        let begin = Instant::now();
        child.kill().unwrap();
        let (_, processor, memory) = end(&mut child);
        drop(pipe);
        if round >= 5 {
            all.entry("g processor of one that is stopped at the gate").or_default().push(processor);
            all.entry("g until one that is stopped is gone").or_default().push(ms(begin.elapsed()));
            all.entry("g the most memory of it, MB").or_default().push(memory as f64 / 1024.0);
        }
    }
    for (name, times) in all {
        println!("{:60} {}, n={}", &name[2..], words(times.clone()), times.len());
    }
}

/// So many compilers that wait: how long until all of them do, and what the system says that they hold.
fn waiting_ones(program: &Path, count: usize) {
    let folder = std::env::temp_dir().join("gate-waiting");
    fs::create_dir_all(&folder).unwrap();
    let mut took = Vec::new();
    for round in 0..20 {
        let begin = Instant::now();
        let mut all: Vec<(Child, PathBuf)> = (0..count)
            .map(|at| {
                let gate = folder.join(format!("gate-{at}"));
                named_pipe(&gate);
                let mut command = Command::new(program);
                command.arg(at_file(&gate)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
                (command.spawn().unwrap(), gate)
            })
            .collect();
        let pipes: Vec<File> = all.iter().map(|(_, gate)| OpenOptions::new().write(true).open(gate).unwrap()).collect();
        took.push(ms(begin.elapsed()));
        if round == 19 {
            std::thread::sleep(Duration::from_millis(100));
            println!("{count} that wait:");
            for (child, _) in &all {
                let id = child.id().to_string();
                if cfg!(target_os = "macos") {
                    let said = Command::new("footprint")
                        .arg(&id)
                        .output()
                        .map(|it| String::from_utf8_lossy(&it.stdout).into_owned())
                        .unwrap_or_default();
                    let size = Command::new("ps").args(["-o", "rss=,vsz=", "-p", &id]).output().unwrap().stdout;
                    println!(
                        "   rss and vsz {}   {}",
                        String::from_utf8_lossy(&size).trim(),
                        said.lines().find(|it| it.contains("Footprint")).unwrap_or("").trim()
                    );
                } else {
                    let map = fs::read_to_string(format!("/proc/{id}/smaps_rollup")).unwrap();
                    let line = |name: &str| {
                        map.lines()
                            .find(|it| it.starts_with(name))
                            .unwrap_or("")
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or("?")
                            .to_owned()
                    };
                    println!(
                        "   KB: rss {}, its share {}, only its own {} written and {} read, shared {}",
                        line("Rss:"),
                        line("Pss:"),
                        line("Private_Dirty:"),
                        line("Private_Clean:"),
                        line("Shared_Clean:")
                    );
                }
            }
        }
        drop(pipes);
        all.iter_mut().for_each(|(child, _)| {
            end(child);
        });
    }
    println!("   until all of them wait: {} ms", words(took));
}

fn main() {
    let mut args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if let Some(folder) = std::env::var_os("GATE_NOTES") {
        record(&folder, args);
    }
    let what = args.remove(0).into_string().unwrap();
    let program = rustc();
    let text = |at: usize| args[at].clone().into_string().unwrap();
    let edit_of = || Edit { file: args[0].clone().into(), text: text(1), count: 0 };
    let notes = |from: usize| (from..args.len()).map(|at| Note::read(&text(at))).collect::<Vec<_>>();
    match what.as_str() {
        "life" => life(&program),
        "edit" => edit(&program, edit_of(), text(2).parse().unwrap(), &notes(3)),
        "same" => same(&program, edit_of(), text(2).parse().unwrap(), &notes(3)),
        "gone" => gone(&program, Path::new(&args[0]), &notes(1)),
        "passes" => notes(3).iter().for_each(|note| passes(&program, edit_of(), text(2).parse().unwrap(), note)),
        "waiting" => waiting_ones(&program, text(0).parse().unwrap()),
        _ => panic!("gate does not know {what}"),
    }
}
