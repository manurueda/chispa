//! Answers before anybody asks.
//!
//! An agent lets some seconds pass between its last edit and its question. Whoever edits says so with `chispa ahead`,
//! for example a hook of that agent. Where that happens, whoever asks something leaves a process behind with the same
//! question, in the same place and with the same variables. It asks again after each edit, so when the person does,
//! the answer is there or on its way.
//!
//! It goes when somebody asks anything, because they leave another one, and when nobody has edited for a long time.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use chispa_verdict::time::Time;

use crate::answers;
use crate::ask::{Asker, Trouble};
use crate::behind;
use crate::cli::Ahead;
use crate::desk::{Desk, Source, now};
use crate::engines::Engines;

/// How often to look for news while there is something to do.
const LOOK: Duration = Duration::from_millis(50);

/// The longest time between two looks. Whoever has waited for a while can be a bit late.
const LAZY_LOOK: Duration = Duration::from_millis(500);

/// Several files are often edited at once, so an edit counts when there has been no other for this long.
const CALM: Duration = Duration::from_millis(150);

/// For how long after the last edit or question to expect another.
const PATIENCE: Duration = Duration::from_secs(60 * 60);

/// Somebody has edited something in this worktree.
pub fn edited(desk: &Desk) -> io::Result<()> {
    fs::write(desk.diary.edited(), serde_json::to_string(&now())?)
}

/// Somebody asks the question with this name, which is the one that this process was started with. Whatever was being
/// answered ahead matters only if it is the same. If they say when they edit, somebody stays behind to answer this one
/// again after each edit.
pub fn asked(desk: &Desk, name: &str, color: bool) -> io::Result<()> {
    // Whoever starts late, because the machine is busy, has to know which edits they have missed.
    let edit = read(&desk.diary.edited())?;
    fs::write(desk.diary.asked(), name)?;
    let last = serde_json::from_str::<Time>(&edit);
    if !last.is_ok_and(|it| now().since(it) < PATIENCE) {
        return Ok(());
    }
    let mut command = Command::new(std::env::current_exe()?);
    command.args(["_ahead", if color { "color" } else { "plain" }, name, &edit]).args(std::env::args_os().skip(1));
    behind::start(command, fs::File::open("/dev/null")?, &desk.diary.log())
}

/// Answers a question again after each edit, until somebody asks something or until they seem to have gone.
pub fn run(desk: &Desk, engines: &Engines, ahead: Ahead, stop: &AtomicBool) -> Result<(), String> {
    let text = |error: io::Error| error.to_string();
    let Ahead { question: ask, color, asked, edit } = ahead;
    let mut watch = Watch { desk, stop, edit, asked };
    while watch.wait_for_edit() {
        // Those that nobody has read are about an older source.
        desk.answers.clear().map_err(text)?;
        let source = desk.look()?;
        let name = answers::name(&desk.subject(&source, ask.action, &ask.args)?, ask.engine.as_deref(), color);
        let answered = watch.while_it_matters(&source, &name, |stop| {
            Asker { desk, engines, color, is_ahead: true, stop }.ask(&ask, &mut |_| ())
        });
        match answered {
            Ok(_) | Err(Trouble::Stopped) => {}
            Err(Trouble::Wrong(why) | Trouble::NotHere(why)) => return Err(why),
        }
    }
    Ok(())
}

/// What we have seen of what the person does.
struct Watch<'a> {
    desk: &'a Desk,
    stop: &'a AtomicBool,
    /// The last edit that we know about.
    edit: String,
    /// The question that was the last one when somebody sent for us.
    asked: String,
}

impl Watch<'_> {
    /// Waits until somebody has edited something. Says no when there is nothing else to do here.
    fn wait_for_edit(&mut self) -> bool {
        let start = Instant::now();
        let mut calm_since = None;
        while !self.stop.load(Ordering::Relaxed) && self.last_asked() == self.asked && start.elapsed() < PATIENCE {
            let last = self.last_edit();
            if last != self.edit {
                self.edit = last;
                calm_since = Some(Instant::now());
            } else if calm_since.is_some_and(|it| it.elapsed() >= CALM) {
                return true;
            }
            let look = if calm_since.is_some() { LOOK } else { (start.elapsed() / 200).clamp(LOOK, LAZY_LOOK) };
            thread::sleep(look);
        }
        false
    }

    /// Does something for as long as the source stays like this and nobody asks anything else.
    fn while_it_matters<T>(&self, source: &Source, name: &str, work: impl FnOnce(&AtomicBool) -> T) -> T {
        let enough = &AtomicBool::new(false);
        let (working, worked) = mpsc::channel::<()>();
        thread::scope(|scope| {
            scope.spawn(move || {
                let mut seen = self.edit.clone();
                while worked.recv_timeout(LOOK) == Err(RecvTimeoutError::Timeout) {
                    let asked = self.last_asked();
                    let last = self.last_edit();
                    // A hook may say that something was edited when it was something else.
                    let is_old = last != seen && source.snapshot.changed_since().map_or(true, |it| !it.is_empty());
                    seen = last;
                    if is_old || asked != self.asked && asked != name || self.stop.load(Ordering::Relaxed) {
                        enough.store(true, Ordering::Relaxed);
                    }
                }
            });
            let done = work(enough);
            drop(working);
            done
        })
    }

    fn last_edit(&self) -> String {
        read(&self.desk.diary.edited()).unwrap_or_default()
    }

    fn last_asked(&self) -> String {
        read(&self.desk.diary.asked()).unwrap_or_default()
    }
}

/// What a file says, or nothing if it is not there. What is not text is not what we are looking for either.
fn read(path: &Path) -> io::Result<String> {
    match fs::read(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        text => Ok(String::from_utf8_lossy(&text?).into_owned()),
    }
}
