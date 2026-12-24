//! Takes the place of the linker for the programs of a debug build, so that linking them again is cheap.
//!
//! An edit leaves most of a program as it was: the standard library and what Cargo downloaded do not change. But the
//! linker copies all of it into every program that uses it, and macOS reads each new program whole before its first
//! launch. So here the stable part is linked once, into a library of the system's loader that many programs share, and
//! each program is only what changes. This is for quick answers that somebody confirms later: such a program needs
//! files that are not inside of it.
//!
//! # When a program can be cut in two
//!
//! A program in two parts does the same as in one if:
//!
//! 1. No name is defined in both parts. Then there is one of each function, each static and each thread-local.
//! 2. The stable part wants nothing of the other but the functions of the allocator, which rustc writes for each
//!    program. It looks for them when the program starts.
//! 3. The program uses nothing that the stable part keeps for itself.
//! 4. The same functions run before `main`, in the same order. So there is another library for the programs in which
//!    others run, and if both parts have some, the program is not cut.
//! 5. Nothing looks at the image that it is in. There are tricks of the linker and the loader for that: sections that
//!    are put together, functions that are chosen at the start, names for the ends of a section.
//!
//! All this is read in the object files before linking, and what comes out of the linker is read too. Only what rustc
//! and clang write for plain Rust and C is known here. With anything else, be it a word of the command line, a section,
//! a kind of name, a variable or another linker, the program is linked as rustc asked, and the caller gets the reason.
//!
//! # What is not the same
//!
//! - The program works while there is the shared folder, or else the folder that is next to it, `<program>.link`. It
//!   cannot be taken anywhere else.
//! - Whoever looks at the images of the process sees one more. `dladdr` says so for the stable part, and `dlsym` finds
//!   the functions of C that are in it, but not those of Rust.
//! - The first launch is much quicker, but for the first program of all that loads a library: macOS reads that one
//!   whole too. Each of the later ones costs a few milliseconds more, because there is one more image to load.
//! - `strip` breaks it if it is not told to leave the names for others (`-x`). The one of rustc leaves them.
//! - What the linker warns about the stable part is not shown.
//!
//! # What is on the disk
//!
//! The shared folder has a folder for each set of stable libraries, and `clean` deletes those that nobody uses. The
//! folder next to a program has what is needed to link it again without rustc, and a copy of the library in case that
//! somebody cleans. Everything is complete before it has its name, so any process can be killed at any moment.

#![forbid(unsafe_code)]

mod cut;
mod image;
mod imports;
mod key;
mod line;
mod linker;
mod members;
mod names;
mod natives;
mod own;
mod part;
mod places;
mod recipe;
mod record;
mod signature;
mod stable;
mod stamp;
mod table;
#[cfg(all(test, target_os = "macos"))]
mod testing;

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{self, Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::Duration;

use tempfile::TempDir;

use line::Line;
pub use line::WITHOUT_DEBUG_INFO;
use linker::{Environment, Linked, Linker};
pub use recipe::Recipe;
use record::Record;

/// No link takes this long.
const LONG: Duration = Duration::from_secs(60 * 60);

/// Why something cannot be done as we would like, for people.
pub(crate) type Reason = String;

/// What the caller knows and we do not.
#[derive(Clone, Copy)]
pub struct Stable<'a> {
    /// The folder of the parts that programs share. We run what is there, so nobody else may be able to write in it.
    pub shared: &'a Path,
    /// What tells the content of a library from any other, like its digest. Nothing if people edit it, or if it is not
    /// worth sharing. We ask for each `.rlib` of a program, those of the standard library too.
    ///
    /// A library that has one must not change while we link. Afterwards nobody needs it: we have a copy.
    pub identity: &'a dyn Fn(&Path) -> Option<String>,
}

/// How a program was linked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum How {
    /// In two parts: what changes, and this library, which other programs use too.
    Shared(PathBuf),
    /// As rustc asked, because nobody has made the part that it would share. That is for [`prepare`], because it takes
    /// longer than a link and somebody waits for this one.
    NotReady,
    /// As rustc asked, because of this. To wait does not help.
    Normally(String),
}

/// Does what rustc asks of the linker, which is `program`, with these arguments. What the linker says goes to our own
/// outputs, and the status is its own.
///
/// It leaves next to the program what [`repeat`] needs, if it can. It is for whatever rustc links, but there is nothing
/// to gain in what is only linked once, like build scripts.
pub fn link(program: &Path, args: &[OsString], stable: Stable) -> io::Result<(ExitStatus, How)> {
    if let Some(output) = line::output(args) {
        record::clear(&record::folder(&output))?;
    }
    let made = Line::parse(args).and_then(|line| {
        let linker = Linker::new(program, &environment())?;
        make(&line, &linker, stable, &record::folder(&line.output), record::stays).map_err(|error| error.to_string())
    });
    match made {
        Ok((how, linked)) => {
            io::stdout().write_all(&linked.output.stdout)?;
            io::stderr().write_all(&linked.output.stderr)?;
            Ok((linked.output.status, how))
        }
        Err(reason) => Ok((Command::new(program).args(args).status()?, How::Normally(reason))),
    }
}

/// Links again a program that [`link`] made, with its libraries as they are now. If it cannot, it says why, and the
/// program that was there is still there. There may be none, because Cargo deletes it before it calls the compiler.
///
/// It checks everything but what only the caller can know: that rustc would write the same object files for the program
/// now, and what it does after linking. That is not done again, but [`leave_out_debug_info`] comes to the same as one
/// kind of `strip`.
pub fn repeat(program: &Path, stable: Stable) -> Result<How, String> {
    let folder = record::folder(program);
    let record = Record::read(&folder, &environment())?;
    // There are copies of those that rustc has deleted.
    let made = make(&record.line()?, &record.linker, stable, &folder, |_| true);
    let (how, linked) = made.map_err(|error| error.to_string())?;
    if linked.output.status.success() { Ok(how) } else { Err(linked.complaint()) }
}

/// Forgets how a program was linked, if there may be another one soon and nobody knows who is going to link that one.
/// [`repeat`] cannot tell once Cargo has deleted the program. The one that is there goes on working.
pub fn forget(program: &Path) -> io::Result<()> {
    record::forget(&record::folder(program))
}

/// Writes down that rustc has taken the debug information out of a program of [`link`], so that whoever links it again
/// leaves it out.
///
/// That is what `-C strip=debuginfo` asks for, and Cargo adds it if a profile has `debug = 0`, because the standard library
/// always has some. For macOS rustc tells the linker nothing about it. Afterwards it runs `rust-objcopy --strip-debug`:
/// see `link_natively` in `compiler/rustc_codegen_ssa/src/back/link.rs`, which does the same in 1.93.1, 1.96.0 and
/// 1.100.1. If the linker leaves it out, the code, the data and the names are the same and in the same places. Only the
/// mark is another one, and where the text of each name is.
///
/// The other kind, `-C strip=symbols`, takes out names too, and no word of the linker does the same.
pub fn leave_out_debug_info(program: &Path) -> Result<(), String> {
    let folder = record::folder(program);
    Record::read(&folder, &environment())?.leave_out_debug_info(&folder)
}

/// How to link a program of [`link`] in another place, where [`adopt`] gets it ready. Its files have to be as they
/// were.
pub fn recipe(program: &Path) -> Result<Recipe, String> {
    Record::read(&record::folder(program), &environment()).map(Record::recipe)
}

/// Gets ready for [`repeat`] a program that rustc has made in another place, as if it had done it here. All the files
/// of the recipe have to be where it says, and nobody but the caller can know that they are the same. If there is
/// another program there, `repeat` puts this one in its place.
///
/// The caller also has to see that no library of the recipe is still in the other place ([`Recipe::libraries`]). The
/// program would have the code of that one, and nothing would look wrong.
pub fn adopt(recipe: &Recipe) -> Result<(), String> {
    Record::adopt(recipe)
}

/// Makes the part that a program of [`link`] would share, so that it is there the next time that somebody links it. If
/// it is there already, there is nothing to do. It does not touch the program.
///
/// It can take as long and as much memory as linking the whole program, so only one process does it at a time for each
/// shared folder, and the others wait. It can be done while Cargo is working: a library that changes in the meantime is
/// noticed.
pub fn prepare(program: &Path, stable: Stable) -> Result<(), String> {
    let record = Record::read(&record::folder(program), &environment())?;
    let shared = &path::absolute(stable.shared).map_err(|error| error.to_string())?;
    cut::prepare(&record.line()?, &record.linker, Stable { shared, ..stable })
}

/// Deletes the shared parts that no link has used for this long. The programs that were linked with them go on working,
/// because each one has a copy, but backtraces do not say the lines of the stable libraries any more.
pub fn clean(shared: &Path, unused_for: Duration) -> io::Result<()> {
    part::clean(shared, unused_for)
}

/// Links a program in two parts, or as it is written if that cannot be. The program is there only if it is whole, and
/// the folder has what is needed to do it again, with copies of the object files that do not stay where they are.
fn make(
    line: &Line,
    linker: &Linker,
    stable: Stable,
    folder: &Path,
    stays: fn(&Path) -> bool,
) -> io::Result<(How, Linked)> {
    fs::create_dir_all(folder)?;
    // It is only room on the disk. If it does not work, somebody else will do it.
    let _ = part::sweep(folder, LONG);
    let desk = TempDir::with_prefix_in(part::MAKING, folder)?;
    // A program has to find it from anywhere.
    let shared = &path::absolute(stable.shared)?;
    let stable = Stable { shared, ..stable };
    let program = desk.path().join(line.output.file_name().unwrap_or_default());
    let whole = || linker.link(&line.args(&program), desk.path());
    let (library, how, linked) = match cut::link(line, linker, stable, folder, &program) {
        Ok(Some((library, linked))) => (Some(library.clone()), How::Shared(library), linked),
        Ok(None) => (None, How::NotReady, whole()?),
        Err(reason) => (None, How::Normally(reason), whole()?),
    };
    if linked.output.status.success() {
        library.as_deref().map_or(Ok(()), |it| part::keep(it, desk.path(), folder))?;
        fs::rename(&program, &line.output)?;
        // Until now the program of before needed the others.
        let _ = part::keep_only(library.as_deref(), folder);
        // Without a record nobody can repeat it, and that is all.
        let _ = Record::write(line, linker, &linked.read, shared, folder, stays);
    }
    Ok((how, linked))
}

/// The variables of this process that are text.
fn environment() -> Environment {
    std::env::vars_os().filter_map(|(name, value)| name.into_string().ok().zip(value.into_string().ok())).collect()
}
