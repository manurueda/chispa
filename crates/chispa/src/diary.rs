//! What happened in one worktree, and who is taking care of confirming it.
//!
//! The commands that people type write here, and the [confirmer](crate::confirmer) reads. There is no
//! other communication between them.

use std::fs::{self, DirBuilder, File, Metadata, TryLockError};
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use chispa_verdict::journal;
use chispa_verdict::policy::{Decision, Event, History};
use chispa_verdict::time::Time;
use chispa_verdict::verdict::{Command, Digest};
use serde::{Deserialize, Serialize};

use crate::desk::now;

/// How the names of the files that say where our own engine builds start.
const PLACE: &str = "place-";

/// Something that happened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// When.
    pub at: Time,
    /// The tools of whoever did it. Another toolchain or other variables make another question.
    pub tools: Digest,
    /// What.
    pub event: Event,
    /// Why it failed, if it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// What is being confirmed, if stock Rust started.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<Command>,
}

impl Line {
    /// Something that happens now, with these tools.
    pub fn new(tools: Digest, event: Event) -> Self {
        Self { at: now(), tools, event, why: None, commands: Vec::new() }
    }
}

/// The diary of one worktree.
pub struct Diary {
    dir: PathBuf,
}

/// Being in charge of confirming what is asked with some tools. It ends when it is dropped, or when the
/// process ends, however it ends.
pub struct Charge(File);

impl From<Charge> for File {
    /// Whoever gets this file is in charge.
    fn from(it: Charge) -> Self {
        it.0
    }
}

/// Waiting in front of the screen until something is confirmed.
pub struct InFront(#[expect(dead_code, reason = "it is a lock")] File);

/// Being the only one who uses the copy of the worktree.
pub struct TheCopy(File);

impl From<TheCopy> for File {
    /// Whoever gets this file has the copy.
    fn from(it: TheCopy) -> Self {
        it.0
    }
}

impl Diary {
    /// The one in this directory, which does not have to exist.
    pub fn open(dir: PathBuf) -> io::Result<Self> {
        DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        Ok(Self { dir })
    }

    /// Where whoever confirms leaves what stock Rust printed the last time.
    pub fn output(&self) -> PathBuf {
        self.dir.join("confirmation.log")
    }

    /// Where whoever works behind says what goes wrong with itself.
    pub fn log(&self) -> PathBuf {
        self.dir.join("behind.log")
    }

    /// When somebody edited something, which only whoever wants answers ahead says.
    pub fn edited(&self) -> PathBuf {
        self.dir.join("edited")
    }

    /// The name of the last question that somebody asked.
    pub fn asked(&self) -> PathBuf {
        self.dir.join("asked")
    }

    /// Where our own engine builds for this asker.
    pub fn place(&self, asker: &str) -> PathBuf {
        self.dir.join(format!("{PLACE}{asker}"))
    }

    /// The same for everybody who has asked, in the worktree that has its diary in this directory.
    pub fn places(dir: &Path) -> impl Iterator<Item = PathBuf> {
        let entries = fs::read_dir(dir).into_iter().flatten().flatten();
        entries.filter(|it| it.file_name().as_encoded_bytes().starts_with(PLACE.as_bytes())).map(|it| it.path())
    }

    /// Adds something that has just happened.
    pub fn add(&self, line: &Line) -> io::Result<()> {
        let _pen = self.pen()?;
        journal::append(&self.file(), line)
    }

    /// Everything that has happened and still matters, the oldest first. If somebody has taken the diary away, it is
    /// not found, which is not the same as an empty one.
    pub fn read(&self) -> io::Result<Vec<Line>> {
        let lines = journal::read(&self.file())?;
        if lines.is_empty() {
            fs::metadata(&self.dir)?;
        }
        Ok(lines)
    }

    /// Takes charge of confirming what is asked with these tools, if nobody else is.
    pub fn take_charge(&self, tools: &Digest) -> io::Result<Option<Charge>> {
        let file = self.charge(tools)?;
        Ok(is_free(&file)?.then_some(Charge(file)))
    }

    /// The charge that this process got as its input from whoever [started](crate::behind::start) it. If nobody gave it
    /// one, it takes it.
    pub fn inherit_charge(&self, tools: &Digest) -> io::Result<Option<Charge>> {
        match given(&self.charge(tools)?)? {
            Some(given) => Ok(Some(Charge(given))),
            None => self.take_charge(tools),
        }
    }

    /// The copy that this process got in the same way, if somebody gave it to it.
    pub fn inherit_copy(&self) -> io::Result<Option<TheCopy>> {
        Ok(given(&self.lock("copy")?)?.map(TheCopy))
    }

    fn charge(&self, tools: &Digest) -> io::Result<File> {
        self.lock(&format!("confirming-{tools}"))
    }

    /// Says that somebody is waiting in front of the screen, until what it returns is dropped.
    pub fn wait_in_front(&self) -> io::Result<InFront> {
        let file = self.lock("in-front")?;
        // Several can wait at once.
        file.lock_shared().map(|()| InFront(file))
    }

    /// Whether somebody is. They do the work themselves, because what runs behind is slow on a busy machine.
    pub fn is_somebody_in_front(&self) -> io::Result<bool> {
        is_free(&self.lock("in-front")?).map(|it| !it)
    }

    /// Stops being in charge, unless there is something in the diary that `seen` does not have.
    ///
    /// Nobody can write at the same time. So whoever writes later finds nobody in charge and sends for
    /// somebody, and nothing is ever forgotten between the two.
    pub fn leave(&self, charge: Charge, seen: &[Line]) -> io::Result<Option<Charge>> {
        let _pen = self.pen()?;
        if self.read()? != seen {
            return Ok(Some(charge));
        }
        // Closing it is not enough if it is our input too.
        charge.0.unlock()?;
        Ok(None)
    }

    /// Forgets what does not matter any more, when nothing with these tools is left to confirm.
    pub fn tidy(&self, tools: &Digest, seen: &[Line]) -> io::Result<()> {
        let _pen = self.pen()?;
        if self.read()? != seen {
            return Ok(());
        }
        let last = last_confirmation(seen, tools, |_| true).map(|(start, end)| [start, end]);
        let kept = seen.iter().filter(|it| it.tools != *tools).chain(last.into_iter().flatten());
        let new = self.dir.join("diary.new");
        if let Err(error) = fs::remove_file(&new)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        // Without any line it would not exist.
        File::create(&new)?;
        kept.into_iter().try_for_each(|it| journal::append(&new, it))?;
        fs::rename(new, self.file())
    }

    /// Waits until nobody else uses the copy of this worktree. Nobody will, until what it returns is dropped.
    /// Returns nothing if it was stopped before that.
    pub fn take_copy(&self, stop: &AtomicBool) -> io::Result<Option<TheCopy>> {
        let (file, wanted) = (self.lock("copy")?, self.lock("copy-wanted")?);
        // Several can wait at once. Whoever has it and can do without it lets go.
        wanted.lock_shared()?;
        while !stop.load(Ordering::Relaxed) {
            if is_free(&file)? {
                return Ok(Some(TheCopy(file)));
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(None)
    }

    /// Whether somebody is waiting for the copy.
    pub fn is_copy_wanted(&self) -> io::Result<bool> {
        is_free(&self.lock("copy-wanted")?).map(|it| !it)
    }

    fn file(&self) -> PathBuf {
        self.dir.join("diary")
    }

    /// Whoever writes has it.
    fn pen(&self) -> io::Result<File> {
        let file = self.lock("pen")?;
        file.lock()?;
        Ok(file)
    }

    fn lock(&self, name: &str) -> io::Result<File> {
        File::options().create(true).append(true).open(self.dir.join(name))
    }
}

/// The input of this process, if it is this lock. Then whoever [started](crate::behind::start) it had it, and now it is
/// ours.
fn given(lock: &File) -> io::Result<Option<File>> {
    let given = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    let is_it = |one: Metadata, other: Metadata| (one.dev(), one.ino()) == (other.dev(), other.ino());
    Ok(is_it(given.metadata()?, lock.metadata()?).then_some(given))
}

/// Whether nobody else has this lock. If so, from now on it is ours.
fn is_free(lock: &File) -> io::Result<bool> {
    match lock.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// What to do now about what was asked with these tools.
///
/// If somebody has asked with other tools since, it is their turn: there is one copy of the worktree, and
/// what matters is what the person did last.
pub fn decide(lines: &[Line], tools: &Digest, now: Time) -> Decision {
    let by_people = |it: &&Line| matches!(it.event, Event::Answered { .. } | Event::Asked | Event::Step);
    if lines.iter().rev().find(by_people).is_some_and(|it| it.tools != *tools) {
        return Decision::Stop;
    }
    let mut history = History::default();
    history.extend(lines.iter().filter(|it| it.tools == *tools).map(|it| (it.event, it.at)));
    history.decide(now)
}

/// How long it took the last time to confirm these commands with these tools. Others say nothing about that: one test may
/// take a second, and all of them ten minutes.
pub fn last_time(lines: &[Line], tools: &Digest, commands: &[Command]) -> Option<Duration> {
    let (start, end) = last_confirmation(lines, tools, |it| it.commands == commands)?;
    Some(end.at.since(start.at))
}

/// Whether a confirmation with these tools started and nobody wrote how it ended.
pub fn is_open(lines: &[Line], tools: &Digest) -> bool {
    let is_about_it =
        |it: &&Line| it.tools == *tools && !matches!(it.event, Event::Answered { .. } | Event::Asked | Event::Step);
    lines.iter().rev().find(is_about_it).is_some_and(|it| matches!(it.event, Event::Started { .. }))
}

/// The last one that ended, among those whose start `counts`.
fn last_confirmation<'a>(
    lines: &'a [Line],
    tools: &Digest,
    counts: impl Fn(&Line) -> bool,
) -> Option<(&'a Line, &'a Line)> {
    let mut start = None;
    let mut last = None;
    for line in lines.iter().filter(|it| it.tools == *tools) {
        match line.event {
            Event::Started { snapshot, .. } => start = counts(line).then_some((snapshot, line)),
            Event::Settled { snapshot } => {
                last = start.take().filter(|it| it.0 == snapshot).map(|(_, start)| (start, line)).or(last);
            }
            Event::Stopped | Event::Failed => start = None,
            Event::Answered { .. } | Event::Asked | Event::Step => {}
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use std::slice;
    use std::time::SystemTime;

    use chispa_vandal::read_damaged;

    use super::*;

    fn name(number: u8) -> Digest {
        format!("{number:064x}").parse().unwrap()
    }

    fn at(seconds: u64) -> Time {
        Time::from(SystemTime::UNIX_EPOCH) + Duration::from_secs(seconds)
    }

    fn line(seconds: u64, tools: u8, event: Event) -> Line {
        Line { at: at(seconds), ..Line::new(name(tools), event) }
    }

    fn started(snapshot: u8) -> Event {
        Event::Started { snapshot: name(snapshot), expected: None }
    }

    fn settled(snapshot: u8) -> Event {
        Event::Settled { snapshot: name(snapshot) }
    }

    fn diary(lines: &[Line]) -> (tempfile::TempDir, Diary) {
        let dir = tempfile::tempdir().unwrap();
        let diary = Diary::open(dir.path().join("one")).unwrap();
        lines.iter().for_each(|it| diary.add(it).unwrap());
        (dir, diary)
    }

    #[test]
    fn what_is_written_is_read() {
        let lines = [
            line(1, 1, Event::Asked),
            Line { why: Some("no space".into()), ..line(2, 1, Event::Failed) },
            line(3, 2, started(7)),
        ];
        assert_eq!(diary(&lines).1.read().unwrap(), lines);
        let (dir, diary) = diary(&[]);
        assert_eq!(diary.read().unwrap(), []);
        drop(dir);
        assert_eq!(diary.read().unwrap_err().kind(), io::ErrorKind::NotFound, "it is gone, and not empty");
    }

    /// These words are on the disks of people, so writing others does not make them go away.
    #[test]
    fn what_an_older_version_wrote_is_understood() {
        let (_dir, diary) = diary(&[]);
        let nine = name(9);
        let events = [
            format!(r#"{{"answered":{{"snapshot":"{nine}","risky":true,"every":2}}}}"#),
            format!(r#"{{"started":{{"snapshot":"{nine}","expected":{{"secs":3,"nanos":0}}}}}}"#),
            format!(r#"{{"settled":{{"snapshot":"{nine}"}}}}"#),
        ];
        let words = ["asked", "step", "stopped", "failed"].map(|it| format!("\"{it}\""));
        let line = |event: &String| format!("{{\"at\":1000,\"tools\":\"{}\",\"event\":{event}}}", name(1));
        let lines: Vec<_> = events.iter().chain(&words).map(line).collect();
        fs::write(diary.file(), lines.join("\n")).unwrap();
        let expected = [
            Event::Answered { snapshot: nine, risky: true, every: 2 },
            Event::Started { snapshot: nine, expected: Some(Duration::from_secs(3)) },
            settled(9),
            Event::Asked,
            Event::Step,
            Event::Stopped,
            Event::Failed,
        ];
        assert_eq!(diary.read().unwrap(), expected.map(|it| self::line(1, 1, it)));
    }

    #[test]
    fn whatever_a_damaged_one_says_we_go_on_or_there_is_a_reason() {
        let command = Command { dir: "leaf".into(), args: vec!["test".into()] };
        let lines = [
            line(1, 1, Event::Answered { snapshot: name(7), risky: true, every: 3 }),
            Line { commands: vec![command.clone()], ..line(2, 1, started(7)) },
            line(3, 1, settled(7)),
            Line { why: Some("no space".into()), ..line(4, 2, Event::Failed) },
        ];
        let (dir, diary) = diary(&lines);
        let whole = fs::read(diary.file()).unwrap();
        read_damaged(&[whole], move |bytes| {
            let _ = &dir;
            fs::write(diary.file(), bytes).unwrap();
            let Ok(lines) = diary.read() else { return };
            _ = (decide(&lines, &name(1), at(5)), is_open(&lines, &name(1)));
            _ = last_time(&lines, &name(1), slice::from_ref(&command));
            diary.tidy(&name(1), &lines).unwrap();
            assert!(diary.read().unwrap().len() <= lines.len());
        });
    }

    #[test]
    fn one_is_in_charge_for_each_set_of_tools() {
        let (_dir, diary) = diary(&[]);
        let first = diary.take_charge(&name(1)).unwrap();
        assert!(first.is_some());
        assert!(diary.take_charge(&name(1)).unwrap().is_none());
        assert!(diary.take_charge(&name(2)).unwrap().is_some());
        drop(first);
    }

    #[test]
    fn whoever_waits_in_front_is_seen() {
        let (_dir, diary) = diary(&[]);
        assert!(!diary.is_somebody_in_front().unwrap());
        let two = [diary.wait_in_front().unwrap(), diary.wait_in_front().unwrap()];
        assert!(diary.is_somebody_in_front().unwrap());
        drop(two);
        assert!((0..200).any(|_| {
            thread::sleep(Duration::from_millis(10));
            !diary.is_somebody_in_front().unwrap()
        }));
    }

    #[test]
    fn whoever_has_the_copy_sees_that_somebody_wants_it() {
        let (_dir, diary) = diary(&[]);
        let (diary, stop) = (&diary, &AtomicBool::new(false));
        // While another test starts a process, that process has our locks too, for an instant.
        let becomes = |is_wanted: bool| {
            (0..200).any(|_| {
                thread::sleep(Duration::from_millis(10));
                diary.is_copy_wanted().unwrap() == is_wanted
            })
        };
        let the_copy = diary.take_copy(stop).unwrap().unwrap();
        assert!(becomes(false), "whoever has it does not wait for it");
        thread::scope(|scope| {
            let other = scope.spawn(|| diary.take_copy(stop).unwrap().is_some());
            let is_seen = becomes(true);
            drop(the_copy);
            assert!(other.join().unwrap() && is_seen);
        });
        assert!(becomes(false));
    }

    #[test]
    fn nobody_leaves_with_something_unread() {
        let (_dir, diary) = diary(&[line(1, 1, Event::Asked)]);
        let charge = diary.take_charge(&name(1)).unwrap().unwrap();
        let charge = diary.leave(charge, &[]).unwrap().expect("there is a line that was not seen");
        assert!(diary.leave(charge, &diary.read().unwrap()).unwrap().is_none());
        // While another test starts a process, that process has our lock too, for an instant.
        let is_free = || {
            thread::sleep(Duration::from_millis(10));
            diary.take_charge(&name(1)).unwrap().is_some()
        };
        assert!((0..200).any(|_| is_free()));
    }

    #[test]
    fn it_does_not_grow_for_ever() {
        let lines = [
            line(1, 1, started(1)),
            line(9, 1, settled(1)),
            line(10, 2, Event::Asked),
            line(11, 1, started(2)),
            line(15, 1, settled(2)),
            line(16, 1, started(3)),
            line(17, 1, Event::Stopped),
        ];
        let (_dir, diary) = diary(&lines);
        diary.tidy(&name(1), &lines[1..]).unwrap();
        assert_eq!(diary.read().unwrap(), lines, "somebody wrote meanwhile, so it stays as it is");
        diary.tidy(&name(1), &lines).unwrap();
        let left = diary.read().unwrap();
        assert_eq!(
            left,
            [lines[2].clone(), lines[3].clone(), lines[4].clone()],
            "what others need, and how long it takes"
        );
        assert_eq!(last_time(&left, &name(1), &[]), Some(Duration::from_secs(4)));
        diary.tidy(&name(2), &left).unwrap();
        diary.add(&line(20, 1, Event::Asked)).unwrap();
        assert_eq!(diary.read().unwrap().len(), 3);
    }

    #[test]
    fn each_command_takes_its_own_time() {
        let command = |word: &str| vec![Command { dir: String::new(), args: vec!["test".into(), word.into()] }];
        let start = |seconds, word| Line { commands: command(word), ..line(seconds, 1, started(1)) };
        let lines = [start(1, "all"), line(601, 1, settled(1)), start(700, "one"), line(701, 1, settled(1))];
        let last = |word| last_time(&lines, &name(1), &command(word)).map(|it| it.as_secs());
        assert_eq!([last("all"), last("one"), last("another")], [Some(600), Some(1), None]);
    }

    #[test]
    fn one_that_died_is_noticed() {
        assert!(!is_open(&[], &name(1)));
        let lines = [line(1, 1, started(1)), line(2, 1, Event::Asked), line(3, 2, settled(1))];
        assert!(is_open(&lines, &name(1)));
        assert!(!is_open(&lines, &name(2)));
        assert_eq!(last_time(&lines, &name(1), &[]), None);
    }

    #[test]
    fn whoever_asked_last_goes_first() {
        let answered = |tools, seconds| {
            let event = Event::Answered { snapshot: name(9), risky: false, every: 1 };
            line(seconds, tools, event)
        };
        let lines = [answered(1, 1), answered(2, 2), line(3, 1, settled(5))];
        assert_eq!(decide(&lines, &name(1), at(3)), Decision::Stop);
        let lines = [answered(1, 1), answered(2, 2), line(3, 1, Event::Asked)];
        assert_eq!(decide(&lines, &name(2), at(3)), Decision::Stop);
        assert!(matches!(decide(&lines, &name(1), at(3)), Decision::Confirm(it, _) if it == name(9)));
    }
}
