//! Outputs that stay as they are, for whoever only wants a quick answer.
//!
//! Whoever runs tests goes by the date of a program and by which file it is: if both are the ones of the last time,
//! there is nothing to run. So an output that is right already is not touched. Two things are in the way:
//!
//! - Cargo deletes libraries and programs before it asks for them again. So they have a second name, in a folder where
//!   nobody looks for libraries, and from there they come back.
//! - Cargo asks again for what is older than what it was made from. Only then does it get a new date, or if another
//!   output of the crate is new: who is above may only look at the date of the metadata.
//!
//! The date belongs to the file, and not to one of its names. If another worktree has the same file (`cp -l`), its
//! Cargo would take it for new too, whatever it was made from there. So the one that gets a new date is a copy then.
//!
//! On a Mac, Cargo copies a program instead of giving it a second name, because the system has killed some that had
//! just got one. Here a copy is of no use, because it is another file. We have not seen it happen, and `quick` runs a
//! program that fails next to others again, alone.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process;
use std::time::SystemTime;

use chispa_store::Digest;

use super::Unit;
use crate::relink::{Kind, kind};
use crate::stamp::{Moment, Stamp};
use crate::{apart, beside, sys};

impl Unit<'_> {
    /// Whether an output is the one with a digest, under any of its names. If Cargo has deleted it, it comes back.
    pub(super) fn is_there(&self, output: &str, wanted: Digest) -> bool {
        let names = [self.output(output), self.second_name(output)];
        let is_it = |it: &Path| names.iter().any(|name| self.here.digests.known(it, name) == Some(wanted));
        let [first, second] = &names;
        is_it(first) || (is_it(second) && fs::hard_link(second, first).is_ok())
    }

    /// Gives the date of now to outputs that are all in their place, if one of them `is_new` or Cargo would not take
    /// them for new without it.
    pub(super) fn renew<'a>(&self, outputs: impl IntoIterator<Item = &'a str>, is_new: bool) -> io::Result<()> {
        let outputs: Vec<_> = outputs.into_iter().map(|it| [self.output(it), self.second_name(it)]).collect();
        // All of them have to be: next to a new library, a build without us can leave metadata that are older.
        let oldest = dates(outputs.iter().map(|[output, _]| output)).min();
        if !is_new && dates(self.made_from()).max() <= oldest {
            return Ok(());
        }
        outputs.iter().try_for_each(|names| renew(&names[0], has_more_names(names)?))
    }

    /// Gives the date of now to the metadata that rustc has just left, if they are from before it `started`.
    ///
    /// Since 1.90, if a crate shows the same as the last time, rustc does not write them: it gives a second name to
    /// those that it remembers, with their old date (rust-lang/rust#114669). For the library of a crate above, Cargo
    /// only looks at that date. So if only this crate is built after an edit in a library in C, the next build takes
    /// all that is above for new, and the program stays as it was. When it only checks, Cargo mends it itself. From
    /// 1.102 on (rust-lang/cargo#17732) it does not go by the dates of outputs any more, so whoever needs nothing older
    /// can take this out.
    pub(super) fn renew_metadata(&self, output: &str, started: Moment) -> io::Result<()> {
        let file = self.output(output);
        if Stamp::of(&file)?.was_written_before(started) { renew(&file, true) } else { Ok(()) }
    }

    /// Gives a second name to some outputs, because Cargo may delete them.
    pub(super) fn name_twice<'a>(&self, outputs: impl IntoIterator<Item = &'a str>) {
        for output in outputs.into_iter().filter(|_| self.faces.is_some()) {
            let second = self.second_name(output);
            // Cargo makes neither its folder nor the one of `ours`. What is above them is only gone if somebody has
            // deleted all of it, and then it has to stay away.
            let _ = second.parent().map(beside::make_folder_of);
            let _ = beside::make_folder_of(&second);
            // Without it the output gets another date, and that is only slower. An old one must not stay.
            let _ = fs::remove_file(&second);
            let _ = fs::hard_link(self.output(output), &second);
        }
    }

    /// The second name of a library lasts longer than its folder. A program is of no use without the object files and
    /// the folder of `chispa-link` that are next to it, so if Cargo deletes those, its second name has to go with them.
    pub(super) fn second_name(&self, output: &str) -> PathBuf {
        let folder = match kind(output) {
            Some(Kind::Metadata | Kind::Library) => self.ours("kept"),
            None => self.output(&format!("{}.kept", self.compile.stem())),
        };
        folder.join(output)
    }

    /// The files whose dates Cargo compares with those of the outputs: the libraries that the crate uses, and what its
    /// build script said.
    fn made_from(&self) -> impl Iterator<Item = PathBuf> {
        let libraries = self.compile.externs.iter().filter_map(|it| it.file.clone());
        let out = self.here.environment.get("OUT_DIR").map(Path::new);
        // It had the other name before.
        let said = out.into_iter().flat_map(|it| ["run/stdout", "output"].map(|name| it.with_file_name(name)));
        libraries.chain(said)
    }
}

/// Gives a file the date of now, or puts a copy with that date in its place if others have the file too.
fn renew(file: &Path, is_of_others: bool) -> io::Result<()> {
    if is_of_others {
        apart::replace(file, &file.with_file_name(format!(".chispa-{}", process::id())))?;
    }
    sys::renew(&File::open(file)?)
}

/// Whether the file with the first of these names has more than the two. Then somebody else has it, or rustc has given
/// one to the metadata of a crate, for what it remembers.
fn has_more_names([first, second]: &[PathBuf; 2]) -> io::Result<bool> {
    let file = fs::metadata(first)?;
    let is_same = fs::metadata(second).is_ok_and(|it| (it.dev(), it.ino()) == (file.dev(), file.ino()));
    Ok(file.nlink() > 1 + u64::from(is_same))
}

/// The dates of those files that are there.
fn dates(files: impl IntoIterator<Item = impl AsRef<Path>>) -> impl Iterator<Item = SystemTime> {
    files.into_iter().filter_map(|it| fs::metadata(it).and_then(|it| it.modified()).ok())
}
