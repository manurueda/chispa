//! A Git worktree.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use crate::content::{Format, Oid};
use crate::conversion::{Converted, Way, converted};
use crate::error::there;
use crate::git::Git;
use crate::index::{Entry, Index};
use crate::look::{Habits, Look};
use crate::names::{Names, recall};
use crate::settings::Settings;
use crate::shell::Shell;
use crate::stat::Stat;
use crate::stored::stored;
use crate::{Claim, Error, Snapshot, claim, files};

/// The files somebody is working on, as Git sees them.
///
/// Every tracked file counts, and every other one that Git would offer to add. `Cargo.lock`, a toolchain file and
/// the configuration in `.cargo` count even if Git ignores them, because builds obey them. A `target` directory next
/// to a manifest does not count, unless it is committed. The files of a submodule count like the rest.
#[derive(Debug, Clone)]
pub struct Worktree {
    root: PathBuf,
    repository: PathBuf,
    pub(crate) git: Git,
    pub(crate) format: Format,
    /// The file that says which commit this is.
    pub(crate) head: PathBuf,
    /// Where Git's index is.
    pub(crate) index: PathBuf,
    /// The index of the commit in progress. Without one, it is the same as the other.
    pub(crate) next_index: PathBuf,
    pub(crate) habits: Habits,
    attributes: PathBuf,
    pub(crate) settings: Settings,
    /// Those that we have looked for already.
    submodules: Arc<Mutex<BTreeMap<Vec<u8>, Worktree>>>,
    /// Where the names of contents are remembered.
    names: Option<PathBuf>,
    /// How many files this one and its copies have read.
    #[cfg(test)]
    pub read: Arc<std::sync::atomic::AtomicUsize>,
}

impl Worktree {
    /// Finds the worktree that contains a directory. What Git's configuration says is read here, once.
    pub fn find(dir: &Path) -> Result<Self, Error> {
        Self::find_with(&Git::new(std::env::vars_os()), dir)
    }

    pub(crate) fn find_with(git: &Git, dir: &Path) -> Result<Self, Error> {
        let next_index = git.variable("GIT_INDEX_FILE").map(PathBuf::from);
        let git = git.untied();
        let (places, settings) = thread::scope(|scope| {
            let settings = scope.spawn(|| Settings::ask(&git, dir));
            let places = ["--show-toplevel", "--git-common-dir", "--git-dir", "--show-object-format"].into_iter();
            let files = ["index", "info/exclude", "info/attributes"].into_iter().flat_map(|it| ["--git-path", it]);
            let places = git.ask(dir, ["rev-parse", "--path-format=absolute"].into_iter().chain(places).chain(files));
            (places, settings.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
        });
        let places = places?;
        let places: Vec<_> =
            places.trim_ascii_end().split(|it| *it == b'\n').map(|it| Path::new(OsStr::from_bytes(it))).collect();
        let [root, repository, git_dir, format, index, exclude, attributes] = places[..] else {
            let name = dir.as_os_str().as_bytes();
            return Err(Error::cannot_name(name, "there is a line break in the name of its directory"));
        };
        let format = match format.as_os_str().as_bytes() {
            b"sha1" => Format::Sha1,
            b"sha256" => Format::Sha256,
            _ => return Err(Error::cannot_name(b".git", "it names contents in a way that is new to us")),
        };
        let settings = settings?;
        // Git looks for it from the top of the worktree, and whoever wants none says so with an empty name.
        let ignore_file = Some(&settings.ignore_file).filter(|it| !it.as_os_str().is_empty()).map(|it| root.join(it));
        let next_index = next_index.map_or(Ok(None), |it| of_commit(&root.join(it), git_dir))?;
        let next_index = next_index.unwrap_or_else(|| index.into());
        Ok(Self {
            root: root.into(),
            repository: repository.into(),
            format,
            head: git_dir.join("HEAD"),
            index: index.into(),
            next_index,
            habits: Habits {
                excludes: ignore_file.into_iter().chain([exclude.into()]).collect(),
                any_case: settings.any_case,
                composes: settings.composes,
            },
            attributes: attributes.into(),
            settings,
            git,
            submodules: Arc::default(),
            names: None,
            #[cfg(test)]
            read: Arc::default(),
        })
    }

    /// The same worktree, remembering in this file what the others say, so that nobody has to read them again.
    ///
    /// Without it, what Git's index does not know as it is on disk is read each time: files that are new or edited
    /// and, in a repository that converts the ends of lines, all of them. The file is only for this, and to lose it
    /// only costs time. There is one exception: if Git does not convert a file any more, only this file still knows
    /// that it did, because Git leaves it on disk as it was and says that nothing has changed.
    pub fn remembering(self, file: PathBuf) -> Self {
        Self { names: Some(file), ..self }
    }

    /// Its top directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The directory where Git keeps the repository. It is the same for all its worktrees.
    pub fn repository(&self) -> &Path {
        &self.repository
    }

    /// The directory where Git keeps what is only about this worktree.
    pub fn git_folder(&self) -> &Path {
        self.head.parent().unwrap_or(&self.repository)
    }

    /// A directory for things about this worktree in `home`, which is created if it is not there.
    /// [`Shadow::clean_up`] removes it when the worktree is gone.
    ///
    /// It is the one where a copy in this `home` would be. The file `worktree` in it says which one it is for, and the
    /// rest is free. Nobody holds it, so whoever works there has to see to it that others do not at the same time.
    ///
    /// [`Shadow::clean_up`]: crate::Shadow::clean_up
    pub fn place_in(&self, home: &Path) -> Result<PathBuf, Error> {
        claim::place(home, &self.root)
    }

    /// The same directory, which nobody [discards](Claim::discard) while this lives. Several can have it at once.
    pub fn share_in(&self, home: &Path) -> Result<Claim, Error> {
        Claim::share(home, &self.root)
    }

    /// Names what is on disk now.
    ///
    /// It fails if the source needs something that does not count, because then no name would say when that changes:
    /// with [`Error::Outside`] if that is not in the worktree, and with [`Error::CannotName`] if Git ignores it.
    pub fn snapshot(&self) -> Result<Snapshot, Error> {
        let memory = recall(self.names.as_deref());
        let (snapshot, read) = files::on_disk(self, Some(&Names::new(&memory)))?.name(self, true)?;
        if let Some(file) = &self.names {
            // If that is not possible, somebody will read them again.
            _ = memory.renew(file, &read);
        }
        snapshot.settle_folders();
        Ok(snapshot)
    }

    /// Names what a commit would contain, as it would be on disk here. In a hook of a commit in
    /// progress, that is what this commit will contain. It fails when [`snapshot`](Self::snapshot) does.
    pub fn staged(&self) -> Result<Snapshot, Error> {
        let commit = self.read_index(&self.next_index)?;
        if let Some(entry) = commit.entries.iter().find(|it| it.in_conflict) {
            return Err(Error::cannot_name(&entry.path, "a merge left it in conflict"));
        }
        let memory = recall(self.names.as_deref());
        let files = files::as_committed(self, &Names::new(&memory), &commit, &commit, &self.next_index)?;
        Ok(files.name(self, false)?.0)
    }

    /// Names what is in the last commit, as it would be on disk here. It fails when [`snapshot`](Self::snapshot) does.
    pub fn committed(&self) -> Result<Snapshot, Error> {
        let (commit, seen) = (self.files_of("HEAD")?, self.read_index(&self.index)?);
        let memory = recall(self.names.as_deref());
        let files = files::as_committed(self, &Names::new(&memory), &commit, &seen, &self.index)?;
        Ok(files.name(self, false)?.0)
    }

    /// The last commit, and how it came to be the last one, in the words of Git. For example `commit (amend): …`.
    pub fn last_step(&self) -> Result<(String, String), Error> {
        let format = "--format=%H%n%gs";
        let said = self.git.ask(&self.root, ["log", "--walk-reflogs", "-1", "--no-show-signature", format, "HEAD"])?;
        let said = String::from_utf8_lossy(&said);
        let (commit, how) = said.split_once('\n').unwrap_or_default();
        Ok((commit.into(), how.trim_end().into()))
    }

    /// Its variables, for other tools that somebody starts at the top.
    pub(crate) fn shell(&self) -> Shell<'_> {
        Shell { variables: &self.git.environment, dir: &self.root }
    }

    /// The files of a commit of this repository.
    pub(crate) fn commit(&self, commit: Oid) -> Result<Index, Error> {
        self.files_of(&commit.to_hex(self.format))
    }

    fn files_of(&self, commit: &str) -> Result<Index, Error> {
        let listing = self.git.ask(&self.root, ["ls-tree", "-r", "-z", "--full-tree", commit])?;
        Index::from_commit(&listing).ok_or_else(|| {
            Error::cannot_name(b".git", "a commit has a path that Git would not write, or Git lists it in a new way")
        })
    }

    /// The submodule at a path, which has to be there.
    pub(crate) fn submodule(&self, path: &[u8]) -> Result<Self, Error> {
        let mut submodules = self.submodules.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = submodules.get(path) {
            return Ok(known.clone());
        }
        let root = self.root.join(OsStr::from_bytes(path));
        let submodule = Self::find_with(&self.git, &root)?;
        if submodule.root != root || submodule.format != self.format {
            let reason = "this submodule has its files somewhere else, or other names for contents";
            return Err(Error::cannot_name(path, reason));
        }
        submodules.insert(path.into(), submodule.clone());
        Ok(submodule)
    }

    /// The repository that has a file, this one or that of a submodule, and the path of the file in it.
    pub(crate) fn owner<'a>(&self, path: &'a [u8]) -> (Self, &'a [u8]) {
        let submodules = self.submodules.lock().unwrap_or_else(PoisonError::into_inner);
        let below = |name: &Vec<u8>| path.strip_prefix(&name[..])?.strip_prefix(b"/");
        match submodules.iter().find_map(|(name, submodule)| Some((submodule, below(name)?))) {
            Some((submodule, path)) => submodule.owner(path),
            None => (self.clone(), path),
        }
    }

    /// Reads what Git keeps of some files, each one from the repository that has it, in the same order. Some may not
    /// be there.
    pub(crate) fn stored(&self, files: &[(&[u8], Oid)]) -> Result<Vec<Option<Vec<u8>>>, Error> {
        let mut by_owner: BTreeMap<PathBuf, (Self, Vec<usize>)> = BTreeMap::new();
        for (at, (path, _)) in files.iter().enumerate() {
            let (owner, _) = self.owner(path);
            by_owner.entry(owner.root.clone()).or_insert_with(|| (owner, Vec::new())).1.push(at);
        }
        let mut contents = vec![None; files.len()];
        for (owner, places) in by_owner.into_values() {
            let names: Vec<_> = places.iter().map(|at| files[*at].1).collect();
            let found = stored(&owner.git, &owner.root, &names, owner.format)?;
            places.into_iter().zip(found).for_each(|(at, content)| contents[at] = content);
        }
        Ok(contents)
    }

    pub(crate) fn read_index(&self, path: &Path) -> Result<Index, Error> {
        if let Some(index) = Index::read(path, self.format)? {
            return Ok(index);
        }
        let git = self.git.with_index(path);
        let listing = git.ask(&self.root, ["ls-files", "-z", "--stage", "--debug"])?;
        Index::from_git(&listing)
            .ok_or_else(|| Error::cannot_name(b".git/index", "neither we nor this Git can list it"))
    }

    /// The files that Git may change on the way to a commit or from it.
    pub(crate) fn converted(
        &self,
        way: Way,
        index_path: &Path,
        index: &Index,
        look: &Look,
    ) -> Result<Converted, Error> {
        // Git reads these from the index when they are not on disk.
        let is_missing = |(entry, stat): (&Entry, &Option<Stat>)| {
            stat.is_none() && (entry.path == b".gitattributes" || entry.path.ends_with(b"/.gitattributes"))
        };
        let is_any_missing = index.entries.iter().zip(&look.tracked).any(is_missing);
        let attributes = self.settings.attribute_files.as_ref().filter(|_| !is_any_missing);
        let files: Option<Vec<_>> = attributes.map(|elsewhere| {
            let here = look.attributes.iter().map(|it| self.root.join(OsStr::from_bytes(it)));
            here.chain(elsewhere.iter().map(|it| self.root.join(it))).chain([self.attributes.clone()]).collect()
        });
        converted(way, &self.settings, files.as_deref(), &self.git.with_index(index_path), &self.root)
    }
}

/// The index of the commit in progress, unless that commit is in another repository.
fn of_commit(index: &Path, git_dir: &Path) -> Result<Option<PathBuf>, Error> {
    let real = |it: &Path| there(it, fs::canonicalize(it));
    let look = |it: &Path| there(it, fs::metadata(it));
    let place = index.parent().unwrap_or(index);
    let (Some(theirs), Some(ours)) = (real(place)?, real(git_dir)?) else { return Ok(None) };
    let is_there = look(index)?.is_some_and(|it| it.is_file());
    Ok((theirs == ours || is_there && look(&place.join("HEAD"))?.is_none()).then(|| index.into()))
}
