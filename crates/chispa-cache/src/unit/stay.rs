//! Outputs that stay as they are, for whoever only wants a quick answer.
//!
//! Whoever runs tests goes by the date of a program and by which file it is: if both are the ones of the last time,
//! there is nothing to run. So an output that is right already is not touched. Two things are in the way:
//!
//! - Cargo deletes libraries and programs before it asks for them again. So they have a second name, in a folder where
//!   nobody looks for libraries, and from there they come back.
//! - Cargo asks again for what is older than what it was made from. Only then does it get a new date.
//!
//! On a Mac, Cargo copies a program instead of giving it a second name, because the system has killed some that had
//! just got one. Here a copy is of no use, because it is another file. We have not seen it happen, and `quick` runs a
//! program that fails next to others again, alone.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chispa_store::Digest;

use super::Unit;

impl Unit<'_> {
    /// Whether an output is the one with a digest, under any of its names. If Cargo has deleted it, it comes back.
    pub(super) fn is_there(&self, output: &str, wanted: Digest) -> bool {
        let names = [self.output(output), self.second_name(output)];
        let is_it = |it: &Path| names.iter().any(|name| self.here.digests.known(it, name) == Some(wanted));
        let [first, second] = &names;
        is_it(first) || (is_it(second) && fs::hard_link(second, first).is_ok())
    }

    /// Gives the date of now to outputs that are all in their place, if Cargo would not take them for new without it.
    pub(super) fn renew(&self, outputs: &[&Path]) -> io::Result<()> {
        if newest(self.made_from()) <= newest(outputs) {
            return Ok(());
        }
        outputs.iter().try_for_each(|it| File::open(it)?.set_modified(SystemTime::now()))
    }

    /// Gives a second name to some outputs, because Cargo may delete them.
    pub(super) fn name_twice<'a>(&self, outputs: impl IntoIterator<Item = &'a str>) {
        for output in outputs.into_iter().filter(|_| self.faces.is_some()) {
            let second = self.second_name(output);
            // Without it the output gets another date, and that is only slower. An old one must not stay.
            let _ = second.parent().map(fs::create_dir_all);
            let _ = fs::remove_file(&second);
            let _ = fs::hard_link(self.output(output), &second);
        }
    }

    pub(super) fn second_name(&self, output: &str) -> PathBuf {
        self.output(&format!("{}.kept", self.compile.stem())).join(output)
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

/// The date of the newest file, of those that are there.
fn newest(files: impl IntoIterator<Item = impl AsRef<Path>>) -> Option<SystemTime> {
    files.into_iter().filter_map(|it| fs::metadata(it).and_then(|it| it.modified()).ok()).max()
}
