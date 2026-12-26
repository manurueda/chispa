//! What each crate shows to those that use it, so that an edit that they cannot see does not compile them again.
//!
//! Almost any edit gives a crate other metadata, because they say in which line everything is. Then Cargo has
//! everything above it compiled again, and what comes out is the same. Here, a crate that shows the same as before
//! (`chispa-edge`) goes on having the metadata that the others have already seen, with its new code. They find what
//! they were, and only the programs are linked again.
//!
//! In a new target directory nobody has seen anything yet. There a crate has the metadata of the first one that anybody
//! compiled and shows the same, because that is what the others in the store were compiled with. What a crate that
//! knows its directory shows may depend on it, and its sources do not say so. So there rustc has to have made the same.
//!
//! It is only for answers that somebody confirms later, in a target directory that nobody else uses. What it leaves
//! there is not what rustc makes, and it has three flaws:
//!
//! - A crate whose code is where it was is the one that rustc made of another version. It has the documentation of that
//!   one inside, and a debugger may say that the source has changed. If it has macros, its code can also be in other
//!   lines, because nobody hears of them.
//! - The others have a copy of every generic and inlined function that they use, with the numbers of the lines and
//!   columns that it had when they were compiled.
//! - They take for granted that the crate has the copies of generic functions that it had. If it has no use for one any
//!   more, the linker does not find it. Then [`undo_relinks`] and another build put it right.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chispa_process::files::if_there;
use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use crate::beside;
use crate::inputs::Environment;
use crate::key::Key;

/// The variable with the directory where we remember what the crates of a target directory have shown. Without it,
/// every crate shows what rustc made.
pub const RELINK_VARIABLE: &str = "CHISPA_RELINK";

/// What the crates of a target directory have shown to each other.
pub(crate) struct Faces(PathBuf);

/// What others see of a crate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Face {
    /// Two versions of the crate that show the same have the same one.
    pub name: Digest,
    /// The metadata that they see.
    pub metadata: Digest,
    /// A library that has them too.
    pub library: Digest,
    /// Whether the code of the crate is only good where it was made. Then what others see may be too.
    #[serde(default)]
    pub is_tied: bool,
}

/// What the others have seen of a crate in a target directory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Shown {
    pub face: Face,
    /// The digest of the directories of the build, which some crates have inside.
    pub place: Digest,
    /// Where the metadata are, if the code that is there now came out with others.
    pub lent: Option<PathBuf>,
    /// Whether that did not work, and it has to show what rustc makes of it now.
    pub is_undone: bool,
}

impl Faces {
    /// Nothing if whoever builds wants what rustc makes.
    pub fn new(environment: &Environment) -> Option<Self> {
        environment.get(RELINK_VARIABLE).filter(|it| !it.is_empty()).map(|it| Self(it.into()))
    }

    /// What the others have seen of a crate, by how the names of its outputs start.
    pub fn read(&self, stem: &str) -> Option<Shown> {
        serde_json::from_slice(&fs::read(self.0.join(stem)).ok()?).ok()
    }

    /// Remembers what they see now.
    pub fn write(&self, stem: &str, shown: &Shown) -> io::Result<()> {
        if self.read(stem).as_ref() == Some(shown) {
            return Ok(());
        }
        beside::write(&self.0.join(stem), serde_json::to_vec(shown)?)
    }
}

impl Face {
    /// The digest that an output has to have for those who have seen this face, given what rustc made.
    pub fn digest(&self, output: &str, made: Digest) -> Digest {
        match kind(output) {
            Some(Kind::Metadata) => self.metadata,
            Some(Kind::Library) if made != self.library => {
                let mut key = Key::new("a library with the metadata of another");
                key.add("library", &made.to_string());
                key.add("other", &self.library.to_string());
                key.digest()
            }
            _ => made,
        }
    }
}

/// The outputs that others look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Metadata,
    Library,
}

/// What an output is for those who use the crate, if it is for them.
pub(crate) fn kind(output: &str) -> Option<Kind> {
    match output.rsplit_once('.')?.1 {
        "rmeta" => Some(Kind::Metadata),
        "rlib" => Some(Kind::Library),
        _ => None,
    }
}

/// Makes every crate show what rustc made of it, the next time that Cargo builds. It is for when a program cannot be
/// linked. False if they all did already, because then it is not our fault.
///
/// `directory` is what [`RELINK_VARIABLE`] says. It has to be next to what Cargo builds or somewhere above that.
pub fn undo_relinks(directory: &Path) -> io::Result<bool> {
    let Some(faces) = if_there(fs::read_dir(directory))? else { return Ok(false) };
    // Somebody may have copied all of it from another worktree. What that one shows is not ours.
    let real = |it: &Path| it.canonicalize().ok();
    let place = directory.parent().and_then(real);
    let is_here = |metadata: &PathBuf| {
        metadata.parent().and_then(real).zip(place.as_ref()).is_some_and(|(it, place)| it.starts_with(place))
    };
    let mut is_ours = false;
    for file in faces {
        let file = file?.path();
        let shown = fs::read(&file).ok().and_then(|it| serde_json::from_slice::<Shown>(&it).ok());
        if let Some((shown, metadata)) = shown.and_then(|it| it.lent.clone().filter(is_here).map(|lent| (it, lent))) {
            beside::write(&file, serde_json::to_vec(&Shown { lent: None, is_undone: true, ..shown })?)?;
            // Without this output, Cargo asks for the crate again, and for everything above it.
            if_there(fs::remove_file(&metadata))?;
            is_ours = true;
        }
    }
    Ok(is_ours)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(lent: Option<PathBuf>) -> Shown {
        let [name, place, metadata, library] = [b"name", b"here", b"meta", b"libr"].map(|it| Digest::of(it));
        Shown { face: Face { name, metadata, library, is_tied: false }, place, lent, is_undone: false }
    }

    #[test]
    fn what_a_crate_shows_is_remembered_until_somebody_has_to_undo_it() {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path().join("relink");
        assert!(!undo_relinks(&directory).unwrap(), "there is nothing");
        let environment = [(RELINK_VARIABLE.to_owned(), directory.display().to_string())].into();
        let faces = Faces::new(&environment).unwrap();
        assert!(Faces::new(&Environment::new()).is_none());

        assert_eq!(faces.read("leaf-1"), None);
        faces.write("leaf-1", &shown(None)).unwrap();
        assert_eq!(faces.read("leaf-1"), Some(shown(None)));
        assert!(!undo_relinks(&directory).unwrap(), "it shows what rustc made");
        assert_eq!(faces.read("leaf-1"), Some(shown(None)));

        let metadata = dir.path().join("libleaf-1.rmeta");
        fs::write(&metadata, "of before").unwrap();
        faces.write("leaf-1", &shown(Some(metadata.clone()))).unwrap();
        faces.write("deep-3", &shown(Some(metadata.with_file_name("libdeep-3.rmeta")))).unwrap();
        faces.write("mid-2", &shown(None)).unwrap();
        assert!(undo_relinks(&directory).unwrap());
        assert!(!metadata.exists());
        for undone in ["leaf-1", "deep-3"] {
            assert_eq!(faces.read(undone), Some(Shown { is_undone: true, ..shown(None) }), "{undone}");
        }
        assert_eq!(faces.read("mid-2"), Some(shown(None)));
        assert!(!undo_relinks(&directory).unwrap(), "once is enough");

        let theirs = tempfile::tempdir().unwrap();
        let metadata = theirs.path().join("libleaf-1.rmeta");
        fs::write(&metadata, "of another worktree").unwrap();
        faces.write("leaf-1", &shown(Some(metadata.clone()))).unwrap();
        assert!(!undo_relinks(&directory).unwrap() && metadata.exists(), "somebody has copied this from there");
    }

    #[test]
    fn it_is_not_remembered_where_somebody_has_deleted_everything() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        let faces = Faces(target.join("relink"));
        assert!(faces.write("leaf-1", &shown(None)).is_err() && !target.exists());
        fs::create_dir(&target).unwrap();
        faces.write("leaf-1", &shown(None)).unwrap();
        assert_eq!(faces.read("leaf-1"), Some(shown(None)));
    }

    #[test]
    fn a_library_with_borrowed_metadata_is_none_of_the_two() {
        let (face, made) = (shown(None).face, Digest::of(b"new"));
        assert_eq!(face.digest("libleaf-1.rmeta", made), face.metadata);
        assert_eq!(face.digest("libleaf-1.rlib", face.library), face.library);
        assert_eq!(face.digest("leaf-1.d", made), made);
        let mixed = face.digest("libleaf-1.rlib", made);
        assert!(mixed != made && mixed != face.library);
        assert_ne!(face.digest("libleaf-1.rlib", Digest::of(b"newer")), mixed);
        let another = Face { library: Digest::of(b"another"), ..face };
        assert_ne!(another.digest("libleaf-1.rlib", made), mixed);
    }
}
