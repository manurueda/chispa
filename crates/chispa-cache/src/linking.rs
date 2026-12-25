//! Our place between rustc and the linker, and linking without rustc (`chispa-link`), for whoever only wants a quick
//! answer.
//!
//! rustc starts us as `cc`, which is how we know what it wants. The first time that a program is linked somewhere, it
//! comes out as rustc asked, because that one goes to the store and everybody can use it. What is new is that
//! everything that is needed to link it again stays next to it.
//!
//! After an edit, what nobody edits is not linked again: the program shares it with others. Making that part takes
//! longer than a link, so nobody waits for it. Until it is there, and until somebody has seen what a program asks of
//! the system, programs are linked in one piece.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitCode};

use chispa_link::{How, Shelf, Stable};
use chispa_store::Digest;

use crate::arguments::Reason;
use crate::behind;
use crate::dep_info;
use crate::digests::Digests;
use crate::inputs::{Environment, Here};
use crate::notes::Notes;
use crate::review;
use crate::roots::profile;
use crate::stamp::Stamp;
use crate::worker::Worker;

/// What rustc starts to link if nobody says anything, and what it finds. We are only here if it is that one.
pub(crate) const NAME: &str = "cc";
const REAL: &str = "/usr/bin/cc";

/// The folder in the cache with our program under that name, in a folder for each place where there is one.
pub(crate) const LINKERS: &str = "linkers";

/// The folder in the cache with the parts that many programs share.
pub(crate) const PARTS: &str = "parts";

/// The linker that rustc has to start so that we are in between.
pub(crate) fn linker(cache: &Path) -> io::Result<PathBuf> {
    let us = env::current_exe()?;
    // Two versions of us never fight for one name.
    let folder = cache.join(LINKERS).join(&Digest::of(us.as_os_str().as_bytes()).to_string()[..16]);
    let linker = folder.join(NAME);
    if !linker.exists() {
        DirBuilder::new().recursive(true).mode(0o700).create(&folder)?;
        let unfinished = folder.join(process::id().to_string());
        symlink(us, &unfinished)?;
        fs::rename(unfinished, &linker)?;
    }
    Ok(linker)
}

/// Whether rustc has started us to link, given the name that we got.
pub(crate) fn is_linker(us: &OsStr) -> bool {
    Path::new(us).file_name().is_some_and(|it| it == NAME)
}

/// Links what rustc wants. Without a cache, as if we were not here. `place` is the one of everybody.
pub(crate) fn link(args: &[OsString], place: Option<&Path>, environment: &Environment) -> ExitCode {
    let (digests, shelf) = (Digests::default(), Shelf::default());
    let program = args.iter().skip_while(|it| *it != "-o").nth(1).map(Path::new);
    let cache = place.and_then(|it| review::cache(it, program, environment).ok());
    let is_new = program.is_none_or(is_new);
    let identity = |library: &Path| if is_new { None } else { identity(library, &digests) };
    let linked = match &cache {
        Some(cache) => {
            let (shared, shelf) = (&cache.join(PARTS), &shelf);
            let stable = Stable { shared, identity: &identity, environment, shelf, run: &|mut it| it.output() };
            chispa_link::link(Path::new(REAL), args, stable).map(|(status, how)| {
                // The next time it will be the same as now, and nothing worse.
                let _ = program.and_then(|it| needed(&how, it)).map(behind::start);
                status
            })
        }
        None => Command::new(REAL).args(args).status(),
    };
    match linked {
        Ok(status) => chispa_process::code(status).into(),
        Err(error) => {
            eprintln!("chispa: {REAL} cannot run: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Whether nobody has compiled a program here before. Whoever did has left its notes, and they also decide whether this
/// one is for everybody (`is_edit` in `unit`).
pub(crate) fn is_new(program: &Path) -> bool {
    let notes = || Some(Notes::of(program.parent()?, program.file_name()?.to_str()?));
    notes().is_none_or(|it| !it.exist())
}

/// Links a program again with its libraries as they are now. Its object files have to be the right ones.
pub(crate) fn link_again(program: &Path, cache: &Path, here: &Here, worker: &Worker) -> Result<(), Reason> {
    let identity = |library: &Path| identity(library, &here.digests);
    let (shared, environment, shelf) = (&cache.join(PARTS), here.environment, &*worker.shelf);
    let stable = Stable { shared, identity: &identity, environment, shelf, run: worker.run };
    let how = chispa_link::repeat(program, stable)?;
    let _ = needed(&how, program).map(|it| (worker.behind)(&it));
    Ok(())
}

/// What to tell somebody behind so that the next link of a program is of two parts, if this one could not be yet.
fn needed<'a>(how: &How, program: &'a Path) -> Option<[&'a OsStr; 2]> {
    (*how == How::NotReady).then(|| [OsStr::new(behind::PREPARE_PART), program.as_os_str()])
}

/// Makes the part that a program can share with others, and learns from the program what it asks of the system. It
/// waits until nobody is making another part.
pub(crate) fn prepare(program: &Path, place: &Path, environment: &Environment) -> Result<(), Reason> {
    let (digests, cache) = (Digests::default(), review::cache(place, Some(program), environment)?);
    let identity = |library: &Path| identity(library, &digests);
    let (shared, shelf) = (&cache.join(PARTS), &Shelf::default());
    chispa_link::prepare(
        program,
        Stable { shared, identity: &identity, environment, shelf, run: &|mut it| it.output() },
    )
}

/// What tells the content of a library from any other, if nobody edits it.
fn identity(library: &Path, digests: &Digests) -> Option<String> {
    if profile(library.parent()?).is_none() {
        // It comes with the compiler. That one is where it is for everybody, so its stamp is enough.
        return Some(format!("{:?}", Stamp::of(library).ok()?));
    }
    let name = library.file_stem()?.to_str()?.strip_prefix("lib")?;
    let is_download = dep_info::is_from_elsewhere(&library.with_file_name(format!("{name}.d"))).ok()?;
    is_download.then(|| digests.of(library).ok())?.map(|it| it.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rustc_starts_us_under_another_name() {
        let dir = tempfile::tempdir().unwrap();
        let linker = linker(dir.path()).unwrap();
        assert!(is_linker(linker.as_os_str()) && !is_linker(env::current_exe().unwrap().as_os_str()));
        assert_eq!(fs::canonicalize(&linker).unwrap(), fs::canonicalize(env::current_exe().unwrap()).unwrap());
        assert_eq!(super::linker(dir.path()).unwrap(), linker);
        let names: Vec<_> = fs::read_dir(linker.parent().unwrap()).unwrap().map(|it| it.unwrap().file_name()).collect();
        assert_eq!(names, [NAME]);

        // Somebody has moved us.
        fs::remove_file(&linker).unwrap();
        symlink("/nowhere", &linker).unwrap();
        assert!(super::linker(dir.path()).unwrap().exists());
    }

    #[test]
    fn only_what_nobody_edits_can_be_shared() {
        let dir = tempfile::tempdir().unwrap();
        let library = |name: &str, source: Option<&str>| {
            let out = dir.path().join("target/debug/build").join(name).join("2bc67de9803cd479/out");
            fs::create_dir_all(&out).unwrap();
            if let Some(source) = source {
                let list = format!("{0}/{name}-2b.d: {source} b.rs\n\n{source}:\nb.rs:\n", out.display());
                fs::write(out.join(format!("{name}-2b.d")), list).unwrap();
            }
            let library = out.join(format!("lib{name}-2b.rlib"));
            fs::write(&library, name).unwrap();
            identity(&library, &Digests::default())
        };
        assert_eq!(library("leaf", Some("leaf/src/lib.rs")), None);
        assert_eq!(
            library("serde", Some("/home/.cargo/registry/src/x/serde/src/lib.rs")),
            Some(Digest::of(b"serde").to_string())
        );
        assert_eq!(library("odd", None), None, "who knows");
        let std = dir.path().join("lib/libstd-3b.rlib");
        fs::create_dir(std.parent().unwrap()).unwrap();
        fs::write(&std, "std").unwrap();
        let before = identity(&std, &Digests::default());
        assert!(before.is_some());
        fs::write(&std, "another").unwrap();
        assert_ne!(identity(&std, &Digests::default()), before);
    }
}
