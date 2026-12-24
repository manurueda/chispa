//! A second copy of a worktree, where nobody types.
//!
//! It is a directory of its own with the files in `source`, and what we remember of them in `memory`. The files are the
//! snapshot, exactly: each one is checked before it takes its place, and what a program did to them is put right by the
//! next update. What Cargo makes of them stays where Cargo puts it, in `target` directories that no update touches.
//!
//! For Git it is one more worktree of the same repository, with what it needs for that in `worktrees/copy`. Build
//! scripts and tests ask which commit this is or what has changed, and without an answer they do something else here
//! than where somebody works.

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File};
use std::io::{self, ErrorKind, Write};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rustix::fs::{CWD, FileType};
use rustix::io::Errno;

use crate::above::{above, bring};
use crate::claim::{Claim, clean_up, remove};
use crate::ignored::{MOST, Size, ignored};
use crate::index::Index;
use crate::look::{Look, look, open};
use crate::memory::{Memory, What, Written};
use crate::original::{Original, Ready, at_path};
use crate::place::{Place, split};
use crate::read::whole;
use crate::snapshot::path;
use crate::stat::{Stat, settle};
use crate::wanted::{Wanted, wanted};
use crate::{Error, Snapshot, Worktree, pool};

/// How often the ignore files of a snapshot may change what an update has to remove. Once is enough, and this ends.
const ROUNDS: usize = 3;

/// How far apart the clocks of two computers may be, if another one keeps the files.
const CLOCKS_DIFFER: Duration = Duration::from_secs(60);

/// What is now where we have put some of the wanted files, and what is worth remembering of it.
type Put = BTreeMap<usize, (Option<Stat>, What)>;

/// A second copy of a worktree, where nobody types.
///
/// While it is open, nobody else can use it.
#[derive(Debug)]
pub struct Shadow {
    claim: Claim,
    source: PathBuf,
    memory: Memory,
    pub(crate) most: Size,
}

/// What an update did, with paths from the top of the copy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Updated {
    /// Files that were written, new ones included.
    pub written: Vec<PathBuf>,
    /// Files that were removed.
    pub removed: Vec<PathBuf>,
    /// What Git ignores in the worktree and is not in the copy, because it is too large. A build that needs it fails
    /// here and not there.
    pub missing: Vec<PathBuf>,
}

impl Shadow {
    /// Opens the copy of a worktree, and creates it if this is the first time. All of them are in `home`, which
    /// must not be inside the worktree.
    pub fn open(home: &Path, of: &Worktree) -> Result<Self, Error> {
        let claim = Claim::take(home, of.root())?;
        let source = claim.dir.join("source");
        let mut shadow = Self { claim, source, memory: Memory::default(), most: MOST };
        shadow.remember()?;
        Ok(shadow)
    }

    /// The top directory of the copy.
    pub fn root(&self) -> &Path {
        &self.source
    }

    /// Another target directory, for whoever cannot use the default one of Cargo in the copy. There is one for each
    /// name. It is next to the copy, and alone in its parent, because some tools take that for the directory of the
    /// workspace.
    pub fn target(&self, name: &str) -> PathBuf {
        self.file("made").join(name).join("target")
    }

    /// Brings the copy to a snapshot, and touches only what differs. What changes gets the time of now, as if
    /// somebody had just edited it, and everything else keeps the time that it had.
    ///
    /// What Git ignores in the worktree comes along, as it is now, but not what Cargo has built there. What Cargo
    /// builds in the copy stays. If the content of some file is no longer anywhere, neither in the worktree nor in
    /// Git, it fails with [`Error::Moved`] and the copy stays as it was. It also fails if another program is writing in
    /// one of those files of the copy at that moment.
    pub fn update(&mut self, to: &Snapshot) -> Result<Updated, Error> {
        self.remember()?;
        self.check_clock()?;
        let along = above(to, &self.claim.dir)?;
        let around = ignored(to, self.most)?;
        let wanted = wanted(to, &around.files);
        let empty: Vec<_> = to.empty.iter().chain(&around.empty).map(Vec::as_slice).collect();
        let mut updated = Updated::default();
        for _ in 0..ROUNDS {
            let did = self.bring(to, &wanted, &empty)?;
            let is_rule = |it: &PathBuf| it.file_name().is_some_and(|it| it.eq_ignore_ascii_case(".gitignore"));
            let is_done = !did.written.iter().chain(&did.removed).any(is_rule);
            updated.written.extend(did.written);
            updated.removed.extend(did.removed);
            if is_done {
                break;
            }
        }
        bring(&self.claim.dir, &along).map_err(Error::io(&self.claim.dir))?;
        self.join(&to.worktree).map_err(Error::io(&self.claim.dir))?;
        updated.written.sort();
        updated.removed.sort();
        updated.missing = around.too_large.into_iter().map(path).collect();
        Ok(updated)
    }

    /// Removes the copies of worktrees that no longer exist, and the directories of [`Worktree::place_in`]. Says which
    /// worktrees they were. A copy that is in use stays, and so does what is about a worktree whose disk is not
    /// connected. If somebody is still writing in a directory, or was stopped while [discarding](Claim::discard) one,
    /// the next time finishes it.
    pub fn clean_up(home: &Path) -> Result<Vec<PathBuf>, Error> {
        clean_up(home)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.claim.dir.join(name)
    }

    /// Reads what we remember of the copy. If that is broken nobody knows what is there, nor from what it was built, so
    /// it starts again.
    fn remember(&mut self) -> Result<(), Error> {
        let (memory, pending) = (self.file("memory"), self.file("pending"));
        self.memory = match Memory::read_with(&memory, &pending).map_err(Error::io(&memory))? {
            Some(known) if fs::symlink_metadata(&self.source).is_ok_and(|it| it.is_dir()) => known,
            _ => {
                for dir in [&self.source, &self.file("made")] {
                    remove(dir).map_err(Error::io(dir))?;
                }
                DirBuilder::new().mode(0o700).create(&self.source).map_err(Error::io(&self.source))?;
                Memory::write(&memory, &[]).map_err(Error::io(&memory))?;
                remove(&pending).map_err(Error::io(&pending))?;
                Memory::default()
            }
        };
        Ok(())
    }

    /// Cargo believes that what is older than a build was in it. If somebody has set the clock back, that is not true
    /// of what changes now, so it starts again.
    fn check_clock(&mut self) -> Result<(), Error> {
        if SystemTime::now() + CLOCKS_DIFFER >= self.memory.written() {
            return Ok(());
        }
        remove(&self.source).map_err(Error::io(&self.source))?;
        self.remember()
    }

    /// Makes the copy one more worktree of the repository, at the same commit. Git does not list it with the others, and
    /// it has an index of its own, so what somebody does here with `git add` stays here.
    ///
    /// Whoever has many worktrees often has them around a repository without files of its own, whose configuration says
    /// so for everybody. Git does not believe that where it finds a `commondir`. The libraries that Cargo asks have
    /// other ways to know a worktree, and without them nothing with a build script is built here: libgit2 looks for a
    /// `gitdir`, and gitoxide at the name of the directory above.
    fn join(&self, of: &Worktree) -> io::Result<()> {
        let (dir, link) = (self.file("worktrees/copy"), self.source.join(".git"));
        fs::create_dir_all(&dir)?;
        renew(&dir.join("commondir"), of.repository().as_os_str().as_bytes())?;
        renew(&dir.join("gitdir"), &[link.as_os_str().as_bytes(), b"\n"].concat())?;
        renew(&dir.join("HEAD"), &fs::read(&of.head)?)?;
        renew(&link, &[b"gitdir: ", dir.as_os_str().as_bytes(), b"\n"].concat())?;
        let (theirs, ours) = (&of.index, dir.join("index"));
        let time = |it: &Path| fs::metadata(it).and_then(|it| it.modified()).ok();
        if time(theirs) > time(&ours) {
            fs::copy(theirs, ours)?;
            // It knows the files by their times, and here they have others. If some are different too, it says so.
            _ = of.git.ask(&self.source, ["update-index", "-q", "--refresh"]);
        }
        Ok(())
    }

    fn bring(&mut self, to: &Snapshot, wanted: &[Wanted], empty: &[&[u8]]) -> Result<Updated, Error> {
        let source = self.source.clone();
        let failed = |error: Errno| Error::io(&source)(error.into());
        let place = Place::open(&source).map_err(failed)?;
        let original = Original::new(to, &source)?;
        let now = look(&source, &Index::of(wanted.iter().map(|it| it.path)), &to.worktree.habits)?;
        let different = self.different(&original, &place, wanted, &now)?;
        // Until here, and until everything is finished next to it, nothing changes in the copy.
        let ready = original.finish(&self.file("incoming"), wanted, &different)?;

        let is_wanted = |path: &[u8]| wanted.binary_search_by(|it| it.path.cmp(path)).is_ok();
        let ours = self.memory.files.iter().map(|it| &it.path[..]).filter(|it| !is_wanted(it));
        let mut to_remove: Vec<_> = ours.chain(now.others.iter().map(|it| &it.path[..])).collect();
        to_remove.sort_unstable();
        to_remove.dedup();
        self.announce(wanted, &ready)?;
        // Nobody can write in them until they are in their place, and whoever does it then will give them another time.
        settle(ready.iter().map(|it| it.stat));

        let mut updated = Updated::default();
        for it in to_remove {
            if place.remove(it).map_err(failed)? {
                updated.removed.push(path(it.into()));
            }
        }
        self.put(&place, wanted, &ready)?;
        for it in now.empty.iter().filter(|it| !empty.contains(&&it[..])) {
            place.remove_empty(it).map_err(failed)?;
        }
        for it in empty {
            place.directory(it, true).map_err(failed)?;
        }
        updated.written = ready.iter().map(|it| path(wanted[it.at].path.into())).collect();
        self.write_down(&place, wanted, &now, self.look_again(&original, &place, wanted, &ready)?)?;
        Ok(updated)
    }

    /// Finds the files that are not as they have to be. Those that nobody touched since we wrote them do not have to
    /// be read.
    fn different(&self, of: &Original, place: &Place, wanted: &[Wanted], now: &Look) -> Result<Vec<usize>, Error> {
        let is_known = |at: usize, stat: &Stat| {
            let known = self.memory.find(wanted[at].path);
            known.is_some_and(|it| it.what == wanted[at].what && self.memory.vouches(it, stat))
        };
        let doubtful = (0..wanted.len()).filter(|at| !now.tracked[*at].is_some_and(|stat| is_known(*at, &stat)));
        let some = doubtful.collect::<Vec<_>>().chunks(16).map(<[usize]>::to_vec).collect();
        let different = pool::each(some, |some, _| {
            let mut different = Vec::new();
            for at in some {
                if now.tracked[at].is_none() || !of.is_in(place.top(), &wanted[at])? {
                    different.push(at);
                }
            }
            Ok(different)
        })?;
        let mut different: Vec<_> = different.into_iter().flatten().collect();
        different.sort_unstable();
        Ok(different)
    }

    /// Writes down what is new before it is there. If somebody stops us in the middle, the next update still knows
    /// that these files are ours. So are those of others that were stopped before, until one finishes.
    fn announce(&self, wanted: &[Wanted], ready: &[Ready]) -> Result<(), Error> {
        let new = ready.iter().map(|it| wanted[it.at].path).filter(|it| self.memory.find(it).is_none());
        let unknown = Stat { mode: 0, size: 0, inode: 0, modified: (0, 0), changed: (0, 0) };
        let new = new.map(|it| Written { path: it.into(), what: What::Unknown, stat: unknown });
        let before = self.memory.files.iter().filter(|it| it.what == What::Unknown).cloned();
        let all: Vec<_> = before.chain(new).collect();
        let pending = self.file("pending");
        if all.is_empty() { Ok(()) } else { Memory::write(&pending, &all).map_err(Error::io(&pending)) }
    }

    /// Moves what is finished to its place.
    fn put(&self, place: &Place, wanted: &[Wanted], ready: &[Ready]) -> Result<(), Error> {
        if ready.is_empty() {
            return Ok(());
        }
        let dir = self.file("incoming");
        let incoming = open(CWD, dir.as_os_str().as_bytes()).map_err(|error| Error::io(&dir)(error.into()))?;
        pool::each(ready.chunks(16).collect(), |some, _| {
            let mut last: Option<(&[u8], OwnedFd)> = None;
            for it in some {
                let file = wanted[it.at].path;
                let failed = |error: Errno| at_path(&self.source, file)(error.into());
                let (parent, name) = split(file);
                let is_open = last.as_ref().is_some_and(|(path, _)| *path == parent);
                if !is_open {
                    last = place.directory(parent, true).map_err(failed)?.map(|dir| (parent, dir));
                }
                if let Some((_, parent)) = &last {
                    Place::put(&incoming, &it.name, parent, name).map_err(failed)?;
                }
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Looks again at what we have just put in its place. A test may have left a program behind, and that may have
    /// written there since.
    fn look_again(&self, of: &Original, place: &Place, wanted: &[Wanted], ready: &[Ready]) -> Result<Put, Error> {
        let about = |it: &Stat| (it.inode, it.size, it.modified);
        let mut found = Put::new();
        for put in ready {
            let it = &wanted[put.at];
            let failed = at_path(&self.source, it.path);
            let now = match Stat::at(place.top(), it.path) {
                Ok(now) => now,
                Err(error) => return Err(failed(error.into())),
            };
            let mut what = it.what;
            if now.is_none_or(|now| about(&now) != about(&put.stat)) {
                let is_there = |other: &Ready| other.at != put.at && now.is_some_and(|it| it.inode == other.stat.inode);
                if ready.iter().any(is_there) {
                    return Err(Error::cannot_name(it.path, "on this disk, another file has the same name"));
                }
                if !of.is_in(place.top(), it)? {
                    if it.source.is_none() {
                        return Err(failed(io::Error::new(ErrorKind::ResourceBusy, "another program is writing it")));
                    }
                    // It does not count, so this is no error, but the next update has to look at it.
                    what = What::Unknown;
                }
            }
            found.insert(put.at, (now, what));
        }
        Ok(found)
    }

    /// Remembers how everything is now.
    fn write_down(&mut self, place: &Place, wanted: &[Wanted], now: &Look, mut put: Put) -> Result<(), Error> {
        let mut files = Vec::with_capacity(wanted.len());
        for (at, it) in wanted.iter().enumerate() {
            let failed = |error: Errno| at_path(&self.source, it.path)(error.into());
            let (mut stat, what) = put.remove(&at).unwrap_or((now.tracked[at], it.what));
            if stat.is_some_and(|stat| stat.kind() == FileType::RegularFile && stat.mode & 0o777 != it.mode) {
                place.permit(it.path, it.mode).map_err(failed)?;
                stat = Stat::at(place.top(), it.path).map_err(failed)?;
            }
            files.extend(stat.map(|stat| Written { path: it.path.into(), what, stat }));
        }
        // Without this nobody could tell later that the last ones are still what we wrote.
        settle(files.iter().map(|it| it.stat));
        let (memory, pending) = (self.file("memory"), self.file("pending"));
        if !self.memory.renew(&memory, &files).map_err(Error::io(&memory))? {
            // Something may be built now, and if the clock goes back later, that has to be seen.
            let now = |it: File| it.set_modified(SystemTime::now());
            File::options().write(true).open(&memory).and_then(now).map_err(Error::io(&memory))?;
        }
        remove(&pending).map_err(Error::io(&pending))?;
        self.remember()
    }
}

/// Writes a file only if it says something else now. Build scripts look at the time of some of these. A test may have put
/// a link there, and where it leads is not ours.
fn renew(file: &Path, content: &[u8]) -> io::Result<()> {
    if whole(file).is_ok_and(|it| it == content) {
        return Ok(());
    }
    remove(file)?;
    File::create_new(file)?.write_all(content)
}
