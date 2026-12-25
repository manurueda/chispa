//! A second copy of a worktree, where nobody types.
//!
//! It is a directory of its own with the files in `source`, and what we remember of them in `memory`. The files are the
//! snapshot, exactly: each one is checked before it takes its place, and what a program did to them, or left next to
//! them, is put right by the next update. So nothing that one build or test leaves there decides how the next one ends.
//! What Cargo makes stays where Cargo puts it, in `target` directories that no update touches.
//!
//! For Git it is one more worktree of the same repository, with what it needs for that in `worktrees/copy`. Build
//! scripts and tests ask which commit this is or what has changed, and without an answer they do something else here
//! than where somebody works.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder, File};
use std::io::{self, ErrorKind, Write};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chispa_process::files::if_there;
use rustix::fs::{CWD, FileType};
use rustix::io::Errno;

use crate::above::{above, bring};
use crate::claim::{Claim, clean_up, is_closed, open_all, remove};
use crate::ignored::{MOST, Size, TooLarge, ignored, leads_away};
use crate::index::Index;
use crate::look::{Look, look, open};
use crate::memory::{Memory, What, Written};
use crate::needs::{Says, build_scripts};
use crate::original::{Original, Ready, at_path};
use crate::place::{Place, split};
use crate::read::whole;
use crate::snapshot::path;
use crate::stat::{Stat, settle};
use crate::wanted::{Wanted, has_room, under, wanted};
use crate::{Error, Snapshot, Worktree, pool};

/// How far apart the clocks of two computers may be, if another one keeps the files.
const CLOCKS_DIFFER: Duration = Duration::from_secs(60);

/// What nobody has asked the system.
const NOTHING: Stat = Stat { mode: 0, size: 0, inode: 0, modified: (0, 0), changed: (0, 0) };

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
    /// What Git ignores in the worktree and is not in the copy: it is too large, or it says that the files around it
    /// are of a repository that is somewhere else. A build that needs it fails here and not there.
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

    /// Takes away what tests have left in the folders that Cargo gives them for that in a target directory of the copy
    /// (`CARGO_TARGET_TMPDIR`). The folders stay: Cargo makes one when it compiles a test that wants it, and not each
    /// time that the test runs.
    pub fn empty_tmp(&self, target: &Path) -> Result<(), Error> {
        let dir = if_there(fs::canonicalize(target)).map_err(Error::io(target))?;
        let Some(dir) = dir else { return Ok(()) };
        // A link can lead from the copy to where somebody works, and what is there is theirs.
        if !dir.starts_with(&self.claim.dir) {
            return Ok(());
        }
        let is_folder = |it: &PathBuf| fs::symlink_metadata(it).is_ok_and(|it| it.is_dir());
        // What Cargo builds for one platform can be in a folder of its own, with one of these in it.
        let folders = paths_in(&dir).map_err(Error::io(&dir))?.into_iter().filter(is_folder);
        for tmp in folders.chain([dir]).map(|it| it.join("tmp")).filter(is_folder) {
            // The source can have something there too.
            let empty = || paths_in(&tmp)?.iter().filter(|it| !self.has(it)).try_for_each(|it| remove(it));
            let emptied = match empty() {
                // A test has closed it.
                Err(error) if is_closed(&error, &tmp) => empty(),
                emptied => emptied,
            };
            emptied.map_err(Error::io(&tmp))?;
        }
        Ok(())
    }

    /// Whether we have put something in this place of the copy, or below it.
    pub fn has(&self, path: &Path) -> bool {
        path.strip_prefix(&self.source).is_ok_and(|it| self.memory.has(it.as_os_str().as_bytes()))
    }

    /// Brings the copy to a snapshot, and touches only what differs. What changes gets the time of now, as if
    /// somebody had just edited it, and everything else keeps the time that it had. If a link changes, what is behind
    /// it changes too.
    ///
    /// What Git ignores in the worktree comes along, as it is now, but not what Cargo has built there. Which paths
    /// those are, the snapshot has seen, so if it is not from this moment it has to [look
    /// again](Snapshot::with_what_is_around) first. What Cargo builds in the copy stays, and so does everything that
    /// says that it is a cache. Whatever else somebody has left there goes, also where Git ignores it. A build script
    /// may have made it, so then Cargo has to run all of them again. Only a folder that is too large to come along
    /// stays as it is, if what is in it here is too much as well: somebody has installed or downloaded that, and would
    /// do it each time.
    ///
    /// If the content of some file is no longer anywhere, neither in the worktree nor in Git, it fails with
    /// [`Error::Moved`] and the copy stays as it was. It also fails if another program is writing in one of those files
    /// of the copy at that moment.
    pub fn update(&mut self, to: &Snapshot) -> Result<Updated, Error> {
        match self.update_what_is_open(to) {
            Err(Error::Io { path, error }) if path.starts_with(&self.source) && is_closed(&error, &self.source) => {
                self.update_what_is_open(to)
            }
            done => done,
        }
    }

    /// The same, unless a test has closed a directory of the copy.
    pub(crate) fn update_what_is_open(&mut self, to: &Snapshot) -> Result<Updated, Error> {
        self.remember()?;
        self.check_clock()?;
        let along = above(to, &self.claim.dir)?;
        let around = ignored(&to.worktree, &to.ignored, self.most)?;
        let (away, files): (Vec<_>, Vec<_>) =
            around.files.into_iter().partition(|it| leads_away(to.worktree.root(), it));
        let wanted = wanted(to, &files);
        let empty = to.empty.iter().chain(&around.empty).map(Vec::as_slice);
        let empty: BTreeSet<_> = empty.filter(|it| has_room(to, it)).collect();
        let mut updated = self.bring(to, &wanted, &empty, &around.too_large)?;
        bring(&self.claim.dir, &along).map_err(Error::io(&self.claim.dir))?;
        self.join(to).map_err(Error::io(&self.claim.dir))?;
        updated.written.sort();
        updated.removed.sort();
        let too_large = around.too_large.into_iter().map(|it| it.path);
        updated.missing = too_large.chain(away.into_iter().map(|it| it.path)).map(path).collect();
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

    /// Makes the copy one more worktree of the repository, at the same commit. Git does not list it with the others,
    /// and it has an index of its own, so what somebody does here with `git add` stays here.
    ///
    /// Whoever has many worktrees often has them around a repository without files of its own, whose configuration says
    /// so for everybody. Git does not believe that where it finds a `commondir`. The libraries that Cargo asks have
    /// other ways to know a worktree, and without them nothing with a build script is built here: libgit2 looks for a
    /// `gitdir`, and gitoxide at the name of the directory above.
    fn join(&self, to: &Snapshot) -> io::Result<()> {
        let of = &to.worktree;
        let (dir, link) = (self.file("worktrees/copy"), self.source.join(".git"));
        fs::create_dir_all(&dir)?;
        renew(&dir.join("commondir"), of.repository().as_os_str().as_bytes())?;
        renew(&dir.join("gitdir"), &[link.as_os_str().as_bytes(), b"\n"].concat())?;
        renew(&dir.join("HEAD"), &fs::read(&of.head)?)?;
        renew(&link, &[b"gitdir: ", dir.as_os_str().as_bytes(), b"\n"].concat())?;
        if of.repository().join("reftable").is_dir() {
            self.take_branch(of, &dir)?;
        }
        // A commit of some files has an index of its own, and what else is staged is not in it.
        self.take_index(of, if to.is_on_disk { &of.index } else { &of.next_index }, &dir)
    }

    /// Some repositories keep their branches in tables. There the file `HEAD` says nothing, and only Git knows how to
    /// write where a worktree is.
    fn take_branch(&self, of: &Worktree, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir.join("reftable"))?;
        let place = |at: &Path| {
            let branch = || Some((of.git.ask(at, ["symbolic-ref", "-q", "HEAD"]).ok()?, true));
            branch().or_else(|| Some((of.git.ask(at, ["rev-parse", "-q", "--verify", "HEAD"]).ok()?, false)))
        };
        let Some((name, is_branch)) = place(of.root()).filter(|it| place(&self.source).as_ref() != Some(it)) else {
            return Ok(());
        };
        let words = if is_branch { &["symbolic-ref", "HEAD"][..] } else { &["update-ref", "--no-deref", "HEAD"] };
        // Without it Git says less here, and the files are the same.
        _ = self.ask_git(of, words, Some(OsStr::from_bytes(name.trim_ascii_end())));
        Ok(())
    }

    /// Gives the copy this index of the worktree, if it is another one than the last time.
    fn take_index(&self, of: &Worktree, index: &Path, dir: &Path) -> io::Result<()> {
        // Somebody may write the next one while we copy this one. Because we look at it before, the next update sees
        // it.
        let Ok(now) = fs::metadata(index) else { return Ok(()) };
        let now = format!("{:?} {} {}", now.modified()?, now.len(), now.ino());
        let (ours, taken) = (dir.join("index"), dir.join("index.taken"));
        if ours.exists() && whole(&taken).is_ok_and(|it| it == now.as_bytes()) {
            return Ok(());
        }
        // Somebody stopped Git here in the middle of something, and while this is there it writes nothing.
        remove(&dir.join("index.lock"))?;
        remove(&ours)?;
        fs::copy(index, ours)?;
        // An index can be in two parts. The other one is next to it.
        parts_of_index(dir)?.iter().try_for_each(|it| remove(&dir.join(it)))?;
        for it in parts_of_index(of.git_folder())? {
            fs::copy(of.git_folder().join(&it), dir.join(&it))?;
        }
        // It knows the files by their times, and here they have others. If some are different too, it says so.
        _ = self.ask_git(of, &["-c", "core.splitIndex=false", "update-index", "-q", "--refresh"], None);
        renew(&taken, now.as_bytes())
    }

    /// Asks Git in the copy, without the programs that the person has for where they work.
    fn ask_git(&self, of: &Worktree, words: &[&str], last: Option<&OsStr>) -> Result<Vec<u8>, Error> {
        let alone = ["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null"];
        of.git.ask(&self.source, alone.iter().chain(words).map(OsStr::new).chain(last))
    }

    fn bring(
        &mut self,
        to: &Snapshot,
        wanted: &[Wanted],
        empty: &BTreeSet<&[u8]>,
        too_large: &[TooLarge],
    ) -> Result<Updated, Error> {
        let source = self.source.clone();
        let failed = |error: Errno| Error::io(&source)(error.into());
        let place = Place::open(&source).map_err(failed)?;
        let original = Original::new(to, &source)?;
        let now = look(&source, &Index::of(wanted.iter().map(|it| it.path)), &to.worktree)?;
        // It has to go, and before that somebody has to look into it.
        if let Some(closed) = now.left_out.iter().find(|it| matches!(open(place.top(), it), Err(Errno::ACCESS))) {
            return Err(at_path(&source, closed)(Errno::ACCESS.into()));
        }
        let different = self.different(&original, &place, wanted, &now)?;
        // Until here, and until everything is finished next to it, nothing changes in the copy.
        let ready = original.finish(&self.file("incoming"), wanted, &different)?;

        let is_wanted = |path: &[u8]| wanted.binary_search_by(|it| it.path.cmp(path)).is_ok();
        let ours = self.memory.files.iter().map(|it| &it.path[..]).filter(|it| !is_wanted(it));
        let left = self.left(&place, &now, wanted, empty, too_large).map_err(failed)?;
        let is_by_others = left.iter().any(|it| self.memory.find(it).is_none());
        let mut to_remove: Vec<_> = ours.chain(left).collect();
        to_remove.sort_unstable();
        to_remove.dedup();
        self.announce(wanted, &ready, empty)?;
        // Nobody can write in them until they are in their place, and whoever does it then will give them another time.
        settle(ready.iter().map(|it| it.stat));
        let changes = self.changes(wanted, &ready, &to_remove);
        let new = ready.iter().map(|it| wanted[it.at].path).collect();
        self.touch_behind(&place, wanted, &changes, &new).map_err(failed)?;
        if is_by_others {
            // Before anything goes. If somebody stops us, the next update still sees what is left.
            self.touch_scripts(&place, wanted).map_err(failed)?;
        }

        let mut updated = Updated::default();
        for it in to_remove {
            let failed = |error: Errno| at_path(&source, it)(error.into());
            if place.remove(it).map_err(failed)? {
                updated.removed.push(path(it.into()));
            } else if !empty.contains(it) {
                // It was a folder with nothing in it.
                place.remove_empty(it).map_err(failed)?;
            }
        }
        self.put(&place, wanted, &ready)?;
        for it in empty {
            place.directory(it, true).map_err(failed)?;
        }
        if now.folders.iter().any(|it| it.1.permissions() & 0o700 != 0o700) {
            // A test has closed some, and nothing had to change there. The next one may write in them.
            _ = open_all(&source);
        }
        self.touch_behind(&place, wanted, &changes, &new).map_err(failed)?;
        updated.written = ready.iter().map(|it| path(wanted[it.at].path.into())).collect();
        self.write_down(&place, wanted, empty, &now, self.look_again(&original, &place, wanted, &ready)?)?;
        Ok(updated)
    }

    /// What is in the copy and nobody wants: files, and folders with nothing in them. Of a folder that is too large to
    /// come along, nothing if what is in it here is too much as well.
    fn left<'a>(
        &self,
        place: &Place,
        now: &'a Look,
        wanted: &[Wanted],
        empty: &BTreeSet<&[u8]>,
        too_large: &[TooLarge],
    ) -> Result<Vec<&'a [u8]>, Errno> {
        let is_in = |path: &[u8], folder: &[u8]| {
            path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with(b"/"))
        };
        let files = || now.others.iter().map(|it| &it.path[..]).chain(now.ignored.iter().map(|it| &it[..]));
        let mut kept = Vec::new();
        for folder in too_large {
            let there: Vec<_> = files().filter(|it| is_in(it, &folder.path)).collect();
            let (has_too_many, mut bytes) = (there.len() > self.most.files, 0);
            if !has_too_many {
                for it in there {
                    bytes += Stat::at(place.top(), it)?.map_or(0, |it| it.size);
                }
            }
            if has_too_many || bytes > self.most.bytes {
                kept.push(&folder.path[..]);
            }
        }
        let is_nothing = |it: &&[u8]| !empty.contains(it) && under(wanted, it).next().is_none();
        let folders = now.empty.iter().map(|it| &it[..]).filter(is_nothing);
        Ok(files().chain(folders).filter(|path| !kept.iter().any(|it| is_in(path, it))).collect())
    }

    /// Has Cargo run the build scripts again, because one of them may have made what goes away now. Cargo does that
    /// when their source is newer than what it has built.
    fn touch_scripts(&self, place: &Place, wanted: &[Wanted]) -> Result<(), Errno> {
        let mut scripts = BTreeSet::new();
        for manifest in wanted.iter().filter(|it| Says::by_name(it.path) == Some(Says::Manifest)) {
            let at = |path: &[u8]| self.source.join(OsStr::from_bytes(path));
            let named = whole(&at(manifest.path)).map(|it| build_scripts(&it)).unwrap_or_default();
            let dir = at(split(manifest.path).0);
            scripts.extend(named.iter().filter_map(|it| self.real(&dir.join(it))));
        }
        let Some(first) = scripts.first() else { return Ok(()) };
        // On a disk that only keeps whole seconds, the time of now could be the one of the last build.
        place.touch(first)?;
        settle(Stat::at(place.top(), first)?.into_iter());
        scripts.iter().try_for_each(|it| place.touch(it))
    }

    /// What is not as the last update left it, or as it has to be. If somebody stopped one before, some of it is
    /// already in its place.
    fn changes<'a>(&self, wanted: &[Wanted<'a>], ready: &[Ready], gone: &[&'a [u8]]) -> Vec<&'a [u8]> {
        if self.memory.files.is_empty() {
            // Nobody has seen anything in a new copy.
            return Vec::new();
        }
        let is_other = |it: &&Wanted| self.memory.find(it.path).is_none_or(|known| known.what != it.what);
        let other = wanted.iter().filter(is_other).chain(ready.iter().map(|it| &wanted[it.at]));
        other.map(|it| it.path).chain(gone.iter().copied()).collect()
    }

    /// Gives the time of now to what is behind those of these paths that are links at this moment. Cargo follows links,
    /// and it does not see when one leads somewhere else: it goes by the date of what is there, or of what was there
    /// when it built. What is `new` has that time already, and with another one it would look as if somebody else had
    /// written there.
    fn touch_behind(
        &self,
        place: &Place,
        wanted: &[Wanted],
        paths: &[&[u8]],
        new: &BTreeSet<&[u8]>,
    ) -> Result<(), Errno> {
        let mut pending: Vec<_> = paths.iter().filter_map(|it| self.behind(it)).collect();
        let mut touched = BTreeSet::new();
        while let Some(there) = pending.pop() {
            for it in under(wanted, &there).filter(|it| touched.insert(*it)) {
                if !new.contains(it) {
                    place.touch(it)?;
                }
                pending.extend(self.behind(it));
            }
        }
        Ok(())
    }

    /// Where a link leads, with paths from the top. Nothing if it is no link, or if it leads out of the copy.
    fn behind(&self, link: &[u8]) -> Option<Vec<u8>> {
        let link = self.source.join(OsStr::from_bytes(link));
        let is_link = fs::symlink_metadata(&link).is_ok_and(|it| it.is_symlink());
        if is_link { self.real(&link) } else { None }
    }

    /// Where something really is, with a path from the top. Nothing if it is not there, or out of the copy.
    fn real(&self, path: &Path) -> Option<Vec<u8>> {
        let there = fs::canonicalize(path).ok()?;
        Some(there.strip_prefix(&self.source).ok()?.as_os_str().as_bytes().into())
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
    fn announce(&self, wanted: &[Wanted], ready: &[Ready], empty: &BTreeSet<&[u8]>) -> Result<(), Error> {
        let all = ready.iter().map(|it| wanted[it.at].path).chain(empty.iter().copied());
        let new = all.filter(|it| self.memory.find(it).is_none());
        let new = new.map(|it| Written { path: it.into(), what: What::Unknown, stat: NOTHING });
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
    fn write_down(
        &mut self,
        place: &Place,
        wanted: &[Wanted],
        empty: &BTreeSet<&[u8]>,
        now: &Look,
        mut put: Put,
    ) -> Result<(), Error> {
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
        files.extend(empty.iter().map(|it| Written { path: it.to_vec(), what: What::Empty, stat: NOTHING }));
        files.sort_by(|one, other| one.path.cmp(&other.path));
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

/// What is directly in a directory.
fn paths_in(dir: &Path) -> io::Result<Vec<PathBuf>> {
    fs::read_dir(dir)?.map(|it| Ok(it?.path())).collect()
}

/// The names of the parts of an index that it shares with the ones before it.
fn parts_of_index(dir: &Path) -> io::Result<Vec<OsString>> {
    let names = fs::read_dir(dir)?.map(|it| Ok(it?.file_name())).collect::<io::Result<Vec<_>>>()?;
    Ok(names.into_iter().filter(|it| it.as_bytes().starts_with(b"sharedindex.")).collect())
}

/// Writes a file only if it says something else now. Build scripts look at the time of some of these. A test may have
/// put a link there, and where it leads is not ours.
fn renew(file: &Path, content: &[u8]) -> io::Result<()> {
    if whole(file).is_ok_and(|it| it == content) {
        return Ok(());
    }
    remove(file)?;
    File::create_new(file)?.write_all(content)
}
