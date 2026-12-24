//! Folders where rustc and the linker look for libraries that nobody gave them by path.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{fs, io};

use chispa_store::Digest;
use memchr::memmem;

use crate::arguments::Reason;
use crate::digests::Digests;
use crate::key::Key;
use crate::mach;
use crate::roots::{PROFILE, Roots};
use crate::stamp::Stamp;
use crate::watcher::Seen;

/// How the names of libraries end. The objects and sources that build scripts leave are not looked for.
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
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(key.digest()),
        entries => entries.map_err(unreadable)?,
    };
    key.add("exists", "");
    let mut names = Vec::new();
    for entry in entries {
        let name = entry.map_err(unreadable)?.file_name().to_string_lossy().into_owned();
        if name.ends_with(".framework") {
            return Err(format!("we do not know what the linker reads in {name}"));
        }
        if ENDINGS.iter().any(|it| name.ends_with(it)) || name.contains(".so.") {
            names.push(name);
        }
    }
    names.sort_unstable();
    for name in names {
        let library = folder.join(&name);
        let state = match is_ours {
            true if is_made => digests.of(&library).map_err(unreadable)?.to_string(),
            true => Digest::of_file(&library).map_err(unreadable)?.to_string(),
            false => format!("{:?}", Stamp::of(&library).ok()),
        };
        key.add(&name, &state);
    }
    Ok(key.digest())
}

/// What the linker gets from the folders of the dependencies, by the names that it has in every worktree.
///
/// Since 1.100 Cargo gives each library a folder of its own, so a program uses all that there are. Before, those of a
/// profile are together in `deps`, with the ones that nobody uses any more, and only the compiler knows which it needs.
pub(crate) fn linked(folders: &[PathBuf], seen: &Seen, roots: &Roots) -> Result<BTreeSet<String>, Reason> {
    if let Some(shared) = folders.iter().find(|it| it.ends_with("deps")) {
        let unknown = |why| format!("{} also has libraries that it does not use, and {why}", shared.display());
        return opened(seen, roots).map_err(unknown);
    }
    let mut libraries = BTreeSet::new();
    for folder in folders {
        let unreadable = |error| format!("{} cannot be read: {error}", folder.display());
        for entry in fs::read_dir(folder).map_err(unreadable)? {
            let library = entry.map_err(unreadable)?.path();
            // Metadata is not linked, and what matters of it is in the library too.
            if library.extension().is_some_and(|it| ["dylib", "rlib", "so"].iter().any(|ending| it == *ending)) {
                libraries.insert(roots.name(&library.to_string_lossy()));
            }
        }
    }
    Ok(libraries)
}

/// The libraries that the compiler opened, which are the ones that it uses and perhaps some that turned out to be others.
///
/// It takes no other where these are the same. It looks for each one by its name, which has a hash, and whoever uses a
/// library says which version of it that has to be. So one more in the folder changes nothing, unless somebody copies one
/// under another name, and then rustc would not know which to take.
fn opened(seen: &Seen, roots: &Roots) -> Result<BTreeSet<String>, Reason> {
    let opened = seen.opened.as_ref().ok_or("we cannot see here which ones it opens")?;
    let (its_own, others): (Vec<_>, Vec<_>) = opened.iter().partition(|it| comes_with_the_compiler(it.as_ref()));
    // Whatever is linked has some of these. Without them, this compiler opens libraries in a way that we do not see.
    if its_own.is_empty() {
        return Err("we have not seen which ones it opened".into());
    }
    let macros: BTreeSet<_> = seen.files.iter().map(|it| roots.name(it)).collect();
    let mut names = BTreeSet::new();
    for library in others {
        let name = roots.name(library);
        let is_used = !is_loadable(library.as_ref()) || macros.contains(&name);
        // It opens all the crates of macros with the name of the one that it needs, and leaves the others.
        if !is_used && mach::has_macros(library.as_ref()).unwrap_or(false) {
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

/// What the compiler reads of a library that it only uses: its metadata, which are also in a file next to it. The rest is
/// for the linker. If there is no such file, it is the library.
pub(crate) fn metadata(library: &Path) -> PathBuf {
    let metadata = library.with_extension("rmeta");
    if library.extension().is_some_and(|it| it == "rlib") && metadata.exists() { metadata } else { library.into() }
}

/// Whether a library is one that the compiler can load, as it does with macros.
pub(crate) fn is_loadable(library: &Path) -> bool {
    library.extension().is_some_and(|it| it == "dylib" || it == "so")
}

/// Whether a macro of a library may write a text in the crate that uses it. Those by example are in its metadata with
/// their texts as they are, and the procedural ones have theirs in their code. If nobody can tell, they may.
pub(crate) fn may_write(library: &Path, text: &str) -> bool {
    let Ok(bytes) = fs::read(library) else { return true };
    let has = |it: &str| memmem::find(&bytes, it.as_bytes()).is_some();
    // The metadata of what the compiler can load are compressed, so there we might not see those by example.
    has(text) || (is_loadable(library) && !has(mach::MACROS))
}

/// Whether there is such a library in a folder, as far as we know.
pub(crate) fn may_have_macros(folder: &Path) -> bool {
    fs::read_dir(folder).map_or(true, |mut entries| entries.any(|it| it.map_or(true, |it| is_loadable(&it.path()))))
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
            fs::write(out.join("libz.a"), "code").unwrap();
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

    #[test]
    fn macros_are_libraries_that_can_be_loaded() {
        let dir = tempfile::tempdir().unwrap();
        for (file, is_macro) in [("libleaf-1.rlib", false), ("libleaf-1.rmeta", false), ("libmac-1.dylib", true)] {
            fs::write(dir.path().join(file), "").unwrap();
            assert_eq!(may_have_macros(dir.path()), is_macro, "{file}");
        }
        assert!(may_have_macros(&dir.path().join("none")), "who knows");
    }

    #[test]
    fn the_same_libraries_are_the_same_in_another_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let [one, two] = both(dir.path());
        let before = digest(&one.0, &one.1, &Digests::default()).unwrap();
        assert_eq!(digest(&two.0, &two.1, &Digests::default()).unwrap(), before);
        fs::write(two.0.join("z.o"), "nobody looks for this").unwrap();
        assert_eq!(digest(&two.0, &two.1, &Digests::default()).unwrap(), before);
    }

    #[test]
    fn a_library_that_changes_or_appears_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let [one, two] = both(dir.path());
        let before = digest(&one.0, &one.1, &Digests::default()).unwrap();
        sleep(Duration::from_millis(20));
        fs::write(one.0.join("libz.a"), "CODE").unwrap();
        assert_ne!(digest(&one.0, &one.1, &Digests::default()).unwrap(), before);
        fs::write(two.0.join("libz.dylib"), "found before the other").unwrap();
        assert_ne!(digest(&two.0, &two.1, &Digests::default()).unwrap(), before);
        fs::remove_dir_all(&two.0).unwrap();
        let nothing = digest(&two.0, &two.1, &Digests::default()).unwrap();
        fs::create_dir_all(&two.0).unwrap();
        fs::write(two.0.join("libz.a"), "code").unwrap();
        assert_ne!(digest(&two.0, &two.1, &Digests::default()).unwrap(), nothing);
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
        let roots = Roots::of_member(dir.path());
        let found = linked(&[leaf, mac], &Seen::default(), &roots).unwrap();
        assert_eq!(found, names(&["leaf/1/out/libleaf-1.rlib", "mac/2/out/libmac-2.dylib"]));
        assert!(linked(&[dir.path().join("none")], &Seen::default(), &roots).is_err());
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
        linked(&["/w/target/debug/deps".into()], &seen, &Roots::of_member(Path::new("/w")))
    }

    const STD: &str = "/home/.rustup/toolchains/1.96.0/lib/rustlib/aarch64-apple-darwin/lib/libstd-3bb7.rlib";

    #[test]
    fn where_all_the_libraries_are_together_a_program_gets_those_that_the_compiler_opened() {
        let (leaf, mac) = ("/w/target/debug/deps/libleaf-1.rlib", "/w/target/debug/deps/libmac-2.dylib");
        let found = from_deps(&[STD, leaf, mac], &[mac, "/w/mid/schema.txt"]).unwrap();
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
            assert!(error.starts_with("/w/target/debug/deps also has") && error.contains(why), "{error}");
        }
        let nobody_saw = linked(&["/w/target/debug/deps".into()], &Seen::default(), &Roots::of_member(Path::new("/w")));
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
