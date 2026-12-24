//! Decides which files belong in a snapshot.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use rustix::fs::FileType;

use crate::content::Oid;
use crate::conversion::{Converted, Way};
use crate::found::{Found, Known, read_all};
use crate::index::{Entry, Index, LINK, SUBMODULE};
use crate::look::look;
use crate::memory::Written;
use crate::names::Names;
use crate::needs::Says;
use crate::snapshot::{Around, Kind};
use crate::stat::Stat;
use crate::tree::Tree;
use crate::{Error, Snapshot, Worktree, complete};

/// The files that belong in a snapshot, sorted, and what is around them.
#[derive(Default)]
pub(crate) struct Files {
    found: Vec<Found>,
    around: Around,
}

/// The files on disk that count. If their contents matter, those that nobody has touched since somebody read them are
/// known already.
pub(crate) fn on_disk(of: &Worktree, names: Option<&Names>) -> Result<Files, Error> {
    let index = of.read_index(&of.index)?;
    let look = look(of.root(), &index, &of.habits)?;
    let known = |path: &[u8], stat: &Stat| names?.find(path, stat);
    // Those that say where others are, somebody has to read anyway. A submodule has no content of its own.
    let in_index = |entry: &Entry, stat: &Stat| {
        let is_read = Kind::of(stat).is_some_and(|kind| Says::of(&entry.path, kind).is_some());
        names.is_some() && entry.mode != SUBMODULE && !is_read && index.vouches(entry, stat)
    };
    let is_open = |(entry, stat): (&Entry, &Option<Stat>)| {
        stat.is_some_and(|it| in_index(entry, &it) && known(&entry.path, &it).is_none())
    };
    // Git may have changed them on the way to the index. Which ones it has to say, but only if somebody asks.
    let is_any_open = index.entries.iter().zip(&look.tracked).any(is_open);
    let converted =
        if is_any_open { of.converted(Way::IntoCommit, &of.index, &index, &look)? } else { Converted::Everything };
    let mut files = Files::default();
    for (entry, stat) in index.entries.iter().zip(&look.tracked) {
        let path = &entry.path;
        match stat {
            Some(stat) if entry.mode == SUBMODULE && stat.kind() == FileType::Directory => {}
            Some(stat) => {
                let of_index = || (in_index(entry, stat) && !converted.has(path)).then_some(entry.oid);
                let content = known(path, stat).or_else(of_index);
                let is_news = content.is_none() || converted != Converted::Nothing;
                files.found.push(Found { is_news, ..present(path, *stat, content) });
            }
            None if entry.optional => files.found.push(absent(entry)),
            None => {}
        }
    }
    files.found.extend(look.others.iter().map(|it| present(&it.path, it.stat, known(&it.path, &it.stat))));
    for (at, entry) in index.entries.iter().enumerate().filter(|(_, it)| it.mode == SUBMODULE) {
        if look.submodules.contains(&at) {
            let names = names.map(|it| it.below(&entry.path));
            files.add_below(&entry.path, on_disk(&of.submodule(&entry.path)?, names.as_ref())?);
        } else if look.tracked[at].is_some_and(|it| it.kind() == FileType::Directory) {
            files.found.push(absent(entry));
        }
    }
    files.add_around(Around { left_out: look.left_out, ignored: look.ignored, empty: look.empty });
    Ok(files.sorted())
}

/// The files of a commit, as they would be on disk here. The other index says which of them are
/// on disk already.
pub(crate) fn as_committed(
    of: &Worktree,
    names: &Names,
    commit: &Index,
    seen: &Index,
    seen_path: &Path,
) -> Result<Files, Error> {
    let index = of.read_index(&of.index)?;
    let look = look(of.root(), &index, &of.habits)?;
    let converted = of.converted(Way::OntoDisk, seen_path, &index, &look)?;
    let everywhere = |it: &Index| 0..it.entries.len();
    let mut files = Files::default();
    for entry in commit.entries.iter().filter(|it| !it.intended) {
        let path = &entry.path;
        let here = index.find(&everywhere(&index), path);
        let other = || look.others.binary_search_by(|it| it.path.cmp(path)).ok().map(|it| look.others[it].stat);
        let stat = here.map_or_else(other, |it| look.tracked[it]);
        if entry.mode == SUBMODULE {
            if here.is_some_and(|it| look.submodules.contains(&it)) {
                let submodule = of.submodule(path)?;
                let commit = submodule.commit(entry.oid)?;
                let seen = submodule.read_index(&submodule.index)?;
                let below = as_committed(&submodule, &names.below(path), &commit, &seen, &submodule.index)?;
                files.add_below(path, below);
            } else {
                files.found.push(absent(entry));
            }
            continue;
        }
        if stat.is_none() && here.is_some_and(|it| index.entries[it].optional) {
            files.found.push(absent(entry));
            continue;
        }
        // Some disks say that every file is executable, and Git was told to believe none of it.
        let of_disk = stat.filter(|_| !of.settings.trusts_modes).and_then(|it| Kind::of(&it));
        let kind = if entry.mode == LINK { Kind::Link } else { of_disk.unwrap_or(Kind::of_mode(entry.mode)) };
        // What the system says of the file on disk, if that is the one that will be committed.
        let same = seen.find(&everywhere(seen), path).map(|it| &seen.entries[it]).filter(|it| it.oid == entry.oid);
        let stat = same.and_then(|same| stat.filter(|it| seen.vouches(same, it)));
        let (kind, content) = match stat {
            _ if kind == Kind::Link || !converted.has(path) => (kind, Some(entry.oid)),
            Some(stat) => (kind, names.find(path, &stat)),
            None => (kind.unseen(), Some(entry.oid)),
        };
        files.found.push(Found { path: path.clone(), kind: Some(kind), stat, content, is_news: true });
    }
    // No commit will have them, by somebody's choice, and builds obey them just the same.
    let obeyed = look.others.iter().filter(|it| it.ignored);
    files.found.extend(obeyed.map(|it| present(&it.path, it.stat, None)));
    files.add_around(Around { left_out: look.left_out, ignored: look.ignored, empty: look.empty });
    Ok(files.sorted())
}

/// A file that is on disk. If nobody knows its content, it will be read.
fn present(path: &[u8], stat: Stat, content: Option<Oid>) -> Found {
    Found { path: path.into(), kind: None, stat: Some(stat), content, is_news: true }
}

fn absent(entry: &Entry) -> Found {
    let kind = Some(Kind::Absent);
    Found { path: entry.path.clone(), kind, stat: None, content: Some(entry.oid), is_news: false }
}

impl Files {
    /// Adds the files of a directory.
    fn add_below(&mut self, directory: &[u8], files: Self) {
        let below = |path: Vec<u8>| if path.is_empty() { directory.into() } else { [directory, b"/", &path].concat() };
        self.found.extend(files.found.into_iter().map(|it| Found { path: below(it.path), ..it }));
        let all = |paths: Vec<Vec<u8>>| paths.into_iter().map(below).collect();
        let Around { left_out, ignored, empty } = files.around;
        self.add_around(Around { left_out: all(left_out), ignored: all(ignored), empty: all(empty) });
    }

    fn add_around(&mut self, around: Around) {
        self.around.left_out.extend(around.left_out);
        self.around.ignored.extend(around.ignored);
        self.around.empty.extend(around.empty);
    }

    fn sorted(mut self) -> Self {
        self.found.sort_by(|one, other| one.path.cmp(&other.path));
        for paths in [&mut self.around.left_out, &mut self.around.ignored, &mut self.around.empty] {
            paths.sort_unstable();
        }
        self
    }

    /// What the system says of each file.
    pub fn stats(self) -> Vec<(Vec<u8>, Option<Stat>)> {
        self.found.into_iter().map(|it| (it.path, it.stat)).collect()
    }

    /// Reads what is not known yet, and makes sure that nothing else is needed. It also gives what is worth
    /// remembering.
    pub fn name(self, of: &Worktree, is_on_disk: bool) -> Result<(Snapshot, Vec<Written>), Error> {
        let Known { files, needs, news } = read_all(of, self.found)?;
        let apart = self.around.left_out.iter().chain(&self.around.ignored).map(|it| Path::new(OsStr::from_bytes(it)));
        complete::check(of.root(), &Tree::new(&files, &needs), &needs, &apart.collect::<Vec<_>>())?;
        Ok((Snapshot::new(of, of.format, files, self.around, is_on_disk), news))
    }
}
