//! What others see of a crate: what rustc made of it, or what they have already seen if it shows the same.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chispa_store::{Digest, Store};

use super::Unit;
use crate::record::Record;
use crate::relink::{Face, Kind, Shown, kind};
use crate::rlib::{self, show_the_same};

/// What others have already seen of a crate, ready to be in the place of what rustc makes.
pub(super) struct Lender {
    face: Face,
    /// A library with the metadata that they have seen. It has a name that nobody takes for a library.
    library: PathBuf,
}

impl Drop for Lender {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.library);
    }
}

impl Lender {
    /// The digest that an output has to have, given what rustc made.
    pub fn digest(&self, output: &str, made: Digest) -> Digest {
        self.face.digest(output, made)
    }
}

impl Unit<'_> {
    /// Whether somebody can have seen another version of the crate. This is quick to tell, and what this one shows is
    /// not.
    pub(super) fn may_have_lender(&self) -> bool {
        self.faces.is_some() && !self.cache.lists(&self.key).is_empty()
    }

    /// What others see of the crate, if it is not the metadata that rustc made now. `shows` is the name of what this
    /// version shows.
    pub(super) fn lender(&self, shows: Digest, made: Digest) -> Option<Lender> {
        let face = match self.shown().filter(|it| it.face.name == shows) {
            Some(shown) => (!shown.is_undone).then_some(shown.face),
            None => self.faces.as_ref().and_then(|_| self.published(shows)).filter(|it| self.is_good_here(it, made)),
        };
        let library = self.output(&format!("{}.lender", self.compile.stem()));
        face.filter(|it| it.metadata != made).map(|face| Lender { face, library })
    }

    /// What the others have seen of the crate in this target directory.
    fn shown(&self) -> Option<Shown> {
        self.faces.as_ref()?.read(&self.compile.stem()).filter(|it| it.place == self.here.roots.digest())
    }

    /// What others see of a crate that shows this, wherever they are. The first one counts, because that is what the
    /// rest of the store was compiled with. The one of an edit may be there because the other did not work.
    fn published(&self, name: Digest) -> Option<Face> {
        let faces = |store: &Store| store.records::<Face>(&name).pop();
        self.cache.all().find_map(|it| it.edits().and_then(faces).or_else(|| faces(&it.store)))
    }

    /// Whether what others see of a crate somewhere is what they would see here, where rustc made these metadata.
    fn is_good_here(&self, face: &Face, made: Digest) -> bool {
        let content = |blob: Digest| {
            let file = self.output(&format!("{}.compared", self.compile.stem()));
            let content = self.fetch(&blob, &file).then(|| fs::read(&file).ok()).flatten();
            let _ = fs::remove_file(&file);
            content
        };
        !face.is_tied || content(face.metadata).zip(content(made)).is_some_and(|(it, made)| show_the_same(&it, &made))
    }

    /// Tells everybody what others see of a crate that shows this, unless somebody has.
    fn publish(&self, face: &Face, instead: bool) -> io::Result<()> {
        let (store, needs) = (self.store()?, [face.metadata, face.library]);
        match self.published(face.name) {
            Some(_) if instead => store.replace(&face.name, face, &needs),
            Some(_) => Ok(()),
            None => store.record(&face.name, face, &needs),
        }
    }

    /// Brings the library of a lender. False if it is not in the store any more.
    pub(super) fn prepare(&self, lender: &Lender) -> bool {
        self.fetch(&lender.face.library, &lender.library)
    }

    /// Puts the metadata that others have seen where they look for them. They have not been told yet. If this is an
    /// error, nothing has changed.
    pub(super) fn lend_metadata(&self, lender: &Lender, output: &str) -> io::Result<()> {
        let file = self.output(output);
        if !self.fetch(&lender.face.metadata, &file) {
            return Err(io::Error::other("what others have seen is not in the store any more"));
        }
        // Without this, whoever asks for their digest reads them.
        let _ = self.here.digests.learn(&[(file, lender.face.metadata)]);
        Ok(())
    }

    /// Gives the same metadata to the library that rustc made, whose digest is `made` if we know it.
    pub(super) fn lend_to_library(&self, lender: &Lender, output: &str, made: Option<Digest>) -> io::Result<()> {
        let file = self.output(output);
        rlib::borrow_metadata(&file, &lender.library)?;
        match made {
            Some(made) => self.here.digests.learn(&[(file, lender.digest(output, made))]),
            None => Ok(()),
        }
    }

    /// Remembers what others see now, for the next edit and for other worktrees. It is only slower if that cannot be
    /// done.
    pub(super) fn remember(&self, record: &Record, lender: Option<&Lender>) {
        let Some(faces) = &self.faces else { return };
        let output = |wanted: Kind| record.outputs.iter().find(|(name, _)| kind(name) == Some(wanted));
        let (Some(name), Some((file, metadata)), Some((_, library))) =
            (record.shows, output(Kind::Metadata), output(Kind::Library))
        else {
            return;
        };
        let (face, lent) = match lender {
            Some(lender) => (lender.face.clone(), Some(self.output(file))),
            None => (Face { name, metadata: *metadata, library: *library, is_tied: record.tie.is_some() }, None),
        };
        if lender.is_none() {
            let _ = self.publish(&face, self.shown().is_some_and(|it| it.is_undone && it.face.name == name));
        }
        let shown = Shown { face, place: self.here.roots.digest(), lent, is_undone: false };
        let _ = faces.write(&self.compile.stem(), &shown);
    }

    /// Puts something from the store in a file. False if it is not there.
    fn fetch(&self, blob: &Digest, to: &Path) -> bool {
        self.stores().any(|it| it.restore(blob, to).unwrap_or(false))
    }
}
