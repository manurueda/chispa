//! Keeps what Cargo and build scripts write apart from the other target directories that have the same files.
//!
//! Some give a new worktree a target directory in which every file is one more name for a file of another one (`cp
//! -l`), because that takes no room and no time. The compiler and we always make new files. But Cargo writes in those
//! that are there, and some of them tell it when it built something. So after a build in one worktree it takes what
//! somebody had edited in another one before that for built too. And a build script writes where it did the last time.
//!
//! So a directory gets copies of its files before something is written in them, and the others go on with what there
//! was:
//!
//! - What Cargo wrote about a crate, when it asks us to compile it. By then the file that says that the crate is as it
//!   has to be is empty, and Cargo fills it when we are done. The others keep the empty one. That is what a build
//!   leaves that did not end, so they compile the crate too.
//! - What a build script left, when we compile that script, because then it is about to run.
//! - If it has run without that, when we compile the crate that comes after it. It has already written in the files of
//!   the others, so they hear that theirs has to run again.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process;

use crate::arguments::Compile;
use crate::inputs::Environment;
use crate::roots::profile;
use crate::script::is_script;

/// How the name ends of the file in which Cargo writes whenever it starts something. It gives no other name to it.
/// Until 1.101 all of them are called `invoked.timestamp`, and since then `lib-leaf.timestamp`, in another folder for a
/// script.
const STARTED: &str = "timestamp";

/// How the name starts of the file that says that a build script does not have to run again.
const HAS_RUN: &str = "run-build-script-";

/// Does it for a compile that is about to start. If it does not work, everything is as it would be without us.
pub(crate) fn separate(compile: &Compile, environment: &Environment) {
    let own = Started::compile(compile, environment);
    let had_to = own.is_some_and(|it| matches!(it.separate(false), Ok(true)));
    if had_to && is_script(compile, environment) {
        runs(&compile.out_dir).for_each(|it| _ = it.separate(false));
    }
    if let Some(script) = Started::script_before(compile, environment) {
        let _ = script.separate(true);
    }
}

/// Whether there is nothing to do for a compile, because no other directory has the same files.
pub(crate) fn is_separate(compile: &Compile, environment: &Environment) -> bool {
    let started = [Started::compile(compile, environment), Started::script_before(compile, environment)];
    !started.iter().flatten().flat_map(|it| &it.at).any(|it| matches!(has_other_names(it), Ok(true)))
}

/// Something that Cargo starts: a compiler or a build script.
struct Started {
    /// The files that say when that was the last time. There is one for each Cargo that has been here, if they do not
    /// agree on its name.
    at: Vec<PathBuf>,
    /// Where all the files are that Cargo writes about it, and those that a script writes.
    folders: Vec<PathBuf>,
}

impl Started {
    fn compile(compile: &Compile, environment: &Environment) -> Option<Self> {
        let number = compile.stem().split_off(compile.crate_name.len());
        let folder = about(&compile.out_dir, &format!("{}{number}", environment.get("CARGO_PKG_NAME")?))?;
        Self::new(vec![folder])
    }

    /// The build script that has its directory in this one. Nothing if that is where Cargo compiles something: it would
    /// be a waste to copy that, and somebody can be writing there.
    fn script(folder: &Path) -> Option<Self> {
        if !folder.join("run").is_dir() && !folder.join("invoked.timestamp").exists() {
            return None;
        }
        let about = about(&folder.join("out"), folder.file_name()?.to_str()?)?;
        Self::new(vec![folder.into(), about])
    }

    /// What has its files in these folders. Nothing if it has never started.
    fn new(folders: Vec<PathBuf>) -> Option<Self> {
        let places = folders.iter().flat_map(|it| [it.clone(), it.join("run")]);
        let is_one = |it: &PathBuf| it.extension().is_some_and(|it| it == STARTED);
        let at: Vec<_> = places.flat_map(|it| inside(&it)).filter(is_one).collect();
        (!at.is_empty()).then_some(Self { at, folders })
    }

    /// The one that had to run before a compile. If the script itself asks for it, it has not finished with its files.
    fn script_before(compile: &Compile, environment: &Environment) -> Option<Self> {
        let out = Path::new(environment.get("OUT_DIR")?);
        let is_over = compile.out_dir.starts_with(profile(out)?) && !compile.out_dir.starts_with(out);
        is_over.then(|| Self::script(out.parent()?))?
    }

    /// Puts copies in the place of its files, if other directories have them too, and says whether they do. Those have
    /// to run it again if it has already written in them.
    fn separate(&self, has_written: bool) -> io::Result<bool> {
        let mut shared = Vec::new();
        for it in &self.at {
            if has_other_names(it)? {
                shared.push(it);
            }
        }
        let Some(first) = shared.first() else { return Ok(false) };
        let of_others = if has_written { self.has_run()? } else { Vec::new() };
        // Nobody looks for files here, and somebody else may be doing the same for another crate of the package.
        let copy = first.with_file_name(format!("chispa-{}", process::id()));
        let copied = self.folders.iter().try_for_each(|it| self.replace_below(it, &copy));
        // These come last. If somebody ends us before, the next compile goes on.
        let copied = copied.and_then(|()| shared.into_iter().try_for_each(|it| replace(it, &copy)));
        // This is the only place where we write in what Cargo keeps for somebody else. It empties this file itself
        // before it runs the script, so whoever reads it right now takes theirs for one that did not finish. The worst
        // is that it runs there once more. Without a copy ours is this one, and then it runs again here as well.
        of_others.iter().try_for_each(|it| it.set_len(0))?;
        copied.map(|()| true)
    }

    /// The files that say that it has run, in this directory and in the others.
    fn has_run(&self) -> io::Result<Vec<File>> {
        let mut found = Vec::new();
        for path in self.folders.iter().flat_map(|it| inside(it)) {
            let is_one = path.file_name().is_some_and(|it| it.to_string_lossy().starts_with(HAS_RUN));
            if is_one && has_other_names(&path)? {
                found.push(File::options().write(true).open(path)?);
            }
        }
        Ok(found)
    }

    fn replace_below(&self, folder: &Path, copy: &Path) -> io::Result<()> {
        for path in inside(folder) {
            let kind = fs::symlink_metadata(&path)?.file_type();
            if kind.is_dir() {
                self.replace_below(&path, copy)?;
            } else if kind.is_file() && !self.at.contains(&path) && has_other_names(&path)? {
                replace(&path, copy)?;
            }
        }
        Ok(())
    }
}

/// Has whoever else has this file run their build script again, if it is what says that they do not have to. With `cp
/// -l` the files that the script left are theirs too, and here it is about to write in them. Empty is what a build
/// leaves that did not end. When Cargo has another one here, nobody can find theirs any more.
pub(crate) fn tell_others(note: &Path) -> io::Result<()> {
    let is_one = note.file_name().is_some_and(|it| it.to_string_lossy().starts_with(HAS_RUN));
    if is_one && note.is_file() && has_other_names(note)? {
        File::options().write(true).truncate(true).open(note)?;
    }
    Ok(())
}

/// The build scripts of a package that ran, whatever the options, given where one of them is compiled. Only the number
/// at the end of the names of their folders is another one.
fn runs(out_dir: &Path) -> impl Iterator<Item = Started> {
    let folder = if out_dir.ends_with("out") { out_dir.parent().unwrap_or(out_dir) } else { out_dir };
    let name = without_number(folder);
    let all = inside(folder.parent().unwrap_or(folder)).into_iter();
    all.filter(move |it| without_number(it) == name).filter_map(|it| Started::script(&it))
}

/// The name of a folder of Cargo without the number at its end.
fn without_number(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    name.trim_end_matches(|it: char| it.is_ascii_hexdigit()).into()
}

/// Where Cargo writes how everything was when it made what is in a directory. Older versions have all of that together,
/// with a name for each one.
fn about(outputs: &Path, name: &str) -> Option<PathBuf> {
    let newer = outputs.with_file_name("fingerprint");
    if newer.is_dir() { Some(newer) } else { Some(profile(outputs)?.join(".fingerprint").join(name)) }
}

fn inside(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).into_iter().flatten().flatten().map(|it| it.path()).collect()
}

fn has_other_names(file: &Path) -> io::Result<bool> {
    Ok(fs::symlink_metadata(file)?.nlink() > 1)
}

/// Puts a copy in the place of a file, with the same date. Cargo goes by that and by what the file says, and by nothing
/// else.
pub(crate) fn replace(file: &Path, copy: &Path) -> io::Result<()> {
    fs::copy(file, copy)?;
    File::open(copy)?.set_modified(fs::metadata(file)?.modified()?)?;
    // Somebody may have done the same in the meantime, and then written in it.
    if has_other_names(file)? { fs::rename(copy, file) } else { fs::remove_file(copy) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where each Cargo has what it knows of a build script that has run: until 1.99, until 1.101, since then, and when
    /// one of those has built where another one had.
    const LAYOUTS: [&[&str]; 4] = [
        &["build/leaf-0123456789abcdef/invoked.timestamp", ".fingerprint/leaf-0123456789abcdef/run-build-script-b"],
        &[
            "build/leaf/0123456789abcdef/run/invoked.timestamp",
            "build/leaf/0123456789abcdef/fingerprint/run-build-script-b",
        ],
        &[
            "build/leaf/0123456789abcdef/run/stdout",
            "build/leaf/0123456789abcdef/fingerprint/run-build-script-b.timestamp",
            "build/leaf/0123456789abcdef/fingerprint/run-build-script-b",
        ],
        &[
            "build/leaf/0123456789abcdef/run/invoked.timestamp",
            "build/leaf/0123456789abcdef/fingerprint/run-build-script-b.timestamp",
            "build/leaf/0123456789abcdef/fingerprint/run-build-script-b",
        ],
    ];

    /// Two target directories with the same files, as `cp -l` leaves them, and all their files.
    struct Two {
        dir: tempfile::TempDir,
        files: Vec<String>,
    }

    impl Two {
        fn new(layout: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let folder = layout[0].split("/run/").next().unwrap().split("/fingerprint/").next().unwrap();
            let folder = folder.trim_end_matches("/invoked.timestamp");
            let files: Vec<_> = layout.iter().map(ToString::to_string).chain([format!("{folder}/out/told")]).collect();
            let two = Self { dir, files };
            for file in &two.files {
                let [one, other] = ["one", "other"].map(|it| two.dir.path().join(it).join("debug").join(file));
                [&one, &other].iter().for_each(|it| fs::create_dir_all(it.parent().unwrap()).unwrap());
                fs::write(&one, "a").unwrap();
                fs::hard_link(one, other).unwrap();
            }
            two
        }

        fn script(&self) -> Started {
            let told = self.dir.path().join("one/debug").join(self.files.last().unwrap());
            Started::script(told.parent().unwrap().parent().unwrap()).unwrap()
        }

        /// The files that both still have in common.
        fn shared(&self) -> Vec<&str> {
            let one = self.dir.path().join("one/debug");
            self.files.iter().map(String::as_str).filter(|it| has_other_names(&one.join(it)).unwrap()).collect()
        }

        fn other(&self, file: &str) -> String {
            fs::read_to_string(self.dir.path().join("other/debug").join(file)).unwrap()
        }
    }

    #[test]
    fn every_cargo_gets_files_of_its_own() {
        for layout in LAYOUTS {
            let two = Two::new(layout);
            assert!(two.script().separate(false).unwrap(), "{layout:?}");
            assert_eq!(two.shared(), [""; 0], "{layout:?}");
            assert!(two.files.iter().all(|it| two.other(it) == "a"), "nothing changes for the others: {layout:?}");
            assert!(!two.script().separate(false).unwrap(), "there is nothing left to do: {layout:?}");
        }
    }

    #[test]
    fn where_cargo_compiles_is_no_script() {
        for name in ["invoked.timestamp", "lib-leaf.timestamp"] {
            let two = Two::new(&[&format!("build/leaf/0123456789abcdef/fingerprint/{name}")]);
            let folder = two.dir.path().join("one/debug/build/leaf/0123456789abcdef");
            assert!(Started::script(&folder).is_none(), "{name}");
            let compile = Started::new(vec![folder.join("fingerprint")]).unwrap();
            assert!(compile.separate(false).unwrap());
            assert_eq!(two.shared(), ["build/leaf/0123456789abcdef/out/told"], "only what Cargo writes in");
        }
    }

    #[test]
    fn if_it_has_written_already_the_others_have_to_run_it_again() {
        for layout in LAYOUTS {
            let two = Two::new(layout);
            assert!(two.script().separate(true).unwrap(), "{layout:?}");
            assert_eq!(two.shared(), [""; 0], "{layout:?}");
            assert_eq!(two.other(layout.last().unwrap()), "", "{layout:?}");
        }
    }

    #[test]
    fn before_somebody_deletes_what_says_that_it_has_run_the_others_hear_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str| {
            let [ours, theirs] = ["ours", "theirs"].map(|it| dir.path().join(format!("{name}{it}")));
            fs::write(&ours, text).unwrap();
            fs::hard_link(&ours, &theirs).unwrap();
            tell_others(&ours).unwrap();
            fs::read_to_string(theirs).unwrap()
        };
        assert_eq!(file(HAS_RUN, "how it was"), "");
        assert_eq!(file("lib-", "how it was"), "how it was");
        tell_others(&dir.path().join("nothing")).unwrap();
    }

    /// Somebody ended us when only the files that say when it started were left.
    #[test]
    fn whoever_was_stopped_halfway_goes_on() {
        for layout in LAYOUTS {
            let two = Two::new(layout);
            let script = two.script();
            let copy = two.dir.path().join("copy");
            script.folders.iter().for_each(|it| script.replace_below(it, &copy).unwrap());
            let left = two.shared();
            assert!(!left.is_empty() && left.iter().all(|it| it.ends_with(".timestamp")), "{left:?}");
            assert!(two.script().separate(false).unwrap(), "{layout:?}");
            assert_eq!(two.shared(), [""; 0], "{layout:?}");
        }
    }
}
