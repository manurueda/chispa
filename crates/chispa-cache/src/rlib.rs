//! The libraries that rustc writes: an archive with the metadata of a crate, and its objects.
//!
//! Who uses a library looks at the metadata, and the linker at the objects. If an edit only changes what a crate does,
//! and not what it shows, the metadata can stay as they were, and nobody has to be compiled again because of it. The
//! library has to show the same as the `.rmeta`: rustc refuses one with other metadata than those that somebody has
//! already used.

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

use crate::archive::{Member, Members};

/// The name of the metadata in there.
const METADATA: &[u8] = b"lib.rmeta";
/// A name that nobody looks for, as long as the other.
const UNUSED: &[u8] = b"old.rmeta";
/// The bytes of the hash that rustc gives to a whole crate, also to what others do not see.
const HASH: usize = 16;

/// Gives a library the metadata of another version of the same crate.
///
/// They go at the end. Its own stay where they are, with another name, so nothing moves and hardly anything is written.
pub(crate) fn borrow_metadata(library: &Path, from: &Path) -> io::Result<()> {
    let (library, from) = (File::options().read(true).write(true).open(library)?, File::open(from)?);
    let (own, other) = (find(&library)?, find(&from)?);
    let mut content = vec![0; (other.whole.end - other.whole.start) as usize];
    from.read_exact_at(&mut content, other.whole.start)?;
    let end = library.metadata()?.len();
    // Every member starts at an even place.
    if !end.is_multiple_of(2) {
        library.write_all_at(b"\n", end)?;
    }
    library.write_all_at(&content, end.next_multiple_of(2))?;
    // Last, so that there are always some.
    library.write_all_at(UNUSED, own.name_at)
}

/// What a library shows to whoever compiles with it, without its code.
pub(crate) fn metadata(library: &Path) -> io::Result<Vec<u8>> {
    let library = File::open(library)?;
    let content = find(&library)?.content;
    let mut metadata = vec![0; (content.end - content.start) as usize];
    library.read_exact_at(&mut metadata, content.start)?;
    Ok(metadata)
}

/// Whether those who use a crate see the same in two metadata: only the hash of the crate is another one.
///
/// It is only for what is in the `.rmeta`. A library that rustc makes with `embed-metadata=no` has a stub in their
/// place, with the name and the hash of the crate, so for this any two stubs of a crate show the same.
pub(crate) fn show_the_same(one: &[u8], other: &[u8]) -> bool {
    let differs = |(one, other): (&u8, &u8)| one != other;
    let first = one.iter().zip(other).position(differs);
    let last = one.iter().zip(other).rposition(differs);
    one.len() == other.len() && first.zip(last).is_none_or(|(first, last)| last - first < HASH)
}

/// Looks for the metadata, which are near the start.
fn find(library: &File) -> io::Result<Member> {
    let metadata = Members::of(library)?.find(|it| it.as_ref().map_or(true, |it| it.name == METADATA));
    metadata.unwrap_or_else(|| Err(io::Error::other("there are no metadata in it")))
}

/// For the tests of whoever looks into libraries.
#[cfg(test)]
pub(crate) mod testing {
    /// One that shows something and has some code.
    pub fn library(shows: &str, code: &str) -> String {
        let member = |name: &str, text: &str| format!("{name:<16}{:<32}{:<10}`\n{text:<256}", 0, 256);
        format!("!<arch>\n{}{}", member("lib.rmeta", shows), member("code.o", code))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use chispa_vandal::read_damaged;

    use super::*;

    const LEAF: &str = "pub fn shown() -> u32 { hidden() }\nfn hidden() -> u32 { 1 }\n";

    /// Compiles with the real compiler, in a directory, and says what it complains about.
    fn rustc(dir: &Path, args: &str) -> String {
        let mut rustc = Command::new("rustc");
        let rustc = rustc.args(args.split_whitespace()).arg("--edition=2024").current_dir(dir).output().unwrap();
        String::from_utf8(rustc.stderr).unwrap()
    }

    #[test]
    fn what_was_compiled_for_one_version_is_linked_with_the_code_of_another() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let leaf = |folder: &str, source: &str| {
            fs::create_dir(dir.join(folder)).unwrap();
            fs::write(dir.join(folder).join("leaf.rs"), source).unwrap();
            let args =
                format!("{folder}/leaf.rs --crate-type=lib --emit=metadata,link -Cmetadata=x --out-dir={folder}");
            assert_eq!(rustc(dir, &args), "");
            dir.join(folder).join("libleaf.rlib")
        };
        // The second one has an odd size, and what follows it has to start at an even place.
        let (old, new) = (leaf("old", LEAF), leaf("new", &LEAF.replace("{ 1 }", "{ 1 + 1 }")));
        fs::write(dir.join("mid.rs"), "pub fn mid() -> u32 { leaf::shown() }").unwrap();
        fs::write(dir.join("app.rs"), "fn main() { print!(\"{}\", mid::mid()) }").unwrap();
        let mid = "mid.rs --crate-type=lib --extern=leaf=old/libleaf.rmeta -Ldependency=old";
        assert_eq!(rustc(dir, mid), "");
        let app = |folder: &str| rustc(dir, &format!("app.rs --extern=mid=libmid.rlib -Ldependency={folder}"));
        assert!(app("new").contains("leaf"), "rustc has to refuse it");

        let was = fs::read(&new).unwrap();
        assert_ne!(metadata(&new).unwrap(), metadata(&old).unwrap());
        borrow_metadata(&new, &old).unwrap();
        assert!(metadata(&new).unwrap() == metadata(&old).unwrap(), "now it shows the same");
        assert_eq!(app("new"), "");
        assert_eq!(Command::new(dir.join("app")).output().unwrap().stdout, b"2");
        // Nothing has moved, so the index of the symbols is still right.
        let is = fs::read(&new).unwrap();
        assert_eq!(is[..was.len()].iter().zip(&was).filter(|(one, other)| one != other).count(), 3);
        assert_eq!(fs::read(&old).unwrap().len() % 2, 0);
    }

    /// Both files have the hash of the crate, and only the `.rmeta` has what the crate shows. rustc compares them, so
    /// whoever gets the metadata of another version has to get its stub too.
    #[test]
    fn a_library_can_have_only_the_hash_of_what_it_shows() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        // For a stable compiler it has another name since 1.101. This one is good for all of them.
        let rustc = |args: &str| {
            let mut rustc = Command::new("rustc");
            rustc.args(args.split_whitespace()).arg("--edition=2024").env("RUSTC_BOOTSTRAP", "1").current_dir(dir);
            String::from_utf8(rustc.output().unwrap().stderr).unwrap()
        };
        let leaf = |folder: &str, source: &str| {
            fs::create_dir(dir.join(folder)).unwrap();
            fs::write(dir.join(folder).join("leaf.rs"), source).unwrap();
            let args = "--crate-type=lib --emit=metadata,link -Cmetadata=x -Zembed-metadata=no";
            assert_eq!(rustc(&format!("{folder}/leaf.rs {args} --out-dir={folder}")), "");
            let [library, shown] = ["libleaf.rlib", "libleaf.rmeta"].map(|it| dir.join(folder).join(it));
            (metadata(&library).unwrap(), fs::read(shown).unwrap(), library)
        };
        let source = format!("pub const STEP: u32 = 1;\n{LEAF}");
        let (old_stub, old_shown, old) = leaf("old", &source);
        let (new_stub, new_shown, new) = leaf("new", &source.replace("{ 1 }", "{ 1 + 1 }"));
        let (seen_stub, seen_shown, _) = leaf("seen", &source.replace("u32 = 1", "u32 = 2"));
        // Any edit changes the hash, and that is in both files.
        assert!(old_stub != new_stub && old_stub != seen_stub && old_shown != new_shown);
        assert!(old_stub.len() < old_shown.len(), "{} is all of it", old_stub.len());
        assert!(!show_the_same(&old_shown, &seen_shown), "everybody sees this one");
        assert!(show_the_same(&old_stub, &seen_stub), "and a stub does not say so");

        let app = |folder: &str| {
            fs::write(dir.join("app.rs"), "fn main() { print!(\"{}\", leaf::shown()) }").unwrap();
            let [library, shown] = ["rlib", "rmeta"].map(|it| format!("--extern=leaf={folder}/libleaf.{it}"));
            rustc(&format!("app.rs {library} {shown}"))
        };
        fs::copy(dir.join("old/libleaf.rmeta"), dir.join("new/libleaf.rmeta")).unwrap();
        assert_ne!(app("new"), "", "rustc has to refuse the library of one version with the metadata of another");
        borrow_metadata(&new, &old).unwrap();
        assert_eq!(app("new"), "");
        assert_eq!(Command::new(dir.join("app")).output().unwrap().stdout, b"2");
    }

    #[test]
    fn a_crate_can_know_where_it_is_and_not_show_it() {
        let dir = tempfile::tempdir().unwrap();
        let metadata = |source: &str, place: &str| {
            fs::write(dir.path().join("here.rs"), source).unwrap();
            let mut rustc = Command::new("rustc");
            rustc.args(["here.rs", "--crate-type=lib", "--emit=metadata,link", "-Cmetadata=x", "--edition=2024"]);
            assert!(rustc.current_dir(&dir).env("PLACE", place).status().unwrap().success());
            fs::read(dir.path().join("libhere.rmeta")).unwrap()
        };
        let show_the_same = |source: &str| {
            let [one, other] = ["one", "two"].map(|it| metadata(source, it));
            assert_ne!(one, other, "{source}");
            show_the_same(&one, &other)
        };
        assert!(show_the_same("pub fn place() -> String {\n    env!(\"PLACE\").to_owned()\n}\n"));
        assert!(!show_the_same("pub const PLACE: &str = env!(\"PLACE\");\n"));
        // Only the value is there, and not what it was calculated from.
        assert!(!show_the_same("pub static FIRST: u8 = env!(\"PLACE\").as_bytes()[0];\n"));
        let one = metadata("pub fn place() {}\n", "one");
        assert!(super::show_the_same(&one, &one));
        assert!(!super::show_the_same(&one, &one[..one.len() - 1]));
    }

    #[test]
    fn others_write_archives_too() {
        let dir = tempfile::tempdir().unwrap();
        // As on Linux: an index, short names with a bar at the end, and an odd size. Nobody fills up the last one.
        let member = |name: &str, content: &str| {
            let filler = if content.len().is_multiple_of(2) { "" } else { "\n" };
            format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n{content}{filler}", 0, 0, 0, 644, content.len())
        };
        let write = |name: &str, members: &[(&str, &str)]| {
            let members: String = members.iter().map(|(name, content)| member(name, content)).collect();
            fs::write(dir.path().join(name), format!("!<arch>\n{}", members.trim_end())).unwrap();
            dir.path().join(name)
        };
        for code in ["even", "odd"] {
            let [old, new] = ["old", "new"].map(|it| {
                write(
                    it,
                    &[("/", "index"), ("lib.rmeta/", it), ("lib.rmeta-link/", "names"), (&format!("{it}.o/"), code)],
                )
            });
            borrow_metadata(&new, &old).unwrap();
            let wanted = [
                ("/", "index"),
                ("old.rmeta/", "new"),
                ("lib.rmeta-link/", "names"),
                ("new.o/", code),
                ("lib.rmeta/", "old"),
            ];
            let wanted = fs::read_to_string(write("wanted", &wanted)).unwrap();
            assert_eq!(fs::read_to_string(&new).unwrap(), wanted, "{code}");
        }
    }

    #[test]
    fn a_damaged_library_breaks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let whole = testing::library("what it shows", "code");
        let sample = whole.clone();
        read_damaged(&[sample], move |bytes| {
            let [library, damaged] = ["library", "damaged"].map(|it| dir.path().join(it));
            fs::write(&library, &whole).unwrap();
            fs::write(&damaged, bytes).unwrap();
            let shows = metadata(&damaged).ok();
            if borrow_metadata(&library, &damaged).is_ok() {
                assert_eq!(metadata(&library).ok(), shows);
            } else {
                assert_eq!(fs::read_to_string(&library).unwrap(), whole);
            }
            let _ = borrow_metadata(&damaged, &library);
        });
    }

    #[test]
    fn what_is_not_a_library_stays_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        crate::archive::write(&[], &library).unwrap();
        for text in ["", "!<arch>\n", "something else that is long enough to have a header in it, and more than one"] {
            let other = dir.path().join("other");
            fs::write(&other, text).unwrap();
            assert!(borrow_metadata(&other, &library).is_err() && metadata(&other).is_err(), "{text}");
            assert_eq!(fs::read_to_string(&other).unwrap(), text);
        }
    }
}
