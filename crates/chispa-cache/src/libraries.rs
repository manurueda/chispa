//! Folders where rustc and the linker look for libraries that nobody gave them by path.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::{fs, io};

use chispa_process::files::if_there;
use chispa_store::Digest;
use memchr::memmem;

use crate::arguments::Reason;
use crate::digests::{self, Digests};
use crate::key::Key;
use crate::mach;
use crate::roots::{PROFILE, Roots};
use crate::stamp::Stamp;
use crate::watcher::Seen;

/// How the names of libraries end. The sources that build scripts leave are not looked for, and of the objects only
/// [some](may_be_linked).
const ENDINGS: &[&str] = &[".a", ".dylib", ".lib", ".rlib", ".rmeta", ".so", ".tbd"];

/// The digest of the libraries in a folder. Those of the worktree are told by their content, which can be
/// the same in another one. The rest are where they are for everybody, so their stamps are enough.
pub(crate) fn digest(folder: &Path, roots: &Roots, digests: &Digests) -> Result<Digest, Reason> {
    let unreadable = |error: io::Error| format!("{} cannot be read: {error}", folder.display());
    let name = roots.neutral(&folder.to_string_lossy());
    // Next to what Cargo makes we can write its digest down, and not among the sources.
    let (is_ours, is_made) = (name.starts_with('<'), name.starts_with(PROFILE));
    let mut key = Key::new("libraries");
    key.add("folder", &name);
    let Some(names) = names_in(folder).map_err(unreadable)? else { return Ok(key.digest()) };
    key.add("exists", "");
    if let Some(name) = names.iter().find(|it| it.ends_with(".framework")) {
        return Err(format!("we do not know what the linker reads in {name}"));
    }
    for name in names.iter().filter(|it| is_library(it) || may_be_linked(it)) {
        let library = folder.join(name);
        let state = match is_ours {
            true if is_made => digests.of(&library).map_err(unreadable)?.to_string(),
            true => digests::read(&library).map_err(unreadable)?.to_string(),
            false => stamp(&library),
        };
        key.add(name, &state);
        add_named(&mut key, &library).map_err(unreadable)?;
    }
    Ok(key.digest())
}

/// Adds the files that a library names, which are not in it, and those that they name. It is an error if nobody can
/// tell which ones they are.
fn add_named(key: &mut Key, library: &Path) -> io::Result<()> {
    add_found(key, &all_named(vec![library.to_owned()])?);
    Ok(())
}

/// A file, and how it was. It can be missing.
pub(crate) type Found = (PathBuf, Option<Stamp>);

/// Adds the ones that are there. Most words of a text name no file, and what those are joined with is only true in this
/// worktree.
fn add_found(key: &mut Key, named: &[Found]) {
    for (file, stamp) in named.iter().filter(|it| it.1.is_some()) {
        key.add(&file.to_string_lossy(), &format!("{stamp:?}"));
    }
}

/// Every file that these libraries may name, also through others and also if it is not there.
pub(crate) fn all_named(libraries: Vec<PathBuf>) -> io::Result<Vec<Found>> {
    let (mut left, mut found) = (libraries, BTreeMap::new());
    while let Some(library) = left.pop() {
        for other in named_in(&library)?.into_iter().filter(|it| !it.is_dir()) {
            if let Entry::Vacant(place) = found.entry(other.clone()) {
                // This comes before anybody reads it, so what changes in between has another one.
                place.insert(Stamp::of(&other).ok());
                left.push(other);
            }
        }
    }
    Ok(found.into_iter().collect())
}

/// The digest of what the linker finds by itself in a folder where somebody has installed libraries, which is the same
/// one for everybody. Without that folder there is nothing.
pub(crate) fn installed(folder: &Path) -> io::Result<Digest> {
    let installed = Installed::look(folder)?;
    Ok(installed.digest(&installed.named()?))
}

/// The same for a folder where the linker can find nothing: it is not there, or it only has other things.
pub(crate) fn nothing() -> Digest {
    Installed(Vec::new()).digest(&[])
}

/// How the libraries of such a folder are, without opening any.
pub(crate) struct Installed(Vec<Found>);

impl Installed {
    pub fn look(folder: &Path) -> io::Result<Self> {
        let names = names_in(folder)?.unwrap_or_default().into_iter().filter(|it| is_installed(it));
        let found = |name: String| {
            let library = folder.join(name);
            let stamp = Stamp::of(&library).ok();
            (library, stamp)
        };
        Ok(Self(names.map(found).collect()))
    }

    pub fn libraries(&self) -> &[Found] {
        &self.0
    }

    /// The files that they name. This opens all of them, and there can be thousands.
    pub fn named(&self) -> io::Result<Vec<Found>> {
        all_named(self.0.iter().map(|it| it.0.clone()).collect())
    }

    /// The digest of all of it, given what they name.
    pub fn digest(&self, named: &[Found]) -> Digest {
        let mut key = Key::new("installed libraries");
        for (library, stamp) in &self.0 {
            key.add(&library.file_name().unwrap_or_default().to_string_lossy(), &format!("{stamp:?}"));
        }
        add_found(&mut key, named);
        key.digest()
    }
}

/// Whether the linker may read a file in a folder of the system. On Linux every program begins and ends with some
/// objects, and GCC reads more options from a file with that name.
fn is_installed(name: &str) -> bool {
    is_library(name) || name.ends_with(".o") || name == "specs"
}

/// The files that a library of Linux may name, if it is a text that has the linker read others: `libc.so` is one. A
/// name without a folder is looked for next to it, and in the other folders of the linker, where all that ends like a
/// library counts by itself.
///
/// It is an error if it has anything else: other folders, more texts, or a name that does not end like a library.
fn named_in(library: &Path) -> io::Result<Vec<PathBuf>> {
    /// What those that distributions have say, and in what the kind of program is written, such as `elf64-x86-64`.
    const WORDS: [&str; 6] = ["AS_NEEDED", "GROUP", "INPUT", "OUTPUT_ARCH", "OUTPUT_FORMAT", "elf"];
    let is_known = |word: &str| match word.strip_prefix("-l") {
        // `-lz` is `libz.so` or `libz.a`, and `-l:z.o` is that file.
        Some(name) => name.strip_prefix(':').is_none_or(is_library),
        None if word.contains('/') => word.starts_with('/'),
        None => is_library(word) || WORDS.iter().any(|it| word.starts_with(it)),
    };
    let text = text_in(library)?;
    let words = text.split(|it: char| it.is_whitespace() || "()\",;".contains(it)).filter(|it| !it.is_empty());
    let folder = library.parent().unwrap_or(Path::new(""));
    let named = |word: &str| match is_known(word) {
        true => Ok(folder.join(word)),
        false => Err(io::Error::other(format!("nobody knows what {} has the linker read", library.display()))),
    };
    words.map(named).collect()
}

/// What a library says if it is a text for the linker, in whatever encoding. A real library says nothing.
fn text_in(library: &Path) -> io::Result<String> {
    let name = library.file_name().unwrap_or_default().to_string_lossy();
    let may_be_one = name.ends_with(".a") || name.ends_with(".so") || name.contains(".so.");
    if !may_be_one || !library.is_file() {
        return Ok(String::new());
    }
    let start = digests::start_of(library)?;
    // No text has a zero, and every program and library has one near its start.
    if start.starts_with(b"!<arch>") || start.contains(&0) {
        return Ok(String::new());
    }
    let bytes = fs::read(library)?;
    let text = String::from_utf8_lossy(&bytes);
    // What is between `/*` and `*/` is for people.
    let mut parts = text.split("/*");
    let first = parts.next().unwrap_or_default();
    Ok(parts.fold(first.to_owned(), |all, it| all + " " + it.split_once("*/").map_or("", |(_, rest)| rest)))
}

/// The names of all that is in a folder, in order. Nothing if there is no such folder.
pub(crate) fn names_in(folder: &Path) -> io::Result<Option<Vec<String>>> {
    let Some(entries) = if_there(fs::read_dir(folder))? else { return Ok(None) };
    let names = entries.map(|it| Ok(it?.file_name().to_string_lossy().into_owned()));
    let mut names = names.collect::<io::Result<Vec<_>>>()?;
    names.sort_unstable();
    Ok(Some(names))
}

/// Whether a file is called like a library.
pub(crate) fn is_library(name: &str) -> bool {
    ENDINGS.iter().any(|it| name.ends_with(it)) || name.contains(".so.")
}

/// Whether a file is an object that somebody may have linked by its name. With `-lz.o` the linker of a Mac does not
/// look for `libz.o.a` but for that very file, and so does the one of GNU with `-l:z.o`. Those of the crate `cc` have a
/// hash of 16 digits first, and they are in a library already.
fn may_be_linked(name: &str) -> bool {
    let is_hash = |it: &str| it.len() == 16 && it.bytes().all(|it| it.is_ascii_hexdigit());
    name.ends_with(".o") && !name.split_once('-').is_some_and(|(start, _)| is_hash(start))
}

/// How a library is that nobody reads. It can be a link to nothing.
fn stamp(library: &Path) -> String {
    format!("{:?}", Stamp::of(library).ok())
}

/// Whether all the libraries of a profile are in one folder, with those that nobody uses any more. So it is until
/// 1.100.
pub(crate) fn are_together(folders: &[PathBuf]) -> bool {
    folders.iter().any(|it| it.ends_with("deps"))
}

/// What the linker gets from the folders of the dependencies of a crate, by the names that it has in every worktree.
/// The compiler writes in `out`.
///
/// Since 1.100 Cargo gives each library a folder of its own, so a program uses all that there are. Before, those of a
/// profile are together in `deps`, with the ones that nobody uses any more, and only the compiler knows which it needs.
///
/// Metadata are not linked, and usually what matters of them is in the library too. If they `are_apart`, the library
/// only has the hash of the crate, and the compiler takes from the other file whatever it compiles again here, as
/// generic functions. So then both count.
pub(crate) fn linked(
    folders: &[PathBuf],
    out: &Path,
    are_apart: bool,
    seen: &Seen,
    roots: &Roots,
) -> Result<BTreeSet<String>, Reason> {
    if are_together(folders) {
        const TOGETHER: &str = "this Cargo keeps all the libraries of a profile together";
        if are_apart {
            return Err(format!("{TOGETHER}, and their metadata apart"));
        }
        let unknown = |why| format!("{TOGETHER}, and {why}");
        return opened(seen, roots).map_err(unknown);
    }
    let mut libraries = BTreeSet::new();
    let is_one = |it: &Path| is_for_the_linker(it) || is_loadable(it) || (are_apart && is_metadata(it));
    for folder in folders {
        let names = match names_in(folder).map_err(|error| format!("{} cannot be read: {error}", folder.display()))? {
            Some(names) => names,
            None if is_twin(folder, out) => Vec::new(),
            None => return Err(format!("{} is not there any more", folder.display())),
        };
        for library in names.iter().map(|it| folder.join(it)) {
            if is_one(&library) && !is_for_other_languages(&library) {
                libraries.insert(roots.name(&library.to_string_lossy()));
            }
        }
    }
    Ok(libraries)
}

/// Whether a folder is where Cargo would put a crate if it was a macro. With `--target`, the macros are in other
/// folders than the rest, and Cargo names this one too. Nobody makes it.
fn is_twin(folder: &Path, out: &Path) -> bool {
    // build/<package>/<hash>/out
    folder != out && folder.components().rev().take(4).eq(out.components().rev().take(4))
}

/// The libraries that the compiler opened, which are the ones that it uses and perhaps some that turned out to be
/// others.
///
/// It takes no other where these are the same. It looks for each one by its name, which has a hash, and whoever uses a
/// library says which version of it that has to be. So one more in the folder changes nothing, unless somebody copies
/// one under another name, and then rustc would not know which to take.
fn opened(seen: &Seen, roots: &Roots) -> Result<BTreeSet<String>, Reason> {
    let opened = seen.opened.as_ref().ok_or("we cannot see here which ones it opens")?;
    // Metadata are not linked, and what matters of them is in the library too.
    let libraries = opened.iter().filter(|it| !it.ends_with(".rmeta"));
    let (its_own, others): (Vec<_>, Vec<_>) = libraries.partition(|it| comes_with_the_compiler(it.as_ref()));
    // Whatever is linked has some of these. Without them, this compiler opens libraries in a way that we do not see.
    if its_own.is_empty() {
        return Err("we have not seen which ones it opened".into());
    }
    let macros: BTreeSet<_> = seen.files.iter().map(|it| roots.name(it)).collect();
    let mut names = BTreeSet::new();
    for library in others {
        let name = roots.name(library);
        let is_used = !is_loadable(library.as_ref()) || macros.contains(&name);
        // It opens all that has the name of the one that it needs. It leaves the crates of macros that are another one,
        // and what is not for it.
        let is_left =
            || mach::has_macros(library.as_ref()).unwrap_or(false) || is_for_other_languages(library.as_ref());
        if !is_used && is_left() {
            continue;
        }
        // Somebody in another worktree would look at the one of this.
        if name.starts_with('/') {
            return Err(format!("we do not know what {library} is called in other worktrees"));
        }
        // It is not a macro, so the program is linked with it. Until 1.80 rustc told the linker to look for it in the
        // folder, and then the linker looks there for everything else too.
        if !is_used {
            return Err(format!("the linker may look for more there because of {name}"));
        }
        names.insert(name);
    }
    Ok(names)
}

/// Whether a library is of those that come with the compiler. Who knows the compiler knows them.
pub(crate) fn comes_with_the_compiler(library: &Path) -> bool {
    // lib/rustlib/<machine>/lib/libstd-….rlib
    library.ancestors().nth(3).is_some_and(|it| it.ends_with("lib/rustlib"))
}

/// What the compiler reads of a library that it only uses: its metadata, which are also in a file next to it. The rest
/// is for the linker. If there is no such file, it is the library.
pub(crate) fn metadata(library: &Path) -> PathBuf {
    let metadata = library.with_extension("rmeta");
    if is_for_the_linker(library) && metadata.exists() { metadata } else { library.into() }
}

/// Whether a library has code for whoever is linked with it, and not only metadata.
pub(crate) fn is_for_the_linker(library: &Path) -> bool {
    library.extension().is_some_and(|it| it == "rlib")
}

/// Whether it is only what a crate shows to others.
fn is_metadata(library: &Path) -> bool {
    library.extension().is_some_and(|it| it == "rmeta")
}

/// Whether a library is one that the compiler can load, as it does with macros.
pub(crate) fn is_loadable(library: &Path) -> bool {
    library.extension().is_some_and(|it| it == "dylib" || it == "so")
}

/// Whether a library is only for programs in other languages (`cdylib`). The compiler finds no crate in it, so nothing
/// that it links can have any of it. If nobody can tell, it is not.
fn is_for_other_languages(library: &Path) -> bool {
    is_loadable(library) && !mach::has_metadata(library).unwrap_or(true)
}

/// Whether a macro of a library may write a text in the crate that uses it. Those by example are in its metadata with
/// their texts as they are, and the procedural ones have theirs in their code. If nobody can tell, they may.
pub(crate) fn may_write(library: &Path, text: &str) -> bool {
    let Ok(bytes) = fs::read(library) else { return true };
    let has = |it: &str| memmem::find(&bytes, it.as_bytes()).is_some();
    // The metadata of what the compiler can load are compressed, so there we might not see those by example.
    has(text) || (is_loadable(library) && !has(mach::MACROS))
}

/// Whether there is such a library in one of these folders, as far as we know. The compiler writes in `out`.
pub(crate) fn may_have_macros(folders: &[PathBuf], out: &Path) -> bool {
    folders.iter().any(|folder| match names_in(folder) {
        Ok(Some(names)) => names.iter().any(|it| is_loadable(it.as_ref())),
        Ok(None) => !is_twin(folder, out),
        Err(_) => true,
    })
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;
    use std::time::Duration;

    use super::*;

    /// The same folder of a build script in two worktrees.
    fn both(dir: &Path) -> [(PathBuf, Roots); 2] {
        ["one", "two"].map(|worktree| {
            let here = dir.join(worktree);
            let out = here.join("target/debug/build/z-6e94a2ccab7367b4/out");
            fs::create_dir_all(&out).unwrap();
            fs::write(out.join("libz.a"), "!<arch>\ncode").unwrap();
            let roots = Roots::of_member(&here);
            (out, roots)
        })
    }

    #[test]
    fn the_metadata_of_a_library_are_next_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        for name in ["libleaf-1.rlib", "libleaf-1.rmeta", "libold-1.rlib", "libmac-1.dylib", "libmac-1.rmeta"] {
            fs::write(path(name), "").unwrap();
        }
        assert_eq!(metadata(&path("libleaf-1.rlib")), path("libleaf-1.rmeta"));
        assert_eq!(metadata(&path("libold-1.rlib")), path("libold-1.rlib"));
        assert_eq!(metadata(&path("libmac-1.dylib")), path("libmac-1.dylib"), "the compiler runs it");
    }

    /// `libc.so` is a text in every Linux with the library of GNU.
    #[test]
    fn a_library_that_only_names_others_counts_with_them() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, other) = (dir.path().join("lib"), dir.path().join("libc.so.6"));
        fs::create_dir(&folder).unwrap();
        fs::write(&other, "\x7fELF\0 1").unwrap();
        let text = format!("/* GNU ld script */\nGROUP ( {} AS_NEEDED ( libm.so ) )\n", other.display());
        fs::write(folder.join("libc.so"), text).unwrap();
        let named = named_in(&folder.join("libc.so")).unwrap();
        assert!(named.contains(&other) && named.contains(&folder.join("libm.so")), "{named:?}");
        fs::write(folder.join("libm.a"), "!<arch>\n").unwrap();
        assert!(named_in(&folder.join("libm.a")).unwrap().is_empty(), "it has nothing in it");
        let before = installed(&folder).unwrap();
        assert_eq!(installed(&folder).unwrap(), before);
        sleep(Duration::from_millis(20));
        fs::write(&other, "\x7fELF\0 2").unwrap();
        assert_ne!(installed(&folder).unwrap(), before);
    }

    #[test]
    fn what_each_of_them_names_counts() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, far) = (dir.path().join("lib"), dir.path().join("far"));
        [&folder, &far].iter().for_each(|it| fs::create_dir(it).unwrap());
        let named = ["liba.a", "libb.a"].map(|it| far.join(it));
        for (text, named) in ["liba.so", "libb.so"].iter().zip(&named) {
            fs::write(named, "!<arch>\n").unwrap();
            fs::write(folder.join(text), format!("INPUT({})", named.display())).unwrap();
        }
        for named in &named {
            let before = installed(&folder).unwrap();
            sleep(Duration::from_millis(20));
            fs::write(named, "!<arch>\nmore").unwrap();
            assert_ne!(installed(&folder).unwrap(), before, "{}", named.display());
        }
    }

    #[test]
    fn a_text_for_the_linker_can_name_another_one_and_be_in_any_encoding() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, far) = (dir.path().join("lib"), dir.path().join("far"));
        fs::create_dir(&folder).unwrap();
        fs::create_dir(&far).unwrap();
        let [first, second, last] = ["libone.so", "libtwo.so", "libz.a"].map(|it| far.join(it));
        fs::write(
            folder.join("libz.so"),
            [&b"/* and/or \xf1 */ INPUT ( "[..], first.as_os_str().as_encoded_bytes(), b" )"].concat(),
        )
        .unwrap();
        fs::write(&first, format!("INPUT({})", second.display())).unwrap();
        // They can name each other for ever.
        fs::write(&second, format!("INPUT({} {})", last.display(), first.display())).unwrap();
        fs::write(&last, "!<arch>\n").unwrap();
        let before = installed(&folder).unwrap();
        sleep(Duration::from_millis(20));
        fs::write(&last, "!<arch>\nmore").unwrap();
        assert_ne!(installed(&folder).unwrap(), before);
    }

    #[test]
    fn a_text_that_sends_the_linker_to_other_folders_is_not_understood() {
        let dir = tempfile::tempdir().unwrap();
        for text in [
            "SEARCH_DIR ( /opt/x ) INPUT ( -lz )",
            "INPUT ( sub/libz.a )",
            "INPUT(more.o)",
            "INPUT(-l:z.bin)",
            "INPUT(z)",
            "INCLUDE more.ld",
        ] {
            fs::write(dir.path().join("libz.so"), text).unwrap();
            let error = installed(dir.path()).unwrap_err().to_string();
            assert!(error.contains("libz.so has the linker read"), "{text}: {error}");
        }
    }

    /// These are the ones of Debian, Fedora and Arch, and of the C++ of LLVM.
    #[test]
    fn the_texts_that_distributions_have_are_understood() {
        let dir = tempfile::tempdir().unwrap();
        for text in [
            "/* GNU ld script\n   the static library, so try that secondarily.  */\nOUTPUT_FORMAT(elf64-x86-64)\n\
             GROUP ( /lib/x86_64-linux-gnu/libc.so.6 /usr/lib/x86_64-linux-gnu/libc_nonshared.a  \
             AS_NEEDED ( /lib64/ld-linux-x86-64.so.2 ) )\n",
            "OUTPUT_FORMAT(elf64-littleaarch64)\nGROUP ( /lib/aarch64-linux-gnu/libm.so.6  AS_NEEDED ( libmvec.so.1 ) )",
            "GROUP ( libgcc_s.so.1 -lgcc )",
            "INPUT(libncurses.so.6 -ltinfo)",
            "INPUT(-lncursesw)",
            "INPUT(libc++.so.1 -lc++abi -l:libunwind.so.1)",
        ] {
            fs::write(dir.path().join("libz.so"), text).unwrap();
            assert!(installed(dir.path()).is_ok(), "{text}");
        }
    }

    /// Some programs for a Mac install modules that end like this, however short they are.
    #[test]
    fn what_is_no_text_says_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for start in
            [b"\xcf\xfa\xed\xfe\x0c\0\0\x01", b"\xca\xfe\xba\xbe\0\0\0\x02", b"\x7fELF\x02\x01\x01\0", b"!<arch>\n"]
        {
            fs::write(dir.path().join("libz.so"), [start, &b" some/where.else"[..]].concat()).unwrap();
            assert!(named_in(&dir.path().join("libz.so")).unwrap().is_empty(), "{start:?}");
        }
    }

    #[test]
    fn macros_are_libraries_that_can_be_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let out = Path::new("/w/target/machine/debug/build/app/4/out");
        let may_have_macros = |folder: &str| may_have_macros(&[dir.path().join(folder)], out);
        for (file, is_macro) in [("libleaf-1.rlib", false), ("libleaf-1.rmeta", false), ("libmac-1.dylib", true)] {
            fs::write(dir.path().join(file), "").unwrap();
            assert_eq!(may_have_macros(""), is_macro, "{file}");
        }
        assert!(may_have_macros("none") && may_have_macros("debug/build/app/5/out"), "who knows");
        assert!(!may_have_macros("debug/build/app/4/out"), "with `--target`, `app` would be here if it was a macro");
    }

    #[test]
    fn the_same_libraries_are_the_same_in_another_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let [one, two] = both(dir.path());
        for out in [&one.0, &two.0] {
            fs::write(out.join("libtext.a"), "INPUT ( libz.so.9 /nowhere/libz.a )").unwrap();
        }
        let before = digest(&one.0, &one.1, &Digests::default()).unwrap();
        assert_eq!(digest(&two.0, &two.1, &Digests::default()).unwrap(), before);
        for name in ["z.c", "z.o.d", "0a1b2c3d4e5f6071-z.o"] {
            fs::write(two.0.join(name), "nobody looks for this").unwrap();
        }
        assert_eq!(digest(&two.0, &two.1, &Digests::default()).unwrap(), before);
        // The linker can say where it found them.
        let another = two.0.with_file_name("another");
        fs::rename(&two.0, &another).unwrap();
        assert_ne!(digest(&another, &two.1, &Digests::default()).unwrap(), before);
    }

    #[test]
    fn a_library_that_changes_or_appears_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let [one, two] = both(dir.path());
        let before = digest(&one.0, &one.1, &Digests::default()).unwrap();
        sleep(Duration::from_millis(20));
        fs::write(one.0.join("libz.a"), "!<arch>\nCODE").unwrap();
        assert_ne!(digest(&one.0, &one.1, &Digests::default()).unwrap(), before);
        fs::write(two.0.join("libz.dylib"), "found before the other").unwrap();
        assert_ne!(digest(&two.0, &two.1, &Digests::default()).unwrap(), before);
        fs::remove_dir_all(&two.0).unwrap();
        let nothing = digest(&two.0, &two.1, &Digests::default()).unwrap();
        fs::create_dir_all(&two.0).unwrap();
        let empty = digest(&two.0, &two.1, &Digests::default()).unwrap();
        assert_ne!(empty, nothing, "the linker says so when there is no folder");
        fs::write(two.0.join("libz.a"), "!<arch>\ncode").unwrap();
        assert_ne!(digest(&two.0, &two.1, &Digests::default()).unwrap(), empty);
    }

    /// `cargo::rustc-link-lib=z.o` is enough for that on a Mac.
    #[test]
    fn an_object_that_can_be_linked_by_its_name_counts() {
        let dir = tempfile::tempdir().unwrap();
        let [(out, roots), _] = both(dir.path());
        let mut before = digest(&out, &roots, &Digests::default()).unwrap();
        for (name, code) in [("z.o", "code"), ("z.o", "CODE"), ("crypto-z.o", "code")] {
            sleep(Duration::from_millis(20));
            fs::write(out.join(name), code).unwrap();
            let now = digest(&out, &roots, &Digests::default()).unwrap();
            assert_ne!(now, before, "{name}");
            before = now;
        }
    }

    /// rustc reads the objects where they are (`add_archive` in `rustc_codegen_ssa/src/back/archive.rs`, line 530 of
    /// 1.100.0), and another one can have the same name, size and date.
    #[test]
    fn an_archive_that_only_names_its_objects_does_not_say_what_is_in_them() {
        let dir = tempfile::tempdir().unwrap();
        let [(out, roots), _] = both(dir.path());
        let sources = dir.path().join("one/native");
        fs::create_dir(&sources).unwrap();
        for folder in [out, sources, dir.path().to_owned()] {
            let state = || digest(&folder, &roots, &Digests::default());
            assert!(state().is_ok());
            fs::write(folder.join("libthin.a"), "!<thin>\nz.o/").unwrap();
            assert!(state().unwrap_err().contains("only has the names of its objects"), "{}", folder.display());
        }
    }

    #[test]
    fn a_program_gets_every_library_of_its_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let folder = |name: &str, files: &[&str]| {
            let folder = dir.path().join(name);
            fs::create_dir_all(&folder).unwrap();
            files.iter().for_each(|it| fs::write(folder.join(it), "").unwrap());
            folder
        };
        let leaf = folder("leaf/1/out", &["libleaf-1.rlib", "libleaf-1.rmeta", "leaf-1.d", "leaf-1.x.rcgu.o"]);
        let mac = folder("mac/2/out", &["libmac-2.dylib", "mac-2.d"]);
        let linux = folder("mac/3/out", &["libmac-3.so"]);
        let roots = Roots::of_member(dir.path());
        let out = Path::new("/w/target/machine/debug/build/app/4/out");
        let linked_with = |folders: &[PathBuf], are_apart| linked(folders, out, are_apart, &Seen::default(), &roots);
        let linked = |folders: &[PathBuf]| linked_with(folders, false);
        let all = ["leaf/1/out/libleaf-1.rlib", "mac/2/out/libmac-2.dylib", "mac/3/out/libmac-3.so"];
        assert_eq!(linked(&[leaf.clone(), mac.clone(), linux]).unwrap(), names(&all));
        // If the library only has a stub of what the crate shows, it says the same while that changes.
        let with_metadata = [&["leaf/1/out/libleaf-1.rlib", "leaf/1/out/libleaf-1.rmeta"][..], &all[1..2]].concat();
        assert_eq!(linked_with(&[leaf.clone(), mac], true).unwrap(), names(&with_metadata));
        let together = linked_with(&[folder("deps", &["libleaf-1.rlib"])], true).unwrap_err();
        assert!(together.contains("metadata apart"), "{together}");
        // With `--target`, this is where `app` would be if it was a macro. Somebody has deleted the other one.
        let nowhere = |it: &str| dir.path().join("debug/build/app").join(it).join("out");
        assert_eq!(linked(&[leaf.clone(), nowhere("4")]).unwrap(), names(&all[..1]));
        assert!(linked(&[leaf.clone(), nowhere("5")]).unwrap_err().contains("is not there any more"));
        assert!(linked(&[leaf.join("leaf-1.d")]).unwrap_err().contains("cannot be read"));
    }

    /// The linker prefers some to others, so one that comes can take the place of one that was there.
    #[test]
    fn every_kind_of_library_that_somebody_installs_counts() {
        let dir = tempfile::tempdir().unwrap();
        let mut before = installed(dir.path()).unwrap();
        for name in ["libz.a", "libz.dylib", "libz.so", "libz.so.1", "libz.tbd"] {
            fs::write(dir.path().join(name), "").unwrap();
            let now = installed(dir.path()).unwrap();
            assert_ne!(now, before, "{name}");
            before = now;
        }
    }

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|it| it.to_string()).collect()
    }

    #[test]
    fn a_macro_may_write_what_is_in_its_library_and_whatever_nobody_can_read() {
        let dir = tempfile::tempdir().unwrap();
        for (name, content, may) in [
            ("libby_example.rmeta", Some("env CARGO_MANIFEST_DIR"), true),
            ("libother.rlib", Some("env CARGO_PKG_NAME"), false),
            ("libprocedural.dylib", Some("___rustc_proc_macro_decls_2b__ \"CARGO_MANIFEST_DIR\""), true),
            ("libother.dylib", Some("___rustc_proc_macro_decls_2b__"), false),
            ("libcompressed.dylib", Some("?"), true),
            ("libgone.rlib", None, true),
        ] {
            let library = dir.path().join(name);
            content.iter().for_each(|it| fs::write(&library, it).unwrap());
            assert_eq!(may_write(&library, "CARGO_MANIFEST_DIR"), may, "{name}");
        }
    }

    /// What a program gets from the `deps` of older versions, if the compiler loaded `macros` and opened these.
    fn from_deps(opened: &[&str], macros: &[&str]) -> Result<BTreeSet<String>, Reason> {
        let seen = Seen { opened: Some(names(opened)), files: names(macros), ..Seen::default() };
        linked(&[OLD.into()], OLD.as_ref(), false, &seen, &Roots::of_member(Path::new("/w")))
    }

    const STD: &str = "/home/.rustup/toolchains/1.96.0/lib/rustlib/aarch64-apple-darwin/lib/libstd-3bb7.rlib";
    const OLD: &str = "/w/target/debug/deps";

    #[test]
    fn where_all_the_libraries_are_together_a_program_gets_those_that_the_compiler_opened() {
        let (leaf, mac) = ("/w/target/debug/deps/libleaf-1.rlib", "/w/target/debug/deps/libmac-2.dylib");
        let metadata = "/w/target/debug/deps/libleaf-1.rmeta";
        let found = from_deps(&[STD, leaf, metadata, mac], &[mac, "/w/mid/schema.txt"]).unwrap();
        assert_eq!(found, names(&["<profile>/deps/libleaf-1.rlib", "<profile>/deps/libmac-2.dylib"]));
        assert_eq!(from_deps(&[STD], &[]).unwrap(), names(&[]));
    }

    #[test]
    fn what_a_program_gets_is_not_known_if_there_can_be_more() {
        let (leaf, dynamic) = ("/w/target/debug/deps/libleaf-1.rlib", "/w/target/debug/deps/libmid.dylib");
        let elsewhere = "/other/target/debug/deps/libmid-3.rlib";
        for (opened, why) in [
            (&[leaf][..], "we have not seen"),
            (&[], "we have not seen"),
            (&[STD, leaf, elsewhere], "we do not know what /other/target/debug/deps/libmid-3.rlib is called"),
            (&[STD, leaf, "/w/lib/rustlib/src/target/debug/deps/libmid.dylib"], "the linker may look for more"),
            (&[STD, leaf, dynamic], "because of <profile>/deps/libmid.dylib"),
        ] {
            let error = from_deps(opened, &[]).unwrap_err();
            assert!(error.starts_with("this Cargo keeps all the libraries") && error.contains(why), "{error}");
        }
        let roots = Roots::of_member(Path::new("/w"));
        let nobody_saw = linked(&[OLD.into()], OLD.as_ref(), false, &Seen::default(), &roots);
        assert!(nobody_saw.unwrap_err().contains("we cannot see here"));
    }

    #[test]
    fn what_is_installed_is_told_by_its_stamps() {
        let dir = tempfile::tempdir().unwrap();
        let [(_, roots), _] = both(dir.path());
        let installed = dir.path().join("homebrew/lib");
        fs::create_dir_all(&installed).unwrap();
        fs::write(installed.join("libz.dylib"), "1").unwrap();
        let before = digest(&installed, &roots, &Digests::default()).unwrap();
        assert_eq!(fs::read_dir(&installed).unwrap().count(), 1, "it is not ours to write in");
        sleep(Duration::from_millis(20));
        fs::write(installed.join("libz.dylib"), "1").unwrap();
        assert_ne!(digest(&installed, &roots, &Digests::default()).unwrap(), before);
        fs::create_dir(installed.join("Thing.framework")).unwrap();
        assert!(digest(&installed, &roots, &Digests::default()).unwrap_err().contains("Thing.framework"));
    }
}
