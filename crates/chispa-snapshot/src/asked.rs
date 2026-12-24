//! What rustc and Cargo say of themselves, without starting them each time.
//!
//! To ask takes three processes, and on a busy machine each one waits for its turn. The answer changes when a file of the
//! toolchain does, or when rustup chooses another toolchain, and we know where it looks for that. With anything else
//! between us and them, like a script, nobody knows, so then they are asked each time. But several parts of a question
//! want to know it at the same moment, and one answer is enough for all of them.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::thread;

use crate::Error;
use crate::read::whole;
use crate::shell::Shell;
use crate::tools::{Fact, about, ask, files, names, numbers};

/// How many answers are remembered. People have few toolchains, and few terminals that are not alike.
const MOST: usize = 32;

/// The newest rustup that we have read. A newer one may look for the toolchain somewhere else too, so with it nothing
/// is remembered.
pub const NEWEST_RUSTUP: (u32, u32) = (1, 29);

/// Whoever adds something to what is remembered does it alone.
static TURN: Mutex<()> = Mutex::new(());

/// What somebody in this process is asking right now, for those who want to know the same.
static ASKED: Mutex<Vec<(Question, Weak<Answer>)>> = Mutex::new(Vec::new());

/// Who is asked, from where, and with which variables. What is `around` comes from these, or from the system.
type Question = (OsString, PathBuf, Vec<(OsString, OsString)>);

/// What they said, as soon as they have said it. Nothing if they did not.
type Answer = OnceLock<Option<Said>>;

/// What they say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Said {
    pub rustc: Vec<u8>,
    pub cargo: Vec<u8>,
    /// How the files of the toolchain are.
    pub files: Vec<u8>,
    /// Where they are.
    sysroot: PathBuf,
    /// How its two programs were before anybody asked them.
    programs: Vec<u8>,
}

/// An answer that somebody got before.
struct Asked {
    who: blake3::Hash,
    /// How the files of the toolchain were, its programs included.
    files: blake3::Hash,
    said: [Vec<u8>; 3],
}

/// Where to find what they said before, and whether to believe it.
#[derive(Clone, Copy)]
pub(crate) struct Before<'a> {
    pub memory: &'a Path,
    pub is_enough: bool,
}

/// Asks them, unless what they said `before` is enough. `around` is anything else that may change that.
pub(crate) fn said(shell: Shell, rustc: &OsStr, around: &[&Fact], before: Before) -> Result<Said, Error> {
    let find = || find(shell, [rustc, OsStr::new("cargo")], around, before);
    // What somebody else is hearing now began before.
    if !before.is_enough {
        return find();
    }
    once((rustc.to_owned(), shell.dir.to_owned(), shell.variables.to_vec()), find)
}

/// Finds out something, unless somebody is doing it already. Then this is the answer for both.
fn once(question: Question, find: impl Fn() -> Result<Said, Error>) -> Result<Said, Error> {
    let (answer, mut failure) = (answer_to(question), None);
    let said = answer.get_or_init(|| find().map_err(|error| failure = Some(error)).ok()).clone();
    // If it went wrong for somebody else, this one has to say why too.
    said.map_or_else(|| failure.map_or_else(&find, Err), Ok)
}

/// Where the answer is going to be. It is forgotten when the last of those who are waiting has it.
fn answer_to(question: Question) -> Arc<Answer> {
    let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    asked.retain(|it| it.1.strong_count() > 0);
    asked.iter().find(|it| it.0 == question).and_then(|it| it.1.upgrade()).unwrap_or_else(|| {
        let new = Arc::default();
        asked.push((question, Arc::downgrade(&new)));
        new
    })
}

fn find(shell: Shell, programs: [&OsStr; 2], around: &[&Fact], before: Before) -> Result<Said, Error> {
    let Some(who) = who(shell, programs, around) else { return say(shell, programs) };
    let _alone = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut known = read(before.memory);
    if let Some(said) = known.iter().filter(|it| before.is_enough && it.who == who).find_map(Asked::still) {
        return Ok(said);
    }
    let said = say(shell, programs)?;
    // Somebody may have changed it while they were answering.
    let is_still = || self::who(shell, programs, around) == Some(who) && said.is_still();
    if has_both(&said.sysroot) && is_known(shell, programs) && is_still() {
        keep(&mut known, Asked::new(who, &said));
        // Without it the next one asks again.
        let _ = write(before.memory, &known);
    }
    Ok(said)
}

/// Asks them now.
fn say(shell: Shell, [rustc, cargo]: [&OsStr; 2]) -> Result<Said, Error> {
    let sysroot = ask(shell, "rustc", rustc, &["--print", "sysroot"])?;
    let sysroot = PathBuf::from(OsStr::from_bytes(sysroot.trim_ascii_end()));
    let (files, programs) = (files(&sysroot).map_err(Error::io(&sysroot))?, its_programs(&sysroot));
    let (rustc, cargo) = thread::scope(|scope| {
        let cargo = scope.spawn(|| ask(shell, "cargo", cargo, &["-vV"]));
        let rustc = ask(shell, "rustc", rustc, &["-vV"]);
        (rustc, cargo.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
    });
    Ok(Said { rustc: rustc?, cargo: cargo?, files, sysroot, programs })
}

/// How the programs of a toolchain are.
fn its_programs(sysroot: &Path) -> Vec<u8> {
    ["bin/rustc", "bin/cargo"].map(|it| about(&sysroot.join(it)).unwrap_or_default()).concat()
}

/// The name of whoever would answer. Nothing if that cannot be known from here.
fn who(shell: Shell, programs: [&OsStr; 2], around: &[&Fact]) -> Option<blake3::Hash> {
    let mut who = blake3::Hasher::new_derive_key("chispa-snapshot: who answers for a toolchain, version 1");
    let mut add = |part: &[u8]| {
        who.update(&(part.len() as u64).to_le_bytes()).update(part);
    };
    for program in programs {
        add(&about(&shell.find(program)?)?);
    }
    for fact in around {
        add(fact.name.as_bytes());
        add(&fact.value);
    }
    if are_of_rustup(shell, programs) {
        chosen(shell)?.iter().for_each(|it| add(it));
    } else if !are_together(shell, programs) {
        return None;
    }
    Some(who.finalize())
}

/// All that rustup looks at to choose a toolchain, besides its variables. Nothing if somebody chose one by its path, which
/// can lead anywhere.
fn chosen(shell: Shell) -> Option<Vec<Vec<u8>>> {
    if shell.get("RUSTUP_TOOLCHAIN").is_some_and(|it| it.as_bytes().contains(&b'/')) {
        return None;
    }
    let home = shell.home("RUSTUP_HOME", ".rustup")?;
    let of_everybody =
        shell.get("RUSTUP_OVERRIDE_UNIX_FALLBACK_SETTINGS").unwrap_or("/etc/rustup/settings.toml".as_ref());
    let [own, of_everybody] =
        [home.join("settings.toml"), shell.dir.join(of_everybody)].map(|it| fs::read_to_string(it).unwrap_or_default());
    let here = here(shell.dir, &toml::from_str(&own).ok()?)?;
    let mut all = vec![own.into_bytes(), of_everybody.into_bytes(), here.into_bytes()];
    // One can be a link to somewhere else.
    all.extend(names(&home.join("toolchains")).ok()?.iter().map(|it| about(it).unwrap_or_default()));
    Some(all)
}

/// What somebody chose for this directory, or for the first one above where there is something. Nothing if it is a path.
fn here(dir: &Path, settings: &toml::Table) -> Option<String> {
    let by_directory = settings.get("overrides").and_then(toml::Value::as_table);
    for dir in fs::canonicalize(dir).ok()?.ancestors() {
        if let Some(name) = by_directory.and_then(|it| it.get(&*dir.to_string_lossy())) {
            return Some(format!("settings: {name:?}"));
        }
        let read = |name: &str| String::from_utf8(whole(&dir.join(name)).ok()?).ok();
        let files = ["rust-toolchain", "rust-toolchain.toml"].map(read);
        if files.iter().any(Option::is_some) {
            let has_path = |it: &String| {
                toml::from_str(it)
                    .is_ok_and(|it: toml::Table| it.get("toolchain").and_then(|it| it.get("path")).is_some())
            };
            return (!files.iter().flatten().any(has_path)).then(|| format!("files: {files:?}"));
        }
    }
    Some(String::new())
}

/// Whether these programs are rustup, which is there under many names.
fn are_of_rustup(shell: Shell, programs: [&OsStr; 2]) -> bool {
    let place = |it: &Path| fs::metadata(it).ok().map(|it| (it.dev(), it.ino()));
    let is = |it: PathBuf| place(&it).is_some() && place(&it) == place(&it.with_file_name("rustup"));
    programs.iter().all(|it| shell.find(it).is_some_and(is))
}

/// Whether these programs are those of one toolchain, with nobody in between.
fn are_together(shell: Shell, programs: [&OsStr; 2]) -> bool {
    let real = programs.map(|it| shell.find(it).and_then(|it| fs::canonicalize(it).ok()));
    let toolchain = real[0].as_deref().and_then(Path::parent).and_then(Path::parent);
    toolchain.is_some_and(|it| it.join("lib/rustlib").is_dir() && real[1].as_deref() == Some(&it.join("bin/cargo")))
}

/// Whether a toolchain has its own Cargo. If not, rustup takes the one of another toolchain.
fn has_both(sysroot: &Path) -> bool {
    ["bin/rustc", "bin/cargo"].iter().all(|it| sysroot.join(it).is_file())
}

/// Whether we know all that whoever is in front of them looks at.
fn is_known(shell: Shell, programs: [&OsStr; 2]) -> bool {
    if !are_of_rustup(shell, programs) {
        return true;
    }
    let version = || {
        let rustup = shell.find("rustc")?.with_file_name("rustup");
        numbers(&ask(shell, "rustup", rustup.as_os_str(), &["--version"]).ok()?)
    };
    version().is_some_and(|it| it <= NEWEST_RUSTUP)
}

impl Said {
    /// Whether the toolchain is as it was before they said it.
    fn is_still(&self) -> bool {
        files(&self.sysroot).is_ok_and(|it| it == self.files) && its_programs(&self.sysroot) == self.programs
    }
}

impl Asked {
    fn new(who: blake3::Hash, said: &Said) -> Self {
        let sysroot = said.sysroot.as_os_str().as_bytes().to_vec();
        Self { who, files: Self::files(said), said: [sysroot, said.rustc.clone(), said.cargo.clone()] }
    }

    fn files(said: &Said) -> blake3::Hash {
        blake3::hash(&[&said.programs[..], &said.files].concat())
    }

    /// What they would say now, if the files of the toolchain are still the same.
    fn still(&self) -> Option<Said> {
        let [sysroot, rustc, cargo] = self.said.clone();
        let sysroot = PathBuf::from(OsStr::from_bytes(&sysroot));
        let (files, programs) = (files(&sysroot).ok()?, its_programs(&sysroot));
        Some(Said { rustc, cargo, files, sysroot, programs }).filter(|it| Self::files(it) == self.files)
    }
}

/// Puts an answer before the others. The one that it replaces goes away, and so do the oldest if there are too many.
fn keep(known: &mut Vec<Asked>, new: Asked) {
    known.retain(|it| it.who != new.who);
    known.insert(0, new);
    known.truncate(MOST);
}

/// Reads what was remembered: an answer in each line, after the hash of the line. One that is not whole does not count.
fn read(memory: &Path) -> Vec<Asked> {
    let text = fs::read_to_string(memory).unwrap_or_default();
    let line = |line: &str| {
        let (sum, line) = line.split_once(' ')?;
        if blake3::hash(line.as_bytes()).to_hex().as_str() != sum {
            return None;
        }
        let words = line.split(' ').map(unhex).collect::<Option<Vec<_>>>()?;
        let [who, files, said @ ..] = <[Vec<u8>; 5]>::try_from(words).ok()?;
        let hash = |it: Vec<u8>| it.try_into().ok().map(blake3::Hash::from_bytes);
        Some(Asked { who: hash(who)?, files: hash(files)?, said })
    };
    text.lines().filter_map(line).collect()
}

/// Writes it down for others. They find all of it, or what was there before.
fn write(memory: &Path, known: &[Asked]) -> io::Result<()> {
    let line = |it: &Asked| {
        let words = [&it.who.as_bytes()[..], it.files.as_bytes()].into_iter().chain(it.said.iter().map(|it| &it[..]));
        let line = words.map(hex).collect::<Vec<_>>().join(" ");
        format!("{} {line}\n", blake3::hash(line.as_bytes()))
    };
    let unfinished = memory.with_added_extension(process::id().to_string());
    let mut file = File::options().write(true).create(true).truncate(true).mode(0o600).open(&unfinished)?;
    file.write_all(known.iter().map(line).collect::<String>().as_bytes())?;
    fs::rename(unfinished, memory)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|it| format!("{it:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits = text.as_bytes().chunks(2);
    digits.map(|it| u8::from_str_radix(std::str::from_utf8(it).ok()?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use chispa_vandal::read_damaged;

    use super::*;

    /// How many are waiting for the same answer.
    fn waiting(question: &Question) -> usize {
        ASKED.lock().unwrap().iter().filter(|it| it.0 == *question).map(|it| it.1.strong_count()).sum()
    }

    /// What three hear who ask the same, if the answer does not come before all of them are waiting for it. Says too
    /// how many times somebody asked.
    fn three_hear(name: &str, said: Option<&Said>) -> (Vec<Option<Said>>, usize) {
        let (question, times) = ((name.into(), PathBuf::new(), Vec::new()), AtomicUsize::new(0));
        let find = || {
            let is_first = times.fetch_add(1, Ordering::Relaxed) == 0;
            while is_first && waiting(&question) < 3 {
                thread::sleep(Duration::from_millis(1));
            }
            said.cloned().ok_or_else(|| Error::cannot_name(b"rustc", "it does not start"))
        };
        let heard = thread::scope(|scope| {
            let all: Vec<_> = (0..3).map(|_| scope.spawn(|| once(question.clone(), find).ok())).collect();
            all.into_iter().map(|it| it.join().unwrap()).collect()
        });
        (heard, times.into_inner())
    }

    #[test]
    fn one_answer_is_enough_for_all_who_ask_at_once() {
        let [rustc, cargo, files, programs] = ["rustc 1", "cargo 1", "files", "programs"].map(Vec::from);
        let said = Said { rustc, cargo, files, sysroot: "/toolchain".into(), programs };
        assert_eq!(three_hear("who answers", Some(&said)), (vec![Some(said); 3], 1));
        assert_eq!(three_hear("who does not", None), (vec![None; 3], 3), "each one has to say why");
    }

    #[test]
    fn only_the_last_answers_are_kept() {
        let who = |number: usize| blake3::hash(&number.to_le_bytes());
        let answer = |number, said: &str| Asked { who: who(number), files: who(0), said: [said; 3].map(Into::into) };
        let mut known = Vec::new();
        (0..MOST + 2).for_each(|it| keep(&mut known, answer(it, "first")));
        keep(&mut known, answer(5, "second"));
        let said: Vec<_> = known.iter().map(|it| (it.who, it.said[0].clone())).collect();
        let others = (2..MOST + 2).rev().filter(|it| *it != 5).map(|it| (who(it), b"first".to_vec()));
        assert_eq!(said, [(who(5), b"second".to_vec())].into_iter().chain(others).collect::<Vec<_>>());
    }

    #[test]
    fn a_damaged_answer_breaks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let line = format!("{0} {0} 2f61 727573 636172", "0a".repeat(32));
        read_damaged(&[line], move |bytes| {
            // As if somebody had written it on purpose, its sum is right.
            let sum = blake3::hash(bytes).to_hex();
            let memory = dir.path().join("memory");
            fs::write(&memory, [sum.as_bytes(), b" ", bytes, b"\n"].concat()).unwrap();
            for asked in read(&memory) {
                let _ = asked.still();
            }
        });
    }
}
