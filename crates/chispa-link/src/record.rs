//! What stays next to a program so that it can be linked again without rustc.
//!
//! ```text
//! <program>.link/record            the words of rustc, the linker, and how the files were that only this program has
//! <program>.link/<number>.o        copies of the object files that rustc deletes
//! <program>.link/libstable-….dylib a copy of the shared part, in case that somebody deletes the one of all
//! <program>.link/making-…          what is not complete
//! ```

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use crate::image::{mark, start};
use crate::line::{Line, Word};
use crate::linker::{Environment, Linker};
use crate::members::has_debug_info;
use crate::part::MAKING;
use crate::recipe::Recipe;
use crate::stamp::Stamp;
use crate::{Made, Reason, make_folder};

/// Raise it when a record means something else.
const FORMAT: u32 = 1;

const RECORD: &str = "record";

/// How a program was linked.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Record {
    format: u32,
    args: Vec<String>,
    pub linker: Linker,
    /// Its object files, and the libraries that are not of Rust nor of the system. Those of Rust can change.
    files: Vec<(PathBuf, Stamp)>,
    /// Those of Rust, as they were before the linker read them. Nothing if nobody has linked the program here.
    #[serde(default)]
    libraries: Option<Vec<(PathBuf, Stamp)>>,
    /// What the linker calls the program that is there. With another in its place, somebody else has linked it. Nothing
    /// if there was none.
    mark: Option<[u8; 16]>,
}

/// The folder of a program, next to it.
pub(crate) fn folder(program: &Path) -> PathBuf {
    let mut name = program.file_name().unwrap_or_default().to_owned();
    name.push(".link");
    program.with_file_name(name)
}

/// Forgets a program and what it needs, because somebody is making another one in its place.
pub(crate) fn clear(folder: &Path) -> io::Result<()> {
    forget(folder)?;
    // Without the record nobody looks at the rest. The linker of somebody who died can still be writing in it.
    let _ = fs::remove_dir_all(folder);
    Ok(())
}

/// Forgets how a program was linked. What it needs to work stays there.
pub(crate) fn forget(folder: &Path) -> io::Result<()> {
    // Where a link leads is not ours.
    let is_link = fs::symlink_metadata(folder).is_ok_and(|it| it.is_symlink());
    match fs::remove_file(if is_link { folder.to_owned() } else { folder.join(RECORD) }) {
        Err(error) if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Err(error),
        _ => Ok(()),
    }
}

/// How the libraries of Rust are that the linker is about to read.
pub(crate) fn libraries(line: &Line) -> Option<Vec<(PathBuf, Stamp)>> {
    let paths = line.words.iter().filter_map(|it| if let Word::Library(path) = it { Some(path) } else { None });
    paths.map(|it| Some((it.clone(), Stamp::of(it).ok()?))).collect()
}

/// Whether rustc leaves an object file where it is. The program names those, for debuggers.
pub(crate) fn stays(object: &Path) -> bool {
    start(object).is_ok_and(|it| has_debug_info(&it))
}

impl Record {
    /// Writes down how a program was linked, and copies the object files that do not stay where they are. `read` is
    /// what the linker read. The [`libraries`] are as they were before that.
    pub fn write(
        line: &Line,
        linker: &Linker,
        libraries: Option<Vec<(PathBuf, Stamp)>>,
        read: &[PathBuf],
        folder: &Path,
        stays: fn(&Path) -> bool,
    ) -> io::Result<()> {
        let (mut line, mut files, mut known) = (line.clone(), Vec::new(), HashSet::new());
        for (at, word) in line.words.iter_mut().enumerate() {
            let (Word::Object(path) | Word::Library(path)) = word else { continue };
            known.insert(path.clone());
            if let Word::Object(path) = word {
                if !stays(path) {
                    let copy = folder.join(format!("{at}.o"));
                    fs::copy(&*path, &copy)?;
                    *path = copy;
                }
                files.push(path.clone());
            }
        }
        let others = read.iter().filter(|it| !known.contains(*it) && !it.starts_with(linker.sdk()));
        files.extend(others.cloned());
        Self::save(&line, linker, files, libraries, folder)
    }

    /// Writes down how to link a program that rustc has made somewhere else. All its files have to be here already.
    pub fn adopt(recipe: &Recipe) -> Result<(), Reason> {
        if recipe.format != FORMAT {
            return Err("it is how another version of us links".into());
        }
        let line = parse(&recipe.args)?;
        let files = recipe.files.iter().map(PathBuf::from).collect();
        let saved = Self::save(&line, &recipe.linker, files, None, &folder(&line.output));
        saved.map_err(|error| format!("{} cannot be linked here: {error}", line.output.display()))
    }

    fn save(
        line: &Line,
        linker: &Linker,
        files: Vec<PathBuf>,
        libraries: Option<Vec<(PathBuf, Stamp)>>,
        folder: &Path,
    ) -> io::Result<()> {
        let stamp = |file: PathBuf| match Stamp::of(&file) {
            Ok(stamp) => Ok((file, stamp)),
            Err(error) => Err(io::Error::new(error.kind(), format!("{}: {error}", file.display()))),
        };
        let files = files.into_iter().map(stamp).collect::<io::Result<_>>()?;
        let mark = match mark(&line.output) {
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            there => Some(there?),
        };
        let args = line.args(&line.output);
        Self { format: FORMAT, args, linker: linker.clone(), files, libraries, mark }.put(folder)
    }

    fn put(&self, folder: &Path) -> io::Result<()> {
        make_folder(folder, 0o777)?;
        let desk = TempDir::with_prefix_in(MAKING, folder)?;
        let unfinished = desk.path().join(RECORD);
        fs::write(&unfinished, serde_json::to_vec(self)?)?;
        fs::rename(unfinished, folder.join(RECORD))
    }

    /// Writes down that whoever links the program again has to leave its debug information out.
    pub fn leave_out_debug_info(self, folder: &Path) -> Result<(), Reason> {
        let line = self.line()?.without_debug_info();
        let record = Self { args: line.args(&line.output), ..self };
        record.put(folder).map_err(|error| format!("we cannot write in {}: {error}", folder.display()))
    }

    /// What was written about a program, if everything is as it was but for the libraries of Rust.
    pub fn read(folder: &Path, environment: &Environment) -> Result<Self, Reason> {
        let file = folder.join(RECORD);
        let bytes = fs::read(&file).map_err(|error| format!("we cannot read {}: {error}", file.display()))?;
        // Half a record is none.
        let record: Self = serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", file.display()))?;
        if record.format != FORMAT {
            return Err(format!("{} is of another version", file.display()));
        }
        let program = record.line()?.output;
        // Somebody may have copied all of it from another place, and then it is about the program that is there.
        let real = |folder: &Path| fs::canonicalize(folder).ok();
        if real(&self::folder(&program)) != real(folder) {
            return Err(format!("{} is about {}", file.display(), program.display()));
        }
        record.linker.check(environment)?;
        match mark(&program) {
            Ok(now) if Some(now) == record.mark => {}
            // Cargo deletes it before it calls the compiler.
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            _ => return Err(format!("{} is not the program that we linked", program.display())),
        }
        are_as_they_were(&record.files)?;
        Ok(record)
    }

    /// What the program is made of, if the libraries of Rust are as they were too.
    pub fn made(self) -> Result<Made, Reason> {
        let Line { words, output } = self.line()?;
        let libraries = self.libraries.filter(|_| output.exists());
        let libraries = libraries.ok_or_else(|| format!("nobody has linked {} here", output.display()))?;
        are_as_they_were(&libraries)?;
        // The files are there by themselves, also those that it finds in the folders.
        let is_file = |it: &&Word| matches!(it, Word::Object(_) | Word::Library(_) | Word::Folder(_));
        let words = words.iter().filter(|it| !is_file(it)).flat_map(Word::args);
        let how = words.chain([self.linker.identity()]).collect();
        Ok(Made { files: self.files.into_iter().chain(libraries).map(|it| it.0).collect(), how })
    }

    pub fn line(&self) -> Result<Line, Reason> {
        parse(&self.args)
    }

    /// What is in it for whoever has the same files in another place.
    pub fn recipe(self) -> Recipe {
        let files = self.files.iter().map(|(file, _)| file.to_string_lossy().into_owned()).collect();
        Recipe { format: self.format, args: self.args, linker: self.linker, files }
    }
}

fn are_as_they_were(files: &[(PathBuf, Stamp)]) -> Result<(), Reason> {
    match files.iter().find(|(file, stamp)| !Stamp::of(file).is_ok_and(|now| now == *stamp)) {
        Some((file, _)) => Err(format!("{} is not as it was", file.display())),
        None => Ok(()),
    }
}

fn parse(args: &[String]) -> Result<Line, Reason> {
    Line::parse(&args.iter().map(OsString::from).collect::<Vec<_>>())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;
    use crate::linker::CC;
    use crate::testing::{self, library, object, run};

    /// The files of a program, and the words for its linker. The first object is one of those that rustc deletes.
    fn program() -> (TempDir, Line) {
        let dir = tempfile::tempdir().unwrap();
        object(dir.path(), "shim", "int shim(void) { return 1; }");
        run(dir.path(), CC, &["-c", "shim.c"]);
        object(dir.path(), "main", "int main(void) { return 0; }");
        library(dir.path(), "native", &["int native(void) { return 0; }"]);
        fs::rename(dir.path().join("libnative.rlib"), dir.path().join("libnative.a")).unwrap();
        library(dir.path(), "changing-1", &["int changing(void) { return 0; }"]);
        run(dir.path(), CC, &["main.o", "-o", "app"]);
        fs::create_dir(folder(&dir.path().join("app"))).unwrap();
        let path = |it: &str| dir.path().join(it).display().to_string();
        let words = [&path("shim.o"), &path("main.o"), "-lnative", &path("libchanging-1.rlib"), "-L", &path("")];
        let rest = ["-arch", "arm64", "-Wl,-dead_strip", "-nodefaultlibs", "-o", &path("app")];
        let line = Line::parse(&words.iter().chain(&rest).map(OsString::from).collect::<Vec<_>>()).unwrap();
        (dir, line)
    }

    /// Writes a record as if the linker had read all those files, and says where it is.
    fn write(dir: &TempDir, line: &Line) -> PathBuf {
        write_with(dir, line, stays)
    }

    fn write_with(dir: &TempDir, line: &Line, stays: fn(&Path) -> bool) -> PathBuf {
        let linker = testing::linker();
        let others = [dir.path().join("libnative.a"), linker.sdk().join("usr/lib/libSystem.tbd")];
        let given = line.words.iter().filter_map(|it| match it {
            Word::Object(it) | Word::Library(it) => Some(it.clone()),
            _ => None,
        });
        let (read, folder) = (given.chain(others).collect::<Vec<_>>(), folder(&line.output));
        Record::write(line, &linker, libraries(line), &read, &folder, stays).unwrap();
        folder
    }

    #[test]
    fn it_says_how_to_do_it_again_when_rustc_is_gone() {
        let (dir, line) = program();
        let folder = write(&dir, &line);
        fs::remove_file(dir.path().join("shim.o")).unwrap();
        fs::write(dir.path().join("libchanging-1.rlib"), "another").unwrap();
        let record = Record::read(&folder, &Environment::new()).unwrap();
        let mut expected = line.clone();
        expected.words[0] = Word::Object(folder.join("0.o"));
        assert_eq!(record.line().unwrap(), expected);
        assert!(folder.join("0.o").exists() && !folder.join("1.o").exists(), "the other is where it was");
    }

    #[test]
    fn anything_else_that_changes_is_named() {
        for name in ["main.o", "libnative.a", "app.link/0.o"] {
            let (dir, line) = program();
            let folder = write(&dir, &line);
            fs::write(dir.path().join(name), "another").unwrap();
            let reason = Record::read(&folder, &Environment::new()).unwrap_err();
            assert!(reason.contains(name) && reason.contains("not as it was"), "{reason}");
        }
    }

    #[test]
    fn what_it_is_made_of_is_all_that_the_linker_read_as_it_was_then() {
        let (dir, line) = program();
        let folder = write(&dir, &line);
        let made = || Record::read(&folder, &Environment::new()).unwrap().made();
        let here = |it: &str| dir.path().join(it);
        let all = ["app.link/0.o", "main.o", "libnative.a", "libchanging-1.rlib"].map(here);
        assert_eq!(made().unwrap().files, all);
        // The program can still be linked again, and it will be another one.
        fs::write(here("libchanging-1.rlib"), "another").unwrap();
        assert!(made().unwrap_err().contains("libchanging-1.rlib is not as it was"));
        write(&dir, &line);
        let mut how = made().unwrap().how;
        assert!(how.pop().unwrap().contains(CC), "it says which linker that was");
        assert_eq!(how, ["-lnative", "-arch", "arm64", "-Wl,-dead_strip", "-nodefaultlibs"]);
        fs::remove_file(here("app")).unwrap();
        assert!(made().unwrap_err().contains("nobody has linked"));
    }

    #[test]
    fn a_program_that_somebody_else_put_there_is_not_ours() {
        let (dir, line) = program();
        let folder = write(&dir, &line);
        run(dir.path(), CC, &["-dynamiclib", "main.o", "-o", "app"]);
        assert!(Record::read(&folder, &Environment::new()).unwrap_err().contains("not the program that we linked"));
        fs::write(dir.path().join("app"), "").unwrap();
        assert!(Record::read(&folder, &Environment::new()).unwrap_err().contains("not the program that we linked"));
        fs::remove_file(dir.path().join("app")).unwrap();
        assert!(Record::read(&folder, &Environment::new()).is_ok(), "nobody has put another in its place");
    }

    #[test]
    fn a_copy_of_it_says_nothing_about_the_program_next_to_it() {
        let (dir, line) = program();
        let folder = write(&dir, &line);
        let copy = dir.path().join("copy");
        fs::create_dir(&copy).unwrap();
        run(dir.path(), "/bin/cp", &["-Rp", "app", "app.link", "copy"]);
        let reason = Record::read(&copy.join("app.link"), &Environment::new()).unwrap_err();
        assert!(reason.contains("copy/app.link/record is about "), "{reason}");
        // Another way to the same place is fine.
        std::os::unix::fs::symlink(dir.path(), copy.join("link")).unwrap();
        assert!(Record::read(&copy.join("link/app.link"), &Environment::new()).is_ok());
        assert!(Record::read(&folder, &Environment::new()).is_ok());
    }

    #[test]
    fn another_linker_makes_another_program() {
        let (dir, line) = program();
        let folder = write(&dir, &line);
        let environment = Environment::from([("MACOSX_DEPLOYMENT_TARGET".into(), "12.0".into())]);
        let reason = Record::read(&folder, &environment).unwrap_err();
        assert!(reason.contains("the linker or the SDK is not the one"), "{reason}");
    }

    #[test]
    fn it_can_be_written_again_from_itself() {
        let (dir, line) = program();
        let folder = write(&dir, &line);
        let before = Record::read(&folder, &Environment::new()).unwrap();
        let inode = || Stamp::of(&folder.join(RECORD)).unwrap().inode();
        let first = inode();
        write_with(&dir, &before.line().unwrap(), |_| true);
        assert_eq!(Record::read(&folder, &Environment::new()), Ok(before));
        assert_ne!(inode(), first, "the one of before is whole until there is another");
    }

    #[test]
    fn what_is_not_a_whole_record_is_none() {
        let (dir, line) = program();
        let folder = write(&dir, &line);
        let file = folder.join(RECORD);
        let text = fs::read_to_string(&file).unwrap();
        let read = || Record::read(&folder, &Environment::new());
        assert!(read().is_ok());
        for damaged in ["", &text[..text.len() / 2], &text.replace("\"format\":1", "\"format\":0")] {
            fs::write(&file, damaged).unwrap();
            assert!(read().unwrap_err().contains("record"));
        }
        for _ in 0..2 {
            forget(&folder).unwrap();
            assert!(folder.exists() && read().is_err());
        }
        for _ in 0..2 {
            clear(&folder).unwrap();
            assert!(!folder.exists() && read().is_err());
        }
    }

    #[test]
    fn a_damaged_record_is_none_or_another_one() {
        let (dir, line) = program();
        let folder = write(&dir, &line);
        let text = fs::read(folder.join(RECORD)).unwrap();
        read_damaged(&[text], move |text| {
            let _ = &dir;
            fs::write(folder.join(RECORD), text).unwrap();
            _ = Record::read(&folder, &Environment::new()).map(|it| (it.linker.sdk().to_owned(), it.line()));
        });
    }

    #[test]
    fn a_recipe_that_we_do_not_understand_or_that_has_no_place_is_not_adopted() {
        let (dir, line) = program();
        let folder = write(&dir, &line);
        let recipe = Record::read(&folder, &Environment::new()).unwrap().recipe();
        fs::remove_file(folder.join(RECORD)).unwrap();
        let reason = Record::adopt(&Recipe { format: FORMAT + 1, ..recipe.clone() }).unwrap_err();
        assert!(reason.contains("another version of us"), "{reason}");
        fs::write(&line.output, "of somebody else").unwrap();
        let reason = Record::adopt(&recipe).unwrap_err();
        assert!(reason.contains("app cannot be linked here"), "{reason}");
        assert!(!folder.join(RECORD).exists());
        fs::remove_file(&line.output).unwrap();
        assert_eq!(Record::adopt(&recipe), Ok(()));
        let record = Record::read(&folder, &Environment::new()).unwrap();
        run(dir.path(), CC, &["main.o", "-o", "app"]);
        assert!(record.made().unwrap_err().contains("nobody has linked"), "we only know how to do it");
    }

    #[test]
    fn the_variables_of_the_person_are_not_written() {
        let (dir, line) = program();
        let text = fs::read_to_string(write(&dir, &line).join(RECORD)).unwrap();
        assert!(std::env::var("PATH").is_ok_and(|it| !text.contains(&it)));
    }
}
