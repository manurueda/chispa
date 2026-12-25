//! The digests of the libraries of a build, so that nobody reads them twice.
//!
//! Every crate asks for the digest of every library that it uses, and a large program uses hundreds. They
//! are all in one small file in the directory of the profile, which is read once. What it says about a
//! library is worth nothing once the library changes, and the stamp tells. For those that rustc makes, it is enough to
//! look at the content. Others can be a copy with the date of the original, which can be the date of another one too.

use std::collections::HashMap;
use std::fs::{self, File};
use std::hash::BuildHasher;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use chispa_store::Digest;
use memchr::{memchr, memchr_iter};

use crate::beside;
use crate::key::Key;
use crate::roots::{Roots, profile};
use crate::stamp::{Moment, Stamp};
use crate::{libraries, mach, rlib};

/// The name of the file. Raise the number when the lines mean something else.
const NAME: &str = ".chispa-digests-3";

/// It starts again when it is larger than this. Then some libraries are read once more.
const LIMIT: u64 = 4 << 20;

/// How an archive starts that GNU or LLVM made with `ar T`. Meson makes them on Linux.
const NAMES_ONLY: &[u8] = b"!<thin>\n";

/// What is known about the libraries of the profiles that somebody asked for.
#[derive(Default)]
pub(crate) struct Digests(Mutex<HashMap<PathBuf, Known>>);

/// How a file was, and its digest then.
type Said = ([i64; 4], Digest);

/// What is written about the libraries of a profile. After some days of work there are thousands of lines, and a
/// compile asks for a few of them, so nobody makes sense of a line until somebody asks for it.
struct Known {
    text: Vec<u8>,
    /// How long the file is if nobody else has written there since we read it.
    length: u64,
    /// Where the last line about each name begins, by the hash of the name.
    lines: HashMap<u64, usize>,
    /// What this process has found out since it read that, by the path inside the profile.
    new: HashMap<String, Said>,
}

impl Digests {
    /// The digest of a file, from what is written about it, or from reading it.
    pub fn of(&self, file: &Path) -> io::Result<Digest> {
        self.or_read(file, place(file), "", || read(file))
    }

    /// The same for what counts of a program when it runs, whatever the directories are called.
    pub fn of_what_runs(&self, program: &Path, roots: &Roots) -> io::Result<Digest> {
        let read = || {
            let file = File::open(program)?;
            roots.digest_of_file(&file, &mach::parts_that_run(&file)?)
        };
        // Cargo leaves some at the top of the profile, where there are no libraries.
        let place = roots.profile().and_then(|it| in_profile(program, it));
        // If somebody moves the whole worktree, the program goes on saying where it was.
        self.or_read(program, place, &format!("runs in {}: ", &roots.digest().to_string()[..16]), read)
    }

    /// The same for what a library shows to whoever compiles with it, and not its code. It can have only a stub of
    /// that, and then the rest is in the file next to it. We do not have to know: if there is one, both count.
    pub fn of_what_shows(&self, library: &Path) -> io::Result<Digest> {
        let inside =
            self.or_read(library, place(library), "shows: ", || rlib::metadata(library).map(|it| Digest::of(&it)))?;
        let apart = libraries::metadata(library);
        if apart == library {
            return Ok(inside);
        }
        let mut key = Key::new("what a library shows");
        key.add("inside", &inside.to_string());
        key.add("apart", &self.of(&apart)?.to_string());
        Ok(key.digest())
    }

    /// What is written about something of a file, or what comes from reading it.
    fn or_read(
        &self,
        file: &Path,
        place: Option<(&Path, &str)>,
        what: &str,
        read: impl FnOnce() -> io::Result<Digest>,
    ) -> io::Result<Digest> {
        let Some((profile, name)) = place else { return read() };
        let (name, stamp) = (format!("{what}{name}"), Stamp::of(file)?);
        if let Some(digest) = self.look_up(profile, &name, stamp) {
            return Ok(digest);
        }
        let now = Moment::now();
        let digest = read()?;
        // The stamp is from before reading, so a change in the meantime makes this worthless. One that is as new as
        // this can change again and not show it: some disks only write whole seconds.
        if stamp.is_older_than(now) {
            let _ = self.add(profile, vec![(name, (stamp.into(), digest))]);
        }
        Ok(digest)
    }

    /// What is written about something, if it is as it was then.
    fn look_up(&self, profile: &Path, name: &str, stamp: Stamp) -> Option<Digest> {
        let mut all = self.all();
        let known = all.entry(profile.into()).or_insert_with(|| Known::read(profile));
        let found = known.look_up(name, stamp);
        if found.is_some() || !known.is_behind(profile) {
            return found;
        }
        // Somebody has written there in the meantime, and it may be about this one. What we have found out is there
        // too.
        *known = Known::read(profile);
        known.look_up(name, stamp)
    }

    /// Writes down what somebody has found out about some files of a profile.
    fn add(&self, profile: &Path, all: Vec<(String, Said)>) -> io::Result<()> {
        let lines: String = all.iter().map(|(name, (stamp, digest))| line(name, *stamp, *digest)).collect();
        let is_written = append(profile, &lines);
        // What is not read yet will be read with these lines in it.
        if let Some(known) = self.all().get_mut(profile) {
            known.length += lines.len() as u64;
            known.new.extend(all);
        }
        is_written
    }

    /// Nobody keeps this while a library is read, because others want to know about theirs.
    fn all(&self) -> MutexGuard<'_, HashMap<PathBuf, Known>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The digest of a file, if somebody wrote it down when it was at `before`, which can be where it still is.
    pub fn known(&self, file: &Path, before: &Path) -> Option<Digest> {
        let (profile, name) = place(before)?;
        self.look_up(profile, name, Stamp::of(file).ok()?)
    }

    /// What was last at the place of an output, as far as we know. It can be gone.
    pub fn last(&self, output: &Path) -> Option<Digest> {
        let (profile, name) = place(output)?;
        let mut all = self.all();
        let known = all.entry(profile.into()).or_insert_with(|| Known::read(profile));
        if known.is_behind(profile) {
            *known = Known::read(profile);
        }
        known.last(name).map(|(_, digest)| digest)
    }

    /// Writes down the digests of some outputs that are ready, all of the same profile.
    pub fn learn(&self, files: &[(PathBuf, Digest)]) -> io::Result<()> {
        let (mut all, mut place_of_all) = (Vec::new(), None);
        for (file, digest) in files {
            let Some((profile, name)) = place(file) else { continue };
            all.push((name.to_owned(), (Stamp::of(file)?.of_output(), *digest)));
            place_of_all = Some(profile);
        }
        place_of_all.map_or(Ok(()), |profile| self.add(profile, all))
    }
}

/// The digest of what is in a file, unless that does not say what somebody gets from it: an archive can have only the
/// names of its objects, and whoever uses it reads them where they are.
pub(crate) fn read(file: &Path) -> io::Result<Digest> {
    start_of(file)?;
    Digest::of_file(file)
}

/// The first bytes of a library, which say what it is. It is an error if it only has the names of its objects.
pub(crate) fn start_of(library: &Path) -> io::Result<Vec<u8>> {
    let mut start = Vec::new();
    File::open(library)?.take(64).read_to_end(&mut start)?;
    if start.starts_with(NAMES_ONLY) {
        return Err(io::Error::other(format!("{} only has the names of its objects", library.display())));
    }
    Ok(start)
}

impl Known {
    fn read(profile: &Path) -> Self {
        let text = fs::read(profile.join(NAME)).unwrap_or_default();
        let (mut lines, mut start) = (HashMap::new(), 0);
        for end in memchr_iter(b'\n', &text) {
            if let Some(name) = name_in(&text[start..end]) {
                lines.insert(lines.hasher().hash_one(name), start);
            }
            start = end + 1;
        }
        Self { length: text.len() as u64, text, lines, new: HashMap::new() }
    }

    /// Whether somebody else has written in the file since we read it.
    fn is_behind(&self, profile: &Path) -> bool {
        fs::metadata(profile.join(NAME)).map_or(0, |it| it.len()) != self.length
    }

    /// The digest of a file, if it is as it was when somebody read it or made it.
    fn look_up(&self, name: &str, stamp: Stamp) -> Option<Digest> {
        let (seen, digest) = self.last(name)?;
        (seen == stamp.of_output() || seen == <[i64; 4]>::from(stamp)).then_some(digest)
    }

    /// What is known about a name, also if the file has changed since.
    fn last(&self, name: &str) -> Option<Said> {
        self.new.get(name).copied().or_else(|| self.written(name))
    }

    /// What the last line about a name says, if it can be understood.
    fn written(&self, name: &str) -> Option<Said> {
        let line = &self.text[*self.lines.get(&self.lines.hasher().hash_one(name.as_bytes()))?..];
        let mut words = std::str::from_utf8(&line[..memchr(b'\n', line)?]).ok()?.splitn(WORDS, ' ');
        let mut word = || words.next();
        let digest = word()?.parse().ok()?;
        let mut number = || word()?.parse().ok();
        let stamp = [number()?, number()?, number()?, number()?];
        // Two names can have the same hash.
        (word()? == name).then_some((stamp, digest))
    }
}

/// The profile that a file belongs to, and its name in there.
fn place(file: &Path) -> Option<(&Path, &str)> {
    let folder = file.parent()?;
    // The second name of an output is one folder below the first.
    in_profile(file, profile(folder).or_else(|| profile(folder.parent()?))?)
}

fn in_profile<'a>(file: &'a Path, profile: &'a Path) -> Option<(&'a Path, &'a str)> {
    let name = file.strip_prefix(profile).ok()?.to_str()?;
    (!name.contains('\n')).then_some((profile, name))
}

/// How many words a line has. The last one is the name, and it can have spaces.
const WORDS: usize = 6;

fn line(name: &str, [size, inode, modified, changed]: [i64; 4], digest: Digest) -> String {
    format!("{digest} {size} {inode} {modified} {changed} {name}\n")
}

/// Which name a line is about.
fn name_in(line: &[u8]) -> Option<&[u8]> {
    memchr_iter(b' ', line).nth(WORDS - 2).map(|it| &line[it + 1..])
}

/// Many processes write at once. Each one adds its lines in one go, and the system keeps them together.
fn append(profile: &Path, lines: &str) -> io::Result<()> {
    let mut file = beside::append(&profile.join(NAME))?;
    if file.metadata()?.len() > LIMIT {
        file.set_len(0)?;
    }
    file.write_all(lines.as_bytes())
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::thread::sleep;
    use std::time::{Duration, SystemTime};

    use chispa_vandal::read_damaged;
    use tempfile::TempDir;

    use super::*;
    use crate::shared::Shared;

    const LEAF: &str = "target/debug/build/leaf/2bc67de9803cd479/out/libleaf-2bc67de9803cd479.rlib";

    fn library(text: &str) -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(LEAF);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        sleep(Duration::from_millis(5));
        (dir, file)
    }

    /// Nobody would say this after reading the file.
    fn known() -> Digest {
        Digest::of(b"from the notes")
    }

    #[test]
    fn a_library_is_read_once() {
        let (_dir, file) = library("code");
        let digests = Digests::default();
        assert_eq!(digests.of(&file).unwrap(), Digest::of(b"code"));
        digests.learn(&[(file.clone(), known())]).unwrap();
        assert_eq!(digests.of(&file).unwrap(), known());
        assert_eq!(Digests::default().of(&file).unwrap(), known(), "another process");
    }

    #[test]
    fn what_others_write_after_somebody_has_read_it_counts_too() {
        let (_dir, file) = library("code");
        let digests = Digests::default();
        assert_eq!(digests.of(&file).unwrap(), Digest::of(b"code"));
        fs::write(&file, "new code").unwrap();
        Digests::default().learn(&[(file.clone(), known())]).unwrap();
        assert_eq!(digests.of(&file).unwrap(), known());
    }

    #[test]
    fn the_last_line_about_a_library_counts_among_thousands_about_others() {
        let (dir, file) = library("code");
        let name = LEAF.strip_prefix("target/debug/").unwrap();
        let ([size, inode, modified, changed], other) =
            (Stamp::of(&file).unwrap().of_output(), Digest::of(b"something else"));
        let lines = |digest: Digest, modified: i64| {
            let names = [format!("{name}.rmeta"), format!("a {name}"), name.to_owned(), name[..name.len() - 1].into()];
            names.map(|it| line(&it, [size, inode, modified, changed], digest)).concat()
        };
        let old = lines(other, modified - 1).repeat(5000);
        for (last, found) in [(lines(known(), modified), known()), (lines(other, modified + 1), Digest::of(b"code"))] {
            fs::write(dir.path().join("target/debug").join(NAME), old.clone() + &last).unwrap();
            assert_eq!(Digests::default().of(&file).unwrap(), found);
        }
    }

    /// rustc can leave only a stub in the library, which has the hash of the crate and nothing of what others see.
    #[test]
    fn what_a_library_shows_can_be_in_the_file_next_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(LEAF);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let shows = || Digests::default().of_what_shows(&file).unwrap();
        fs::write(&file, rlib::testing::library("stub", "code")).unwrap();
        let alone = shows();
        fs::write(file.with_extension("rmeta"), "one").unwrap();
        let one = shows();
        fs::write(file.with_extension("rmeta"), "another").unwrap();
        assert!(one != alone && shows() != one);
        let another = shows();
        fs::write(&file, rlib::testing::library("stub", "other code")).unwrap();
        assert_eq!(shows(), another);
    }

    #[test]
    fn a_name_with_the_hash_of_another_one_is_not_known() {
        let (dir, file) = library("code");
        Digests::default().learn(&[(file.clone(), known())]).unwrap();
        let mut notes = Known::read(&dir.path().join("target/debug"));
        let stamp = Stamp::of(&file).unwrap();
        assert_eq!(notes.look_up(LEAF.strip_prefix("target/debug/").unwrap(), stamp), Some(known()));
        notes.lines.insert(notes.lines.hasher().hash_one(&b"another"[..]), 0);
        assert_eq!(notes.look_up("another", stamp), None);
    }

    #[test]
    fn nobody_reads_again_what_they_have_written_themselves() {
        let (dir, file) = library("code");
        let (digests, profile) = (Digests::default(), dir.path().join("target/debug"));
        assert_eq!(digests.known(&file, &file), None);
        digests.learn(&[(file.clone(), known())]).unwrap();
        assert!(!digests.all()[&profile].is_behind(&profile));
        Digests::default().learn(&[(file, known())]).unwrap();
        assert!(digests.all()[&profile].is_behind(&profile));
    }

    #[test]
    fn what_was_read_is_written_down() {
        let (dir, file) = library("code");
        Digests::default().of(&file).unwrap();
        let text = fs::read_to_string(dir.path().join("target/debug").join(NAME)).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(text.starts_with(&Digest::of(b"code").to_string()), "{text}");
        assert!(!text.contains(dir.path().to_str().unwrap()), "{text}");
    }

    /// A build script can write another one in the same second, and there are disks where both have the same date.
    #[test]
    fn a_library_as_new_as_this_is_read_every_time() {
        let (dir, file) = library("code");
        let later = SystemTime::now() + Duration::from_secs(60);
        File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
        assert_eq!(Digests::default().of(&file).unwrap(), Digest::of(b"code"));
        assert!(!dir.path().join("target/debug").join(NAME).exists());
    }

    #[test]
    fn a_library_that_changed_is_read_again() {
        for change in ["CODE", "longer code"] {
            let (_dir, file) = library("code");
            Digests::default().learn(&[(file.clone(), known())]).unwrap();
            fs::write(&file, change).unwrap();
            assert_eq!(Digests::default().of(&file).unwrap(), Digest::of(change.as_bytes()));
        }
        let (_dir, file) = library("code");
        assert_eq!(Digests::default().of(&file).unwrap(), Digest::of(b"code"));
        fs::remove_file(&file).unwrap();
        assert!(Digests::default().of(&file).is_err());
    }

    #[test]
    fn a_library_with_the_date_and_the_size_of_the_last_one_is_read_too() {
        let (_dir, file) = library("code");
        let date = fs::metadata(&file).unwrap().modified().unwrap();
        assert_eq!(Digests::default().of(&file).unwrap(), Digest::of(b"code"));
        fs::write(&file, "CODE").unwrap();
        File::options().write(true).open(&file).unwrap().set_modified(date).unwrap();
        assert_eq!(Digests::default().known(&file, &file), None);
        assert_eq!(Digests::default().of(&file).unwrap(), Digest::of(b"CODE"));
    }

    #[test]
    fn a_file_with_another_name_is_known_as_the_one_that_it_was() {
        let (dir, file) = library("code");
        Digests::default().learn(&[(file.clone(), known())]).unwrap();
        let [second, other] = ["second", "other"].map(|it| dir.path().join(it));
        fs::hard_link(&file, &second).unwrap();
        fs::write(&other, "code").unwrap();
        fs::remove_file(&file).unwrap();
        assert_eq!(Digests::default().known(&second, &file), Some(known()));
        for (nobody, before) in [(&file, &file), (&second, &second), (&other, &file)] {
            assert_eq!(Digests::default().known(nobody, before), None);
        }
    }

    #[test]
    fn a_folder_next_to_the_outputs_is_of_the_same_profile() {
        let of = |file: &'static str| place(Path::new(file)).unwrap();
        let profile = Path::new("/w/target/debug");
        assert_eq!(of("/w/target/debug/deps/tool-2bc67de9803cd479").0, profile);
        assert_eq!(of("/w/target/debug/deps/tool-2bc67de9803cd479.kept/tool-2bc67de9803cd479").0, profile);
        assert_eq!(of("/w/target/debug/build/tool/2bc67de9803cd479/out/tool.kept/tool").0, profile);
    }

    #[test]
    fn another_name_for_the_same_file_changes_nothing() {
        let (dir, file) = library("code");
        Digests::default().learn(&[(file.clone(), known())]).unwrap();
        fs::hard_link(&file, dir.path().join("target/debug/libleaf.rlib")).unwrap();
        assert_eq!(Digests::default().of(&file).unwrap(), known());
    }

    #[test]
    fn a_damaged_file_only_costs_time() {
        let (dir, file) = library("code");
        let notes = dir.path().join("target/debug").join(NAME);
        for damage in [&b"\xff\0"[..], b"\n\n", b"1 2 3", known().to_string().as_bytes()] {
            fs::write(&notes, damage).unwrap();
            assert_eq!(Digests::default().of(&file).unwrap(), Digest::of(b"code"));
        }
        fs::write(&notes, vec![b'x'; LIMIT as usize + 1]).unwrap();
        Digests::default().learn(&[(file.clone(), known())]).unwrap();
        assert_eq!(Digests::default().of(&file).unwrap(), known());
        assert!(fs::metadata(&notes).unwrap().len() < 1000, "it started again");
        read_damaged(&[fs::read(&notes).unwrap()], move |bytes| {
            fs::write(&notes, bytes).unwrap();
            assert!(Digests::default().of(&file).is_ok());
            let _ = &dir;
        });
    }

    #[test]
    fn what_runs_is_read_once_too() {
        let (dir, library) = library("code of /w/one");
        let program = dir.path().join("target/debug/app");
        fs::write(&program, "code of /w/one").unwrap();
        sleep(Duration::from_millis(5));
        let roots = |worktree: &str| Roots::of_program(&library, Path::new(worktree), None, Shared::default()).unwrap();
        for program in [&program, &library] {
            let digest = Digests::default().of_what_runs(program, &roots("/w/one")).unwrap();
            assert_ne!(digest, Digest::of(b"code of /w/one"), "the name of the directory does not count");
            let before = fs::metadata(dir.path().join("target/debug").join(NAME)).unwrap().len();
            assert_eq!(Digests::default().of_what_runs(program, &roots("/w/one")).unwrap(), digest);
            assert_eq!(
                fs::metadata(dir.path().join("target/debug").join(NAME)).unwrap().len(),
                before,
                "nobody read it"
            );
            assert_eq!(
                Digests::default().of(program).unwrap(),
                Digest::of(b"code of /w/one"),
                "this is something else"
            );
            // Somebody has moved the worktree, with all that it has.
            assert_ne!(Digests::default().of_what_runs(program, &roots("/w/two")).unwrap(), digest);
        }
    }

    /// Its objects can change, and it stays the same.
    #[test]
    fn a_library_that_only_has_names_has_no_digest() {
        let (_dir, file) = library("!<thin>\nleaf.o/");
        assert!(read(&file).is_err() && Digests::default().of(&file).is_err());
    }

    #[test]
    fn a_library_from_anywhere_else_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("libz.a");
        fs::write(&file, "code").unwrap();
        assert_eq!(Digests::default().of(&file).unwrap(), Digest::of(b"code"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
