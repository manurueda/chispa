//! How the files look that Git ignores, and what is behind the links among them.
//!
//! Somebody has the data once on the disk, and a link to it in each worktree. When the data changes, the link stays as
//! it was. So what is behind a link counts too, if nobody looks there in another way. One that stays in the worktree
//! says everything with where it leads: that has a place of its own, where somebody looks or, on purpose, does not.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::{fs, mem};

use rustix::fs::{CWD, FileType};

use crate::error::{is_ours, there_or_far};
use crate::ignored::{Ignored, Task, is_noise, walk};
use crate::look::is_repository;
use crate::paths::inside;
use crate::{Error, Worktree, pool};

/// How a file is, without reading it.
pub(crate) struct Looks {
    pub text: String,
    /// Who may do what with it.
    pub mode: u32,
    /// How much there is to read. A link that stays in the worktree has nothing of its own.
    pub bytes: Option<u64>,
    /// The folder that it leads to, if nobody looks there in another way.
    pub folder: Option<PathBuf>,
}

impl Looks {
    fn only(path: &Path) -> Self {
        Self { text: path.as_os_str().as_bytes().escape_ascii().to_string(), mode: 0, bytes: None, folder: None }
    }
}

/// What is in some folders, by the paths that they have in the worktree, and how it looks.
#[derive(Default)]
pub(crate) struct Below {
    pub all: Vec<(Vec<u8>, String)>,
    /// Whether there is more, and nobody has looked at it.
    pub has_more: bool,
}

/// Knows where somebody looks.
pub(crate) struct Behind<'a> {
    of: &'a Worktree,
    /// The folders that somebody looks at, with everything that is below them. These are their real paths.
    known: HashSet<PathBuf>,
}

impl<'a> Behind<'a> {
    /// For a worktree and some folders elsewhere that somebody looks at too.
    pub fn new(of: &'a Worktree, elsewhere: impl Iterator<Item = &'a PathBuf>) -> Self {
        Self { of, known: elsewhere.cloned().chain([of.root().to_owned()]).collect() }
    }

    /// How these files look, in the same order.
    pub fn look(&self, files: &[&Ignored]) -> Result<Vec<Looks>, Error> {
        let mut parts = pool::each(files.chunks(64).enumerate().collect(), |(at, some), _| {
            Ok((at, some.iter().map(|it| self.look_at(it)).collect::<Result<Vec<_>, _>>()?))
        })?;
        parts.sort_by_key(|it| it.0);
        Ok(parts.into_iter().flat_map(|it| it.1).collect())
    }

    fn look_at(&self, it: &Ignored) -> Result<Looks, Error> {
        if it.stat.kind() != FileType::Symlink {
            let mode = it.stat.permissions();
            let text = format!("{mode:o} {} {:?}", it.stat.size, it.stat.modified);
            return Ok(Looks { text, mode, bytes: Some(it.stat.size), folder: None });
        }
        let link = self.of.root().join(OsStr::from_bytes(&it.source));
        let target = there_or_far(&link, fs::read_link(&link))?.unwrap_or_default();
        if self.is_near(&link, &target) {
            return Ok(Looks::only(&target));
        }
        let Some(real) = there_or_far(&link, fs::canonicalize(&link))? else { return Ok(Looks::only(&target)) };
        if self.knows(&real) {
            // In another worktree the same link leads to the same place of that one.
            return Ok(Looks::only(real.strip_prefix(self.of.root()).unwrap_or(&real)));
        }
        let looks = Looks::only(&real);
        Ok(match there_or_far(&real, fs::metadata(&real))? {
            Some(it) if it.is_dir() => Looks { folder: Some(real), ..looks },
            Some(it) if it.is_file() => {
                let mode = it.permissions().mode() & 0o777;
                let text = format!("{} {mode:o} {} {:?}", looks.text, it.len(), it.modified().ok());
                Looks { text, mode, bytes: Some(it.len()), folder: None }
            }
            // What comes out of a pipe or a device is something else each time.
            _ => looks,
        })
    }

    /// Whether a link leads to something below a folder that somebody looks at, by its letters. Most of them do, like
    /// the thousands that some have in `node_modules`, and it takes much longer to ask the system where they lead.
    fn is_near(&self, link: &Path, target: &Path) -> bool {
        let Some(dir) = link.parent().filter(|_| target.is_relative()) else { return false };
        let top = dir.ancestors().find(|it| self.known.contains(*it));
        top.and_then(|it| dir.strip_prefix(it).ok()).is_some_and(|it| inside(&it.join(target)).is_some())
    }

    /// Whether whoever knows this path knows what is there too.
    fn knows(&self, real: &Path) -> bool {
        never_changes(real) || real.ancestors().any(|it| self.known.contains(it))
    }

    /// Looks at everything in the folders that some links lead to, and in those that the links there lead to. Each
    /// folder only once, because some links go round in circles. If there are more files than these, it stops.
    pub fn look_below(&mut self, mut links: Vec<(Vec<u8>, PathBuf)>, most: usize) -> Result<Below, Error> {
        let mut below = Below::default();
        while !links.is_empty() {
            // If two lead to the same folder, it has the name of the first one, and that has to be always the same one.
            links.sort_unstable();
            let mut tasks = Vec::new();
            for (path, folder) in mem::take(&mut links) {
                if self.knows(&folder) {
                    continue;
                }
                if is_theirs(self.of.root(), &folder)? {
                    below.has_more = true;
                } else {
                    tasks.push(Task { of: 0, path, source: folder.as_os_str().as_bytes().into() });
                    self.known.insert(folder);
                }
            }
            let left = most.saturating_sub(below.all.len());
            let parts = match walk(self.of, tasks, left) {
                // A disk that is far away may fail, and it is not the one with the source.
                Err(Error::Io { error, .. }) if !is_ours(&error) => return Ok(Below { has_more: true, ..below }),
                parts => parts?,
            };
            let mut files: Vec<Ignored> = Vec::new();
            for (_, part) in parts {
                files.extend(part.files);
                let empty = part.empty.into_iter().filter(|it| !is_noise(it));
                below.all.extend(empty.map(|it| (it, "empty".to_owned())));
            }
            if files.len() > left {
                return Ok(Below { has_more: true, ..below });
            }
            files.retain(|it| !is_noise(&it.path));
            let looks = self.look(&files.iter().collect::<Vec<_>>())?;
            for (file, looks) in files.into_iter().zip(looks) {
                links.extend(looks.folder.map(|it| (file.path.clone(), it)));
                below.all.push((file.path, looks.text));
            }
        }
        Ok(below)
    }
}

/// Whether everything in a folder elsewhere is the work of somebody else, that changes all the time, or this worktree
/// is in it, and then so is much more that has nothing to do with it. If its disk does not say, it may be so.
pub(crate) fn is_theirs(root: &Path, folder: &Path) -> Result<bool, Error> {
    let is_repository = || is_repository(CWD, folder.as_os_str().as_bytes()).map_err(Into::into);
    Ok(root.starts_with(folder) || there_or_far(folder, is_repository())?.unwrap_or(true))
}

/// Whether this is in the store of Nix or of Guix. Something else there has another name.
pub(crate) fn never_changes(real: &Path) -> bool {
    ["/gnu/store", "/nix/store"].iter().any(|it| real.starts_with(it))
}
