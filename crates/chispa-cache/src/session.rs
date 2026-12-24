//! What rustc leaves for the next time that it compiles a crate, which it calls a session.
//!
//! ```text
//! leaf-1oc7il5v95uru/                                a crate and what it is told, by the names that rustc gives them
//!   s-hpd4db4tic-0zvam3i-1chdlhas9rgyy982f7qrhh8t5/  a finished session: when it was, something random, what came out
//!     dep-graph.bin                                  `RSIC`, the version of rustc, the name of its options, the rest
//!     query-cache.bin, 1bfg5oe09apbr0mgw7o374bg1.o   and more files, but no folders
//!   s-hpd4db4tic-0zvam3i.lock                        whoever uses it has this one locked
//! ```
//!
//! rustc starts from the newest one, if it comes from the same version and the same options. This is how it is from
//! 1.88 to 1.100. In one where it is not, nobody finds a session here, and every crate starts from nothing in a new
//! worktree.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use memchr::memmem;

use crate::filenames::Fingerprint;

/// The first version of Rust whose sessions start like this. Until some moment of 1.87 the name of the options was a
/// number that took more or less room, and nothing in the file says so.
pub(crate) const OLDEST: u32 = 88;

const GRAPH: &str = "dep-graph.bin";

/// How that file starts. The zeros are the number of its format.
const MAGIC: [u8; 6] = *b"RSIC\0\0";

/// How a session starts, which decides who can use it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Start {
    /// The version of rustc.
    compiler: Vec<u8>,
    /// The name of its options.
    options: [u8; 8],
}

impl Start {
    /// Reads it. It is an error if it is not as we know it.
    pub fn read(session: &Path) -> io::Result<Self> {
        let file = File::open(session.join(GRAPH))?;
        let mut start = [0; MAGIC.len() + 1];
        file.read_exact_at(&mut start, 0)?;
        let Some(&[length]) = start.strip_prefix(&MAGIC) else { return Err(unknown()) };
        let mut rest = vec![0; usize::from(length) + 8];
        file.read_exact_at(&mut rest, start.len() as u64)?;
        let (compiler, options) = rest.split_last_chunk().ok_or_else(unknown)?;
        Ok(Self { compiler: compiler.into(), options: *options })
    }

    /// Makes a session of the same version one for these options.
    pub fn rename(&self, session: &Path) -> io::Result<()> {
        if Self::read(session)?.compiler != self.compiler {
            return Err(unknown());
        }
        let at = MAGIC.len() + 1 + self.compiler.len();
        File::options().write(true).open(session.join(GRAPH))?.write_all_at(&self.options, at as u64)
    }
}

fn unknown() -> io::Error {
    io::Error::other("this is not a session as we know it")
}

/// The one that rustc would start from, in the folder of a crate.
pub(crate) fn newest(folder: &Path) -> Option<PathBuf> {
    let sessions = fs::read_dir(folder).ok()?.filter_map(|it| {
        let path = it.ok()?.path();
        Some((time(path.file_name()?.to_str()?)?, path))
    });
    sessions.max().map(|(_, path)| path)
}

/// Whether there is one of any crate whose folder has a name that starts like this.
pub(crate) fn is_there(folder: &Path, start: &str) -> bool {
    let mut crates = fs::read_dir(folder).into_iter().flatten().flatten();
    crates.any(|it| it.file_name().to_string_lossy().starts_with(start) && newest(&it.path()).is_some())
}

/// When a session was, by its name. Nothing if it is not finished, or if it is something else.
fn time(name: &str) -> Option<u64> {
    let mut parts = name.split('-');
    let [Some("s"), Some(time), Some(_), Some(end), None] = std::array::from_fn(|_| parts.next()) else { return None };
    u64::from_str_radix(time, 36).ok().filter(|_| end != "working")
}

/// Has rustc remember another number in the place of one. It is an error if that one is not there, or more than once.
pub(crate) fn replace(session: &Path, old: Fingerprint, new: Fingerprint) -> io::Result<()> {
    let graph = session.join(GRAPH);
    let bytes = fs::read(&graph)?;
    let mut places = memmem::find_iter(&bytes, &old.0);
    let (Some(place), None) = (places.next(), places.next()) else { return Err(unknown()) };
    File::options().write(true).open(graph)?.write_all_at(&new.0, place as u64)
}

/// Puts a session under its name in the folder of a crate, where rustc looks for them.
pub(crate) fn publish(session: &Path, folder: &Path, name: &str) -> io::Result<()> {
    let (lock, _) = name.rsplit_once('-').ok_or_else(unknown)?;
    File::create(folder.join(format!("{lock}.lock")))?;
    fs::rename(session, folder.join(name))
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;

    const NAME: &str = "s-hpd4db4tic-0zvam3i-1chdlhas9rgyy982f7qrhh8t5";

    /// The start of a graph, and something behind it.
    fn graph(compiler: &str, options: &[u8; 8]) -> Vec<u8> {
        [&MAGIC, &[compiler.len() as u8][..], compiler.as_bytes(), options, b"the rest"].concat()
    }

    fn session(folder: &Path, name: &str, graph: &[u8]) -> PathBuf {
        let session = folder.join(name);
        fs::create_dir_all(&session).unwrap();
        fs::write(session.join(GRAPH), graph).unwrap();
        session
    }

    #[test]
    fn rustc_remembers_a_crate_if_it_has_finished_a_session() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_there(&dir.path().join("nowhere"), "leaf-"));
        fs::create_dir_all(dir.path().join("leaf-1x/s-hpd4db4tic-0zvam3i-working")).unwrap();
        assert!(!is_there(dir.path(), "leaf-"));
        fs::create_dir_all(dir.path().join("leaf-2y").join(NAME)).unwrap();
        assert!(is_there(dir.path(), "leaf-") && !is_there(dir.path(), "mid-"));
    }

    #[test]
    fn a_session_can_be_for_other_options_but_not_for_another_compiler() {
        let dir = tempfile::tempdir().unwrap();
        let [ours, theirs, older] =
            [("a", "1.100.1", b"our name"), ("b", "1.100.1", b"another!"), ("c", "1.99.0", b"another!")]
                .map(|(name, compiler, options)| session(dir.path(), name, &graph(compiler, options)));
        let start = Start::read(&ours).unwrap();
        start.rename(&theirs).unwrap();
        assert_eq!(fs::read(theirs.join(GRAPH)).unwrap(), graph("1.100.1", b"our name"));
        assert!(start.rename(&older).is_err());
        assert_eq!(fs::read(older.join(GRAPH)).unwrap(), graph("1.99.0", b"another!"));
    }

    #[test]
    fn a_number_is_only_replaced_if_there_is_no_doubt_which_one() {
        let dir = tempfile::tempdir().unwrap();
        let [old, new] = [1, 2].map(|it| Fingerprint([it; 16]));
        let graph = |numbers: &[Fingerprint]| {
            let numbers: Vec<_> = numbers.iter().flat_map(|it| [&it.0[..], b"between"].concat()).collect();
            [graph("1.100.1", b"our name"), numbers].concat()
        };
        for (at, (before, after)) in [
            (
                vec![Fingerprint([3; 16]), old, Fingerprint([4; 16])],
                Some(vec![Fingerprint([3; 16]), new, Fingerprint([4; 16])]),
            ),
            (vec![old, new, old], None),
            (vec![new], None),
        ]
        .into_iter()
        .enumerate()
        {
            let session = session(dir.path(), &at.to_string(), &graph(&before));
            assert_eq!(replace(&session, old, new).is_ok(), after.is_some());
            assert_eq!(fs::read(session.join(GRAPH)).unwrap(), graph(&after.unwrap_or(before)));
        }
    }

    #[test]
    fn what_we_do_not_know_is_not_a_session() {
        let dir = tempfile::tempdir().unwrap();
        let whole = graph("1.100.1", b"our name");
        let cut = &whole[..whole.len() - "the rest".len() - 1];
        let formats = [b"RSIC\x01\0\x07", b"RSID\0\0\x07"].map(|start| [start, &whole[7..]].concat());
        for wrong in [&formats[0][..], &formats[1], cut, b""] {
            assert!(Start::read(&session(dir.path(), NAME, wrong)).is_err());
        }
        assert!(Start::read(&dir.path().join("none")).is_err());
    }

    #[test]
    fn a_damaged_session_breaks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        read_damaged(&[graph("1.100.1", b"our name")], move |bytes| {
            let session = session(dir.path(), NAME, bytes);
            let Ok(start) = Start::read(&session) else { return };
            start.rename(&session).unwrap();
            assert_eq!(fs::read(session.join(GRAPH)).unwrap(), bytes);
        });
    }

    #[test]
    fn the_newest_finished_one_counts() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(newest(&dir.path().join("none")), None);
        for name in ["s-zzzzzzzzzz-0zvam3i-working", "s-zzzzzzzzzz-0zvam3i.lock", "coming", "s-", "s-_-a-b"] {
            session(dir.path(), name, b"");
            assert_eq!(newest(dir.path()), None, "{name}");
        }
        // The time is a number, and a longer one is later.
        for name in ["s-zzz-0zvam3i-a", NAME, "s-hpd4db4tib-0zvam3i-b"] {
            session(dir.path(), name, b"");
        }
        assert_eq!(newest(dir.path()), Some(dir.path().join(NAME)));
    }

    #[test]
    fn rustc_finds_what_is_published() {
        let dir = tempfile::tempdir().unwrap();
        let coming = session(dir.path(), "coming", b"a graph");
        publish(&coming, dir.path(), NAME).unwrap();
        assert_eq!(fs::read(newest(dir.path()).unwrap().join(GRAPH)).unwrap(), b"a graph");
        assert!(dir.path().join("s-hpd4db4tic-0zvam3i.lock").exists() && !coming.exists());
    }
}
