//! What happened in one worktree, and who is taking care of confirming it.
//!
//! The commands that people type write here, and the [confirmer](crate::confirmer) reads. There is no
//! other communication between them.

use std::fs::{self, DirBuilder, File, Metadata};
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use chispa_process::files::{if_there, is_free};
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
    /// Why it ended without an answer, if somebody has to know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Where it says what happened, if stock Rust changed its mind when it began from nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<String>,
    /// What is being confirmed, if stock Rust started.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<Command>,
}

impl Line {
    /// Something that happens now, with these tools.
    pub fn new(tools: Digest, event: Event) -> Self {
        Self { at: now(), tools, event, why: None, changed: None, commands: Vec::new() }
    }
}

/// The diary of one worktree.
pub struct Diary {
    dir: PathBuf,
}

/// Being in charge of confirming what is asked with some tools. It ends when it is dropped, or when the
/// process ends, however it ends.
pub struct Charge {
    lock: File,
    place: PathBuf,
}

impl Charge {
    /// Whether this is still the file that everybody else finds.
    fn is_in_place(&self) -> io::Result<bool> {
        let Some(there) = if_there(fs::metadata(&self.place))? else { return Ok(false) };
        Ok(is_same(&there, &self.lock.metadata()?))
    }
}

impl From<Charge> for File {
    /// Whoever gets this file is in charge.
    fn from(it: Charge) -> Self {
        it.lock
    }
}

/// Waiting in front of the screen until something is confirmed.
pub struct InFront(#[expect(dead_code, reason = "it is a lock")] File);

/// Being the only one who uses the copy of the worktree.
pub struct TheCopy(#[expect(dead_code, reason = "it is a lock")] File);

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

    /// What there was around the last question that somebody got an answer to.
    pub fn around(&self) -> PathBuf {
        self.dir.join("around")
    }

    /// The files of the source that the tests write again each time.
    pub fn habits(&self) -> PathBuf {
        self.dir.join("habits")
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
        loop {
            let charge = self.charge(tools)?;
            let is_ours = is_free(&charge.lock)?;
            // Whoever leaves takes the file away, and then another one is the lock.
            if charge.is_in_place()? {
                return Ok(is_ours.then_some(charge));
            }
        }
    }

    /// The charge that this process got as its input from whoever [started](crate::behind::start) it. If nobody gave it
    /// one, it takes it.
    pub fn inherit_charge(&self, tools: &Digest) -> io::Result<Option<Charge>> {
        let charge = self.charge(tools)?;
        match given(&charge.lock)? {
            Some(lock) => Ok(Some(Charge { lock, ..charge })),
            None => self.take_charge(tools),
        }
    }

    /// The lock of whoever is in charge.
    fn charge(&self, tools: &Digest) -> io::Result<Charge> {
        let name = format!("confirming-{tools}");
        Ok(Charge { lock: self.lock(&name)?, place: self.dir.join(name) })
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
        // There is one for all the tools that there have ever been here, and these may never come back.
        _ = fs::remove_file(&charge.place);
        // Closing it is not enough if it is our input too.
        charge.lock.unlock()?;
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
        if_there(fs::remove_file(&new))?;
        // Without any line it would not exist.
        File::create(&new)?;
        kept.into_iter().try_for_each(|it| journal::append(&new, it))?;
        fs::rename(new, self.file())
    }

    /// Waits until nobody else uses the copy of this worktree. Nobody will, until what it returns is dropped.
    /// Returns nothing if `is_over` says so before that.
    pub fn take_copy(&self, is_over: impl Fn() -> bool) -> io::Result<Option<TheCopy>> {
        let file = self.lock("copy")?;
        while !is_over() {
            if is_free(&file)? {
                return Ok(Some(TheCopy(file)));
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(None)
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
    Ok(is_same(&given.metadata()?, &lock.metadata()?).then_some(given))
}

fn is_same(one: &Metadata, other: &Metadata) -> bool {
    (one.dev(), one.ino()) == (other.dev(), other.ino())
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

/// How long it took the last time to confirm these commands with these tools. Others say nothing about that: one test
/// may take a second, and all of them ten minutes.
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
    use std::os::unix::fs::PermissionsExt;
    use std::slice;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
    fn a_charge_leaves_nothing_behind() {
        let (_dir, diary) = diary(&[line(1, 1, Event::Asked)]);
        let files = || fs::read_dir(&diary.dir).unwrap().filter(|it| !is_usual(it.as_ref().unwrap())).count();
        let charge = diary.take_charge(&name(1)).unwrap().unwrap();
        assert_eq!(files(), 1);
        let charge = diary.leave(charge, &[]).unwrap().unwrap();
        assert_eq!(files(), 1, "it has not left");
        assert!(diary.leave(charge, &diary.read().unwrap()).unwrap().is_none());
        assert_eq!(files(), 0);
    }

    fn is_usual(it: &fs::DirEntry) -> bool {
        ["diary", "pen"].iter().any(|name| it.file_name() == *name)
    }

    #[test]
    fn however_many_come_and_leave_only_one_is_in_charge() {
        let (_dir, diary) = diary(&[]);
        let (diary, in_charge, turns) = (&diary, &AtomicBool::new(false), &AtomicUsize::new(0));
        let come_and_leave = || {
            while turns.load(Ordering::Relaxed) < 500 {
                let Some(charge) = diary.take_charge(&name(1)).unwrap() else { continue };
                // If one is wrong, the others end too.
                turns.fetch_add(1, Ordering::Relaxed);
                assert!(!in_charge.swap(true, Ordering::SeqCst), "there are two");
                // So long that a second one would meet the first.
                thread::sleep(Duration::from_micros(200));
                in_charge.store(false, Ordering::SeqCst);
                assert!(diary.leave(charge, &[]).unwrap().is_none());
            }
        };
        thread::scope(|scope| (0..8).for_each(|_| _ = scope.spawn(come_and_leave)));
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
        diary.tidy(&name(3), &left).unwrap();
        assert_eq!(diary.read().unwrap(), left, "all of it is of others");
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
    fn only_one_that_ended_says_how_long_it_takes() {
        let last = |rest: &[Line]| {
            let mut lines = vec![line(1, 1, started(1))];
            lines.extend_from_slice(rest);
            last_time(&lines, &name(1), &[]).map(|it| it.as_secs())
        };
        assert_eq!(last(&[line(5, 1, settled(1)), line(9, 1, settled(1))]), Some(4));
        assert_eq!(last(&[line(5, 1, settled(2))]), None, "that is about another source");
        for event in [Event::Stopped, Event::Failed] {
            assert_eq!(last(&[line(3, 1, event), line(5, 1, settled(1))]), None);
        }
    }

    #[test]
    fn whoever_writes_waits_for_the_pen_and_nobody_else_can_look() {
        let (_dir, diary) = diary(&[]);
        let pen = diary.pen().unwrap();
        thread::scope(|scope| {
            let writes = scope.spawn(|| diary.add(&line(1, 1, Event::Asked)));
            thread::sleep(Duration::from_millis(50));
            assert_eq!(diary.read().unwrap(), []);
            pen.unlock().unwrap();
            writes.join().unwrap().unwrap();
        });
        assert_eq!(diary.read().unwrap().len(), 1);
        let mode = fs::metadata(&diary.dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "it says what somebody works on");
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
        // What somebody has confirmed with other tools says nothing about these.
        let lines = [answered(1, 1), line(2, 2, started(9)), line(3, 2, settled(9))];
        assert!(matches!(decide(&lines, &name(1), at(3)), Decision::Confirm(it, _) if it == name(9)));
        assert_eq!(decide(&[answered(1, 1), answered(2, 2)], &name(1), at(3)), Decision::Stop);
    }
}
