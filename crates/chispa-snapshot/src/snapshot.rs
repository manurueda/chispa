//! One exact version of the source.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rustix::fs::{CWD, FileType};

use crate::content::{Format, Oid};
use crate::files;
use crate::index::{Entry, LINK, SUBMODULE};
use crate::stat::{Stat, moment, settle};
use crate::{Error, Id, LeftOut, Worktree, ignored};

/// One exact version of the source.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub(crate) worktree: Worktree,
    /// Sorted by path.
    pub(crate) files: Vec<(Vec<u8>, File)>,
    id: Id,
    /// What Git ignores in the worktree, and other repositories. A directory stands for all that is in it.
    pub(crate) ignored: Vec<Vec<u8>>,
    /// Directories of the worktree with nothing in them. Git does not know of them, but a program may.
    pub(crate) empty: Vec<Vec<u8>>,
    /// The directories where a file would count, as they were before anybody looked into them.
    folders: Vec<(Vec<u8>, Stat)>,
    pub(crate) is_on_disk: bool,
    /// Git was told not to look at some of the files, and they are not as it has them.
    hides_edits: bool,
}

/// What is around the files of a snapshot and does not change its name.
#[derive(Debug, Default)]
pub(crate) struct Around {
    pub left_out: Vec<Vec<u8>>,
    pub ignored: Vec<Vec<u8>>,
    pub empty: Vec<Vec<u8>>,
    pub folders: Vec<(Vec<u8>, Stat)>,
    /// What Git has, where it was told not to look and nobody knows yet whether that is what there is.
    pub unseen: Vec<Entry>,
}

/// A file of a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct File {
    pub kind: Kind,
    pub content: Oid,
    /// What the system said of it, if this is what was on disk.
    pub stat: Option<Stat>,
    /// The [permissions](Stat::unusual) that the file at this path had, whatever it said. They are in no commit, so
    /// there too they are those of the disk.
    pub unusual: Option<u32>,
}

impl File {
    /// Whether Git has the same.
    fn is_as_in(&self, entry: &Entry) -> bool {
        let kind = match entry.mode {
            LINK => Kind::Link,
            SUBMODULE => Kind::Submodule,
            mode => Kind::of_mode(mode),
        };
        (self.kind, self.content) == (kind, entry.oid)
    }
}

/// What there is at a path. Its number is in the name of a snapshot, so a new one goes last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Executable,
    Link,
    /// A submodule that was never checked out. Whoever gets a commit has no more of it than that, unless they ask.
    Submodule,
    /// What Git would write there, we have not seen. The content is what Git has stored.
    Unseen,
    /// The same, for a file that can be executed.
    UnseenExecutable,
    /// Nothing, because Git was told to leave the file out, as in a sparse worktree. Whoever gets a commit has it.
    Absent,
}

impl Kind {
    pub fn of(stat: &Stat) -> Option<Self> {
        match stat.kind() {
            FileType::RegularFile => Some(Self::of_mode(stat.mode)),
            FileType::Symlink => Some(Self::Link),
            _ => None,
        }
    }

    /// The kind of a file that is not a link.
    pub fn of_mode(mode: u32) -> Self {
        if mode & 0o100 != 0 { Self::Executable } else { Self::File }
    }

    /// Whether there is a file.
    pub fn is_there(self) -> bool {
        !matches!(self, Self::Submodule | Self::Absent)
    }

    /// The same kind, when only Git has the content.
    pub fn unseen(self) -> Self {
        match self {
            Self::File => Self::Unseen,
            Self::Executable => Self::UnseenExecutable,
            other => other,
        }
    }
}

impl Snapshot {
    pub(crate) fn new(
        worktree: &Worktree,
        format: Format,
        files: Vec<(Vec<u8>, File)>,
        around: Around,
        is_on_disk: bool,
    ) -> Self {
        let id = name(format, &files);
        let Around { ignored, empty, folders, unseen, .. } = around;
        let is_here = |it: &Entry| {
            files.binary_search_by(|(path, _)| path.cmp(&it.path)).is_ok_and(|at| files[at].1.is_as_in(it))
        };
        let hides_edits = !unseen.iter().all(is_here);
        Self { worktree: worktree.clone(), files, id, ignored, empty, folders, is_on_disk, hides_edits }
    }

    /// Its name. Only the path, the kind, the executable bit and the bytes of each file count.
    pub fn id(&self) -> Id {
        self.id
    }

    /// The files that are not as they were when this was taken, new and deleted ones included. It
    /// looks at sizes, times and inodes, so a file that changed and changed back is still here: an
    /// engine may have read it in between. One that was not there, came and went again leaves nothing to look at: only
    /// [`folders_moved_since`](Self::folders_moved_since) notices.
    pub fn changed_since(&self) -> Result<Vec<PathBuf>, Error> {
        if !self.is_on_disk {
            return Ok(self.difference(&self.worktree.snapshot()?));
        }
        Ok(self.changed(&files::on_disk(&self.worktree, None)?.stats()))
    }

    /// What [`Self::changed_since`] says, and [how everything is by now](Self::look_at_left_out) around the files. Both
    /// with one look, because in a large worktree there are many files to ask the system about.
    pub fn look_again(&self) -> Result<(Vec<PathBuf>, LeftOut), Error> {
        if !self.is_on_disk {
            let now = self.worktree.snapshot()?;
            return Ok((self.difference(&now), now.look_at_left_out()?));
        }
        let now = files::on_disk(&self.worktree, None)?;
        let left_out = LeftOut::look(&self.worktree, now.ignored(), now.empty(), ignored::MOST)?;
        let now = now.stats();
        let files = now.iter().filter_map(|(path, stat)| Some((&**path, (*stat)?.unusual()?)));
        Ok((self.changed(&now), left_out.with_permissions(files)))
    }

    /// The same files with what there is around them by now: what Git ignores, the folders with nothing in them, and
    /// who may do what with these files on disk. None of that changes their name, so whoever copies them long after
    /// this was taken has to look again, and then the copy has exactly what
    /// [`look_at_left_out`](Self::look_at_left_out) says of this one.
    pub fn with_what_is_around(&self) -> Result<Self, Error> {
        let now = files::on_disk(&self.worktree, None)?;
        let mut this = Self { ignored: now.ignored().to_vec(), empty: now.empty().to_vec(), ..self.clone() };
        let now = now.stats();
        // If these are no longer the files on disk, something else may be in the place of one of them.
        this.is_on_disk = self.is_on_disk && self.changed(&now).is_empty();
        for (path, file) in &mut this.files {
            let there = now.binary_search_by(|it| it.0.cmp(path)).ok().and_then(|at| now[at].1);
            let has_permissions = file.kind.is_there() && file.kind != Kind::Link;
            file.unusual = there.filter(|_| has_permissions).and_then(|it| it.unusual());
        }
        Ok(this)
    }

    /// Those that are not as they were, by what the system says of them.
    fn changed(&self, now: &[(Vec<u8>, Option<Stat>)]) -> Vec<PathBuf> {
        unlike(&self.files, now, |then, now| then.stat == *now)
    }

    /// The folders where something has come, gone or got another name since this was taken, and `.` is the top. What
    /// came and went may have been a file that an engine has read. It may also have been of no interest, such as what a
    /// test makes for itself, and nobody can tell. Where Cargo builds does not count, and a commit has no folders.
    pub fn folders_moved_since(&self) -> Result<Vec<PathBuf>, Error> {
        let root = self.worktree.root();
        let mut moved = Vec::new();
        for (folder, then) in &self.folders {
            let name = if folder.is_empty() { PathBuf::from(".") } else { path(folder.clone()) };
            let whole = root.join(&name);
            let now =
                Stat::at(CWD, whole.as_os_str().as_bytes()).map_err(io::Error::from).map_err(Error::io(&whole))?;
            if now != Some(*then) {
                moved.push(name);
            }
        }
        Ok(moved)
    }

    /// Waits until whatever happens in the folders gives them another time.
    pub(crate) fn settle_folders(&self) {
        settle(self.folders.iter().map(|it| it.1));
    }

    /// The files that changed after a moment, as far as their times say. One that was moved here counts,
    /// though it keeps its old time, and so does one that is not on disk as it is here. Deleted files
    /// have no time.
    pub fn changed_after(&self, moment: SystemTime) -> Vec<PathBuf> {
        let since = moment.duration_since(UNIX_EPOCH).map_or((0, 0), |it| (it.as_secs() as i64, it.subsec_nanos()));
        let is_later = |file: &File| file.stat.is_none_or(|it| it.modified.max(it.changed) > since);
        let later = self.files.iter().filter(|(_, file)| file.kind.is_there() && is_later(file));
        later.map(|(it, _)| path(it.clone())).collect()
    }

    /// When somebody did something to each file for the last time, and to each folder where a file would count, as far
    /// as the system says. No program can change that. So one that was edited, and says again what it said, has another
    /// moment.
    pub fn touched(&self) -> impl Iterator<Item = (&Path, SystemTime)> {
        let files = self.files.iter().filter_map(|(path, file)| Some((path, file.stat?)));
        let all = files.chain(self.folders.iter().map(|(path, stat)| (path, *stat)));
        all.map(|(path, stat)| (Path::new(OsStr::from_bytes(path)), moment(stat.changed)))
    }

    /// The files that may be older than they are here. `mv` and `rsync` leave them so, also when somebody moves a whole
    /// directory, and what is behind a link can be from any time. Whoever goes by dates, as Cargo does, may not see
    /// that they are others.
    pub fn older(&self) -> impl Iterator<Item = PathBuf> {
        let mut known = HashMap::new();
        let is_older = move |(path, file): &&(Vec<u8>, File)| {
            file.kind == Kind::Link || came_later(self.worktree.root(), path, file.stat, &mut known)
        };
        self.files.iter().filter(is_older).map(|it| path(it.0.clone()))
    }

    /// The same for what Git ignores. It is not a part of the source, but a build can read it: a `.env`, data that
    /// somebody has downloaded, what a script has made.
    pub fn older_ignored(&self) -> Result<Vec<PathBuf>, Error> {
        let (root, mut known) = (self.worktree.root(), HashMap::new());
        let around = ignored::ignored(&self.worktree, &self.ignored, ignored::MOST)?;
        let large = around.too_large.iter().filter_map(|it| it.whole.as_ref());
        let files = around.files.iter().chain(large.flat_map(|it| &it.files));
        let is_link = |it: &Stat| it.kind() == FileType::Symlink;
        let older = files.filter(|it| is_link(&it.stat) || came_later(root, &it.path, Some(it.stat), &mut known));
        // Of these we have only seen what is behind.
        let links = self.ignored.iter().filter(|it| root.join(OsStr::from_bytes(it)).is_symlink());
        let all = older.map(|it| &it.path).chain(links).filter(|it| !ignored::is_noise(it));
        Ok(all.map(|it| path(it.clone())).collect())
    }

    /// The directories with a manifest of Cargo.
    pub fn packages(&self) -> impl Iterator<Item = PathBuf> {
        let files = self.names().map(|it| it.0);
        files.filter(|it| it.ends_with("Cargo.toml")).filter_map(|it| it.parent()).map(Path::to_owned)
    }

    /// The names of the files in order, whether each one is a link, and a hash of what it says. Those that are
    /// [absent](Self::absent) are not here: when one comes, what somebody has built without it is not of this source.
    pub fn names(&self) -> impl Iterator<Item = (&Path, bool, &[u8])> {
        let files = self.files.iter().filter(|(_, file)| file.kind != Kind::Absent);
        files.map(|(path, file)| (Path::new(OsStr::from_bytes(path)), file.kind == Kind::Link, &file.content.0[..]))
    }

    /// The files that are not the same in both.
    pub fn difference(&self, other: &Self) -> Vec<PathBuf> {
        unlike(&self.files, &other.files, |one, other| (one.kind, one.content) == (other.kind, other.content))
    }

    /// How everything is that Git ignores around these files, except caches. It is not part of their name, and builds
    /// and tests may read it all the same: a `.env`, data that somebody has downloaded, what a script has made, or
    /// another repository inside of this one. Whoever repeats an answer should see whether this is as it was. The
    /// folders with nothing in them are here too, because Git does not know of any, and for Cargo one can be a crate
    /// without a manifest. And so are the permissions of these files, if they are not those that Git gives.
    pub fn look_at_left_out(&self) -> Result<LeftOut, Error> {
        self.look_at_left_out_up_to(ignored::MOST)
    }

    pub(crate) fn look_at_left_out_up_to(&self, most: ignored::Size) -> Result<LeftOut, Error> {
        let files = self.files.iter().filter_map(|(path, file)| Some((&**path, file.unusual?)));
        LeftOut::look(&self.worktree, &self.ignored, &self.empty, most).map(|it| it.with_permissions(files))
    }

    /// Whether a commit has files that are not here as it has them, because Git was told not to look at them.
    pub fn lacks_files(&self) -> bool {
        self.hides_edits || self.absent().next().is_some()
    }

    /// The files that are not on disk because Git was told to leave them out, as in a sparse worktree. Nobody who
    /// builds there sees them, and a commit has them all the same. So [what is staged](Worktree::staged) lacks none.
    pub fn absent(&self) -> impl Iterator<Item = &Path> {
        let absent = self.files.iter().filter(|(_, file)| file.kind == Kind::Absent);
        absent.map(|(it, _)| Path::new(OsStr::from_bytes(it)))
    }

    #[cfg(test)]
    pub(crate) fn content(&self, path: &str) -> Option<Oid> {
        self.files.iter().find(|(it, _)| it == path.as_bytes()).map(|(_, file)| file.content)
    }
}

fn name(format: Format, files: &[(Vec<u8>, File)]) -> Id {
    let mut text = vec![format.len() as u8];
    for (path, file) in files {
        text.push(file.kind as u8);
        text.extend_from_slice(&file.content.0);
        text.extend_from_slice(path);
        // No path has a zero in it, so no two lists of files read the same.
        text.push(0);
    }
    blake3::Hasher::new_derive_key("chispa-snapshot: the files of a worktree, version 1")
        .update(&text)
        .finalize()
        .into()
}

/// The paths that are not the same in two lists, both sorted by path.
fn unlike<A, B>(one: &[(Vec<u8>, A)], other: &[(Vec<u8>, B)], same: impl Fn(&A, &B) -> bool) -> Vec<PathBuf> {
    let (mut one, mut other) = (one.iter().peekable(), other.iter().peekable());
    let mut unlike = Vec::new();
    loop {
        let order = match (one.peek(), other.peek()) {
            (Some(a), Some(b)) => a.0.cmp(&b.0),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => return unlike,
        };
        let a = if order.is_le() { one.next() } else { None };
        let b = if order.is_ge() { other.next() } else { None };
        match (a, b) {
            (Some(a), Some(b)) if same(&a.1, &b.1) => {}
            (Some((it, _)), _) | (_, Some((it, _))) => unlike.push(path(it.clone())),
            (None, None) => {}
        }
    }
}

/// Whether a file came to its place in the worktree with this root after somebody had written it, by itself or with its
/// directory.
fn came_later(root: &Path, path: &[u8], stat: Option<Stat>, known: &mut HashMap<PathBuf, bool>) -> bool {
    let directory = Path::new(OsStr::from_bytes(path)).parent();
    stat.is_some_and(|it| it.came_later()) || directory.is_some_and(|it| has_moved(root, it, known))
}

/// Whether somebody has moved a directory of the worktree with this root, or one above it. One that is a link can lead
/// to something from any time, whatever its own dates say. On a Mac they always say that it came later: the system
/// writes down who has made it, just after it is there.
fn has_moved(root: &Path, directory: &Path, known: &mut HashMap<PathBuf, bool>) -> bool {
    // The root is not a part of the source.
    let Some(above) = directory.parent() else { return false };
    if let Some(known) = known.get(directory) {
        return *known;
    }
    let own = Stat::at(CWD, root.join(directory).as_os_str().as_bytes()).ok().flatten();
    let has = own.is_some_and(|it| it.kind() == FileType::Symlink || it.came_later()) || has_moved(root, above, known);
    known.insert(directory.into(), has);
    has
}

pub(crate) fn path(bytes: Vec<u8>) -> PathBuf {
    OsString::from_vec(bytes).into()
}
