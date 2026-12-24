//! The digests of the libraries of a build, so that nobody reads them twice.
//!
//! Every crate asks for the digest of every library that it uses, and a large program uses hundreds. They
//! are all in one small file in the directory of the profile, which is read once. What it says about a
//! library is worth nothing once the library changes, and the stamp tells. For those that rustc makes, it is enough to
//! look at the content. Others can be a copy with the date of the original, which can be the date of another one too.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use chispa_store::Digest;

use crate::beside;
use crate::roots::{Roots, profile};
use crate::stamp::Stamp;
use crate::{mach, rlib};

/// The name of the file. Raise the number when the lines mean something else.
const NAME: &str = ".chispa-digests-2";

/// It starts again when it is larger than this. Then some libraries are read once more.
const LIMIT: u64 = 4 << 20;

/// What is known about the libraries of the profiles that somebody asked for.
#[derive(Default)]
pub(crate) struct Digests(RefCell<HashMap<PathBuf, Known>>);

/// By the path inside the profile.
type Known = HashMap<String, ([i64; 4], Digest)>;

impl Digests {
    /// The digest of a file, from what is written about it, or from reading it.
    pub fn of(&self, file: &Path) -> io::Result<Digest> {
        self.or_read(file, place(file), "", || Digest::of_file(file))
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

    /// The same for what a library shows to whoever compiles with it, and not its code.
    pub fn of_what_shows(&self, library: &Path) -> io::Result<Digest> {
        self.or_read(library, place(library), "shows: ", || rlib::metadata(library).map(|it| Digest::of(&it)))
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
        let mut all = self.0.borrow_mut();
        let known = all.entry(profile.into()).or_insert_with(|| parse(profile));
        if let Some(digest) = look_up(known, &name, stamp) {
            return Ok(digest);
        }
        let (digest, stamp) = (read()?, stamp.into());
        // The stamp is from before reading, so a change in the meantime makes this worthless.
        let _ = append(profile, &line(&name, stamp, digest));
        known.insert(name, (stamp, digest));
        Ok(digest)
    }

    /// The digest of a file, if somebody wrote it down when it was at `before`, which can be where it still is.
    pub fn known(&self, file: &Path, before: &Path) -> Option<Digest> {
        let (profile, name) = place(before)?;
        let stamp = Stamp::of(file).ok()?;
        look_up(self.0.borrow_mut().entry(profile.into()).or_insert_with(|| parse(profile)), name, stamp)
    }

    /// Writes down the digests of some outputs that are ready, all of the same profile.
    pub fn learn(&self, files: &[(PathBuf, Digest)]) -> io::Result<()> {
        let (mut lines, mut place_of_all) = (String::new(), None);
        let mut read = self.0.borrow_mut();
        for (file, digest) in files {
            let Some((profile, name)) = place(file) else { continue };
            let stamp = Stamp::of(file)?.of_output();
            lines += &line(name, stamp, *digest);
            // What is not read yet will be read with these lines in it.
            if let Some(known) = read.get_mut(profile) {
                known.insert(name.into(), (stamp, *digest));
            }
            place_of_all = Some(profile);
        }
        place_of_all.map_or(Ok(()), |profile| append(profile, &lines))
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

/// The digest of a file, if it is as it was when somebody read it or made it.
fn look_up(known: &Known, name: &str, stamp: Stamp) -> Option<Digest> {
    let (seen, digest) = known.get(name)?;
    (*seen == stamp.of_output() || *seen == <[i64; 4]>::from(stamp)).then_some(*digest)
}

fn line(name: &str, [size, inode, modified, changed]: [i64; 4], digest: Digest) -> String {
    format!("{digest} {size} {inode} {modified} {changed} {name}\n")
}

/// Reads what is written about a profile, as far as it can be understood. The last line about a file is
/// the one that counts.
fn parse(profile: &Path) -> Known {
    let text = fs::read(profile.join(NAME)).unwrap_or_default();
    let line = |line: &[u8]| {
        let mut words = std::str::from_utf8(line).ok()?.splitn(6, ' ');
        let mut word = || words.next();
        let digest = word()?.parse().ok()?;
        let mut number = || word()?.parse().ok();
        let stamp = [number()?, number()?, number()?, number()?];
        Some((word()?.to_owned(), (stamp, digest)))
    };
    text.split(|it| *it == b'\n').filter_map(line).collect()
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
    use std::time::Duration;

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
    fn what_was_read_is_written_down() {
        let (dir, file) = library("code");
        Digests::default().of(&file).unwrap();
        let text = fs::read_to_string(dir.path().join("target/debug").join(NAME)).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(text.starts_with(&Digest::of(b"code").to_string()), "{text}");
        assert!(!text.contains(dir.path().to_str().unwrap()), "{text}");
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

    #[test]
    fn a_library_from_anywhere_else_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("libz.a");
        fs::write(&file, "code").unwrap();
        assert_eq!(Digests::default().of(&file).unwrap(), Digest::of(b"code"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
