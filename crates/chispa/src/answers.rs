//! What is printed while a question is being answered, for whoever asks the same thing meanwhile or a moment later.
//!
//! There is a file for each question. Whoever answers it keeps the file locked, and the kernel unlocks it however they
//! end. So the others can read along, and if nobody got to the end they answer it themselves.

use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use chispa_verdict::time::Time;
use chispa_verdict::verdict::{Subject, Verdict, Word};
use serde::{Deserialize, Serialize};

/// How often to look for more.
const LOOK: Duration = Duration::from_millis(10);

/// The answers that are being given in one worktree, and those that nobody has read yet.
pub struct Answers {
    dir: PathBuf,
}

/// What comes of wanting to answer something.
pub enum Turn {
    /// It is for us to do.
    Ours(Pen),
    /// Somebody else has done it meanwhile, and the verdict is in the book.
    Theirs,
    /// We do not want to know any more.
    Stopped,
}

/// Writes down what is printed while we answer. If it is dropped before the end, nobody will take it for an answer.
pub struct Pen(File);

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    Said(String),
    End(Name),
}

/// Which verdict it was. If the book has another one now, what was printed is not about that one.
#[derive(PartialEq, Serialize, Deserialize)]
struct Name {
    at: Time,
    word: Word,
}

impl Name {
    fn of(verdict: &Verdict) -> Self {
        Self { at: verdict.answered_at(), word: verdict.word() }
    }
}

impl Answers {
    /// Those in this directory, which does not have to exist.
    pub fn open(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Takes the turn to answer something. If somebody else is answering it, says what they print until they end.
    pub fn take_turn(&self, name: &str, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> io::Result<Turn> {
        fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(name);
        while !stop.load(Ordering::Relaxed) {
            if let Some(file) = open(&path)? {
                if !is_free(&file)? && read_along(&file, stop, say)? {
                    return Ok(Turn::Theirs);
                }
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                // It is over, and whoever is here wants another one. Somebody quicker may have begun it already.
                if is_there(&file, &path) {
                    remove(&path)?;
                }
            }
            let file = match File::create_new(&path) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                file => file?,
            };
            // Somebody may have taken it for one that is over, before we could lock it.
            if is_free(&file)? && is_there(&file, &path) {
                return Ok(Turn::Ours(Pen(file)));
            }
        }
        Ok(Turn::Stopped)
    }

    /// What was printed for this verdict, if nobody has read it.
    pub fn read(&self, name: &str, verdict: &Verdict) -> io::Result<Option<Vec<String>>> {
        let Some(mut file) = open(&self.dir.join(name))? else { return Ok(None) };
        let mut text = Vec::new();
        file.read_to_end(&mut text)?;
        let mut said = Vec::new();
        let end = say_lines(&String::from_utf8_lossy(&text), &mut |line| said.push(line.to_owned()));
        Ok(end.is_some_and(|it| it == Name::of(verdict)).then_some(said))
    }

    /// Forgets an answer, because somebody has read it. Whoever is reading along can go on.
    pub fn forget(&self, name: &str) -> io::Result<()> {
        remove(&self.dir.join(name))
    }

    /// Forgets all those that nobody is giving now.
    pub fn clear(&self) -> io::Result<()> {
        let files = match fs::read_dir(&self.dir) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            files => files?,
        };
        for path in files.map(|it| it.map(|it| it.path())) {
            let path = path?;
            if open(&path)?.map(|it| is_free(&it)).transpose()? == Some(true) {
                remove(&path)?;
            }
        }
        Ok(())
    }
}

/// The name of a question, when the person chose this engine or none and wants colors or not.
pub fn name(subject: &Subject, engine: Option<&str>, color: bool) -> String {
    let words = (subject.snapshot, subject.environment, &subject.command, engine, color);
    blake3::hash(format!("{words:?}").as_bytes()).to_hex().to_string()
}

impl Pen {
    /// Writes a line down. If it cannot, whoever reads along will answer by themselves.
    pub fn say(&mut self, line: &str) {
        self.write(&Line::Said(line.into()));
    }

    /// This is all, and this verdict is in the book.
    pub fn end(mut self, verdict: &Verdict) {
        self.write(&Line::End(Name::of(verdict)));
    }

    fn write(&mut self, line: &Line) {
        let text = serde_json::to_string(line).unwrap_or_default();
        _ = self.0.write_all(format!("{text}\n").as_bytes());
    }
}

impl Drop for Pen {
    /// A program that is starting right now may have it too, for an instant, so closing it is not enough.
    fn drop(&mut self) {
        _ = self.0.unlock();
    }
}

/// Says what somebody else writes until they end. Whether they got to the end of the answer. If they did not, and we
/// were not stopped, the file is ours now.
fn read_along(mut file: &File, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> io::Result<bool> {
    let mut unread = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        // In this order, or we could miss what they wrote in between.
        let is_over = is_free(file)?;
        file.read_to_end(&mut unread)?;
        let whole = unread.iter().rposition(|it| *it == b'\n').map_or(0, |it| it + 1);
        let lines: Vec<_> = unread.drain(..whole).collect();
        if say_lines(&String::from_utf8_lossy(&lines), say).is_some() {
            return Ok(true);
        }
        if is_over {
            return Ok(false);
        }
        thread::sleep(LOOK);
    }
    Ok(false)
}

/// Says some lines. If they are all, says of which verdict.
fn say_lines(text: &str, say: &mut dyn FnMut(&str)) -> Option<Name> {
    text.lines().find_map(|line| match serde_json::from_str(line) {
        Ok(Line::Said(line)) => {
            say(&line);
            None
        }
        Ok(Line::End(name)) => Some(name),
        Err(_) => None,
    })
}

fn open(path: &Path) -> io::Result<Option<File>> {
    match File::open(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        file => file.map(Some),
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// Whether nobody else has it. If so, it is ours for as long as this file is open.
fn is_free(file: &File) -> io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn is_there(file: &File, path: &Path) -> bool {
    let place = |it: fs::Metadata| (it.dev(), it.ino());
    file.metadata().and_then(|ours| Ok(place(ours) == place(fs::metadata(path)?))).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;

    use chispa_vandal::read_damaged;
    use chispa_verdict::verdict::Command;

    use super::*;
    use crate::desk::{nobody, now};

    static NEVER: AtomicBool = AtomicBool::new(false);

    fn answers() -> (tempfile::TempDir, Answers) {
        let dir = tempfile::tempdir().unwrap();
        let answers = Answers::open(dir.path().join("answers"));
        (dir, answers)
    }

    fn verdict() -> Verdict {
        verdict_at(now())
    }

    fn verdict_at(time: Time) -> Verdict {
        let name = "0".repeat(64).parse().unwrap();
        let command = Command { dir: String::new(), args: vec!["test".into()] };
        Verdict::answered(Subject { snapshot: name, environment: name, command }, nobody("a test".into()), time)
    }

    fn turn(answers: &Answers) -> Option<Pen> {
        match answers.take_turn("one", &NEVER, &mut |_| ()).unwrap() {
            Turn::Ours(pen) => Some(pen),
            Turn::Theirs | Turn::Stopped => None,
        }
    }

    /// Asks the same as somebody who is answering, and waits until this one is reading along. Whether it is their
    /// turn in the end, and what they have read.
    fn read_along_with(answers: &Answers, meanwhile: impl FnOnce()) -> (bool, Vec<String>) {
        let (reading, read) = mpsc::channel();
        thread::scope(|scope| {
            let other = scope.spawn(move || {
                let mut said = Vec::new();
                let turn = answers.take_turn("one", &NEVER, &mut |line| {
                    said.push(line.to_owned());
                    _ = reading.send(());
                });
                (matches!(turn.unwrap(), Turn::Ours(_)), said)
            });
            read.recv().unwrap();
            meanwhile();
            other.join().unwrap()
        })
    }

    #[test]
    fn whoever_asks_the_same_reads_along() {
        let (_dir, answers) = answers();
        let mut pen = turn(&answers).expect("nobody is answering it");
        pen.say("first \"line\"");
        let (is_theirs, said) = read_along_with(&answers, || {
            pen.say("second");
            pen.end(&verdict());
        });
        assert_eq!((is_theirs, said), (false, vec!["first \"line\"".to_owned(), "second".into()]));
        assert!(matches!(answers.take_turn("other", &NEVER, &mut |_| ()).unwrap(), Turn::Ours(_)));
    }

    #[test]
    fn if_somebody_does_not_get_to_the_end_it_is_the_turn_of_another() {
        let (_dir, answers) = answers();
        let mut pen = turn(&answers).unwrap();
        pen.say("half");
        let (is_theirs, said) = read_along_with(&answers, || drop(pen));
        assert_eq!((is_theirs, said), (true, vec!["half".to_owned()]));
    }

    #[test]
    fn what_was_printed_goes_with_its_verdict_and_no_other() {
        let (_dir, answers) = answers();
        let ours = verdict();
        assert_eq!(answers.read("one", &ours).unwrap(), None);
        let mut pen = turn(&answers).unwrap();
        pen.say("it fails");
        assert_eq!(answers.read("one", &ours).unwrap(), None, "it is not over yet");
        pen.end(&ours);
        assert_eq!(answers.read("one", &ours).unwrap(), Some(vec!["it fails".to_owned()]));
        let later = verdict_at(now() + Duration::from_secs(1));
        assert_eq!(answers.read("one", &later).unwrap(), None, "somebody has asked again since");
        answers.forget("one").unwrap();
        assert_eq!(answers.read("one", &ours).unwrap(), None);
    }

    #[test]
    fn a_damaged_answer_is_not_there_or_goes_with_its_verdict() {
        let (dir, answers) = answers();
        let ours = verdict();
        let mut pen = turn(&answers).unwrap();
        ["it \"fails\"", "in ñandú", ""].iter().for_each(|it| pen.say(it));
        pen.end(&ours);
        let file = answers.dir.join("one");
        let whole = fs::read(&file).unwrap();
        read_damaged(&[whole], move |bytes| {
            let _ = &dir;
            fs::write(&file, bytes).unwrap();
            _ = answers.read("one", &ours).unwrap();
            // It is free, so nobody waits for it.
            drop(turn(&answers).expect("whoever wrote it has gone"));
        });
    }

    #[test]
    fn only_what_nobody_is_answering_is_cleared() {
        let (_dir, answers) = answers();
        answers.clear().unwrap();
        turn(&answers).unwrap().end(&verdict());
        let Turn::Ours(_other) = answers.take_turn("other", &NEVER, &mut |_| ()).unwrap() else { panic!() };
        answers.clear().unwrap();
        let left: Vec<_> = fs::read_dir(&answers.dir).unwrap().map(|it| it.unwrap().file_name()).collect();
        assert_eq!(left, ["other"]);
    }

    #[test]
    fn whoever_does_not_want_to_wait_does_not() {
        let (_dir, answers) = answers();
        let _pen = turn(&answers).unwrap();
        assert!(matches!(answers.take_turn("one", &AtomicBool::new(true), &mut |_| ()).unwrap(), Turn::Stopped));
    }

    #[test]
    fn many_at_once_have_one_turn() {
        const ALL: usize = 16;
        let (_dir, answers) = answers();
        let (answers, readers) = (&answers, &AtomicUsize::new(0));
        let ask = || match answers.take_turn("one", &NEVER, &mut |_| _ = readers.fetch_add(1, Ordering::Relaxed)) {
            Ok(Turn::Ours(mut pen)) => {
                pen.say("wait for me");
                while readers.load(Ordering::Relaxed) < ALL - 1 {
                    thread::sleep(LOOK);
                }
                pen.end(&verdict());
                true
            }
            Ok(Turn::Theirs) => false,
            Ok(Turn::Stopped) | Err(_) => panic!("nobody stopped it"),
        };
        let turns = thread::scope(|scope| {
            let all: Vec<_> = (0..ALL).map(|_| scope.spawn(ask)).collect();
            all.into_iter().map(|it| it.join().unwrap()).filter(|it| *it).count()
        });
        assert_eq!(turns, 1);
    }
}
