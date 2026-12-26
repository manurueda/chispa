//! Whether the `ld` of GNU has looked for a library in a folder that nobody has counted.
//!
//! It reads the libraries that a program is linked with, and also those that they want. If one of them asks for
//! something that the program has, the program shows it to others, and so has other bytes. It looks for those in the
//! same folders as always, and where the library that wants them says (`DT_RUNPATH`, `DT_RPATH`). That can be any
//! folder, and to know it before linking somebody would have to read every library there is. So we look afterwards,
//! before we keep what it made.
//!
//! We start with what the program itself wants. `ld` leaves out what a library wants if it has left out that library
//! (`--as-needed`): see `ldelf_handle_dt_needed` in its [`ldelf.c`][ldelf], in 2.42 and in 2.46. With both we have also
//! seen that one that only discarded code asks for (`--gc-sections`) stays in what the program wants. We have not tried
//! `-flto`. LLD does not read them, but nobody tells us which of the two has linked.
//!
//! An option can also say where to look (`-rpath-link`), and it leaves no trace in the program. Nothing with an option
//! for the linker that we do not know gets here.
//!
//! [ldelf]: https://sourceware.org/git/?p=binutils-gdb.git;a=blob;f=ld/ldelf.c;hb=refs/tags/binutils-2_42#l1014

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::arguments::Reason;
use crate::{elf, libraries};

/// Where the linker looks, and what is there under another name.
struct Places<'a> {
    folders: &'a [PathBuf],
    /// Libraries by the name that they give themselves, or that of the file.
    others: Vec<(String, PathBuf)>,
}

/// Makes sure that all the libraries behind what the linker made are looked for in these folders only. Their names have
/// no links in them.
pub(crate) fn is_inside(made: &[PathBuf], folders: &[PathBuf]) -> Result<(), Reason> {
    let mut left = Vec::new();
    for file in made {
        left.extend(wants(file)?.libraries);
    }
    // Most of what the compiler makes is no program.
    if left.is_empty() {
        return Ok(());
    }
    let places = Places::look(folders)?;
    if let Some(name) = left.iter().find(|it| places.called(it).is_empty()) {
        return Err(format!("nobody knows where the linker found {name}"));
    }
    let mut seen = BTreeSet::new();
    while let Some(name) = left.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        for library in places.called(&name) {
            left.extend(wanted_by(&library, folders)?);
        }
    }
    Ok(())
}

impl<'a> Places<'a> {
    /// Asks each library for its name, and those that a text names, which can be in any folder. In the folders of the
    /// system there are thousands, and distributions give each file the name that it has inside.
    fn look(folders: &'a [PathBuf]) -> Result<Self, Reason> {
        let mut files = Vec::new();
        for folder in folders.iter().filter(|it| !is_of_system(it)) {
            let names = libraries::names_in(folder).map_err(|error| unreadable(folder, &error))?.unwrap_or_default();
            files.extend(names.iter().filter(|it| libraries::is_library(it)).map(|it| folder.join(it)));
        }
        let named = libraries::all_named(files.clone());
        let named = named.map_err(|error| format!("a text for the linker cannot be read: {error}"))?;
        files.extend(named.into_iter().map(|it| it.0));
        let mut others = Vec::new();
        for file in files.into_iter().filter(|it| it.is_file()) {
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if name.ends_with(".so") || name.contains(".so.") {
                others.push((wants(&file)?.own_name.unwrap_or(name), file));
            }
        }
        Ok(Self { folders, others })
    }

    /// The files that the linker can have found by this name. It writes down what a library calls itself, `libz.so.1`,
    /// and may have found it as `libz.so`.
    fn called(&self, name: &str) -> Vec<PathBuf> {
        let short = name.find(".so.").map(|it| &name[..it + ".so".len()]);
        let names = || [name].into_iter().chain(short);
        let by_file = self.folders.iter().flat_map(|folder| names().map(move |it| folder.join(it)));
        let others = self.others.iter().filter(|it| it.0 == name).map(|it| it.1.clone());
        by_file.filter(|it| it.is_file()).chain(others).collect()
    }
}

/// Whether only the packages of the distribution put libraries there.
fn is_of_system(folder: &Path) -> bool {
    folder.starts_with("/usr") && !folder.starts_with("/usr/local")
}

/// What a library wants, if it is looked for in these folders only.
fn wanted_by(library: &Path, folders: &[PathBuf]) -> Result<Vec<String>, Reason> {
    let wants = wants(library)?;
    // Then nobody looks for anything.
    if wants.libraries.is_empty() {
        return Ok(Vec::new());
    }
    let mut own = wants.folders.iter().flat_map(|it| it.split(':'));
    if let Some(other) = own.find(|it| !is_one_of(it, library, folders)) {
        return Err(format!("{} has the linker look in {other:?}", library.display()));
    }
    // What is not called like a library does not count in those folders.
    if let Some(name) = wants.libraries.iter().find(|it| it.contains('/') || !libraries::is_library(it)) {
        return Err(format!("{} has the linker read {name}", library.display()));
    }
    Ok(wants.libraries)
}

/// Whether a folder that a library names is one of these. One that is not there is none of them, because it can come.
fn is_one_of(folder: &str, library: &Path, folders: &[PathBuf]) -> bool {
    let own = library.parent().unwrap_or(Path::new("")).to_string_lossy();
    let folder = ["$ORIGIN", "${ORIGIN}"].iter().find_map(|it| folder.strip_prefix(it)).map_or_else(
        || folder.to_owned(),
        // `$ORIGINAL` is something else, and then the sign stays.
        |rest| if rest.is_empty() || rest.starts_with('/') { format!("{own}{rest}") } else { folder.to_owned() },
    );
    let is_plain = folder.starts_with('/') && !folder.contains('$');
    is_plain && fs::canonicalize(folder).is_ok_and(|it| folders.contains(&it))
}

fn wants(file: &Path) -> Result<elf::Wants, Reason> {
    Ok(elf::wants(file).map_err(|error| unreadable(file, &error))?.unwrap_or_default())
}

fn unreadable(path: &Path, error: &io::Error) -> Reason {
    format!("{} cannot be read: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::elf::testing::{called, library};

    /// A program that wants `libc9.so.1`, which is in `lib`. Nobody counts what is in `other`.
    struct Desk {
        dir: TempDir,
        folders: Vec<PathBuf>,
    }

    impl Desk {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = fs::canonicalize(dir.path()).unwrap();
            let folders = ["lib", "more"].map(|it| root.join(it)).to_vec();
            folders.iter().chain([&root.join("other")]).for_each(|it| fs::create_dir(it).unwrap());
            let desk = Self { dir, folders };
            desk.write("program", &library(&["libc9.so.1"], &[]));
            desk
        }

        fn write(&self, name: &str, bytes: &[u8]) {
            fs::write(self.dir.path().join(name), bytes).unwrap();
        }

        fn at(&self, name: &str) -> String {
            fs::canonicalize(self.dir.path()).unwrap().join(name).display().to_string()
        }

        fn look(&self) -> Result<(), Reason> {
            is_inside(&[self.dir.path().join("program")], &self.folders)
        }
    }

    #[test]
    fn a_library_can_only_name_folders_that_somebody_has_counted() {
        let desk = Desk::new();
        let look = |folders: &str| {
            desk.write("lib/libc9.so.1", &library(&["libb.so"], &[folders]));
            desk.look()
        };
        for good in
            [desk.at("more"), "$ORIGIN".into(), "${ORIGIN}/../more".into(), format!("$ORIGIN:{}", desk.at("lib"))]
        {
            assert_eq!(look(&good), Ok(()), "{good}");
        }
        let two = format!("{}:{}", desk.at("lib"), desk.at("other"));
        let other = desk.at("other");
        for bad in [&*other, "$ORIGIN/../other", "/nowhere", "", "lib", "$ORIGINAL", "/$LIB", &*two] {
            assert!(look(bad).unwrap_err().contains("has the linker look in"), "{bad}");
        }
    }

    #[test]
    fn whoever_wants_two_libraries_has_to_find_both_in_these_folders() {
        let desk = Desk::new();
        desk.write("program", &library(&["libc9.so.1", "libd.so"], &[]));
        desk.write("lib/libc9.so.1", &library(&[], &[]));
        desk.write("other/libd.so", &library(&[], &[]));
        assert!(desk.look().unwrap_err().contains("libd.so"));
        desk.write("more/libd.so", &library(&[], &[]));
        assert_eq!(desk.look(), Ok(()));
        desk.write("lib/libc9.so.1", &library(&["libd.so", "/opt/liba.so"], &[]));
        assert!(desk.look().unwrap_err().contains("has the linker read /opt/liba.so"));
    }

    #[test]
    fn what_a_library_wants_counts_too() {
        let desk = Desk::new();
        desk.write("lib/libc9.so.1", &library(&["libb.so"], &[]));
        desk.write("more/libb.so", &library(&["libc9.so.1", "liba.so"], &[]));
        assert_eq!(desk.look(), Ok(()), "they want each other, and one is not there");
        desk.write("more/libb.so", &library(&["liba.so"], &[&desk.at("other")]));
        assert!(desk.look().is_err());
        desk.write("more/libb.so", &library(&[], &[&desk.at("other")]));
        assert_eq!(desk.look(), Ok(()), "it wants nothing from there");
        desk.write("more/libb.so", &library(&["/opt/liba.so"], &[]));
        assert!(desk.look().unwrap_err().contains("/opt/liba.so"));
    }

    #[test]
    fn one_without_its_number_counts_too() {
        let desk = Desk::new();
        assert!(desk.look().unwrap_err().contains("libc9.so.1"), "nobody can say what it wants");
        desk.write("lib/libc9.so", &library(&["libb.so"], &[&desk.at("other")]));
        desk.write("more/libc9.so.1", &library(&[], &[]));
        assert!(desk.look().is_err());
    }

    /// The system can have another one of that name, and that one is good.
    #[test]
    fn one_that_gives_itself_another_name_counts_too() {
        let desk = Desk::new();
        desk.write("more/libc9.so.1", &library(&[], &[]));
        assert_eq!(desk.look(), Ok(()));
        let other = called(Some("libc9.so.1"), &["libb.so"], &[&desk.at("other")]);
        desk.write("lib/libfoo.so", &other);
        assert!(desk.look().unwrap_err().contains("libfoo.so"));
        desk.write("other/libfoo.so", &other);
        desk.write("lib/libfoo.so", format!("INPUT ( {} )", desk.at("other/libfoo.so")).as_bytes());
        assert!(desk.look().unwrap_err().contains("other/libfoo.so"), "a text names it");
    }

    #[test]
    fn what_is_no_program_wants_nothing() {
        let desk = Desk::new();
        desk.write("program", b"a list of files");
        assert_eq!(desk.look(), Ok(()));
    }
}
