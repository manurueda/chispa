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
            Kind::Submodule | Kind::Absent => return None,
        };
        Some(Wanted { path, what, mode: mode(file), source: None, seen: file.stat })
    });
    let ignored = ignored.iter().filter(|it| has_room(to, &it.path)).map(|it| Wanted {
        path: &it.path,
        what: What::Ignored(it.stat),
        mode: it.stat.permissions(),
        source: Some(&it.source),
        seen: Some(it.stat),
    });
    let mut wanted: Vec<_> = counted.chain(ignored).collect();
    // One that counts though Git ignores it is in both, and the first one stays.
    wanted.sort_by(|one, other| one.path.cmp(other.path));
    wanted.dedup_by(|one, other| one.path == other.path);
    wanted
}

/// The file with this path, or all that are below it. Without a path, all of them.
pub(crate) fn under<'a>(wanted: &[Wanted<'a>], path: &[u8]) -> impl Iterator<Item = &'a [u8]> {
    let start = if path.is_empty() { Vec::new() } else { [path, b"/"].concat() };
    let exact = wanted.binary_search_by(|it| it.path.cmp(path)).ok().map(|at| wanted[at].path);
    let below = wanted[wanted.partition_point(|it| it.path < &start[..])..].iter().map(|it| it.path);
    exact.into_iter().chain(below.take_while(move |it| it.starts_with(&start)))
}

/// Whether something that is around a snapshot can be there too. A commit may have a file where there is a directory
/// now, or the other way round, and what counts goes first.
pub(crate) fn has_room(to: &Snapshot, path: &[u8]) -> bool {
    // Those that are not there on purpose are in nobody's way.
    let is_there = |(_, file): &(Vec<u8>, File)| file.kind.is_there();
    let has =
        |path: &[u8]| to.files.binary_search_by(|(it, _)| it[..].cmp(path)).is_ok_and(|at| is_there(&to.files[at]));
    let has_above = || path.iter().enumerate().any(|(at, it)| *it == b'/' && has(&path[..at]));
    let has_below = || {
        let below = [path, b"/"].concat();
        let next = to.files.partition_point(|(it, _)| *it < below);
        to.files[next..].iter().take_while(|(it, _)| it.starts_with(&below)).any(is_there)
    };
    to.is_on_disk || !(has(path) || has_above() || has_below())
}

/// The permissions of a file of a snapshot. Git only knows whether it can be executed.
fn mode(file: &File) -> u32 {
    // If they were unusual when somebody asked the system and are not now, any that Git gives will do.
    let usual = || file.stat.filter(|it| it.unusual().is_none()).map_or(0o644, |it| it.permissions());
    let mode = file.unusual.unwrap_or_else(usual);
    match file.kind {
        Kind::Executable | Kind::UnseenExecutable if mode & 0o100 == 0 => mode | 0o111,
        Kind::File | Kind::Unseen => mode & !0o111,
        _ => mode,
    }
}
