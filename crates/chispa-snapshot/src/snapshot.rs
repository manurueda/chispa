//! One exact version of the source.

use std::cmp::Ordering;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use rustix::fs::FileType;

use crate::content::{Format, Oid};
use crate::stat::Stat;
use crate::{Error, Id, LeftOut, Worktree, files, ignored};

/// One exact version of the source.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub(crate) worktree: Worktree,
    /// Sorted by path.
    pub(crate) files: Vec<(Vec<u8>, File)>,
    id: Id,
    left_out: Vec<PathBuf>,
    /// What Git ignores in the worktree. A directory stands for all that is in it.
    pub(crate) ignored: Vec<Vec<u8>>,
    /// Directories of the worktree with nothing in them. Git does not know of them, but a program may.
    pub(crate) empty: Vec<Vec<u8>>,
    is_on_disk: bool,
}

/// What is around the files of a snapshot and does not change its name.
#[derive(Debug, Default)]
pub(crate) struct Around {
    pub left_out: Vec<Vec<u8>>,
    pub ignored: Vec<Vec<u8>>,
    pub empty: Vec<Vec<u8>>,
}

/// A file of a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct File {
    pub kind: Kind,
    pub content: Oid,
    /// What the system said of it, if this is what was on disk.
    pub stat: Option<Stat>,
}

/// What there is at a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Executable,
    Link,
    /// Nothing, on purpose: the worktree is sparse, or a submodule was never checked out.
    Absent,
    /// What Git would write there, we have not seen. The content is what Git has stored.
    Unseen,
    /// The same, for a file that can be executed.
    UnseenExecutable,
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
        let Around { left_out, ignored, empty } = around;
        let left_out = left_out.into_iter().map(path).collect();
        Self { worktree: worktree.clone(), files, id, left_out, ignored, empty, is_on_disk }
    }

    /// Its name. Only the path, the kind, the executable bit and the bytes of each file count.
    pub fn id(&self) -> Id {
        self.id
    }

    /// The files that are not as they were when this was taken, new and deleted ones included. It
    /// looks at sizes, times and inodes, so a file that changed and changed back is still here: an
    /// engine may have read it in between.
    pub fn changed_since(&self) -> Result<Vec<PathBuf>, Error> {
        if !self.is_on_disk {
            return Ok(self.difference(&self.worktree.snapshot()?));
        }
        let now = files::on_disk(&self.worktree, None)?.stats();
        Ok(unlike(&self.files, &now, |then, now| then.stat == *now))
    }

    /// The files that changed after a moment, as far as their times say. One that was moved here counts,
    /// though it keeps its old time, and so does one that is not on disk as it is here. Deleted files
    /// have no time.
    pub fn changed_after(&self, moment: SystemTime) -> Vec<PathBuf> {
        let since = moment.duration_since(UNIX_EPOCH).map_or((0, 0), |it| (it.as_secs() as i64, it.subsec_nanos()));
        let is_later = |file: &File| file.stat.is_none_or(|it| it.modified.max(it.changed) > since);
        let later = self.files.iter().filter(|(_, file)| file.kind != Kind::Absent && is_later(file));
        later.map(|(it, _)| path(it.clone())).collect()
    }

    /// The files that are not the same in both.
    pub fn difference(&self, other: &Self) -> Vec<PathBuf> {
        unlike(&self.files, &other.files, |one, other| (one.kind, one.content) == (other.kind, other.content))
    }

    /// What is not part of the name, though builds and tests often read it: ignored files such as
    /// `.env`, other repositories inside this one, and caches. Whoever shows a verdict should
    /// mention them.
    pub fn left_out(&self) -> &[PathBuf] {
        &self.left_out
    }

    /// How everything is that Git ignores around these files, except caches. It is not part of their name, and builds
    /// and tests may read it all the same: a `.env`, data that somebody has downloaded, what a script has made. Whoever
    /// repeats an answer should see whether this is as it was. The folders with nothing in them are here too, because
    /// Git does not know of any, and for Cargo one can be a crate without a manifest.
    pub fn look_at_left_out(&self) -> Result<LeftOut, Error> {
        let mut around = ignored::ignored(self, ignored::MOST)?;
        around.empty.extend(self.empty.iter().cloned());
        Ok(LeftOut::read(self.worktree.root(), &around))
    }

    /// Files of the repository that are not on disk, because the worktree is sparse or a submodule
    /// was never checked out. A commit contains them, and no engine has seen them.
    pub fn absent(&self) -> Vec<PathBuf> {
        let absent = self.files.iter().filter(|(_, file)| file.kind == Kind::Absent);
        absent.map(|(it, _)| path(it.clone())).collect()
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

pub(crate) fn path(bytes: Vec<u8>) -> PathBuf {
    OsString::from_vec(bytes).into()
}
