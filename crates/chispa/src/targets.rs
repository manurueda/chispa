//! What Cargo has left behind: target directories that nobody needs any more.
//!
//! They are by far the largest thing on the disk of whoever has several worktrees, many are not even inside of those,
//! and no program ever takes one away. The shared cache [writes down](chispa_cache::targets) which ones there are, and
//! [`clean`](crate::clean) takes them away when a person says so.
//!
//! Since when nobody builds in one, the directory itself says. Every compile makes something new in one of its folders,
//! whoever starts it, also without us. So nobody has to believe a note.
//!
//! What we build ourselves is not here. It has a [limit](crate::room).

use std::collections::BTreeMap;
use std::fs::{self, DirEntry};
use std::iter;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chispa_cache::targets::{self, Note};
use chispa_engine::Lock;
use rustix::process::getuid;
use serde::{Serialize, Serializer};

use crate::home::Home;
use crate::place::{MADE_FOR, OURS, TAG_NAME, has_tag};

/// For how many days nobody has to have built in one, if a person does not say anything else.
pub const DAYS: u32 = 7;

/// A note can be an hour older than the last compile that we have seen, and that one can have taken a while.
const LATER: Duration = Duration::from_secs(2 * 60 * 60);

/// The folders of a profile that Cargo fills, and makes again if they are not there. Without the first one it takes the
/// others for nothing, so that one goes before them.
const FILLED: [&str; 5] = [".fingerprint", "build", "deps", "incremental", EXAMPLES];

/// These are programs, and `cargo test` leaves all of them there too.
const EXAMPLES: &str = "examples";

/// How deep Cargo makes things in the directory of a profile: `build/leaf/2bc67de9803cd479/out`.
const DEEP: usize = 4;

/// The profile whose programs nobody hands out.
const DEBUG: &str = "debug";

/// How the names end of what Cargo leaves at the top of a profile. A program has no ending on these systems.
const ENDINGS: [&str; 9] = ["a", "d", "dSYM", "dwp", "dylib", "rlib", "rmeta", "so", "wasm"];

/// What Cargo knows about the compiler. It is at the top of each target directory, and Cargo reads it each time that
/// somebody builds there, also if there is nothing to do. Not every disk says when somebody has read a file: often a
/// Mac does not, and Linux does not with `noatime`. So all that we know for sure is when something was compiled.
const ABOUT_RUSTC: &str = ".rustc_info.json";

/// What Cargo, the system and `chispa test` note for themselves in a target directory, in one for another machine and
/// in one of a profile. Nobody misses it.
const NOTES: [&str; 9] = [
    ".DS_Store",
    ".cargo-artifact-lock",
    ".cargo-build-lock",
    ".cargo-lock",
    ".future-incompat-report.json",
    ".rustdoc_fingerprint.json",
    ABOUT_RUSTC,
    MADE_FOR,
    TAG_NAME,
];

/// How the names begin of what the shared cache notes there. It is about what goes.
const NOTES_OF_OURS: &[u8] = b".chispa-";

/// How the name of a folder begins that somebody is deleting. Two numbers follow.
pub(crate) const ASIDE: &str = "chispa-clean-";

/// A target directory that nobody needs any more.
#[derive(Debug, Serialize)]
pub struct Left {
    /// Where it is.
    pub dir: PathBuf,
    /// Why it can go.
    pub why: Why,
    /// Those that we have seen build there, also the ones that are gone.
    pub worktrees: Vec<PathBuf>,
    /// When somebody built there for the last time.
    #[serde(serialize_with = "seconds")]
    pub built: SystemTime,
    /// The names of what stays in it, from there. Not if somebody uses it, because then that is everything.
    pub stays: Vec<String>,
    /// What can go.
    #[serde(skip)]
    pub(crate) goes: Vec<PathBuf>,
}

/// Why something in a target directory can go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// All the worktrees that we have seen build there are gone.
    Gone,
    /// Nobody has built there for so many days.
    Unused,
    /// Somebody wanted to delete it, and was stopped. The rest is in use.
    Unfinished,
}

/// The target directories that nobody needs any more, because all of their worktrees are gone or because nobody has
/// built there for so many days.
pub fn left(home: &Home, days: u32) -> Result<Vec<Left>, String> {
    let home = home.of_everybody();
    let notes = targets::notes(&home.state).map_err(|error| error.to_string())?;
    let mut places: BTreeMap<&Path, Vec<&Note>> = BTreeMap::new();
    for note in &notes {
        places.entry(&note.target.directory.path).or_default().push(note);
    }
    let cache = home.cache.canonicalize().ok();
    let theirs = places.iter().filter(|(dir, _)| !is_ours(dir, cache.as_deref()));
    let mut left: Vec<_> = theirs.filter_map(|(dir, notes)| Left::look(dir, notes, days)).collect();
    let all: Vec<_> = left.iter().map(|it| it.dir.clone()).collect();
    // One that is in another one is here too, so nobody has to hear that it stays.
    left.iter_mut().for_each(|it| it.stays.retain(|name| !all.contains(&it.dir.join(name))));
    Ok(left)
}

/// Whether nobody but us builds in a target directory: it is in our cache, or in the folder that we have in another
/// one.
fn is_ours(dir: &Path, cache: Option<&Path>) -> bool {
    let is_our_folder = |it: &Path| it.ends_with(OURS) && it.parent().is_some_and(has_tag);
    cache.is_some_and(|it| dir.starts_with(it)) || dir.ancestors().any(is_our_folder)
}

impl Left {
    /// Looks at a directory with all the notes about it. Nothing if somebody may need it.
    fn look(dir: &Path, notes: &[&Note], days: u32) -> Option<Self> {
        // If there is a link on the way now, it has another name too, and nobody wants it twice.
        let is_itself = dir.canonicalize().is_ok_and(|it| it == dir);
        let built = if is_itself && is_folder(dir) && has_tag(dir) { built(dir)? } else { return None };
        // If the clock was ahead, or somebody has set it back, that was just now.
        let is_unused = built.elapsed().unwrap_or_default() >= Duration::from_secs(u64::from(days) * 24 * 60 * 60);
        let why = match (is_gone(notes, built), is_unused) {
            (true, _) => Why::Gone,
            (false, true) => Why::Unused,
            (false, false) => Why::Unfinished,
        };
        let goes = what_goes(dir, why);
        let stays = if why == Why::Unfinished { Vec::new() } else { what_stays(dir, &goes) };
        let is_empty = why == Why::Gone && stays.is_empty();
        let mut worktrees: Vec<_> =
            notes.iter().filter_map(|it| Some(it.target.worktree.as_ref()?.path.clone())).collect();
        worktrees.sort_unstable();
        (is_empty || !goes.is_empty()).then(|| Self { dir: dir.into(), why, worktrees, built, stays, goes })
    }

    /// Whether the same could go if somebody looked now. If not, somebody has built there, or taken it away.
    pub(crate) fn is_still_so(&self, home: &Home, days: u32) -> bool {
        let notes = targets::notes(&home.of_everybody().state).unwrap_or_default();
        let about: Vec<_> = notes.iter().filter(|it| it.target.directory.path == self.dir).collect();
        let now = Self::look(&self.dir, &about, days);
        now.is_some_and(|it| (it.why, it.built, &it.goes) == (self.why, self.built, &self.goes))
    }

    /// How many bytes would come back. It looks at every file, so it can take seconds.
    pub fn size(&self) -> u64 {
        chispa_cache::size_of(&self.goes).own
    }
}

/// Whether all the worktrees that somebody has seen build there are gone, and nobody has built there after them. Those
/// others would have a worktree that we do not know.
fn is_gone(notes: &[&Note], built: SystemTime) -> bool {
    let seen = || notes.iter().filter_map(|it| Some((it.target.worktree.as_ref()?, it.at)));
    let last = seen().map(|(_, at)| at).max();
    seen().all(|(worktree, _)| worktree.is_gone()) && last.is_some_and(|it| built <= it + LATER)
}

/// The folders that Cargo makes around what it builds, each one after those that are in it.
pub(crate) fn frame(target: &Path) -> Vec<PathBuf> {
    let (roots, profiles) = (roots(target), profiles(target));
    // These it makes too, whether there is something for them or not. The other one is for the tests.
    let inner = profiles.iter().map(|it| it.join(EXAMPLES)).chain(roots.iter().map(|it| it.join("tmp")));
    let empty = inner.filter(|it| is_folder(it) && entries(it).next().is_none());
    empty.chain(profiles.iter().cloned()).chain(roots.iter().rev().cloned()).collect()
}

/// The folders where Cargo has those of its profiles: a target directory, and one in it for each other machine. Those
/// have the mark of what can be made again as well.
fn roots(target: &Path) -> Vec<PathBuf> {
    let machines = parts(target).filter(|it| has_tag(it) && !Lock::is_in(it));
    iter::once(target.to_owned()).chain(machines).collect()
}

/// The directories of the profiles in a target directory. They are where Cargo takes its locks. On a network disk it
/// does not, and then nobody can say whether it is building, so for us there is none.
pub(crate) fn profiles(target: &Path) -> Vec<PathBuf> {
    parts_like(target, Lock::is_in)
}

/// The folders that can be the one of a profile and are like this.
fn parts_like(target: &Path, is_one: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut profiles: Vec<_> = roots(target).iter().flat_map(|it| parts(it)).filter(|it| is_one(it)).collect();
    profiles.sort_unstable();
    profiles
}

/// Whether Cargo has noted there that it has built something. Since 1.100 it does so in the folder of each thing.
fn has_built(profile: &Path) -> bool {
    let mut built = folders(&profile.join("build")).flat_map(|it| folders(&it));
    is_folder(&profile.join(".fingerprint")) || built.any(|it| is_folder(&it.join("fingerprint")))
}

/// The folders in a target directory that are about it. One that is a target directory too has a life of its own, such
/// as what an editor builds, and so does ours.
fn parts(target: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let is_apart = |it: &PathBuf| it.join(ABOUT_RUSTC).exists() || it.ends_with(OURS) || is_aside(it);
    folders(target).filter(move |it| !is_apart(it))
}

/// What somebody was deleting in a target directory when they were stopped, or is deleting now.
pub(crate) fn asides(target: &Path) -> Vec<PathBuf> {
    folders(target).filter(|it| is_aside(it)).collect()
}

/// Whether somebody was deleting this.
fn is_aside(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let numbers = name.strip_prefix(ASIDE).and_then(|it| it.split_once('-'));
    numbers.is_some_and(|(one, two)| [one, two].iter().all(|it| it.parse::<u128>().is_ok()))
}

/// What Cargo makes again in a target directory, and what somebody was deleting when they were stopped.
pub(crate) fn what_goes(target: &Path, why: Why) -> Vec<PathBuf> {
    let profiles = if why == Why::Unfinished { Vec::new() } else { profiles(target) };
    // While there is a worktree, somebody may start a program every day and never build it.
    let debug = profiles.iter().filter(|it| why == Why::Gone && it.ends_with(DEBUG));
    let is_known = |it: &PathBuf| is_of_cargo(&it.with_extension("d"));
    let mut goes: Vec<_> = debug.flat_map(|it| programs(it)).filter(is_known).collect();
    // What says whose a program is goes after it. If somebody kills us in between, the next one has to know that too.
    goes.sort_by_key(|it| it.extension().is_some_and(|it| it == "d"));
    let is_handed_out = |it: &PathBuf| it.ends_with(EXAMPLES) && it.parent().is_some_and(|it| !it.ends_with(DEBUG));
    goes.extend(profiles.iter().flat_map(|it| filled(it)).filter(|it| !is_handed_out(it)));
    goes.extend(asides(target));
    goes
}

/// All that Cargo has built in one of ours, where nobody else builds. So there a profile needs no lock to be one, and
/// on a network disk it has none. And whatever has a name like a program goes, unless the source has it there: a test
/// could start one that Cargo does not build any more.
pub(crate) fn what_is_built(target: &Path, is_of_source: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let profiles = parts_like(target, |it| Lock::is_in(it) || has_built(it));
    let programs = profiles.iter().flat_map(|it| programs(it)).filter(|it| !is_of_source(it));
    programs.chain(profiles.iter().flat_map(|it| filled(it))).chain(asides(target)).collect()
}

/// The [folders](FILLED) that a profile has.
fn filled(profile: &Path) -> impl Iterator<Item = PathBuf> {
    FILLED.into_iter().map(move |name| profile.join(name)).filter(|it| is_folder(it))
}

/// What has a name at the top of a profile like the programs and the libraries of Cargo, and like what it writes next
/// to them.
fn programs(profile: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let has_ending = |it: &PathBuf| it.extension().is_none_or(|it| ENDINGS.iter().any(|ending| it == *ending));
    entries(profile).map(|it| it.path()).filter(move |it| !is_folder(it) && !is_note(it) && has_ending(it))
}

/// Whether Cargo has written this next to a program or a library: it begins with the path of that one, and then come
/// its sources. Only the name counts, because somebody may have moved the directory. Next to a program that only a test
/// needs there is none, and then nobody can say whose it is.
fn is_of_cargo(about: &Path) -> bool {
    if !about.is_file() {
        return false;
    }
    let text = fs::read(about).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let line = text.lines().next().unwrap_or_default();
    // Cargo writes a backslash before the spaces of a path, so this one is not of the path.
    let made = line.split_once(": ").map(|it| it.0).or_else(|| line.strip_suffix(':')).unwrap_or_default();
    let made = PathBuf::from(made.replace("\\ ", " "));
    made.file_stem().is_some_and(|it| Some(it) == about.file_stem())
}

/// Whether something in a target directory is only a note.
pub(crate) fn is_note(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default();
    NOTES.iter().any(|it| name == *it) || name.as_encoded_bytes().starts_with(NOTES_OF_OURS)
}

/// The names of what is in a target directory and does not go, without the notes.
fn what_stays(target: &Path, goes: &[PathBuf]) -> Vec<String> {
    let (frame, ours) = (frame(target), target.join(OURS));
    let all = frame.iter().flat_map(|it| entries(it)).map(|it| it.path());
    let stays = all.filter(|it| !is_note(it) && !goes.contains(it) && !frame.contains(it) && *it != ours);
    let mut names: Vec<_> =
        stays.filter_map(|it| Some(it.strip_prefix(target).ok()?.to_string_lossy().into_owned())).collect();
    names.sort_unstable();
    names
}

/// When somebody built there for the last time. Tests and measurements write there too, and only whoever runs them
/// again has nothing to build. If there is nothing, it is when somebody took that away.
fn built(target: &Path) -> Option<SystemTime> {
    let rustc = fs::symlink_metadata(target.join(ABOUT_RUSTC)).ok();
    let asked = rustc.iter().flat_map(|it| [it.modified(), it.accessed()]).flatten();
    // The folder of another machine is one more.
    let built = parts(target).filter_map(|it| newest(&it, DEEP + 1)).chain(asked).max();
    built.or_else(|| newest(target, 0))
}

/// The newest date of a folder, and of those below it as deep as this.
fn newest(folder: &Path, deep: usize) -> Option<SystemTime> {
    let own = fs::symlink_metadata(folder).and_then(|it| it.modified()).ok();
    if deep == 0 {
        return own;
    }
    let below = entries(folder).filter(|it| it.file_type().is_ok_and(|it| it.is_dir()));
    below.filter_map(|it| newest(&it.path(), deep - 1)).max().max(own)
}

/// Whether something is a folder of this user, and not a link to one.
pub(crate) fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|it| it.is_dir() && it.uid() == getuid().as_raw())
}

fn folders(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    entries(dir).map(|it| it.path()).filter(|it| is_folder(it))
}

/// What there is in a folder. Nothing if we may not look.
fn entries(dir: &Path) -> impl Iterator<Item = DirEntry> + use<> {
    fs::read_dir(dir).into_iter().flatten().flatten()
}

fn seconds<S: Serializer>(date: &SystemTime, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u64(date.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs())
}

/// Somebody with several worktrees, who does not clean up.
#[cfg(test)]
pub(crate) mod kit {
    use std::fs::{File, FileTimes};

    use tempfile::TempDir;

    use super::*;

    pub(crate) const HOUR: Duration = Duration::from_secs(60 * 60);
    pub(crate) const DAY: Duration = HOUR.saturating_mul(24);

    pub(crate) struct Person {
        dir: TempDir,
        pub(crate) home: Home,
    }

    impl Person {
        pub(crate) fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let home = Home::new(dir.path().join("state"), dir.path().join("cache"));
            [&home.state, &home.cache].iter().for_each(|it| fs::create_dir(it).unwrap());
            Self { dir, home }
        }

        pub(crate) fn path(&self, name: &str) -> PathBuf {
            self.dir.path().canonicalize().unwrap().join(name)
        }

        pub(crate) fn write(&self, name: &str, text: &str) {
            let file = self.path(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }

        /// What Cargo leaves in the target directory of a worktree, as it was before 1.100 and as it is now. The names
        /// of both are below the folder of the person.
        pub(crate) fn builds(&self, worktree: &str, target: &str, ago: Duration) {
            fs::create_dir_all(self.path(worktree).join(".git")).unwrap();
            for (name, text) in [
                (TAG_NAME, "Signature: 8a477f597d28d172789f06886806bc55\n# by cargo\n"),
                (ABOUT_RUSTC, "{}"),
                ("debug/.cargo-lock", ""),
                ("debug/.fingerprint/leaf-2bc67de9803cd479/lib-leaf", ""),
                ("debug/deps/libleaf-2bc67de9803cd479.rlib", "a library"),
                ("release/.cargo-lock", ""),
                ("release/build/leaf/2bc67de9803cd479/out/libleaf.rlib", "another"),
            ] {
                self.write(&format!("{target}/{name}"), text);
            }
            self.notes(worktree, target, ago);
        }

        /// Somebody sees Cargo build there, so long ago. Nothing has happened there since then.
        pub(crate) fn notes(&self, worktree: &str, target: &str, ago: Duration) {
            targets::remember(&self.home.state, &self.path(target), Some(&self.path(worktree))).unwrap();
            let (folder, name) = (self.home.state.join("targets"), format!("{:?}", self.path(worktree)));
            let is_about_it = |it: &DirEntry| fs::read_to_string(it.path()).unwrap().contains(&name);
            entries(&folder).filter(is_about_it).for_each(|it| set_back(&it.path(), ago));
            set_back(&self.path(target), ago);
        }

        /// The target directories that nobody needs, by their names here.
        pub(crate) fn left(&self) -> Vec<String> {
            let left = left(&self.home, DAYS).unwrap();
            let name = |it: &Left| it.dir.strip_prefix(self.path("")).unwrap().display().to_string();
            let why = |it: &Left| match it.why {
                Why::Gone => ", without a worktree",
                Why::Unused => "",
                Why::Unfinished => ", in use",
            };
            left.iter().map(|it| name(it) + why(it)).collect()
        }

        pub(crate) fn is_left(&self) -> bool {
            !self.left().is_empty()
        }

        /// The names of all the files in a folder and below it.
        pub(crate) fn files(&self, folder: &str) -> Vec<String> {
            let below = |it: &Path| entries(it).map(|it| it.path());
            let (mut pending, mut files) = (below(&self.path(folder)).collect::<Vec<_>>(), Vec::new());
            while let Some(path) = pending.pop() {
                if fs::symlink_metadata(&path).unwrap().is_dir() {
                    pending.extend(below(&path))
                } else {
                    files.push(path)
                }
            }
            let name = |it: &PathBuf| it.strip_prefix(self.path(folder)).unwrap().display().to_string();
            let mut names: Vec<_> = files.iter().map(name).collect();
            names.sort_unstable();
            names
        }
    }

    /// What Cargo writes in a file with this name, next to a program.
    pub(crate) fn about(name: &str) -> String {
        format!("/my\\ work/target/debug/{}: /my\\ work/src/main.rs\n", name.strip_suffix(".d").unwrap())
    }

    /// Gives a date to something, and to all that is in it.
    pub(crate) fn set_back(path: &Path, ago: Duration) {
        entries(path).filter(|it| !it.file_type().unwrap().is_symlink()).for_each(|it| set_back(&it.path(), ago));
        date(path, SystemTime::now() - ago);
    }

    pub(crate) fn date(path: &Path, date: SystemTime) {
        File::open(path).unwrap().set_times(FileTimes::new().set_accessed(date).set_modified(date)).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{File, FileTimes};
    use std::os::unix::fs::symlink;

    use serde_json::json;

    use super::kit::*;
    use super::*;

    #[test]
    fn one_where_nobody_has_built_for_a_week_is_left_and_one_in_use_is_not() {
        let person = Person::new();
        person.builds("work/old", "work/old/target", 8 * DAY);
        person.builds("work/older", "targets/older", 30 * DAY);
        person.builds("work/new", "work/new/target", 6 * DAY);
        assert_eq!(person.left(), ["targets/older", "work/old/target"]);
        let left = &left(&person.home, DAYS).unwrap()[0];
        assert_eq!(left.size(), "a library".len() as u64 + "another".len() as u64);
        assert_eq!(left.worktrees, [person.path("work/older")]);
        assert!(left.built.elapsed().unwrap() >= 30 * DAY);
        let after = |days: u32| super::left(&person.home, days).unwrap().len();
        assert_eq!([31, 30, 8, 7, 6, 0].map(after), [0, 1, 2, 2, 3, 3]);
    }

    #[test]
    fn one_goes_with_its_worktree_and_not_with_one_of_several() {
        let person = Person::new();
        for (worktree, target) in
            [("work/one", "targets/one"), ("work/one", "targets/both"), ("work/two", "targets/both")]
        {
            person.builds(worktree, target, HOUR);
        }
        assert!(!person.is_left());
        fs::remove_dir_all(person.path("work/one")).unwrap();
        assert_eq!(person.left(), ["targets/one, without a worktree"]);
        fs::remove_dir_all(person.path("work/two")).unwrap();
        assert_eq!(person.left().len(), 2);
    }

    /// Without us between Cargo and rustc, nobody writes anything down.
    #[test]
    fn somebody_whom_we_have_never_seen_may_build_there_too() {
        let person = Person::new();
        person.builds("work/one", "target", 5 * HOUR);
        fs::remove_dir_all(person.path("work/one")).unwrap();
        assert!(person.is_left());
        set_back(&person.path("target/debug/deps"), 2 * HOUR);
        assert!(!person.is_left(), "that was not the one who is gone");
        set_back(&person.path("target"), 8 * DAY);
        assert!(person.is_left(), "that was long ago too");
    }

    /// Cargo says where it would build for whoever asks `chispa test`, and it may do it only for others.
    #[test]
    fn where_nobody_has_seen_a_build_only_the_date_counts() {
        let person = Person::new();
        person.builds("work/one", "target", HOUR);
        let say = || targets::remember(&person.home.state, &person.path("target"), None).unwrap();
        say();
        fs::remove_dir_all(person.path("work/one")).unwrap();
        assert!(person.is_left(), "what Cargo says does not matter");
        fs::remove_dir_all(person.home.state.join("targets")).unwrap();
        say();
        assert!(!person.is_left());
        set_back(&person.path("target"), 8 * DAY);
        assert!(person.is_left());
    }

    #[test]
    fn a_worktree_on_a_disk_that_is_away_is_not_gone() {
        let person = Person::new();
        person.builds("work/one", "target", HOUR);
        let place = |name: &str, disk: &str| json!({ "path": person.path(name), "disk": disk });
        let text =
            json!({ "directory": place("target", "/"), "worktree": place("volume/one", "/no such disk") }).to_string();
        let note = entries(&person.home.state.join("targets")).next().unwrap().path();
        fs::write(note, format!("{} {text}", blake3::hash(text.as_bytes()))).unwrap();
        assert!(!person.path("volume/one").exists() && !person.is_left());
        set_back(&person.path("target"), 8 * DAY);
        assert!(person.is_left(), "it is the only one that is written down");
    }

    #[test]
    fn every_build_is_seen_wherever_cargo_puts_something() {
        let person = Person::new();
        person.builds("work", "target", 8 * DAY);
        for place in [
            "debug",
            "debug/deps",
            "debug/.fingerprint/leaf-2bc67de9803cd479",
            "release/build",
            "release/build/leaf/2bc67de9803cd479/out",
            "aarch64-apple-darwin/release/build/leaf/2bc67de9803cd479/out",
            // Whoever measures or tests again what is there has nothing to build.
            "criterion/next/new",
            "tmp",
        ] {
            fs::create_dir_all(person.path("target").join(place)).unwrap();
            set_back(&person.path("target"), 8 * DAY);
            assert!(person.is_left());
            date(&person.path("target").join(place), SystemTime::now());
            assert!(!person.is_left(), "{place}");
        }
        set_back(&person.path("target"), 8 * DAY);
        // Somebody has built, and there was nothing to do.
        let rustc = File::open(person.path("target/.rustc_info.json")).unwrap();
        rustc.set_times(FileTimes::new().set_accessed(SystemTime::now())).unwrap();
        assert!(!person.is_left());
    }

    #[test]
    fn what_was_built_on_a_day_to_come_was_built_now() {
        let person = Person::new();
        person.builds("work", "target", 8 * DAY);
        date(&person.path("target/debug/deps"), SystemTime::now() + 30 * DAY);
        assert!(!person.is_left());
    }

    #[test]
    fn what_only_looks_like_one_is_not_one() {
        let person = Person::new();
        let try_one = |change: &dyn Fn(&Path)| {
            person.builds("work", "target", 8 * DAY);
            assert!(person.is_left());
            change(&person.path("target"));
            // It is as old as before, also if something in it has changed.
            if person.path("target").is_dir() {
                set_back(&person.path("target"), 8 * DAY);
            }
            let is_left = person.is_left();
            _ = fs::remove_dir_all(person.path("target")).or_else(|_| fs::remove_file(person.path("target")));
            is_left
        };
        assert!(try_one(&|_| {}));
        assert!(!try_one(&|it| fs::remove_file(it.join("CACHEDIR.TAG")).unwrap()));
        assert!(!try_one(&|it| fs::write(it.join("CACHEDIR.TAG"), "my own").unwrap()));
        let locks = ["debug/.cargo-lock", "release/.cargo-lock"];
        assert!(!try_one(&|it| locks.iter().for_each(|lock| fs::remove_file(it.join(lock)).unwrap())));
        assert!(!try_one(&|it| ["debug", "release"].iter().for_each(|name| {
            fs::remove_dir_all(it.join(name)).unwrap();
            fs::create_dir(it.join(name)).unwrap();
            fs::write(it.join(name).join(".cargo-lock"), "").unwrap();
        })));
        // Somebody has moved it to a larger disk.
        assert!(!try_one(&|it| {
            fs::rename(it, it.with_file_name("elsewhere")).unwrap();
            symlink(it.with_file_name("elsewhere"), it).unwrap();
        }));
        fs::remove_dir_all(person.path("elsewhere")).unwrap();
        // The same with the folder where it is.
        person.builds("work", "targets/one", 8 * DAY);
        assert!(person.is_left());
        fs::rename(person.path("targets"), person.path("elsewhere")).unwrap();
        symlink(person.path("elsewhere"), person.path("targets")).unwrap();
        assert!(person.path("targets/one/debug/deps").exists() && !person.is_left());
        fs::remove_dir_all(person.path("elsewhere")).unwrap();
        // The same with what is in it. The rest of it can go.
        person.builds("work", "target", 8 * DAY);
        fs::rename(person.path("target/debug"), person.path("elsewhere")).unwrap();
        symlink(person.path("elsewhere"), person.path("target/debug")).unwrap();
        set_back(&person.path("target"), 8 * DAY);
        let left = left(&person.home, DAYS).unwrap();
        assert_eq!(left[0].goes, [person.path("target/release/build")]);
        assert_eq!(left[0].stays, ["debug"]);
    }

    #[test]
    fn what_belongs_to_somebody_else_is_not_ours_to_take() {
        let person = Person::new();
        assert!(is_folder(&person.path("state")) && !is_folder(&person.path("nothing")));
        assert!(getuid().is_root() || !is_folder("/usr".as_ref()));
    }

    #[test]
    fn what_we_build_ourselves_has_its_own_limit() {
        let person = Person::new();
        person.builds("work/app", "work/app/target", 8 * DAY);
        for ours in ["work/app/target/chispa", "work/app/target/chispa/engines/ohm", "cache/copies/1/source/target"] {
            person.builds("work/app", ours, 8 * DAY);
        }
        assert_eq!(person.left(), ["work/app/target"]);
        let ours = person.path("work/app/target/chispa");
        fs::remove_file(ours.join(ABOUT_RUSTC)).unwrap();
        set_back(&person.path("work/app/target"), 8 * DAY);
        let left = left(&person.home, DAYS).unwrap();
        assert!(
            left[0].goes.iter().all(|it| !it.starts_with(&ours)),
            "Cargo has not begun yet, or somebody was killed"
        );
        assert_eq!(left[0].stays, [""; 0], "that is not said here");
        // Somebody can have a project with that name.
        person.builds("work/chispa", "targets/chispa", 8 * DAY);
        assert_eq!(person.left().len(), 2);
    }

    #[test]
    fn what_is_for_another_machine_is_one_deeper_and_an_editor_has_its_own() {
        let person = Person::new();
        person.builds("work", "target", 8 * DAY);
        let tag = fs::read_to_string(person.path("target/CACHEDIR.TAG")).unwrap();
        for (name, text) in
            [("CACHEDIR.TAG", tag.as_str()), ("release/.cargo-lock", ""), ("release/deps/leaf.rlib", "")]
        {
            person.write(&format!("target/aarch64-apple-darwin/{name}"), text);
        }
        set_back(&person.path("target"), 8 * DAY);
        // This one is in use, and says nothing about the one that it is in.
        person.builds("work", "target/rust-analyzer", HOUR);
        let left = left(&person.home, DAYS).unwrap();
        let names: Vec<_> = left[0].goes.iter().map(|it| it.strip_prefix(person.path("target")).unwrap()).collect();
        let expected =
            ["aarch64-apple-darwin/release/deps", "debug/.fingerprint", "debug/deps", "release/build"].map(Path::new);
        assert_eq!(names, expected);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].stays, ["rust-analyzer"]);
        // When nobody needs that one either, it has a line of its own.
        person.builds("work", "target/rust-analyzer", 8 * DAY);
        let left = super::left(&person.home, DAYS).unwrap();
        assert!(left.len() == 2 && left[0].stays.is_empty());
    }

    #[test]
    fn a_folder_with_folders_of_somebody_else_is_not_for_another_machine() {
        let person = Person::new();
        person.builds("work", "target", 8 * DAY);
        // Tests write there, and some of them play with projects.
        ["app/.cargo-lock", "app/deps/leaf.rlib"].iter().for_each(|it| person.write(&format!("target/tmp/{it}"), ""));
        set_back(&person.path("target"), 8 * DAY);
        let left = &left(&person.home, DAYS).unwrap()[0];
        assert!(left.goes.iter().all(|it| !it.starts_with(person.path("target/tmp"))));
        assert_eq!(left.stays, ["tmp"]);
    }

    #[test]
    fn programs_go_with_the_worktree_and_what_somebody_hands_out_stays() {
        let person = Person::new();
        person.builds("work", "targets/one", HOUR);
        let made = ["app", "app.d", "examples/demo", "libleaf.rlib", "libleaf.d", "libplug.so", "libplug.d"];
        // Cargo has written none of the last three. The fourth can be a program that only a test needs.
        let own = ["app.old", "app.toml", "notes", "tool", "notes.d", "todo.d/one", "trace.d"];
        for (profile, name) in
            ["debug", "release"].iter().flat_map(|it| made.iter().chain(&own).map(move |name| (it, name)))
        {
            let text = if made.contains(name) && name.ends_with(".d") { about(name) } else { "mine: app".into() };
            person.write(&format!("targets/one/{profile}/{name}"), &text);
        }
        let all = |days| super::left(&person.home, days).unwrap().remove(0);
        // An example of `debug` is only there because somebody has tested.
        assert_eq!(all(0).stays.len(), 2 * (made.len() + own.len()) - 1, "somebody may start one every day");
        fs::remove_dir_all(person.path("work")).unwrap();
        let left = all(DAYS);
        let goes = |name: &str| left.goes.iter().any(|it| person.path(&format!("targets/one/{name}")).starts_with(it));
        assert!(made.iter().all(|it| goes(&format!("debug/{it}")) && !goes(&format!("release/{it}"))));
        assert!(own.iter().all(|it| !goes(&format!("debug/{it}"))));
        let in_debug: Vec<_> = left.stays.iter().filter(|it| it.starts_with("debug")).cloned().collect();
        assert_eq!(
            in_debug,
            ["app.old", "app.toml", "notes", "notes.d", "todo.d", "tool", "trace.d"].map(|it| format!("debug/{it}"))
        );
    }

    #[test]
    fn what_cargo_writes_next_to_a_program_begins_with_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app.d");
        assert!(!is_of_cargo(&file));
        for (text, expected) in [
            ("/w/target/debug/app: /w/src/main.rs\n", true),
            ("target/debug/app: src/main.rs\n", true),
            ("/my\\ work:\\ one/target/debug/app: /my\\ work:\\ one/src/main.rs\n", true),
            ("/w/target/debug/app.wasm:\n", true),
            ("/w/target/debug/apple: /w/src/main.rs\n", false),
            ("/w/target/debug/app /w/src/main.rs\n", false),
            ("#!/usr/sbin/dtrace -s\n/w/target/debug/app: \n", false),
            ("", false),
        ] {
            fs::write(&file, text).unwrap();
            assert_eq!(is_of_cargo(&file), expected, "{text}");
        }
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert!(!is_of_cargo(&file));
    }

    #[test]
    fn what_somebody_was_deleting_is_always_left() {
        let person = Person::new();
        person.builds("work", "target", HOUR);
        for name in ["chispa-clean-1", "chispa-clean-one-2", "chispa-clean-notes-2026", "clean-1-2"] {
            person.write(&format!("target/{name}/file"), "");
        }
        person.write("target/chispa-clean-3-4", "a file");
        assert!(!person.is_left(), "those have only a name like it");
        person.write("target/chispa-clean-1-2/0/leaf.rlib", "");
        assert_eq!(person.left(), ["target, in use"]);
        let left = &left(&person.home, DAYS).unwrap()[0];
        assert_eq!(left.goes, [person.path("target/chispa-clean-1-2")]);
        assert!(left.stays.is_empty());
        set_back(&person.path("target"), 8 * DAY);
        date(&person.path("target/chispa-clean-1-2"), SystemTime::now());
        assert_eq!(person.left(), ["target"], "to delete is not to build");
    }
}
