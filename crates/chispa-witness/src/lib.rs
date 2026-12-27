//! Writes down what a test program looks at while it runs. If it passes, and nothing of that changes, there is no
//! need to run it again, here or in another worktree.
//!
//! A small library goes into the program when it starts, and into the programs that it starts itself (`library`). It
//! writes a line in a log for everything that they look at or change. When they are over, [`read`] makes sense of
//! the log: what a program made by itself is not something that it looked at, wherever it is.
//!
//! The same library sees what the macros of a compiler do ([`Witness::enter_compiler`], [`read_compiler`]). There it
//! also changes one thing: where the compiler asks for a hard link to a file, it gets a clone, which takes a Mac less
//! time.
//!
//! What we cannot see is never left out in silence: then the answer is [`Blind`], and the program has to run again.
//! The exceptions are few, and `library/lib.rs` has the list. What we know about each function of the system is in
//! `library/lib.rs` too, for those that we watch, and in `library/shared/names.rs`, with the reasons, for those that
//! nobody needs to watch.
//!
//! Today this only works on a Mac with an Apple processor.

mod addresses;
mod alive;
mod log;
mod paths;
mod processes;
mod story;

#[path = "../library/entry.rs"]
mod entry;
#[path = "../library/shared/line.rs"]
mod line;

// The library has no tests of its own, because it cannot have the standard library. This is what it knows without
// asking the system, which can be tried anywhere.
#[cfg(test)]
#[path = "../library/shared/hash.rs"]
mod hash;
#[cfg(test)]
#[path = "../library/shared/names.rs"]
mod names;
#[cfg(test)]
#[path = "../library/start.rs"]
mod start;
#[cfg(test)]
#[path = "../library/std_names.rs"]
mod std_names;

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use entry::{INSERTED, Kind};

/// The library, or nothing if we were compiled for another kind of machine.
const LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/witness"));

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Whether anybody can look into programs on this kind of machine.
pub const fn can_look() -> bool {
    !LIBRARY.is_empty()
}

/// A way to look into programs.
pub struct Witness {
    library: PathBuf,
}

/// What some programs looked at, and what they left changed. What they made themselves is not something that they
/// looked at.
///
/// Every path is absolute and says the same in one way only: it has no `.` or `..`, and it starts with `/private`
/// where the system has a link to there, which is in `/tmp`, `/var` and `/etc`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Seen {
    /// Files that somebody read, and libraries that they loaded, but not those that come with the system.
    pub files: BTreeSet<PathBuf>,
    /// Folders where somebody asked which names there are.
    pub folders: BTreeSet<PathBuf>,
    /// Somebody asked for its size, its dates or who can use it, or learnt that it is not a folder. Most programs do
    /// it just to know whether it is there, and nobody can tell. It is not here if it is in `files`, `programs` or
    /// `known`, although a file with the same content can have another date.
    pub dated: BTreeSet<PathBuf>,
    /// Somebody learnt that it is there, and nothing else.
    pub present: BTreeSet<PathBuf>,
    /// Somebody asked whether it is a link, or where it leads. If it is not a link, that is an answer too.
    pub links: BTreeSet<PathBuf>,
    /// Somebody looked for it and it was not there.
    pub absent: BTreeSet<PathBuf>,
    /// Variables that somebody asked for by their names.
    pub variables: BTreeSet<String>,
    /// The programs that could look at all of them, by where they really are. The first one can be here, and so can
    /// those that they made themselves.
    pub all_variables: BTreeSet<PathBuf>,
    /// Whether somebody asked for the date.
    pub clock: bool,
    /// Whether somebody asked which folder they were in, or where their program was.
    pub place: bool,
    /// What somebody asked about the machine and its users, for people.
    pub machine: BTreeSet<String>,
    /// Programs that they started, and that we could see too.
    pub programs: BTreeSet<PathBuf>,
    /// Programs that they started and that nobody saw, but whoever reads this knew what they look at.
    pub known: BTreeSet<PathBuf>,
    /// What they made, changed or removed outside their own directories. If they made a folder, what is inside is not
    /// here. What was not there before and is not there any more is not here either.
    pub written: BTreeSet<PathBuf>,
}

/// What the macros of a compiler did, and what it did itself. It says what it reads by other means.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Compiled {
    /// As if all the macros were one program, whose `files` have their libraries too. The compiler itself can be in
    /// `programs`, if it was started in another way, and then in `all_variables`.
    pub macros: Seen,
    /// The libraries that the compiler opened, by the path that it gave. Of some it only opens the metadata, and those
    /// of the crate that it makes are here too.
    pub opened: BTreeSet<PathBuf>,
    /// The programs that it started, by the path that it gave, which may be only a name. Nobody saw what they did.
    pub started: BTreeSet<PathBuf>,
}

/// Why nobody can know all that some programs looked at.
#[derive(Debug, Clone, PartialEq)]
pub struct Blind {
    /// For people. It goes after the name of the first program, as in "it runs /bin/sh, which nobody can look into".
    pub why: String,
    /// Whether they depended on something that can change although no file does, such as the network, a device or a
    /// process that was there before them. Then not even the same program in the same place has to give the same
    /// answer again. If it is false, it is only that we could not see. If both happened, this is true, and `why` is
    /// about this.
    pub is_restless: bool,
}

impl Witness {
    /// `folder` is where the library stays. Nothing if we cannot look into programs here.
    pub fn new(folder: &Path) -> Option<Self> {
        let library = can_look().then(|| install(folder, "witness", LIBRARY)).flatten()?;
        Some(Self { library })
    }

    /// Makes a program that is about to start, and whatever it starts, write in `log` what they look at. The program
    /// runs the same whether we can look into it or not. If we cannot, [`read`] will say so.
    ///
    /// Everything that `program` needs has to be there already, because another way to start it, such as another
    /// folder, can make it another program.
    pub fn enter(&self, program: &mut Command, log: &Path) -> io::Result<()> {
        self.enter_with(entry::LOG, program, log)
    }

    /// The same for a compiler, or for a program that starts one, as rustup does once it has chosen it. Only what its
    /// macros do is written down, and nobody goes with the programs that they start.
    pub fn enter_compiler(&self, compiler: &mut Command, log: &Path) -> io::Result<()> {
        self.enter_with(entry::LOG_OF_MACROS, compiler, log)
    }

    fn enter_with(&self, variable: &str, program: &mut Command, log: &Path) -> io::Result<()> {
        let (path, log) = (std::path::absolute(program.get_program())?, std::path::absolute(log)?);
        let is_open = !has_another_library(program) && lets_us_in(&path)?;
        log::create(&log, &path, is_open)?;
        if is_open {
            let first = [format!("{}:", log::FIRST).as_bytes(), log.as_os_str().as_bytes()].concat();
            program.env(INSERTED, &self.library).env(variable, OsString::from_vec(first));
        }
        Ok(())
    }
}

/// A program that nobody can look into, and how somebody started it.
#[derive(Debug, Clone, Copy)]
pub struct Closed<'a> {
    /// Where it is.
    pub program: &'a Path,
    /// What it was given, without its own name.
    pub args: &'a [OsString],
    /// Where it started.
    pub folder: &'a Path,
}

/// What a program looks at although nobody saw it, because somebody knows what it does.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Known {
    /// Files that it reads and folders that it lists. It does not matter if they are not there. If they are not
    /// absolute, they start where the program did.
    pub files: Vec<PathBuf>,
    /// The names of the variables that it asks for.
    pub variables: Vec<String>,
}

/// Makes sense of a log, once the program and everything that it started are over.
///
/// What is below `own` is of no interest: their temporary directories, which were empty when they started.
///
/// `knows` hears of each program that they started and that nobody could see. Its answer has to be all that the
/// program looks at, besides its standard input, which we follow like any other file. The program must not change
/// anything but what it writes in its standard output, because we would not know who did it. If nobody knows a
/// program, nobody knows what they all looked at.
pub fn read(log: &Path, own: &[PathBuf], knows: &dyn Fn(&Closed) -> Option<Known>) -> Result<Seen, Blind> {
    story::tell(&log::read(log)?, own, knows)
}

/// Makes sense of the log of a compiler, which can still be running. Then it is what its macros have done so far.
/// Nothing if we are not in it, and if it could not start either, that can be because of us.
///
/// `knows` hears of each program that a macro started, as in [`read`]. For the reason why nobody can know what they
/// did, they are one program: "runs git, which nobody can look into".
pub fn read_compiler(log: &Path, knows: &dyn Fn(&Closed) -> Option<Known>) -> Result<Option<Compiled>, Blind> {
    story::tell_of_compiler(&log::read(log)?, knows)
}

impl Blind {
    /// We could not see something.
    fn unseen(why: impl Into<String>) -> Self {
        Self { why: why.into(), is_restless: false }
    }

    /// They depended on something that is not in any file.
    fn restless(why: impl Into<String>) -> Self {
        Self { why: why.into(), is_restless: true }
    }
}

/// Whether somebody wants the system to load something else into the program.
fn has_another_library(program: &Command) -> bool {
    let mut changed = program.get_envs().filter(|(name, _)| *name == INSERTED);
    changed.next().map_or_else(|| std::env::var_os(INSERTED).is_some(), |(_, value)| value.is_some())
}

/// Whether the system lets our library into a program.
fn lets_us_in(program: &Path) -> io::Result<bool> {
    Ok(match kind_of(program)? {
        Kind::Open => true,
        Kind::Closed => false,
        Kind::Script(line) => {
            let interpreter = line.split(|it| *it == 0).next().unwrap_or_default();
            matches!(kind_of(Path::new(OsStr::from_bytes(interpreter))), Ok(Kind::Open))
        }
    })
}

fn kind_of(program: &Path) -> io::Result<Kind> {
    /// Whoever starts it becomes somebody else.
    const CHANGES_USER: u32 = 0o6000;
    let file = File::open(program)?;
    if file.metadata()?.mode() & CHANGES_USER != 0 {
        return Ok(Kind::Closed);
    }
    Ok(entry::kind(&|place, bytes| file.read_at(bytes, place).unwrap_or(0)))
}

/// Writes a library that goes into programs in a folder, once, whole or not at all, and says where it is. Its name
/// starts with this word, and each content has another one. Nothing if that cannot be done there.
pub fn install(folder: &Path, word: &str, content: &[u8]) -> Option<PathBuf> {
    let mut name = DefaultHasher::new();
    content.hash(&mut name);
    let library = std::path::absolute(folder).ok()?.join(format!("{word}-{:016x}.dylib", name.finish()));
    // The system separates several libraries with a colon.
    if library.as_os_str().as_bytes().contains(&b':') {
        return None;
    }
    // A program that finds a damaged library does not start, or it dies when it gets to the damage.
    if !fs::read(&library).is_ok_and(|it| it == content) {
        write_whole(&library, content).ok()?;
    }
    // If that is not possible, it goes away sooner and comes back.
    let _ = note_use(&library);
    Some(library)
}

/// Leaves a trace of when somebody used a library, once a day. Every version of us has its own, and no program starts
/// without the one that it has to take in. So one goes away only when nobody has used it for long.
fn note_use(library: &Path) -> io::Result<()> {
    let is_recent = |it: SystemTime| it.elapsed().is_ok_and(|ago| ago < DAY);
    if fs::metadata(library)?.modified().is_ok_and(is_recent) {
        return Ok(());
    }
    File::open(library)?.set_modified(SystemTime::now())
}

/// Writes the library where nobody sees half of it, not even other threads that do the same. Whoever could change it
/// would be in every program.
fn write_whole(library: &Path, content: &[u8]) -> io::Result<()> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let unfinished = library.with_extension(format!("{}-{count}", std::process::id()));
    let file = File::options().write(true).create_new(true).mode(0o600).open(&unfinished);
    file.and_then(|mut it| it.write_all(content)).and_then(|()| fs::rename(&unfinished, library)).inspect_err(|_| {
        let _ = fs::remove_file(&unfinished);
    })
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    #[test]
    fn a_damaged_library_is_written_again() {
        let folder = tempfile::tempdir().unwrap();
        let install = || install(folder.path(), "witness", b"a library").unwrap();
        let library = install();
        // As long as the whole one.
        fs::write(&library, "a damaged").unwrap();
        thread::scope(|scope| (0..8).for_each(|_| _ = scope.spawn(install)));
        assert_eq!(fs::read(&library).unwrap(), b"a library");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1, "nothing else stays");
    }

    #[test]
    fn a_folder_with_a_colon_is_of_no_use() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("a:b");
        fs::create_dir(&folder).unwrap();
        assert!(install(&folder, "witness", b"a library").is_none());
    }

    /// Everybody could read it in our program.
    #[test]
    fn it_does_not_say_where_it_was_built() {
        let folder = env!("OUT_DIR").as_bytes();
        assert!(!LIBRARY.windows(folder.len()).any(|it| it == folder));
    }

    #[test]
    fn the_date_of_a_library_says_when_somebody_used_it() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("witness.dylib");
        assert!(note_use(&library).is_err() && !library.exists(), "it does not come back");
        fs::write(&library, "whole").unwrap();
        let now = SystemTime::now();
        // The last one is what a clock that was ahead leaves.
        for (last, is_enough) in [(now - DAY / 2, true), (now - 2 * DAY, false), (now + 9 * DAY, false)] {
            File::open(&library).unwrap().set_modified(last).unwrap();
            let before = fs::metadata(&library).unwrap().modified().unwrap();
            note_use(&library).unwrap();
            let after = fs::metadata(&library).unwrap().modified().unwrap();
            assert_eq!(after == before, is_enough);
            assert!(is_enough || after.elapsed().unwrap() < DAY / 2);
        }
        assert_eq!(fs::read(&library).unwrap(), b"whole");
    }

    /// Cargo tells only itself what is in that file, and this goes into the programs of others.
    #[test]
    fn rustc_goes_around_its_faults_here_too() {
        let file = include_str!("../../../.cargo/config.toml");
        let flags = file.split_once("rustflags = [").unwrap().1.split_once(']').unwrap().0;
        let mut flags = flags.split('"').skip(1).step_by(2);
        let told = include_str!(concat!(env!("OUT_DIR"), "/witness.told"));
        assert!(LIBRARY.is_empty() || flags.all(|it| told.contains(it)), "{told}");
    }
}
