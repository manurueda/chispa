//! What a copy has to have.

use crate::Snapshot;
use crate::ignored::Ignored;
use crate::memory::What;
use crate::snapshot::{File, Kind};
use crate::stat::Stat;

/// A file that a copy has to have.
pub(crate) struct Wanted<'a> {
    pub path: &'a [u8],
    pub what: What,
    pub mode: u32,
    /// Where a file that Git ignores comes from. The others come from their place in the worktree, or from Git.
    pub source: Option<&'a [u8]>,
    /// What the system said of the original.
    pub seen: Option<Stat>,
}

/// The files of a snapshot and those that Git ignores around it, sorted by path.
pub(crate) fn wanted<'a>(to: &'a Snapshot, ignored: &'a [Ignored]) -> Vec<Wanted<'a>> {
    let counted = to.files.iter().filter_map(|(path, file)| {
        let what = match file.kind {
            Kind::File | Kind::Executable => What::Content(file.content),
            Kind::Link => What::Link(file.content),
            Kind::Unseen | Kind::UnseenExecutable => What::Converted(file.content),
            Kind::Absent => return None,
        };
        Some(Wanted { path, what, mode: mode(file), source: None, seen: file.stat })
    });
    let ignored = ignored.iter().map(|it| Wanted {
        path: &it.path,
        what: What::Ignored(it.stat),
        mode: it.stat.mode & 0o777,
        source: Some(&it.source),
        seen: Some(it.stat),
    });
    let mut wanted: Vec<_> = counted.chain(ignored).collect();
    // One that counts though Git ignores it is in both, and the first one stays.
    wanted.sort_by(|one, other| one.path.cmp(other.path));
    wanted.dedup_by(|one, other| one.path == other.path);
    wanted
}

/// The permissions of a file of a snapshot. Git only knows whether it can be executed.
fn mode(file: &File) -> u32 {
    let mode = file.stat.map_or(0o644, |it| it.mode & 0o777);
    match file.kind {
        Kind::Executable | Kind::UnseenExecutable if mode & 0o100 == 0 => mode | 0o111,
        Kind::File | Kind::Unseen => mode & !0o111,
        _ => mode,
    }
}
