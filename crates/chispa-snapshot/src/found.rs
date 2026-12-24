//! Reads those files of a snapshot that nobody knows yet, and finds out what they all need.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use crate::content::Oid;
use crate::memory::{What, Written};
use crate::needs::{Needs, Says};
use crate::original::at_path;
use crate::snapshot::{File, Kind, path};
use crate::stat::Stat;
use crate::tree::{Alias, Tree};
use crate::{Error, Worktree, pool, read};

/// A file that belongs in a snapshot, before anybody has to read it.
pub(crate) struct Found {
    pub path: Vec<u8>,
    /// Decided already, or whatever the disk says.
    pub kind: Option<Kind>,
    /// What the system says of it, if this is what is on disk.
    pub stat: Option<Stat>,
    /// Known already, or to be read.
    pub content: Option<Oid>,
    /// Whether the index alone does not say it, so that it is worth remembering.
    pub is_news: bool,
}

impl Found {
    fn says(&self) -> Option<Says> {
        Says::of(&self.path, self.kind.or_else(|| Kind::of(&self.stat?))?)
    }
}

/// The files with their contents.
pub(crate) struct Known {
    pub files: Vec<(Vec<u8>, File)>,
    /// What they need.
    pub needs: Vec<Needs>,
    /// What is worth remembering of them.
    pub news: Vec<Written>,
}

/// What came of reading one file.
struct Read {
    at: usize,
    file: Option<(Stat, Oid)>,
    needs: Option<Needs>,
}

pub(crate) fn read_all(of: &Worktree, found: Vec<Found>) -> Result<Known, Error> {
    let top = fs::File::open(of.root()).map_err(Error::io(of.root()))?;
    let one = |at: usize| {
        let it = &found[at];
        let says = it.says();
        let mut text = says.map(|_| Vec::new());
        let file = read::read(top.as_fd(), &it.path, of.format, text.as_mut()).map_err(at_path(of.root(), &it.path))?;
        // What will be committed may not be what is on disk.
        let is_it = file.is_some_and(|(_, content)| it.content.is_none_or(|expected| expected == content));
        let read = says.zip(text).filter(|_| is_it);
        let needs = read.map(|(says, text)| Needs::read(Path::new(OsStr::from_bytes(&it.path)), says, &text));
        Ok(Read { at, file, needs })
    };
    let to_read = (0..found.len()).filter(|it| found[*it].content.is_none() || found[*it].says().is_some());
    let to_read: Vec<_> = to_read.collect();
    #[cfg(test)]
    of.read.fetch_add(to_read.len(), std::sync::atomic::Ordering::Relaxed);
    // Several at a time, because taking a task is not free either.
    let some = to_read.chunks(16).map(<[usize]>::to_vec).collect();
    let read = pool::each(some, |some, _| some.into_iter().map(one).collect::<Result<Vec<_>, _>>())?;
    let mut read: BTreeMap<_, _> = read.into_iter().flatten().map(|it| (it.at, it)).collect();

    let (mut files, mut needs, mut news) = (Vec::with_capacity(found.len()), Vec::new(), Vec::new());
    // Those that say something, and what they say is not what somebody has just read.
    let mut open = Vec::new();
    for (at, it) in found.into_iter().enumerate() {
        let (now, read) = read.remove(&at).map_or((None, None), |it| (it.file, it.needs));
        let (stat, content) = match (it.content, now) {
            (Some(content), _) => (it.stat, content),
            // Only what is on disk right now would do, and it is not that any more.
            (None, now) if it.kind.is_some() && now.map(|it| it.0) != it.stat => {
                return Err(Error::Moved(vec![path(it.path)]));
            }
            (None, Some((stat, content))) => (Some(stat), content),
            (None, None) => continue,
        };
        let Some(kind) = it.kind.or_else(|| Kind::of(&stat?)) else { continue };
        let says = Says::of(&it.path, kind);
        // What has to be read each time, nobody has to remember.
        if let Some(stat) = stat.filter(|_| it.is_news && says.is_none()) {
            news.push(Written { path: it.path.clone(), what: What::Content(content), stat });
        }
        match read.filter(|it| Some(it.says) == says) {
            Some(known) => needs.push(known),
            None => open.extend(says.map(|says| Alias { name: path(it.path.clone()), says, at: files.len() })),
        }
        files.push((it.path, File { kind, content, stat }));
    }

    needs.extend(needs_of(of, &files, &open)?);
    let mut asked = 0;
    // Cargo reads some files by other names too, and one of those may lead to more.
    loop {
        let aliases = Tree::new(&files, &needs).aliases(&needs, asked..needs.len())?;
        if aliases.is_empty() {
            break;
        }
        asked = needs.len();
        needs.extend(needs_of(of, &files, &aliases)?);
    }
    needs.sort_by(|one, other| one.from.cmp(&other.from));
    Ok(Known { files, needs, news })
}

/// What some files need by the names that lead to them. It reads them on disk if they still say the same there, and
/// otherwise in Git.
fn needs_of(of: &Worktree, files: &[(Vec<u8>, File)], names: &[Alias]) -> Result<Vec<Needs>, Error> {
    let top = fs::File::open(of.root()).map_err(Error::io(of.root()))?;
    let on_disk = |it: &Alias| {
        let (path, file) = &files[it.at];
        let mut text = Vec::new();
        let read = read::read(top.as_fd(), path, of.format, Some(&mut text)).map_err(at_path(of.root(), path))?;
        Ok(read.filter(|it| it.1 == file.content).map(|_| text))
    };
    #[cfg(test)]
    of.read.fetch_add(names.len(), std::sync::atomic::Ordering::Relaxed);
    let mut texts = names.iter().map(on_disk).collect::<Result<Vec<_>, Error>>()?;
    let elsewhere: Vec<_> = (0..names.len()).filter(|it| texts[*it].is_none()).collect();
    let stored = elsewhere.iter().map(|it| &files[names[*it].at]).map(|(path, file)| (&path[..], file.content));
    let stored = of.stored(&stored.collect::<Vec<_>>())?;
    elsewhere.into_iter().zip(stored).for_each(|(at, text)| texts[at] = text);

    let lost = |(name, file): &(Vec<u8>, File)| match file.stat {
        // It was on disk a moment ago.
        Some(_) => Error::Moved(vec![path(name.clone())]),
        None => Error::cannot_name(name, "Git does not have what is staged"),
    };
    let one = |(it, text): (&Alias, Option<Vec<u8>>)| {
        Ok(Needs::read(&it.name, it.says, &text.ok_or_else(|| lost(&files[it.at]))?))
    };
    names.iter().zip(texts).map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Repo;

    #[test]
    fn a_file_may_become_a_link_after_somebody_saw_it() {
        let repo = Repo::new();
        repo.write("Cargo.toml", "[workspace]\n");
        let look = || Stat::at(fs::File::open(&repo.dir).unwrap(), b"Cargo.toml").unwrap();
        let (path, stat) = (b"Cargo.toml".to_vec(), look());
        repo.remove("Cargo.toml");
        repo.link("Cargo.toml", "elsewhere/manifest");
        let known =
            read_all(&repo.worktree(), vec![Found { path, kind: None, stat, content: None, is_news: true }]).unwrap();
        assert_eq!((known.files[0].1.kind, known.files[0].1.stat), (Kind::Link, look()));
        let [needs] = &known.needs[..] else { panic!("{:?}", known.needs) };
        assert_eq!((needs.says, &needs.paths[0].written), (Says::Link, &"elsewhere/manifest".into()));
    }
}
