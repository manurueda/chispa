//! What a compile looked at, and how that is now in this worktree.
//!
//! The list only has names, so it stays the same after most edits, and from it we can tell what the result
//! of the next compile will be called before anybody makes it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, DirEntry, Metadata};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use crate::arguments::Reason;
use crate::digests::Digests;
use crate::key::Key;
use crate::notes::Notes;
use crate::roots::{PROFILE, Roots, WORKSPACE};
use crate::secret::Secret;
use crate::stamp::{Moment, Stamp, has_same_links};
use crate::watched::Watched;

/// The variables that a compile can see.
pub(crate) type Environment = BTreeMap<String, String>;

/// Everything that a compile looked at.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Inputs(Vec<Input>);

/// Something that a compile looked at, by the name that it has in every worktree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Input {
    /// What is in a file.
    File(String),
    /// The same for one that every worktree shares, and how it was. That spares them reading it.
    Shared(String, Stamp, Digest),
    /// Which names are in a folder.
    Folder(String),
    /// Whether there is something in a place.
    Place(String),
    /// Whether that is a link, and where it leads.
    Link(String),
    Variable(String),
    /// What counts of a program when it runs.
    Program(String),
    /// Whether there is something in a place, and how long it is.
    Size(String),
    /// What a library shows to whoever compiles with it.
    Shows(String),
    /// Which libraries are in a folder.
    Libraries(String),
    /// All the variables that matter.
    Variables,
    /// The date, for whoever goes by it. So that is good for a day.
    Date,
    /// The folder that the worktree is in, for whoever finds something near it.
    Above,
    /// Whether something has this name in any of the folders that the worktree is in, for whoever finds nothing near
    /// it.
    Nowhere(String),
    /// Where this directory of the worktree is in the others, for whoever may have gone from it to them, or the other
    /// way.
    WayUp(String),
    /// Where a folder with this name is on the way to the worktree, for whoever looks at something outside that is
    /// called like that.
    Called(String),
    /// When a file was changed and made, for whoever writes that down.
    Dates(String),
}

/// Where a compile happens.
pub(crate) struct Here<'a> {
    pub roots: &'a Roots,
    pub environment: &'a Environment,
    /// Whether a variable says something to whoever goes through all of them.
    pub matters: fn(&str) -> bool,
    /// Whether it counts who can read a file, write in it or run it. A test can ask for that, and rustc does not.
    pub counts_permissions: bool,
    /// When this is, for whoever goes by the date.
    pub now: Moment,
    pub secret: &'a Secret,
    pub digests: Arc<Digests>,
    pub notes: Notes,
}

impl<'a> Here<'a> {
    pub fn new(roots: &'a Roots, environment: &'a Environment, secret: &'a Secret, notes: Notes) -> Self {
        let (digests, now) = (Arc::default(), Moment::now());
        Self { roots, environment, matters: |_| true, counts_permissions: false, now, secret, digests, notes }
    }
}

/// How a place is when there is nothing.
const EMPTY: &str = "empty";
/// How it is when there is only a link that leads nowhere. Whoever follows links finds nothing, and whoever does not
/// finds one.
const LEADS_NOWHERE: &str = "a link that leads nowhere";

impl Inputs {
    /// Only the first file of a crate, when we know nothing else about it.
    pub fn only(source: &str, roots: &Roots) -> Self {
        Self(vec![Input::File(roots.name(source))])
    }

    /// Lists what a compile looked at and says how it was. It is an error if some of it changed after
    /// `since`, because then the compiler may have seen something else.
    pub fn take(watched: Watched, here: &Here, since: Moment) -> Result<(Self, Digest), Reason> {
        let mut list = Vec::new();
        let mut add =
            |names: &BTreeSet<String>, kind: fn(String) -> Input| list.extend(names.iter().cloned().map(kind));
        add(&watched.files, Input::File);
        add(&watched.folders, Input::Folder);
        add(&watched.present, Input::Place);
        add(&watched.absent, Input::Place);
        add(&watched.links, Input::Link);
        add(&watched.variables, Input::Variable);
        add(&watched.programs, Input::Program);
        add(&watched.sizes, Input::Size);
        add(&watched.dates, Input::Dates);
        add(&watched.shows, Input::Shows);
        add(&watched.libraries, Input::Libraries);
        list.extend(watched.all_variables.then_some(Input::Variables));
        list.extend(watched.date.then_some(Input::Date));
        list.extend(here.around(&list, &watched));
        let is_older =
            |file: &Path| Stamp::of(file).is_ok_and(|it| it.is_older_than(since)) && has_same_links(file, since);
        let is_old_link = |name: &String| {
            let link = here.roots.path(name);
            fs::symlink_metadata(&link).is_ok() && has_same_links(&link, since)
        };
        let (mut inputs, mut state) = (Vec::new(), Key::new("state"));
        for input in list {
            let how = here.look_at(&input).map_err(|error| format!("{input} cannot be read: {error}"))?;
            // After reading, so that a change in the meantime shows too.
            let is_as_it_was = match &input {
                // If somebody has found something there, perhaps it led somewhere then.
                Input::Place(name) if how == LEADS_NOWHERE => !watched.present.contains(name) && is_old_link(name),
                Input::Place(name) => (how != EMPTY) == watched.present.contains(name),
                Input::File(name) | Input::Folder(name) | Input::Program(name) | Input::Shows(name) => {
                    is_older(&here.roots.path(name))
                }
                Input::Dates(name) => is_older(&here.roots.path(name)),
                // We leave things there ourselves, so the date of the folder says nothing. If somebody has taken away a
                // library that was used, that one cannot be read.
                Input::Libraries(name) => entries(&here.roots.path(name), is_library)
                    .is_ok_and(|all| all.iter().all(|it| is_older(&it.path()))),
                Input::Size(name) => {
                    let place = here.roots.path(name);
                    fs::metadata(&place).is_ok_and(|it| !it.is_file() || is_older(&place))
                }
                Input::Link(name) => is_old_link(name),
                Input::Date => since.dates() == here.now.dates(),
                Input::Shared(..) | Input::Variable(_) | Input::Variables => true,
                Input::Above | Input::Nowhere(_) | Input::WayUp(_) | Input::Called(_) => true,
            };
            if !is_as_it_was {
                return Err(format!("{input} changed while compiling"));
            }
            state.add(&input.to_string(), &how);
            inputs.push(input.with_stamp(&here.notes));
        }
        if let Some(twin) = watched.twins.iter().find(|it| !is_older(&here.roots.path(it))) {
            return Err(format!("{twin} came while compiling"));
        }
        match here.moved(inputs.iter().filter_map(Input::place).chain(watched.twins.iter().map(String::as_str)), since)
        {
            Some(folder) => Err(format!("./{folder} may have been moved while compiling")),
            None => Ok((Self(inputs), state.digest())),
        }
    }

    /// Says how all of it is here now.
    pub fn state(&self, here: &Here) -> Digest {
        let mut state = Key::new("state");
        for input in &self.0 {
            let name = input.to_string();
            // Nobody has taken anything that was like this, so nothing is found.
            let how = here.look_at(input).unwrap_or_else(|_| {
                here.notes.add(&name, Digest::of(b""));
                "a mystery".into()
            });
            state.add(&name, &how);
        }
        state.digest()
    }

    /// The rest of the list for quick answers, without the contents of these files.
    pub fn without(&self, files: &BTreeSet<String>) -> Self {
        let is_one = |it: &Input| matches!(it, Input::File(name) | Input::Shared(name, ..) if files.contains(name));
        Self(self.without_dates().filter(|it| !is_one(it)).cloned().collect())
    }

    /// What counts for a quick answer. A program with the dates of before does the same, and whoever has the answer
    /// confirmed gets the right ones.
    fn without_dates(&self) -> impl Iterator<Item = &Input> {
        self.0.iter().filter(|it| !matches!(it, Input::Dates(_)))
    }

    /// The files whose contents count.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.0.iter().filter_map(|it| match it {
            Input::File(name) | Input::Shared(name, ..) => Some(name.as_str()),
            _ => None,
        })
    }

    /// All of them, in words.
    pub fn names(&self) -> impl Iterator<Item = String> {
        self.0.iter().map(Input::to_string)
    }

    /// The same list for quick answers, with other files in the place of these.
    pub fn with_files(&self, instead: impl Fn(&str) -> String) -> Self {
        let change = |it: &Input| match it {
            Input::File(name) => Input::File(instead(name)),
            other => other.clone(),
        };
        Self(self.without_dates().map(change).collect())
    }

    /// The same list, if we had to read a file that every worktree shares and the next ones do not have to.
    pub fn renewed(&self, notes: &Notes) -> Option<Self> {
        let renewed = Self(self.0.iter().cloned().map(|it| it.with_stamp(notes)).collect());
        (renewed != *self).then_some(renewed)
    }
}

impl Input {
    /// The name of it, if it is somewhere.
    fn place(&self) -> Option<&str> {
        match self {
            Self::File(name) | Self::Shared(name, ..) | Self::Folder(name) | Self::Place(name) => Some(name),
            Self::Link(name) | Self::Program(name) | Self::Size(name) | Self::Dates(name) => Some(name),
            Self::Shows(name) | Self::Libraries(name) => Some(name),
            Self::Variable(_) | Self::Variables | Self::Date => None,
            Self::Above | Self::Nowhere(_) | Self::WayUp(_) | Self::Called(_) => None,
        }
    }

    /// Adds how it is to the name of a file that every worktree shares.
    fn with_stamp(self, notes: &Notes) -> Self {
        let (Self::File(name) | Self::Shared(name, ..)) = &self else { return self };
        match notes.stamped(name).filter(|_| name.starts_with('/')) {
            Some((stamp, digest)) => Self::Shared(name.clone(), stamp, digest),
            None => self,
        }
    }
}

/// In words that a person understands before "changed".
impl fmt::Display for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(name) | Self::Shared(name, ..) => write!(f, "{name}"),
            Self::Folder(name) => write!(f, "the list of files in ./{name}"),
            Self::Place(name) => write!(f, "the existence of {name}"),
            Self::Link(name) => write!(f, "the place where {name} leads"),
            Self::Variable(name) => write!(f, "the variable {name}"),
            Self::Program(name) => write!(f, "the program {name}"),
            Self::Size(name) => write!(f, "the size of {name}"),
            Self::Dates(name) => write!(f, "the date of {name}"),
            Self::Shows(name) => write!(f, "what {name} shows"),
            Self::Libraries(name) => write!(f, "the list of libraries in ./{name}"),
            Self::Variables => f.write_str("some variable"),
            Self::Date => f.write_str("the date"),
            Self::Above => f.write_str("the folder of the worktree"),
            Self::Nowhere(name) => write!(f, "the existence of {name} above the worktree"),
            Self::WayUp(name) => write!(f, "the way up from {name}"),
            Self::Called(name) => write!(f, "the place of {name} in the path of the worktree"),
        }
    }
}

impl Here<'_> {
    /// What else counts if somebody has looked at something [near](Roots::is_near) the worktree. We see where they got,
    /// and not how. If they went up from the worktree, the same steps lead somewhere else from another folder. What
    /// they did not find there may be there too. And anywhere outside, near or not, they can have looked for something
    /// with the name of the worktree.
    fn around(&self, list: &[Input], watched: &Watched) -> Vec<Input> {
        let near = list.iter().filter_map(Input::place).filter(|it| self.roots.is_near(it));
        let (missing, found): (Vec<_>, Vec<_>) = near.partition(|it| watched.absent.contains(*it));
        let names: BTreeSet<_> = missing.into_iter().flat_map(|it| self.roots.names_from_above(it)).collect();
        let is_above = found.into_iter().any(|it| !self.is_told(it, watched));
        let nowhere = names.into_iter().map(|it| Input::Nowhere(it.into()));
        let called: BTreeSet<_> =
            list.iter().filter_map(Input::place).flat_map(|it| self.roots.called_after(it)).collect();
        let called = called.into_iter().map(|it| Input::Called(it.into()));
        nowhere.chain(is_above.then_some(Input::Above)).chain(self.ways_up(list, watched)).chain(called).collect()
    }

    /// The same inside the worktree, where these directories are not always in the same place. The names of what is
    /// around the workspace say that somebody may have gone up from there. Whoever goes up from the profile has asked
    /// before where that is, and whoever gets there without asking has come from the worktree.
    fn ways_up(&self, list: &[Input], watched: &Watched) -> impl Iterator<Item = Input> {
        let is_around = |it: &str| it.starts_with('<') && !it.starts_with(PROFILE);
        let from_workspace = list.iter().filter_map(Input::place).any(is_around);
        let told = self.told(watched).map(|it| self.roots.neutral(&self.roots.given(it)));
        let told: Vec<_> = told.filter(|it| it.contains(PROFILE)).collect();
        let goes_up = watched.leaves_profile && !told.is_empty();
        let goes_down = watched.in_profile.iter().any(|place| !told.iter().any(|it| Path::new(place).starts_with(it)));
        let ways = [(from_workspace, WORKSPACE), (goes_up || goes_down, PROFILE)];
        ways.into_iter().filter(|it| it.0).map(|it| Input::WayUp(it.1.into()))
    }

    /// Whether a variable that somebody asked for leads to a place, as `PATH` does to a program. If the worktree is in
    /// that place too, as it is in `HOME`, nobody knows whether it was the variable.
    fn is_told(&self, place: &str, watched: &Watched) -> bool {
        let leads = |it: &str| {
            let is_above = || self.roots.folders().any(|folder| folder == Path::new(it));
            it.starts_with('/') && Path::new(place).starts_with(it) && !is_above()
        };
        self.told(watched).any(|value| value.split(':').any(leads))
    }

    /// The values of the variables that somebody asked for.
    fn told<'a>(&'a self, watched: &'a Watched) -> impl Iterator<Item = &'a str> {
        let is_known = |name: &str| watched.variables.contains(name) || (watched.all_variables && (self.matters)(name));
        self.environment.iter().filter(move |(name, _)| is_known(name)).map(|(_, value)| value.as_str())
    }

    /// How something is here. Different states never have the same text.
    fn look_at(&self, input: &Input) -> io::Result<String> {
        let how = match input {
            Input::File(name) => return self.file(name, None),
            Input::Shared(name, stamp, digest) => return self.file(name, Some((*stamp, *digest))),
            Input::Folder(name) => return self.names(input, name, |_| true),
            Input::Libraries(name) => return self.names(input, name, is_library),
            Input::Place(name) => kind(&self.roots.path(name)).into(),
            Input::Link(name) => {
                let link = self.roots.path(name);
                let text = |end: io::Result<PathBuf>| end.unwrap_or_default().into_os_string().into_string();
                let ends = [text(fs::read_link(&link)), text(fs::canonicalize(&link))];
                let [Ok(next), Ok(last)] = ends.map(|it| it.map(|it| self.roots.neutral(&it))) else {
                    return Err(io::Error::other("it leads to a name that is not text"));
                };
                format!("{} {:?}", kind(&link), [next, last])
            }
            Input::Variable(name) => match self.environment.get(name) {
                Some(value) => self.secret.digest(&self.roots.neutral(value))?.to_string(),
                None => "not set".into(),
            },
            Input::Program(name) => self.digests.of_what_runs(&self.roots.path(name), self.roots)?.to_string(),
            Input::Shows(name) => self.digests.of_what_shows(&self.roots.path(name))?.to_string(),
            Input::Size(name) => {
                let place = self.roots.path(name);
                let about = fs::metadata(&place).ok();
                let size = about.as_ref().filter(|it| it.is_file()).map(Metadata::len);
                let permissions = about.map_or_else(String::new, |it| self.permissions(&it));
                format!("{} {size:?}{permissions}", kind(&place))
            }
            Input::Dates(name) => {
                let about = fs::metadata(self.roots.path(name))?;
                format!("{:?}", [about.modified().ok(), about.created().ok()])
            }
            Input::Variables => {
                let all = self.environment.iter().filter(|(name, _)| (self.matters)(name));
                let all: Vec<_> = all.map(|(name, value)| (name, self.roots.neutral(value))).collect();
                self.secret.digest(&format!("{all:?}"))?.to_string()
            }
            Input::Date => format!("{:?}", self.now.dates()),
            Input::Nowhere(name) if self.roots.folders().all(|it| kind(&it.join(name)) == EMPTY) => EMPTY.into(),
            Input::Above | Input::Nowhere(_) => format!("{:?}", self.roots.parents().collect::<Vec<_>>()),
            Input::WayUp(name) => format!("{:?}", self.roots.way_up(name)),
            Input::Called(name) => format!("{:?}", self.roots.where_called(name)),
        };
        self.notes.add(&input.to_string(), Digest::of(how.as_bytes()));
        Ok(how)
    }

    /// A folder that may have taken the place of another one since a moment, of those that lead to these. The files in
    /// such a one keep their times. It has a new one itself, and so does the folder that it is in. Whoever saves a file
    /// changes only the folder where that is.
    fn moved<'a>(&self, places: impl Iterator<Item = &'a str>, since: Moment) -> Option<String> {
        let is_new = |it: io::Result<Metadata>| it.is_ok_and(|it| !Stamp::new(&it).is_older_than(since));
        let is_moved = |it: &PathBuf| {
            is_new(fs::symlink_metadata(it)) && it.parent().is_some_and(|parent| is_new(fs::metadata(parent)))
        };
        let folders: BTreeSet<_> = places.flat_map(|it| self.roots.leading_to(it)).collect();
        // The deepest one comes last, and says most.
        folders.iter().rfind(|it| is_moved(it)).map(|it| self.roots.name(&it.to_string_lossy()))
    }

    /// Which names that somebody wants are in a folder. If it is outside, those that are called after the worktree
    /// count twice: whoever looks for them finds others from another worktree, or nothing.
    fn names(&self, input: &Input, folder: &str, is_wanted: fn(&[u8]) -> bool) -> io::Result<String> {
        let place = self.roots.path(folder);
        let digest = self.notes.digest(&input.to_string(), Stamp::of(&place)?, || names(&place, is_wanted))?;
        if self.roots.outside(folder).is_none() {
            return Ok(digest.to_string());
        }
        let is_called = |it: &DirEntry| !self.roots.called_after(&it.path().to_string_lossy()).is_empty();
        let all = entries(&place, is_wanted)?;
        let called: BTreeSet<_> = all.iter().filter(|it| is_called(it)).map(DirEntry::file_name).collect();
        Ok(format!("{digest} {called:?}"))
    }

    /// What is in a file.
    pub fn content(&self, name: &str) -> io::Result<Digest> {
        let place = self.roots.path(name);
        self.content_at(name, &place, &of_a_file(&place)?)
    }

    /// The same, if we know already where it is and how.
    fn content_at(&self, name: &str, place: &Path, about: &Metadata) -> io::Result<Digest> {
        // Many crates ask for what Cargo makes. For a source only its own does, and that one has its notes.
        let is_made = name.starts_with(PROFILE);
        let read = || if is_made { self.digests.of(place) } else { Digest::of_file(place) };
        self.notes.digest(name, Stamp::new(about), read)
    }

    /// What is in a file, and who can use it if that counts. `known` is how one that every worktree shares was before,
    /// and what was in it. The name of such a one is its path.
    fn file(&self, name: &str, known: Option<(Stamp, Digest)>) -> io::Result<String> {
        let place = if known.is_some() { name.into() } else { self.roots.path(name) };
        let about = of_a_file(&place)?;
        let same = known.filter(|it| it.0 == Stamp::new(&about)).map(|it| it.1);
        let digest = same.map_or_else(|| self.content_at(name, &place, &about), Ok)?;
        Ok(format!("{digest}{}", self.permissions(&about)))
    }

    /// Who can use something, if that counts. An editor that writes a file again can forget who could run it.
    fn permissions(&self, about: &Metadata) -> String {
        if self.counts_permissions { format!(" {:o}", about.mode() & 0o7777) } else { String::new() }
    }
}

/// What a source says. Somebody may have written its name with something else in mind.
pub(crate) fn read(source: &Path) -> io::Result<Vec<u8>> {
    of_a_file(source).and_then(|_| fs::read(source))
}

/// How a file is. To read anything else could take forever, and it would say something else every time.
fn of_a_file(place: &Path) -> io::Result<Metadata> {
    let metadata = fs::metadata(place)?;
    if metadata.is_file() { Ok(metadata) } else { Err(io::Error::other("it is not a file")) }
}

/// What there is in a place.
fn kind(place: &Path) -> &'static str {
    match fs::metadata(place) {
        Err(_) if place.is_symlink() => LEADS_NOWHERE,
        Err(_) => EMPTY,
        Ok(it) if it.is_file() => "a file",
        Ok(it) if it.is_dir() => "a folder",
        Ok(_) => "a device",
    }
}

/// The digest of the names in a folder that somebody wants. Whoever reads the names also hears which ones are folders
/// and links.
fn names(folder: &Path, is_wanted: fn(&[u8]) -> bool) -> io::Result<Digest> {
    let name = |it: DirEntry| {
        let (mut name, kind) = (it.file_name().into_vec(), it.file_type()?);
        name.extend([b'/', kind.is_dir().into(), kind.is_symlink().into()]);
        Ok(name)
    };
    let mut names = entries(folder, is_wanted)?.into_iter().map(name).collect::<io::Result<Vec<_>>>()?;
    names.sort_unstable();
    Ok(Digest::of(&names.join(&0)))
}

/// What there is in a folder that somebody wants.
fn entries(folder: &Path, is_wanted: fn(&[u8]) -> bool) -> io::Result<Vec<DirEntry>> {
    let mut all = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    all.retain(|it| is_wanted(it.file_name().as_bytes()));
    Ok(all)
}

/// Whether rustc could take it for a library. Next to them there are files that it does not look at, some of them ours.
fn is_library(name: &[u8]) -> bool {
    name.starts_with(b"lib") && [&b".rlib"[..], b".rmeta", b".dylib", b".so", b".a"].iter().any(|it| name.ends_with(it))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ffi::OsStr;
    use std::fs::File;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::thread::sleep;
    use std::time::{Duration, UNIX_EPOCH};

    use tempfile::TempDir;

    use super::*;
    use crate::arguments::Compile;
    use crate::dep_info::DepInfo;
    use crate::rlib::testing::library;
    use crate::shared::Shared;

    /// Two worktrees with the same small crate, and a file for both.
    struct Desk {
        dir: TempDir,
        secret: Secret,
        is_tomorrow: Cell<bool>,
        counts_permissions: Cell<bool>,
    }

    impl Desk {
        fn new() -> Self {
            // As the system says where a program runs: without links.
            let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
            for worktree in ["one", "two"] {
                for (file, text) in
                    [("lib.rs", "mod parser;"), ("parser.rs", "fn x() {}"), ("sql/1.sql", "create"), ("TODO", "")]
                {
                    let path = dir.path().join(worktree).join("leaf/src").join(file);
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    fs::write(path, text).unwrap();
                }
                fs::create_dir(dir.path().join(worktree).join("leaf/docs")).unwrap();
                symlink("docs", dir.path().join(worktree).join("leaf/now")).unwrap();
            }
            fs::write(dir.path().join("shared.rs"), "for both").unwrap();
            sleep(Duration::from_millis(20));
            let secret = Secret::new(dir.path().join("secret"));
            Self { dir, secret, is_tomorrow: Cell::new(false), counts_permissions: Cell::new(false) }
        }

        fn path(&self, worktree: &str, file: &str) -> PathBuf {
            self.dir.path().join(worktree).join("leaf/src").join(file)
        }

        fn shared(&self) -> String {
            self.dir.path().join("shared.rs").display().to_string()
        }

        fn at<T>(&self, worktree: &str, variables: &[(&str, &str)], then: impl FnOnce(&Here) -> T) -> T {
            let here = self.dir.path().join(worktree);
            let roots = Roots::of_member(&here);
            let environment = variables.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
            let notes = Notes::new(here.join("notes"));
            let mut here = Here::new(&roots, &environment, &self.secret, notes);
            here.matters = |it| it != "SESSION";
            here.counts_permissions = self.counts_permissions.get();
            if self.is_tomorrow.get() {
                here.now = here.now.a_day_later();
            }
            then(&here)
        }

        /// What a compile in the first worktree looked at, and how it was.
        fn take(&self, variables: &[(&str, &str)]) -> (Inputs, Digest) {
            let owned = |list: &[&str]| list.iter().map(|it| it.to_string()).collect();
            let watched = Watched {
                files: owned(&["leaf/src/lib.rs", "leaf/src/parser.rs", "leaf/src/sql/1.sql", &self.shared()]),
                folders: owned(&["leaf/src", "leaf/src/sql"]),
                present: owned(&["leaf/docs"]),
                absent: owned(&["leaf/src/parser/mod.rs"]),
                links: owned(&["leaf/now"]),
                variables: owned(&["VERSION", "HOME_OF_IT", "NOT_SET"]),
                ..Watched::default()
            };
            self.at("one", variables, |here| Inputs::take(watched, here, Moment::now()).unwrap())
        }

        /// How that is in a worktree.
        fn state(&self, inputs: &Inputs, worktree: &str, variables: &[(&str, &str)]) -> Digest {
            self.at(worktree, variables, |here| inputs.state(here))
        }
    }

    #[test]
    fn the_same_things_are_the_same_in_another_worktree() {
        let desk = Desk::new();
        let home = |worktree: &str| desk.dir.path().join(worktree).join("leaf").display().to_string();
        let (inputs, state) = desk.take(&[("VERSION", "1"), ("HOME_OF_IT", &home("one"))]);
        assert_eq!(desk.state(&inputs, "one", &[("VERSION", "1"), ("HOME_OF_IT", &home("one"))]), state);
        assert_eq!(desk.state(&inputs, "two", &[("VERSION", "1"), ("HOME_OF_IT", &home("two"))]), state);
        assert_ne!(desk.state(&inputs, "two", &[("VERSION", "1"), ("HOME_OF_IT", &home("one"))]), state);
    }

    #[test]
    fn every_kind_of_change_is_seen_and_has_a_name() {
        type Change = fn(&Desk);
        let changes: [(&str, Change); 13] = [
            ("leaf/src/parser.rs", |desk| fs::write(desk.path("two", "parser.rs"), "fn y() {}").unwrap()),
            ("leaf/src/parser.rs", |desk| fs::remove_file(desk.path("two", "parser.rs")).unwrap()),
            ("the existence of leaf/src/parser/mod.rs", |desk| {
                fs::create_dir(desk.path("two", "parser")).unwrap();
                fs::write(desk.path("two", "parser/mod.rs"), "").unwrap();
            }),
            ("the existence of leaf/src/parser/mod.rs", |desk| {
                fs::create_dir(desk.path("two", "parser")).unwrap();
                symlink("nothing", desk.path("two", "parser/mod.rs")).unwrap();
            }),
            ("the list of files in ./leaf/src/sql", |desk| fs::write(desk.path("two", "sql/2.sql"), "drop").unwrap()),
            // Whoever lists a folder sees what the system and editors leave there too.
            ("the list of files in ./leaf/src/sql", |desk| fs::write(desk.path("two", "sql/.DS_Store"), "").unwrap()),
            ("leaf/src/sql/1.sql", |desk| {
                fs::rename(desk.path("two", "sql/1.sql"), desk.path("two", "sql/0.sql")).unwrap();
            }),
            ("the list of files in ./leaf/src", |desk| fs::create_dir(desk.path("two", "assets")).unwrap()),
            ("the existence of leaf/docs", |desk| fs::remove_dir(desk.path("two", "../docs")).unwrap()),
            ("the existence of leaf/docs", |desk| {
                fs::remove_dir(desk.path("two", "../docs")).unwrap();
                fs::write(desk.path("two", "../docs"), "").unwrap();
            }),
            ("the list of files in ./leaf/src", |desk| {
                fs::remove_file(desk.path("two", "TODO")).unwrap();
                symlink("../docs", desk.path("two", "TODO")).unwrap();
            }),
            ("the list of files in ./leaf/src", |desk| {
                fs::remove_file(desk.path("two", "TODO")).unwrap();
                fs::create_dir(desk.path("two", "TODO")).unwrap();
            }),
            ("the place where leaf/now leads", |desk| {
                fs::remove_file(desk.path("two", "../now")).unwrap();
                symlink("src", desk.path("two", "../now")).unwrap();
            }),
        ];
        for (what, change) in changes {
            let desk = Desk::new();
            let (inputs, state) = desk.take(&[]);
            desk.at("two", &[], |here| {
                assert_eq!(inputs.state(here), state);
                here.notes.save().unwrap();
            });
            change(&desk);
            desk.at("two", &[], |here| {
                assert_ne!(inputs.state(here), state, "{what}");
                assert_eq!(here.notes.difference().as_deref(), Some(what));
            });
            assert_eq!(desk.state(&inputs, "one", &[]), state);
        }
    }

    /// Whoever follows links finds nothing there, and whoever does not finds one.
    #[test]
    fn a_link_that_leads_nowhere_is_not_the_same_as_nothing() {
        let desk = Desk::new();
        let link = |worktree: &str| symlink("nothing", desk.path(worktree, "loose")).unwrap();
        ["one", "two"].into_iter().for_each(link);
        let started = Moment::now();
        sleep(Duration::from_millis(20));
        let place = || ["leaf/src/loose".into()].into();
        let missed = || Watched { absent: place(), ..Watched::default() };
        let take = |watched, since| desk.at("one", &[], |here| Inputs::take(watched, here, since));
        let (inputs, state) = take(missed(), Moment::now()).unwrap();
        assert_eq!(desk.state(&inputs, "two", &[]), state);
        fs::write(desk.path("two", "nothing"), "").unwrap();
        assert_ne!(desk.state(&inputs, "two", &[]), state, "now it leads somewhere");
        fs::remove_file(desk.path("two", "nothing")).unwrap();
        fs::remove_file(desk.path("two", "loose")).unwrap();
        assert_ne!(desk.state(&inputs, "two", &[]), state, "now there is nothing");

        let is_other = |taken: Result<(Inputs, Digest), Reason>| taken.unwrap_err().contains("changed while compiling");
        let found = Watched { present: place(), ..Watched::default() };
        assert!(is_other(take(found, Moment::now())), "perhaps it led somewhere");
        fs::remove_file(desk.path("one", "loose")).unwrap();
        link("one");
        assert!(is_other(take(missed(), started)), "perhaps there was nothing");
    }

    /// What only a program that runs can look at.
    #[test]
    fn what_a_program_goes_by_is_seen_and_has_a_name() {
        const PROGRAM: &str = "target/debug/leaf";
        type Variables = &'static [(&'static str, &'static str)];
        type Change = fn(&Desk);
        let same: Variables = &[("VERSION", "1"), ("SESSION", "7")];
        let changes: [(&str, Variables, Change); 12] = [
            ("", &[("VERSION", "1"), ("SESSION", "another")], |_| ()),
            ("", same, |desk| fs::write(desk.path("two", "TODO"), "tea").unwrap()),
            ("the size of leaf/src/TODO", same, |desk| fs::write(desk.path("two", "TODO"), "coffee").unwrap()),
            ("the size of leaf/src/TODO", same, |desk| fs::remove_file(desk.path("two", "TODO")).unwrap()),
            ("the size of leaf/docs", same, |desk| fs::remove_dir(desk.path("two", "../docs")).unwrap()),
            ("the program <profile>/leaf", same, |desk| {
                fs::write(desk.path("two", "../../target/debug/leaf"), "").unwrap()
            }),
            ("", same, |desk| fs::write(desk.path("two", "../../target/debug/leaf.launch.chispa"), "ours").unwrap()),
            ("the list of libraries in ./<profile>", same, |desk| {
                fs::write(desk.path("two", "../../target/debug/libmore.rmeta"), "").unwrap()
            }),
            ("what <profile>/libleaf.rlib shows", same, |desk| {
                fs::write(desk.path("two", "../../target/debug/libleaf.rlib"), library("more", "")).unwrap()
            }),
            ("some variable", &[("VERSION", "2")], |_| ()),
            ("some variable", &[("VERSION", "1"), ("ANOTHER", "")], |_| ()),
            ("the date", same, |desk| desk.is_tomorrow.set(true)),
        ];
        for (what, variables, change) in changes {
            let desk = Desk::new();
            for worktree in ["one", "two"] {
                let root = desk.dir.path().join(worktree);
                fs::create_dir_all(root.join("target/debug")).unwrap();
                fs::write(root.join(PROGRAM), format!("code of {}", root.display())).unwrap();
                let library = library("the same", &format!("code of {}", root.display()));
                fs::write(root.join("target/debug/libleaf.rlib"), library).unwrap();
                fs::write(desk.path(worktree, "TODO"), "eat").unwrap();
            }
            sleep(Duration::from_millis(20));
            let watched = Watched {
                programs: ["<profile>/leaf".into()].into(),
                sizes: ["leaf/src/TODO".into(), "leaf/docs".into()].into(),
                shows: ["<profile>/libleaf.rlib".into()].into(),
                libraries: ["<profile>".into()].into(),
                all_variables: true,
                date: true,
                ..Watched::default()
            };
            let (inputs, state) = desk.at("one", same, |here| Inputs::take(watched, here, Moment::now()).unwrap());
            desk.at("two", same, |here| {
                assert_eq!(inputs.state(here), state);
                here.notes.save().unwrap();
            });
            change(&desk);
            desk.at("two", variables, |here| {
                assert_eq!(inputs.state(here) == state, what.is_empty(), "{what}");
                assert_eq!(here.notes.difference().unwrap_or_default(), what);
            });
        }
    }

    /// A test can ask who can run a script. rustc never does, and nobody wants to compile something again for that.
    #[test]
    fn who_can_use_something_counts_only_where_somebody_says_so() {
        for counts in [false, true] {
            let desk = Desk::new();
            desk.counts_permissions.set(counts);
            let watched = Watched {
                files: ["leaf/src/lib.rs".into(), desk.shared()].into(),
                sizes: ["leaf/src/TODO".into(), "leaf/docs".into()].into(),
                ..Watched::default()
            };
            let (inputs, state) = desk.at("one", &[], |here| Inputs::take(watched, here, Moment::now()).unwrap());
            let places = ["lib.rs", "TODO", "../docs"].map(|it| desk.path("two", it));
            for place in places.into_iter().chain([desk.shared().into()]) {
                let before = fs::metadata(&place).unwrap().permissions();
                fs::set_permissions(&place, fs::Permissions::from_mode(0o700)).unwrap();
                assert_eq!(desk.state(&inputs, "two", &[]) == state, !counts, "{}", place.display());
                fs::set_permissions(&place, before).unwrap();
                assert_eq!(desk.state(&inputs, "two", &[]), state, "{} is as it was", place.display());
            }
        }
    }

    /// If there is one more, rustc may take that one, or not know which.
    #[test]
    fn a_library_of_any_kind_that_appears_is_seen() {
        let desk = Desk::new();
        let watched = Watched { libraries: ["leaf/src".into()].into(), ..Watched::default() };
        let (inputs, state) = desk.at("one", &[], |here| Inputs::take(watched, here, Moment::now()).unwrap());
        for library in ["libz.a", "libz.dylib", "libz.rlib", "libz.rmeta", "libz.so"] {
            fs::write(desk.path("two", library), "").unwrap();
            assert_ne!(desk.state(&inputs, "two", &[]), state, "{library}");
            fs::remove_file(desk.path("two", library)).unwrap();
        }
        assert_eq!(desk.state(&inputs, "two", &[]), state);
    }

    /// Moves the second worktree to another folder, a deeper one.
    fn move_away(desk: &Desk) {
        fs::create_dir_all(desk.dir.path().join("others/deep")).unwrap();
        fs::rename(desk.dir.path().join("two"), desk.dir.path().join("others/deep/two")).unwrap();
    }

    #[test]
    fn whoever_goes_up_and_finds_nothing_finds_nothing_from_another_folder() {
        let all: [fn(&Path) -> io::Result<()>; 2] = [|it| symlink("nothing", it), |it| fs::write(it, "")];
        for found in ["others/.env", "others/deep/shared/words.txt", "others/shared/words.txt", "shared/words.txt"] {
            let desk = Desk::new();
            let absent = [".env", "shared/words.txt"].map(|it| desk.dir.path().join(it).display().to_string());
            let watched = Watched { absent: absent.into(), ..Watched::default() };
            let (inputs, state) = desk.at("one", &[], |here| Inputs::take(watched, here, Moment::now()).unwrap());
            move_away(&desk);
            assert_eq!(desk.state(&inputs, "others/deep/two", &[]), state);
            let found = desk.dir.path().join(found);
            fs::create_dir_all(found.parent().unwrap()).unwrap();
            for put in all {
                put(&found).unwrap();
                assert_ne!(desk.state(&inputs, "others/deep/two", &[]), state, "{}", found.display());
                let is_shared = found == desk.dir.path().join("shared/words.txt");
                assert_eq!(desk.state(&inputs, "one", &[]) == state, !is_shared);
                fs::remove_file(&found).unwrap();
            }
        }
    }

    #[test]
    fn what_a_variable_leads_to_is_in_the_same_place_for_all() {
        let desk = Desk::new();
        let place = |name: &str| desk.dir.path().join(name).display().to_string();
        fs::create_dir_all(place("tools/bin")).unwrap();
        fs::write(place("tools/bin/cc"), "").unwrap();
        move_away(&desk);
        let path = format!("/usr/bin:{}", place("tools/bin"));
        let home = place("");
        let variables = [("PATH", &*path), ("HOME", home.trim_end_matches('/')), ("SESSION", &path), ("EMPTY", "")];
        let is_same = |asked: &[&str], all_variables: bool| {
            let variables = &variables[usize::from(all_variables && asked == ["HOME"])..];
            let watched = Watched {
                present: [place("tools/bin/cc")].into(),
                variables: asked.iter().map(|it| it.to_string()).collect(),
                all_variables,
                ..Watched::default()
            };
            let taken = desk.at("one", variables, |here| Inputs::take(watched, here, Moment::now()).unwrap());
            desk.state(&taken.0, "others/deep/two", variables) == taken.1
        };
        assert!(is_same(&["PATH"], false) && is_same(&["HOME", "PATH"], false) && is_same(&[], true));
        assert!(!is_same(&[], false), "nobody asked for it");
        assert!(!is_same(&["HOME"], false), "the worktree is there too");
        assert!(!is_same(&["HOME"], true), "the variable that would say it does not count");
        assert!(!is_same(&["EMPTY"], false), "it leads nowhere");
    }

    /// Whoever takes the name of the worktree from its path looks for another one from another worktree.
    #[test]
    fn what_has_the_name_of_a_worktree_is_only_for_that_one() {
        let desk = Desk::new();
        let place = |name: &str| desk.dir.path().join(name).display().to_string();
        for folder in ["data", "listed", "three"] {
            fs::create_dir(place(folder)).unwrap();
        }
        ["one.txt", "data/words.txt", "listed/two.txt"].iter().for_each(|it| fs::write(place(it), "").unwrap());
        sleep(Duration::from_millis(20));
        let is_same = |watched: Watched, other: &str| {
            let (inputs, state) = desk.at("one", &[], |here| Inputs::take(watched, here, Moment::now()).unwrap());
            assert_eq!(desk.state(&inputs, "one", &[]), state);
            desk.state(&inputs, other, &[]) == state
        };
        let none = Watched::default;
        assert!(!is_same(Watched { files: [place("one.txt")].into(), ..none() }, "two"));
        assert!(!is_same(Watched { files: ["../one.txt".into()].into(), ..none() }, "two"));
        assert!(!is_same(Watched { absent: [place("data/one")].into(), ..none() }, "two"));
        assert!(!is_same(Watched { absent: ["/somewhere/one/else".into()].into(), ..none() }, "two"));
        assert!(is_same(Watched { files: [place("data/words.txt")].into(), ..none() }, "two"));
        let lists = |folder: &str| Watched { folders: [place(folder)].into(), ..none() };
        assert!(is_same(lists("data"), "two"));
        assert!(!is_same(lists("listed"), "two"), "it is there for this one");
        assert!(is_same(lists("listed"), "three"), "and not for this one");
        let (inputs, state) = desk.at("one", &[], |here| Inputs::take(lists("data"), here, Moment::now()).unwrap());
        fs::write(place("data/more.txt"), "").unwrap();
        assert_ne!(desk.state(&inputs, "two", &[]), state, "there is one more for everybody");
    }

    /// Cargo does not build in the same place of every worktree.
    #[test]
    fn whoever_goes_from_where_cargo_builds_to_the_worktree_or_back_finds_the_same_by_the_same_way() {
        let desk = Desk::new();
        let variables = |target: &str| {
            [("OUT_DIR", format!("{target}/debug/build/leaf/2bc67de9803cd479/out")), ("HOME", "/home/a".into())]
                .map(|(name, value)| (name.to_owned(), value))
                .into()
        };
        let at = |target: &str, then: &mut dyn FnMut(&Here)| {
            let (workspace, environment) = (desk.dir.path().join("one"), variables(target));
            let compile = Compile { out_dir: format!("{target}/debug/deps").into(), ..Compile::default() };
            let roots = Roots::new(&workspace, &compile, &Shared::default()).unwrap();
            then(&Here::new(&roots, &environment, &desk.secret, Notes::default()));
        };
        let place = |target: &str| desk.dir.path().join(target).display().to_string();
        let is_same = |asked: &str, in_profile: &[&str], leaves_profile: bool| {
            let looked = Watched {
                files: ["leaf/src/lib.rs".into()].into(),
                variables: [asked.into()].into(),
                in_profile: in_profile.iter().map(|it| it.to_string()).collect(),
                leaves_profile,
                ..Watched::default()
            };
            let (mut looked, mut taken) = (Some(looked), None);
            at(&place("one/target"), &mut |here| {
                taken = Some(Inputs::take(looked.take().unwrap(), here, Moment::now()).unwrap());
            });
            let (inputs, state) = taken.unwrap();
            at(&place("one/target"), &mut |here| assert_eq!(inputs.state(here), state));
            [place("one/target/chispa"), place("elsewhere")].map(|it| {
                let mut found = None;
                at(&it, &mut |here| found = Some(inputs.state(here)));
                found.unwrap() == state
            })
        };
        assert_eq!(is_same("OUT_DIR", &[], true), [false, false]);
        assert_eq!(is_same("HOME", &[], true), [true, true], "it did not know where to start");
        let made = "<profile>/build/leaf/2bc67de9803cd479/out/table.rs";
        assert_eq!(is_same("OUT_DIR", &[made], false), [true, true], "it has stayed there");
        assert_eq!(is_same("OUT_DIR", &[made, "<profile>/words.txt"], false), [false, false]);
        assert_eq!(is_same("HOME", &[made], false), [false, false], "it came from the worktree");
    }

    /// A workspace can be only a part of its repository, and not in the same folder of every worktree.
    #[test]
    fn whoever_goes_up_from_the_workspace_to_its_repository_finds_the_same_by_the_same_way() {
        let desk = Desk::new();
        let write = |file: &str| {
            let file = desk.dir.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        };
        let files =
            [".git", "words.txt", "rust/lib.rs"].map(|it| ["one", "two"].map(|worktree| format!("{worktree}/{it}")));
        files.iter().flatten().for_each(|it| write(it));
        write("two/deep/rust/lib.rs");
        sleep(Duration::from_millis(20));
        let words = "<repository>/words.txt".to_owned();
        let watched = Watched { files: ["lib.rs".into()].into(), present: [words].into(), ..Watched::default() };
        let (inputs, state) = desk.at("one/rust", &[], |here| Inputs::take(watched, here, Moment::now()).unwrap());
        assert_eq!(desk.state(&inputs, "two/rust", &[]), state);
        assert_ne!(desk.state(&inputs, "two/deep/rust", &[]), state, "there is one more folder on the way");
    }

    /// Whoever looks for something from the worktree upwards may find another one there.
    #[test]
    fn what_is_above_a_worktree_is_only_the_same_in_its_folder() {
        let desk = Desk::new();
        let inside = Watched { files: ["leaf/src/lib.rs".into()].into(), ..Watched::default() };
        let (looks_above, state) = desk.take(&[]);
        let (does_not, its_state) = desk.at("one", &[], |here| Inputs::take(inside, here, Moment::now()).unwrap());
        assert_eq!(desk.state(&looks_above, "two", &[]), state);
        fs::create_dir(desk.dir.path().join("others")).unwrap();
        fs::rename(desk.dir.path().join("two"), desk.dir.path().join("others/two")).unwrap();
        assert_ne!(desk.state(&looks_above, "others/two", &[]), state);
        assert_eq!(desk.state(&does_not, "others/two", &[]), its_state);
    }

    #[test]
    fn variables_are_compared_without_showing_them() {
        let desk = Desk::new();
        let (inputs, state) = desk.take(&[("VERSION", "s3cret")]);
        for wrong in [&[("VERSION", "other")][..], &[], &[("VERSION", "s3cret"), ("NOT_SET", "")]] {
            assert_ne!(desk.state(&inputs, "one", wrong), state, "{wrong:?}");
        }
        desk.at("one", &[("VERSION", "s3cret")], |here| {
            inputs.state(here);
            here.notes.save().unwrap();
        });
        let written = fs::read_to_string(desk.dir.path().join("one/notes")).unwrap();
        assert!(!written.contains("s3cret") && !written.contains(&Digest::of(b"s3cret").to_string()), "{written}");
        assert!(!serde_json::to_string(&inputs).unwrap().contains("s3cret"));
    }

    #[test]
    fn a_file_with_a_new_time_and_the_same_content_is_the_same() {
        let desk = Desk::new();
        let (inputs, state) = desk.take(&[]);
        fs::write(desk.path("one", "lib.rs"), "mod parser;").unwrap();
        assert_eq!(desk.state(&inputs, "one", &[]), state);
    }

    #[test]
    fn a_file_with_a_new_time_is_another_one_for_whoever_writes_it_down() {
        let desk = Desk::new();
        let name = || BTreeSet::from(["leaf/src/sql/1.sql".to_owned()]);
        let set = |seconds| {
            let date = UNIX_EPOCH + Duration::from_secs(seconds);
            File::open(desk.path("one", "sql/1.sql")).unwrap().set_modified(date).unwrap();
        };
        set(1_000_000_000);
        sleep(Duration::from_millis(20));
        let watched = Watched { files: name(), dates: name(), ..Watched::default() };
        let (inputs, state) = desk.at("one", &[], |here| Inputs::take(watched, here, Moment::now())).unwrap();
        let for_quick_answers = [inputs.without(&BTreeSet::new()), inputs.with_files(str::to_owned)];
        let before = for_quick_answers.clone().map(|it| desk.state(&it, "one", &[]));
        for (date, is_same) in [(1_000_000_000, true), (1_100_000_000, false), (1_000_000_000, true)] {
            set(date);
            assert_eq!(desk.state(&inputs, "one", &[]) == state, is_same, "{date}");
            assert_eq!(for_quick_answers.clone().map(|it| desk.state(&it, "one", &[])), before, "{date}");
        }
    }

    #[test]
    fn what_changed_while_compiling_is_not_taken() {
        for change in ["lib.rs", "sql/new.sql", "libz.a"] {
            let desk = Desk::new();
            let started = Moment::now();
            sleep(Duration::from_millis(20));
            fs::write(desk.path("one", change), "changed").unwrap();
            let watched = Watched {
                files: ["leaf/src/lib.rs".into()].into(),
                folders: ["leaf/src/sql".into()].into(),
                libraries: ["leaf/src".into()].into(),
                ..Watched::default()
            };
            let taken = desk.at("one", &[], |here| Inputs::take(watched, here, started));
            assert!(taken.unwrap_err().contains("changed while compiling"), "{change}");
        }
        let desk = Desk::new();
        let watched = Watched { absent: ["leaf/docs".into()].into(), ..Watched::default() };
        assert!(desk.at("one", &[], |here| Inputs::take(watched, here, Moment::now())).is_err(), "it appeared");
        desk.is_tomorrow.set(true);
        let watched = Watched { date: true, ..Watched::default() };
        assert!(desk.at("one", &[], |here| Inputs::take(watched, here, Moment::now())).is_err(), "it was midnight");
    }

    /// rustc refuses a module with two files. If the second one comes when it has already looked, only we can tell.
    #[test]
    fn a_second_file_for_a_module_that_came_while_compiling_is_not_taken() {
        let read = DepInfo::read("a.d: leaf/src/parser.rs\n\nleaf/src/parser.rs:\n", &Default::default()).unwrap();
        for from in [None, Some("folder")] {
            let desk = Desk::new();
            let take = |since| desk.at("one", &[], |here| Inputs::take(Watched::new(&read, here.roots), here, since));
            if let Some(folder) = from {
                fs::create_dir(desk.path("one", folder)).unwrap();
                fs::write(desk.path("one", folder).join("mod.rs"), "").unwrap();
                sleep(Duration::from_millis(20));
            }
            let started = Moment::now();
            sleep(Duration::from_millis(20));
            let (inputs, state) = take(started).unwrap();
            match from {
                Some(folder) => fs::rename(desk.path("one", folder), desk.path("one", "parser")).unwrap(),
                None => {
                    fs::create_dir(desk.path("one", "parser")).unwrap();
                    fs::write(desk.path("one", "parser/mod.rs"), "").unwrap();
                }
            }
            assert_ne!(desk.state(&inputs, "one", &[]), state);
            let why = take(started).unwrap_err();
            assert!(why.contains("while compiling") && why.contains("leaf/src/parser"), "{why}");
            sleep(Duration::from_millis(20));
            assert!(take(Moment::now()).is_ok(), "if it was there before, it is not a module");
        }
    }

    /// As when somebody goes to another branch, where a link leads to another file that has always been there.
    #[test]
    fn a_link_that_leads_to_another_old_file_since_then_is_not_taken() {
        let link = |desk: &Desk, to: &str| {
            let _ = fs::remove_file(desk.path("one", "words.txt"));
            symlink(to, desk.path("one", "words.txt")).unwrap();
        };
        let name = || BTreeSet::from(["leaf/src/words.txt".to_owned()]);
        let kinds: [fn(BTreeSet<String>) -> Watched; 3] = [
            |files| Watched { files, ..Watched::default() },
            |sizes| Watched { sizes, ..Watched::default() },
            |links| Watched { links, ..Watched::default() },
        ];
        for watched in kinds {
            let desk = Desk::new();
            link(&desk, "sql/1.sql");
            sleep(Duration::from_millis(20));
            let started = Moment::now();
            sleep(Duration::from_millis(20));
            let take = || desk.at("one", &[], |here| Inputs::take(watched(name()), here, started));
            assert!(take().is_ok());
            link(&desk, "parser.rs");
            assert!(take().unwrap_err().ends_with("changed while compiling"));
        }
    }

    /// What is in a folder keeps its times when the folder gets another name.
    #[test]
    fn a_folder_that_was_put_in_the_place_of_another_one_while_compiling_is_not_taken() {
        for (folder, file) in [("leaf/src/sql", "leaf/src/sql/1.sql"), ("leaf", "leaf/src/lib.rs")] {
            let desk = Desk::new();
            let (one, old, new) =
                (desk.dir.path().join("one"), desk.dir.path().join("old"), desk.dir.path().join("new"));
            fs::create_dir_all(new.join(file).parent().unwrap()).unwrap();
            fs::write(new.join(file), "changed").unwrap();
            // One that nobody moves comes first.
            fs::write(one.join("first.rs"), "").unwrap();
            sleep(Duration::from_millis(20));
            let started = Moment::now();
            sleep(Duration::from_millis(20));
            let take = || {
                let watched = Watched { files: ["first.rs".into(), file.into()].into(), ..Watched::default() };
                desk.at("one", &[], |here| Inputs::take(watched, here, started))
            };
            // Whoever saves a file changes the time of its folder too.
            fs::write(one.join(file).with_file_name("another"), "").unwrap();
            assert!(take().is_ok());
            fs::rename(one.join(folder), old).unwrap();
            fs::rename(new.join(folder), one.join(folder)).unwrap();
            assert_eq!(take().unwrap_err(), format!("./{folder} may have been moved while compiling"));
        }
    }

    #[test]
    fn a_file_that_every_worktree_shares_is_read_once() {
        let desk = Desk::new();
        let (mut inputs, state) = desk.take(&[]);
        let unchanged = desk.at("two", &[], |here| {
            inputs.state(here);
            inputs.renewed(&here.notes)
        });
        assert_eq!(unchanged, None);
        let Some(Input::Shared(_, _, digest)) = inputs.0.iter_mut().find(|it| matches!(it, Input::Shared(..))) else {
            panic!("{inputs:?}");
        };
        // If it were read, this would not be its digest.
        *digest = Digest::of(b"something else");
        assert_ne!(desk.state(&inputs, "two", &[]), state);
        // As when Cargo deletes its downloads and gets them again.
        fs::write(desk.shared(), "for both").unwrap();
        sleep(Duration::from_millis(20));
        let renewed = desk.at("two", &[], |here| {
            assert_eq!(inputs.state(here), state, "now it is read");
            inputs.renewed(&here.notes).unwrap()
        });
        assert_eq!(renewed.0.len(), inputs.0.len());
        assert_eq!(desk.state(&renewed, "one", &[]), state);
        assert_eq!(
            desk.at("one", &[], |here| {
                renewed.state(here);
                renewed.renewed(&here.notes)
            }),
            None
        );
    }

    /// Its text would be the same for many of them.
    #[test]
    fn a_link_to_what_is_not_text_is_nobody_elses() {
        let desk = Desk::new();
        fs::remove_file(desk.path("one", "../now")).unwrap();
        symlink(OsStr::from_bytes(b"docs/\xff"), desk.path("one", "../now")).unwrap();
        let watched = Watched { links: ["leaf/now".into()].into(), ..Watched::default() };
        assert!(desk.at("one", &[], |here| Inputs::take(watched, here, Moment::now())).is_err());
    }

    #[test]
    fn what_is_not_a_file_is_not_read() {
        let desk = Desk::new();
        let watched = || Watched { files: ["leaf/src".into()].into(), ..Watched::default() };
        assert!(desk.at("one", &[], |here| Inputs::take(watched(), here, Moment::now())).is_err());
        let device = Watched { files: ["/dev/zero".into()].into(), ..Watched::default() };
        assert!(desk.at("one", &[], |here| Inputs::take(device, here, Moment::now())).is_err());
    }
}
