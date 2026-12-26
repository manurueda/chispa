//! Decides which files belong in a snapshot.

use std::ffi::OsStr;
use std::mem;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use rustix::fs::FileType;

use crate::content::Oid;
use crate::conversion::{Converted, Way};
use crate::found::{Found, Known, read_all};
use crate::index::{Entry, Index, LINK, SUBMODULE};
use crate::look::{Look, look};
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
    let look = look(of.root(), &index, of)?;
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
    // Git can be told not to believe the disk about who can execute a file. Then a commit has what its index says, and
    // of a new file that nobody can. If the disk says the same of them all, it does not know, and this goes by Git too.
    let has_doubts = !of.settings.trusts_modes;
    let is_blind = has_doubts && says_the_same_of_all(&look);
    let in_git = |mode: u32| is_blind.then(|| Kind::of_mode(mode));
    let is_misjudged = |stat: &Stat, mode: u32| {
        let is_other = |it: Kind| it != Kind::Link && it != Kind::of_mode(mode);
        has_doubts && !is_blind && Kind::of(stat).is_some_and(is_other)
    };
    let mut files = Files::default();
    let mut unseen = Vec::new();
    for (entry, stat) in index.entries.iter().zip(&look.tracked) {
        let path = &entry.path;
        // Whatever is there, a commit goes on having this one. Those that are absent say so by themselves, and the
        // folder of a submodule says nothing.
        let is_same = || stat.map_or(entry.optional, |it| entry.mode != SUBMODULE && index.vouches(entry, &it));
        let is_unseen = (entry.optional || entry.assumed) && !is_same();
        if is_unseen || stat.is_some_and(|it| is_misjudged(&it, entry.mode)) {
            unseen.push(entry.clone());
        }
        match stat {
            Some(stat) if entry.mode == SUBMODULE && stat.kind() == FileType::Directory => {}
            Some(stat) => {
                let of_index = || (in_index(entry, stat) && !converted.has(path)).then_some(entry.oid);
                let content = known(path, stat).or_else(of_index);
                // When Git gets other rules, it leaves what it has converted as it is, and does not say so.
                let is_news = content != Some(entry.oid) || converted != Converted::Nothing;
                files.found.push(Found { is_news, in_git: in_git(entry.mode), ..present(path, *stat, content) });
            }
            None if entry.optional => files.found.push(absent(entry)),
            None => {}
        }
    }
    // Those that Git ignores are in no commit.
    let misjudged = look.others.iter().filter(|it| !it.ignored && is_misjudged(&it.stat, 0));
    unseen.extend(Index::of(misjudged.map(|it| &it.path[..])).entries);
    files.found.extend(look.others.iter().map(|it| Found {
        in_git: in_git(0).filter(|_| !it.ignored),
        ..present(&it.path, it.stat, known(&it.path, &it.stat))
    }));
    for (at, entry) in index.entries.iter().enumerate().filter(|(_, it)| it.mode == SUBMODULE) {
        if look.submodules.contains(&at) {
            let names = names.map(|it| it.below(&entry.path));
            files.add_below(&entry.path, on_disk(&of.submodule(&entry.path)?, names.as_ref())?);
        } else if look.tracked[at].is_some_and(|it| it.kind() == FileType::Directory) {
            files.found.push(absent(entry));
        }
    }
    let Look { left_out, ignored, empty, folders, .. } = look;
    files.add_around(Around { left_out, ignored, empty, folders, unseen });
    Ok(files.sorted())
}

/// The files of a commit, as they would be on disk here, also those that Git was told to leave out: whoever gets the
/// commit has them. The other index says which of them are on disk already.
pub(crate) fn as_committed(
    of: &Worktree,
    names: &Names,
    commit: &Index,
    seen: &Index,
    seen_path: &Path,
) -> Result<Files, Error> {
    let index = of.read_index(&of.index)?;
    let look = look(of.root(), &index, of)?;
    let changed = |way| of.converted(way, seen_path, &index, &look);
    let (stored_otherwise, converted) = (changed(Way::IntoCommit)?, changed(Way::OntoDisk)?);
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
                let commit = submodule.commit(entry.oid).map_err(|error| match error {
                    Error::Git(_) => Error::never_brought(path, &entry.oid.to_hex(submodule.format)),
                    other => other,
                })?;
                let seen = submodule.read_index(&submodule.index)?;
                let below = as_committed(&submodule, &names.below(path), &commit, &seen, &submodule.index)?;
                files.add_below(path, below);
            } else {
                files.found.push(absent(entry));
            }
            continue;
        }
        // Whatever is there by now, and whoever can execute it.
        let kind = if entry.mode == LINK { Kind::Link } else { Kind::of_mode(entry.mode) };
        let unusual = stat.filter(|_| kind != Kind::Link).and_then(|it| it.unusual());
        // What the system says of the file on disk, if that is the one that will be committed.
        let same = seen.find(&everywhere(seen), path).map(|it| &seen.entries[it]).filter(|it| it.oid == entry.oid);
        // Git may change it on the way to a commit and not on the way back. Then that is another one.
        let is_as_stored = |stat: &Stat| {
            converted.has(path) || !stored_otherwise.has(path) || names.find(path, stat) == Some(entry.oid)
        };
        let stat = same.and_then(|same| stat.filter(|it| seen.vouches(same, it) && is_as_stored(it)));
        let (kind, content) = match stat {
            _ if kind == Kind::Link || !converted.has(path) => (kind, Some(entry.oid)),
            Some(stat) => (kind, names.find(path, &stat)),
            None => (kind.unseen(), Some(entry.oid)),
        };
        let kind = Some(kind);
        files.found.push(Found { path: path.clone(), kind, in_git: None, stat, unusual, content, is_news: true });
    }
    // No commit will have them, by somebody's choice, and builds obey them just the same.
    let obeyed = look.others.iter().filter(|it| it.ignored);
    files.found.extend(obeyed.map(|it| present(&it.path, it.stat, None)));
    // Nobody builds here what is only in a commit, so nobody asks whether its folders have moved.
    let Look { left_out, ignored, empty, .. } = look;
    files.add_around(Around { left_out, ignored, empty, ..Around::default() });
    Ok(files.sorted())
}

/// Whether the disk says that somebody can execute every file, or none. Some say one of the two whatever anybody does.
fn says_the_same_of_all(look: &Look) -> bool {
    let stats = look.tracked.iter().flatten().chain(look.others.iter().map(|it| &it.stat));
    let mut kinds = stats.filter_map(Kind::of).filter(|it| *it != Kind::Link);
    let first = kinds.next();
    kinds.all(|it| Some(it) == first)
}

/// A file that is on disk. If nobody knows its content, it will be read.
fn present(path: &[u8], stat: Stat, content: Option<Oid>) -> Found {
    Found { path: path.into(), kind: None, in_git: None, stat: Some(stat), unusual: None, content, is_news: true }
}

/// What Git knows of and is not on disk.
fn absent(entry: &Entry) -> Found {
    let kind = Some(if entry.mode == SUBMODULE { Kind::Submodule } else { Kind::Absent });
    let (path, content) = (entry.path.clone(), Some(entry.oid));
    Found { path, kind, in_git: None, stat: None, unusual: None, content, is_news: false }
}

impl Files {
    /// Adds the files of a directory.
    fn add_below(&mut self, directory: &[u8], files: Self) {
        let below = |path: Vec<u8>| if path.is_empty() { directory.into() } else { [directory, b"/", &path].concat() };
        self.found.extend(files.found.into_iter().map(|it| Found { path: below(it.path), ..it }));
        let all = |paths: Vec<Vec<u8>>| paths.into_iter().map(below).collect();
        let Around { left_out, ignored, empty, folders, mut unseen } = files.around;
        let folders = folders.into_iter().map(|(path, stat)| (below(path), stat)).collect();
        unseen.iter_mut().for_each(|it| it.path = below(mem::take(&mut it.path)));
        self.add_around(Around { left_out: all(left_out), ignored: all(ignored), empty: all(empty), folders, unseen });
    }

    fn add_around(&mut self, around: Around) {
        self.around.left_out.extend(around.left_out);
        self.around.ignored.extend(around.ignored);
        self.around.empty.extend(around.empty);
        self.around.folders.extend(around.folders);
        self.around.unseen.extend(around.unseen);
    }

    fn sorted(mut self) -> Self {
        self.found.sort_by(|one, other| one.path.cmp(&other.path));
        for paths in [&mut self.around.left_out, &mut self.around.ignored, &mut self.around.empty] {
            paths.sort_unstable();
        }
        self.around.folders.sort_by(|one, other| one.0.cmp(&other.0));
        self
    }

    /// Everything that Git ignores, and other repositories. A directory stands for all that is in it.
    pub fn ignored(&self) -> &[Vec<u8>] {
        &self.around.ignored
    }

    /// The directories with nothing in them.
    pub fn empty(&self) -> &[Vec<u8>] {
        &self.around.empty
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
