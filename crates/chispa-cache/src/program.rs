//! What a program needs to be at home in another worktree: its debug information.
//!
//! On a Mac the program only has the paths of the objects that have it. Those of the libraries are inside
//! them, and the libraries are here too. Those of the program itself are loose files next to it, so we take
//! them along.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::mach::Program;

/// The objects with debug information that belong to a program.
pub(crate) fn objects(program: &Path) -> io::Result<Vec<PathBuf>> {
    let file = File::open(program)?;
    let Some(read) = Program::read(&file)? else { return Ok(Vec::new()) };
    let objects = read.objects()?.into_iter().filter(|it| is_loose(it)).map(PathBuf::from);
    Ok(objects.filter(|it| it.parent() == program.parent()).collect())
}

/// Whether we are sure that a program does not say where any debug information is. The standard library always has
/// some, so somebody has taken it out.
pub(crate) fn lacks_debug_info(program: &Path) -> bool {
    let objects = || Program::read(&File::open(program)?)?.map(|it| it.objects()).transpose();
    objects().is_ok_and(|it| it.is_some_and(|it| it.is_empty()))
}

/// Makes a program that has just been put here look for its debug information here, and for its own objects
/// in an archive. A library says that it is here too. `from` are the ways to say where the profile is where it was
/// made. False if it cannot be done.
pub(crate) fn settle(program: &Path, archive: &Path, from: &[String], here: &str) -> io::Result<bool> {
    let file = File::options().read(true).write(true).open(program)?;
    let Some(read) = Program::read(&file)? else { return Ok(true) };
    let own = program.parent().unwrap_or(Path::new(""));
    let inside = |name: &str, from: &String| Some(name.strip_prefix(from)?.to_owned()).filter(|it| it.starts_with('/'));
    let moved = |name: &str| Some(format!("{here}{}", from.iter().find_map(|from| inside(name, from))?));
    // With `@` it says how to look for it, and that is the same everywhere.
    if read.own_name().is_some_and(|it| !it.starts_with('@') && moved(&it).is_none()) {
        return Ok(false);
    }
    let object = |name: &str| {
        let moved = moved(name)?;
        match Path::new(&moved).strip_prefix(own) {
            Ok(object) if is_loose(&moved) => Some(format!("{}({})", archive.display(), object.display())),
            _ => Some(moved),
        }
    };
    read.rename(object, moved)
}

/// Whether an object is a file of its own, and not a member of an archive.
fn is_loose(object: &str) -> bool {
    !object.ends_with(')')
}
