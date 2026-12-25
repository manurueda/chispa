//! Records how a session goes, if somebody wants to know: what was asked, whether anything had been edited, how it
//! ended and how long it took. The [format](chispa_trace) has no place for anything that says what the session was
//! about.
//!
//! To go on with a recording one has to know more, such as which worktree is its number 3. That stays in our own
//! folder. No answer depends on any of this: what goes wrong here is said, and nothing else.

use std::fs::{self, DirBuilder, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use chispa_engine::{Action, Outcome};
use chispa_process::files::if_there;
use chispa_trace::{Asked, Line, Outcome as Ended, Trace};
use chispa_verdict::policy::Event;
use chispa_verdict::time::Time;
use chispa_verdict::verdict::{Digest, Verdict, Word};
use serde::{Deserialize, Serialize};

use crate::cleaning::DAY;
use crate::confirm::End;
use crate::desk::{Desk, now};
use crate::guard::Ruling;
use crate::home::Home;
use crate::notes;
use crate::voice::say;

/// Whoever sets it to the name of a file has every session of that terminal recorded there.
pub const VARIABLE: &str = "CHISPA_RECORD";

/// In our home it has a folder for each recording.
const FOLDER: &str = "recordings";

/// There, what the numbers of a recording stand for.
const NUMBERS: &str = "numbers";

/// How long to wait for somebody else who writes in the same recording. They can be suspended in the middle.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long we can go on with a recording to which nobody adds anything.
const KEPT: Duration = DAY.saturating_mul(30);

/// Since when somebody waits, and what everything that we had started by then has cost.
#[derive(Debug, Clone, Copy)]
pub struct Began {
    at: Time,
    clock: Instant,
    cpu: Duration,
}

impl Began {
    /// It begins now.
    pub fn now() -> Self {
        Self { at: now(), clock: Instant::now(), cpu: chispa_process::cpu_of_children() }
    }

    /// It ends now, in this way.
    fn ended(&self, command: Asked, result: Ended) -> Line {
        Line {
            at: 0.0,
            client: 0,
            command,
            source: None,
            risky: false,
            result,
            provisional: false,
            seconds: rounded(self.clock.elapsed(), 100.0),
            cpu: rounded(chispa_process::cpu_of_children().saturating_sub(self.cpu), 100.0),
        }
    }
}

/// Seconds, with as many parts of each one.
fn rounded(time: Duration, parts: f64) -> f64 {
    (time.as_secs_f64() * parts).round() / parts
}

/// Somebody asked something about the source, and has heard this. Nothing if they stopped it.
pub fn asked(desk: &Desk, action: Action, answer: Option<&Verdict>, began: &Began) {
    let command = match action {
        Action::Check => Asked::Check,
        Action::Clippy => Asked::Clippy,
        Action::Build => Asked::Build,
        Action::Test => Asked::Test,
    };
    let line = began.ended(command, result(answer));
    let provisional = answer.filter(|it| matches!(it.word(), Word::ProvisionalPass | Word::ProvisionalFail));
    record(desk, began, true, answer.map(name), || Line {
        provisional: provisional.is_some(),
        risky: provisional.is_some_and(|it| is_risky(desk, &name(it))),
        ..line
    });
}

/// Somebody waited until stock Rust had confirmed what they knew. Whoever has no patience has only finished a step.
pub fn waited(desk: &Desk, patience: Option<Duration>, answer: Option<&Verdict>, began: &Began) {
    let command = if patience == Some(Duration::ZERO) { Asked::Step } else { Asked::Wait };
    let line = began.ended(command, result(answer));
    record(desk, began, true, answer.map(name), || line);
}

/// Somebody waited until the guard had looked at the source that they want to commit.
pub fn guarded(desk: &Desk, source: Digest, ruling: Option<&Ruling>, began: &Began) {
    let result = match ruling {
        Some(Ruling::Go) => Ended::Passed,
        Some(Ruling::Stay(..)) => Ended::Failed,
        None => Ended::Superseded,
    };
    let line = began.ended(Asked::Wait, result);
    record(desk, began, true, ruling.map(|_| source), || line);
}

/// Stock Rust confirmed what was waiting for it, or tried. Nobody asked for a recording with this, so it begins none.
pub fn confirmed(desk: &Desk, source: Digest, end: &End, began: &Began) {
    let result = match end {
        End::Settled(all) if all.iter().all(|it| it.last().outcome == Outcome::Passed) => Ended::Passed,
        End::Settled(_) | End::NotInTheCopy(_) | End::Unknown(_) => Ended::Failed,
        End::Stopped | End::Gone => Ended::Superseded,
    };
    let line = began.ended(Asked::Confirm, result);
    record(desk, began, false, Some(source), || line);
}

fn result(answer: Option<&Verdict>) -> Ended {
    match answer.map(|it| &it.last().outcome) {
        Some(Outcome::Passed) => Ended::Passed,
        Some(Outcome::Failed | Outcome::Unanswered(_)) => Ended::Failed,
        None => Ended::Superseded,
    }
}

/// The source that it is about.
fn name(verdict: &Verdict) -> Digest {
    verdict.subject().snapshot
}

/// Whether whoever confirms has been told that what changed in this source is risky.
fn is_risky(desk: &Desk, source: &Digest) -> bool {
    let is_it = |it: &Event| matches!(it, Event::Answered { snapshot, risky: true, .. } if snapshot == source);
    desk.diary.read().is_ok_and(|it| it.iter().any(|it| is_it(&it.event)))
}

/// Adds a line about this source, if somebody wants a recording.
fn record(desk: &Desk, began: &Began, may_begin: bool, source: Option<Digest>, line: impl FnOnce() -> Line) {
    let Some(file) = std::env::var_os(VARIABLE).filter(|it| !it.is_empty()).map(PathBuf::from) else { return };
    let opened = Recording::open(&file, desk.root(), desk.home.of_everybody(), began.at, may_begin);
    let done = opened.and_then(|it| match it {
        Some(mut recording) => recording.add(desk.root(), source, line(), began.at),
        None => Ok(()),
    });
    if let Err(why) = done {
        say(format!("chispa: this is not in the recording: {why}"));
    }
}

/// A recording to which somebody is adding a line. Nobody else can meanwhile.
struct Recording {
    /// What they may give to others.
    file: File,
    /// What is only for us.
    dir: PathBuf,
    numbers: Numbers,
}

/// What the numbers of a recording stand for.
#[derive(Default, Serialize, Deserialize)]
struct Numbers {
    /// When it began, which is its second zero.
    began: Time,
    /// The worktree with each number, by a name that does not say where it is.
    clients: Vec<String>,
    /// The same for each source, whatever worktree it is in. Its own name would tell which commit it is to whoever has
    /// the project.
    sources: Vec<String>,
}

impl Recording {
    /// Opens the one in this file, or begins it if there is nothing there. Nothing if it cannot begin.
    fn open(path: &Path, worktree: &Path, home: &Home, now: Time, may_begin: bool) -> Result<Option<Self>, String> {
        let name = path.display();
        if path.is_relative() {
            return Err(format!("{VARIABLE} has to be a whole path, not {name}"));
        }
        if path.parent().and_then(|it| it.canonicalize().ok()).is_some_and(|it| it.starts_with(worktree)) {
            return Err(format!(
                "{name} is in this worktree, and each line would change the source. Choose another place"
            ));
        }
        let failed = |error: io::Error| format!("{name}: {error}");
        let file = match File::options().read(true).append(true).create(may_begin).mode(0o600).open(path) {
            Err(error) if error.kind() == ErrorKind::NotFound && !may_begin => return Ok(None),
            file => file.map_err(failed)?,
        };
        lock(&file).map_err(failed)?;
        let first = Trace::first() + "\n";
        let mut start = Vec::new();
        (&file).take(first.len() as u64).read_to_end(&mut start).map_err(failed)?;
        let dir = home.state.join(FOLDER).join(&blake3::hash(path.as_os_str().as_encoded_bytes()).to_hex()[..32]);
        if start.is_empty() {
            return if may_begin { Self::begin(path, file, dir, now).map(Some).map_err(failed) } else { Ok(None) };
        }
        match notes::read(&dir.join(NUMBERS)).filter(|_| start == first.as_bytes()) {
            Some(numbers) => Ok(Some(Self { file, dir, numbers })),
            None => Err(format!("we have not begun {name}, or no longer know its numbers. Choose another file")),
        }
    }

    fn begin(path: &Path, mut file: File, dir: PathBuf, now: Time) -> io::Result<Self> {
        if_there(fs::remove_dir_all(&dir))?;
        DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let numbers = Numbers { began: now, ..Numbers::default() };
        notes::write(&dir.join(NUMBERS), &numbers)?;
        file.write_all((Trace::first() + "\n").as_bytes())?;
        say(format!(
            "chispa: recording this session in {}: what is asked, how it ends, and how long things take, with no names \
             and no code. `unset {VARIABLE}` stops it",
            path.display()
        ));
        Ok(Self { file, dir, numbers })
    }

    fn add(&mut self, worktree: &Path, source: Option<Digest>, line: Line, at: Time) -> Result<(), String> {
        let client = number(&mut self.numbers.clients, worktree.as_os_str().as_encoded_bytes());
        let source = source.map(|it| number(&mut self.numbers.sources, it.to_string().as_bytes()));
        let line = Line { at: rounded(at.since(self.numbers.began), 10.0), client, source, ..line };
        // Whoever reads a number has to find what it stands for, so that is written first.
        let kept = notes::write(&self.dir.join(NUMBERS), &self.numbers);
        kept.and_then(|()| self.file.write_all((line.write() + "\n").as_bytes())).map_err(|error| error.to_string())
    }
}

/// The number of a name in one recording.
fn number(names: &mut Vec<String>, name: &[u8]) -> u32 {
    let name = blake3::hash(name).to_hex().to_string();
    let place = names.iter().position(|it| *it == name).unwrap_or_else(|| {
        names.push(name);
        names.len() - 1
    });
    place as u32
}

fn lock(file: &File) -> io::Result<()> {
    let start = Instant::now();
    while let Err(error) = file.try_lock() {
        let error = io::Error::from(error);
        if error.kind() != ErrorKind::WouldBlock || start.elapsed() > PATIENCE {
            return Err(error);
        }
        thread::sleep(PATIENCE / 500);
    }
    Ok(())
}

/// Forgets what is only for us of the recordings with which nobody has gone on.
pub fn clean(home: &Home) -> Result<(), String> {
    let text = |error: io::Error| error.to_string();
    let Ok(recordings) = fs::read_dir(home.state.join(FOLDER)) else { return Ok(()) };
    for dir in recordings.map(|it| it.map(|it| it.path())) {
        let dir = dir.map_err(text)?;
        let last = fs::metadata(dir.join(NUMBERS)).and_then(|it| it.modified());
        let is_going_on = last.is_ok_and(|it| now().since(it.into()) < KEPT);
        if !is_going_on {
            fs::remove_dir_all(&dir).map_err(text)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    /// A home, and a folder that no worktree has.
    struct Here {
        dir: tempfile::TempDir,
        home: Home,
        file: PathBuf,
    }

    impl Here {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let home = Home::new(dir.path().join("state"), dir.path().join("cache"));
            Self { home, file: dir.path().join("session.jsonl"), dir }
        }

        fn worktree(&self) -> PathBuf {
            self.dir.path().canonicalize().unwrap().join("work")
        }

        fn open_at(&self, seconds: u64, may_begin: bool) -> Result<Option<Recording>, String> {
            let now = Time::default() + Duration::from_secs(seconds);
            Recording::open(&self.file, &self.worktree(), &self.home, now, may_begin)
        }

        /// Adds a line about a worktree, always with the same source.
        fn add(&self, worktree: &str, seconds: u64) {
            self.add_about(worktree, Some("a source"), seconds);
        }

        fn add_about(&self, worktree: &str, source: Option<&str>, seconds: u64) {
            let source = source.map(|it| Digest::from(blake3::hash(it.as_bytes())));
            let (line, at) =
                (Began::now().ended(Asked::Wait, Ended::Passed), Time::default() + Duration::from_secs(seconds));
            self.open_at(seconds, true).unwrap().unwrap().add(worktree.as_ref(), source, line, at).unwrap();
        }

        fn said(&self) -> String {
            fs::read_to_string(&self.file).unwrap()
        }

        /// The worktree and the moment of each line.
        fn lines(&self) -> Vec<(u32, f64)> {
            Trace::read(&self.said()).unwrap().lines.iter().map(|it| (it.client, it.at)).collect()
        }

        /// How many recordings we know something about.
        fn known(&self) -> usize {
            fs::read_dir(self.home.state.join(FOLDER)).unwrap().count()
        }
    }

    #[test]
    fn a_name_is_a_number_and_a_moment_is_how_long_it_has_been() {
        let here = Here::new();
        here.add("/secret/one", 1000);
        here.add("/secret/two", 1007);
        here.add("/secret/one", 1060);
        assert_eq!(here.lines(), [(0, 0.0), (1, 7.0), (0, 60.0)]);
        assert!(!here.said().contains("secret"));
    }

    #[test]
    fn a_source_has_the_same_number_wherever_and_whenever_it_is() {
        let here = Here::new();
        for (worktree, source) in [("/one", "first"), ("/one", "other"), ("/two", "first"), ("/two", "new")] {
            here.add_about(worktree, Some(source), 0);
        }
        here.add_about("/two", None, 0);
        let sources: Vec<_> = Trace::read(&here.said()).unwrap().lines.iter().map(|it| it.source).collect();
        assert_eq!(sources, [Some(0), Some(1), Some(0), Some(2), None]);
        assert!(!here.said().contains(&*blake3::hash(b"first").to_hex()), "its name could say which commit it is");
    }

    #[test]
    fn to_empty_the_file_is_to_begin_again() {
        let here = Here::new();
        here.add("/one", 1000);
        fs::write(&here.file, "").unwrap();
        here.add("/two", 2000);
        assert_eq!(here.lines(), [(0, 0.0)], "it is the first one now");
    }

    #[test]
    fn whoever_works_behind_begins_none() {
        let here = Here::new();
        assert!(here.open_at(0, false).unwrap().is_none() && !here.file.exists());
        fs::write(&here.file, "").unwrap();
        assert!(here.open_at(0, false).unwrap().is_none() && here.said().is_empty());
        here.add("/one", 0);
        assert!(here.open_at(1, false).unwrap().is_some());
    }

    #[test]
    fn what_we_have_not_begun_stays_as_it_is() {
        let (here, ours) = (Here::new(), Trace::first() + "\n");
        for text in ["my notes", &ours, "{\"trace\":1}\n", "{"] {
            fs::write(&here.file, text).unwrap();
            assert!(here.open_at(0, true).err().unwrap().contains("Choose another file"), "{text}");
            assert_eq!(here.said(), text);
        }
        let open = |file: &str| Recording::open(file.as_ref(), "/".as_ref(), &here.home, Time::default(), true);
        assert!(open("session.jsonl").err().unwrap().contains("a whole path"));
        let inside = here.dir.path().join("new.jsonl");
        assert!(open(inside.to_str().unwrap()).err().unwrap().contains("in this worktree"));
        assert!(!inside.exists());
    }

    #[test]
    fn several_can_write_at_once() {
        let here = Here::new();
        thread::scope(|scope| {
            for worktree in ["/one", "/two", "/three", "/four"] {
                let here = &here;
                scope.spawn(move || (0..5).for_each(|it| here.add(worktree, 1000 + it)));
            }
        });
        let mut lines = here.lines();
        lines.dedup();
        assert_eq!(lines.len(), 20, "each one is there, and is one line");
    }

    #[test]
    fn what_is_only_for_us_does_not_stay_for_ever() {
        let here = Here::new();
        here.add("/one", 0);
        clean(&here.home).unwrap();
        assert_eq!(here.known(), 1);
        let dir = here.open_at(0, true).unwrap().unwrap().dir;
        let numbers = File::options().write(true).open(dir.join(NUMBERS)).unwrap();
        numbers.set_modified(SystemTime::now() - KEPT).unwrap();
        clean(&here.home).unwrap();
        assert_eq!(here.known(), 0);
        assert!(here.open_at(0, true).err().unwrap().contains("no longer know"));
        clean(&Home::new("/nowhere/state".into(), "/nowhere/cache".into())).unwrap();
    }
}
