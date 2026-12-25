//! Where the engines build.
//!
//! Each one has a directory of its own, except stock Cargo, which builds where it always does, unless other worktrees
//! may [build there too](of_stock). So nobody waits for an editor or another Cargo that is using the one of the
//! project, and nobody can take what one of them leaves for the work of another.
//!
//! They are in the one of the project if that is possible, because then they are at the same place in every worktree,
//! and what the compiler remembers in one is good for the others (`chispa_cache`). `cargo clean` takes them away. If
//! the project has none that is only for this worktree and that Git ignores, they are with everything else of ours.
//!
//! Wherever it is, there is a directory of ours for the worktree, and whoever builds shares it meanwhile. So nobody
//! [makes room](crate::room) with what is in use.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Deref;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, io};

use chispa_cache::{create_own_target, create_target};
use chispa_engine::{Cargo, Question, Quick, alone, asked_profiles, forget_made, forget_made_with_others, profiles};
use chispa_process::files::is_called_as_by_emacs;
use chispa_snapshot::{Claim, Snapshot, chosen};
use serde::{Deserialize, Serialize};

use crate::desk::Desk;
use crate::diary::Diary;
use crate::engines::STOCK;
use crate::{notes, outside};

/// What says where Cargo builds, besides the project itself.
const VARIABLES: [&str; 4] = ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_BUILD_BUILD_DIR", "CARGO_HOME"];

/// What says that a directory can be made again, and how it starts. See <https://bford.info/cachedir/>.
pub(crate) const TAG_NAME: &str = "CACHEDIR.TAG";
pub(crate) const SIGNATURE: &str = "Signature: 8a477f597d28d172789f06886806bc55";

/// The name of ours in the one of the project. [`Quick`] builds in it.
pub(crate) const OURS: &str = "chispa";

/// What says in a target directory for which worktree there is something in it.
pub(crate) const MADE_FOR: &str = "chispa-made-for";

/// Where the others build in ours, each one in a directory with its name.
const OTHERS: &str = "engines";

/// One of those directories. Until this is dropped, nobody takes it away.
pub struct Place {
    dir: PathBuf,
    _claim: Claim,
}

impl Deref for Place {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.dir
    }
}

/// The directory where the engine with this name builds for whoever is at this desk. Only Cargo knows where the one of
/// the project is, and to ask it takes a moment, so we go by what it said the last time. Whoever confirms behind
/// [asks again](ask_again).
pub fn find(desk: &Desk, engine: &str) -> Result<Place, String> {
    let claim = desk.worktree.share_in(&desk.home.quick()).map_err(|error| error.to_string())?;
    let create_ours = |target: PathBuf| {
        let ours = target.join(OURS);
        let created = create_target(&target, claim.dir()).and_then(|()| create_own_target(&ours, claim.dir()));
        created.is_ok().then_some(ours)
    };
    let inside = of_project(desk).and_then(create_ours);
    let ours = inside.unwrap_or_else(|| claim.dir().into());
    let dir = if engine == Quick::NAME { ours } else { ours.join(OTHERS).join(engine) };
    Ok(Place { dir, _claim: claim })
}

/// Creates the directory where stock Cargo is going to build, if that is in the worktree and Git ignores it. When Cargo
/// creates it something changes in the folder around it, and nobody could tell that from a file that came and went. So
/// whoever looks at the source does this first.
pub fn prepare(desk: &Desk) {
    let Some(target) = of_project(desk).filter(|it| !it.is_dir()) else { return };
    // If that is not possible, Cargo says why, or the first answer takes two runs.
    _ = desk.worktree.share_in(&desk.home.quick()).map(|claim| create_target(&target, claim.dir()));
}

/// Where the project builds, as Cargo said the last time, if we can build there too.
fn of_project(desk: &Desk) -> Option<PathBuf> {
    let dir = desk.dir();
    let target = notes::read(&memory(desk, &dir)).unwrap_or_else(|| ask_again(desk, &dir));
    target.filter(|it| is_in(it, desk.root()))
}

/// Asks Cargo where the project builds if somebody is in this directory, and remembers it. Nothing if we cannot build
/// there. If Cargo does not know, that is not remembered.
pub fn ask_again(desk: &Desk, dir: &Path) -> Option<PathBuf> {
    let places = Cargo::places(dir, &[]).ok()?;
    let fits = is_for_us(&places, desk.root(), &desk.home.cache);
    // Whoever builds there with plain Cargo leaves something too, and we may never see them do it.
    let state = &desk.home.of_everybody().state;
    places.iter().for_each(|it| _ = chispa_cache::targets::remember(state, it, None));
    let [target, _] = places;
    let target = fits.then_some(target);
    // Without it, the next one has to ask too.
    _ = notes::write(&memory(desk, dir), &target);
    target
}

/// Where stock Cargo builds for this question, and that place if it is not the one of the project. Several worktrees
/// can share one directory, as with `CARGO_TARGET_DIR`, and there Cargo calls their packages the same. So it could run
/// what somebody has just built for another worktree. Nothing if Cargo does not know, and then it will not build.
pub fn of_stock(desk: &Desk, question: &Question) -> Result<(Option<PathBuf>, Option<Place>), String> {
    // What we remember of this may be old or about another project, and here it has to be right.
    let Ok(places) = Cargo::places(&question.dir, &question.args) else { return Ok((None, None)) };
    if places.iter().all(|it| is_in(it, desk.root())) {
        let [_, build] = places;
        return Ok((Some(build), None));
    }
    let place = find(desk, STOCK)?;
    Ok((Some(place.to_path_buf()), Some(place)))
}

/// What we know of what Cargo has made in some directories, from the last time that it built there for us.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Known {
    /// When somebody wrote down that all that is there is [for this worktree](here_since).
    since: Option<SystemTime>,
    names: Names,
    /// When the last file came that looks older than it is, if somebody has looked for those.
    last: Option<SystemTime>,
}

impl Known {
    /// Nothing if that was about something else.
    fn read(note: &Path, since: Option<SystemTime>) -> Self {
        notes::read(note).filter(|it: &Self| since.is_some() && it.since == since).unwrap_or_default()
    }

    /// Without a note the next one makes all of it again. So if this one cannot be written, the one of before goes too.
    fn write(&self, note: &Path) {
        _ = notes::write(note, self).or_else(|_| fs::remove_file(note));
    }
}

/// When a target directory became the one of the worktree at this `root`. Somebody may have copied a project with all
/// that was built in it, or moved it. Cargo finds nothing to do then, but a program knows where its package was, as
/// with `env!("CARGO_MANIFEST_DIR")`. So the tests would look at the files of the other place. If it was for another
/// place, or if nobody knows, it is for this one from now on, and nothing counts that somebody knew of it. Nothing if
/// that is not possible.
fn here_since(desk: &Desk, root: &Path, target: &Path) -> Option<SystemTime> {
    let (note, here) = (target.join(MADE_FOR), root.as_os_str().as_encoded_bytes());
    if !fs::read(&note).is_ok_and(|it| it == here) {
        let claim = desk.worktree.share_in(&desk.home.quick()).ok()?;
        create_target(target, claim.dir()).and_then(|()| fs::write(&note, here)).ok()?;
    }
    fs::metadata(note).and_then(|it| it.modified()).ok()
}

/// Has Cargo make again what may not be of this source where an engine builds, though Cargo would not see it: what was
/// made for [another place](here_since), and the packages where a file has come or gone, or is a link now, or no link
/// any more. Cargo only looks at what rustc has read, and nobody has read what is new. And everything, if the
/// [variables that Cargo gives](GIVEN) are others. An engine goes on without the rest that counts [for stock
/// Rust](ForStock), or each new file would cost it a whole package, and stock says if it was wrong.
///
/// Whoever else is building there may have begun before that, and what they make comes later. So if there is something
/// to make again, this waits until they are done.
pub fn fits(
    desk: &Desk,
    question: &Question,
    target: &Path,
    snapshot: &Snapshot,
    stop: &AtomicBool,
    say: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let (note, since) = (memory(desk, target).with_extension("made"), here_since(desk, &question.root, target));
    let now = Known { since, names: all_names(desk, question, snapshot, None)?, last: None };
    if now == Known::read(&note, since) {
        return Ok(());
    }
    let profiles = profiles(target);
    let _alone = alone(&profiles, stop, say);
    let before = Known::read(&note, since);
    let why = |error| format!("in {} there may be something of before: {error}", target.display());
    make_again(&question.root, &profiles, snapshot, [&before.names, &now.names]).map_err(why)?;
    now.write(&note);
    Ok(())
}

/// Has Cargo make again what there is in the directories of these `profiles` of the packages that are others now than
/// before.
fn make_again(root: &Path, profiles: &[PathBuf], snapshot: &Snapshot, [before, now]: [&Names; 2]) -> io::Result<()> {
    forget_made(profiles, others(before, now).map(|it| root.join(it)))?;
    let is_gone = |it: (&PathBuf, &String)| it.1 == LINK && now.get(it.0) != Some(it.1);
    if before.iter().any(is_gone) {
        // What it led to can be in any of them.
        forget_made_with_others(profiles, snapshot.packages().map(|it| root.join(it)))?;
    }
    Ok(())
}

/// The packages that are not as they were before, or of which nobody knows how they were.
fn others<'a>(before: &'a Names, now: &'a Names) -> impl Iterator<Item = &'a Path> {
    let are_all = [GIVEN, OF_CLIPPY].iter().any(|it| before.get(Path::new(it)) != now.get(Path::new(it)));
    let is_other = move |it: &(&PathBuf, &String)| are_all || before.get(it.0) != Some(it.1);
    now.iter().filter(is_other).map(|it| outside::package(it.0))
}

/// Each package of a source, with a hash of the names of its files and of what some of them say. The same of what it
/// reads [somewhere else](outside). And each link, with [what says that it is one](LINK).
type Names = BTreeMap<PathBuf, String>;

const LINK: &str = "link";

/// Next to them, a name for the variables in `[env]`. Until 1.84 Cargo does not see that one has another value now, and
/// until 1.86 it does not if a build script has named it. Nothing in a worktree has this path.
const GIVEN: &str = "/[env]";

/// And the places where Clippy finds its settings. It goes up from each package to the nearest ones, and tells nobody
/// that it has looked where there were none. So when some come Cargo finds nothing to do. An edit in those that it has
/// read, Cargo sees.
const OF_CLIPPY: &str = "/[clippy]";

/// Where the macros of `sqlx` find what a database has said. They look in their package, and then at the top of the
/// workspace. When `cargo sqlx prepare` writes something else here, it gives the sources the date of now, so that Cargo
/// builds again. In a copy nobody sees that, because the sources are the same.
const SQLX: &str = ".sqlx";

/// Whether Cargo sees by itself when a file says something else. What only a macro has read, on a stable compiler
/// nobody tells it.
fn is_seen(file: &Path) -> bool {
    const BY_CARGO: [&str; 4] = ["Cargo.toml", "Cargo.lock", "rust-toolchain", "rust-toolchain.toml"];
    file.extension().is_some_and(|it| it == "rs") || BY_CARGO.iter().any(|it| file.ends_with(it))
}

/// A package that Cargo has downloaded has this next to its manifest, also if `cargo vendor` has put it in the
/// worktree. It is compiled once, and nobody looks at its sources again.
const DOWNLOADED: &str = ".cargo-checksum.json";

/// What there is in a source that Cargo [does not see](is_seen) by itself, each thing with what it says. In a package
/// that it has [downloaded](DOWNLOADED) that is everything.
///
/// Where people work, somebody can build with an edit that somebody else takes back: the editor, plain Cargo, or we, if
/// they edit while we build. Then the file says what it said, and what was made with it does not. So there it also
/// counts when each one was [touched](Snapshot::touched) for the last time, and the same of a folder with nothing else
/// in it, because one can have come and gone. What the tests write each time is a [habit](Desk::habits), and with that
/// it would all be made again each time.
fn data<'a>(snapshot: &'a Snapshot, habits: Option<&BTreeSet<PathBuf>>) -> Vec<(&'a Path, Vec<u8>)> {
    let downloaded = snapshot.names().map(|it| it.0).filter(|it| it.ends_with(DOWNLOADED));
    let downloaded: HashSet<_> = downloaded.filter_map(Path::parent).collect();
    // When somebody edits a build script Cargo runs it again, but what the one of before has left is still there.
    let packages: HashSet<_> = snapshot.packages().collect();
    let is_script = |it: &Path| it.ends_with("build.rs") && it.parent().is_some_and(|it| packages.contains(it));
    let is_downloaded = |it: &Path| !downloaded.is_empty() && it.ancestors().any(|it| downloaded.contains(it));
    let is_seen = |it: &Path| is_seen(it) && !is_script(it) && !is_downloaded(it);
    let (seen, others): (Vec<_>, Vec<_>) = snapshot.names().partition(|it| is_seen(it.0));
    let mut data: Vec<_> = others.into_iter().map(|(file, _, says)| (file, says.to_vec())).collect();
    if let Some(habits) = habits {
        // Whoever saves a source may write another file next to it first.
        let with_sources: HashSet<_> = seen.into_iter().filter_map(|it| it.0.parent()).collect();
        let counts = |it: &Path| !is_seen(it) && !with_sources.contains(it) && !habits.contains(it);
        let nanoseconds = |it: SystemTime| it.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let touched = snapshot.touched().filter(|it| counts(it.0));
        data.extend(touched.map(|(path, when)| (path, nanoseconds(when).to_le_bytes().to_vec())));
    }
    data
}

/// With the `data` all the files count, and without them only [some](fits).
fn names(snapshot: &Snapshot, data: Option<&[(&Path, Vec<u8>)]>) -> Names {
    let mut packages = Packages::of(snapshot);
    // A module has `parser.rs` or `parser/mod.rs`, and with both rustc refuses it.
    let folders: HashSet<_> =
        snapshot.names().filter(|it| it.0.ends_with("mod.rs")).filter_map(|it| it.0.parent()).collect();
    let is_twice =
        |file: &Path| file.extension().is_some_and(|it| it == "rs") && folders.contains(&*file.with_extension(""));
    // What Emacs leaves next to a file comes and goes all the time, and nothing is behind it.
    let is_link = |file: &Path, is_one: bool| is_one && (data.is_some() || !is_called_as_by_emacs(file));
    for (file, is_one, _) in snapshot.names().filter(|it| data.is_some() || is_link(it.0, it.1) || is_twice(it.0)) {
        // A link counts anyway, so it has to show that its module has another file too.
        packages.add(file, &[u8::from(is_one) + 2 * u8::from(is_twice(file))]);
    }
    for (path, says) in data.into_iter().flatten() {
        packages.add(path, says);
        let Some(depth) = path.iter().position(|it| it == SQLX) else { continue };
        packages.add_below(&path.iter().take(depth).collect::<PathBuf>(), path, says);
    }
    // A name that is no text cannot be written down as it is.
    let links = snapshot.names().filter(|it| is_link(it.0, it.1));
    let links = links.map(|it| PathBuf::from(it.0.to_string_lossy().into_owned()));
    packages.names().chain(links.map(|it| (it, LINK.into()))).collect()
}

/// What the name of each package of a source is made of. One can be inside of another one, as a project that its tests
/// use, and then what is in it counts for both.
struct Packages<'a> {
    /// Where what counts for each one is in the others.
    places: HashMap<PathBuf, usize>,
    counts: Vec<Vec<u8>>,
    /// Which ones are around the folders of the files until now. A source has thousands of files and few folders.
    around: HashMap<&'a Path, Vec<usize>>,
}

impl<'a> Packages<'a> {
    fn of(snapshot: &Snapshot) -> Self {
        let places: HashMap<_, _> = snapshot.packages().enumerate().map(|(place, it)| (it, place)).collect();
        Self { counts: vec![Vec::new(); places.len()], places, around: HashMap::new() }
    }

    /// Adds what there is at a path to all that are around it.
    fn add(&mut self, path: &'a Path, says: &[u8]) {
        let Some(folder) = path.parent() else { return };
        let find = || folder.ancestors().filter_map(|it| self.places.get(it).copied()).collect();
        for place in self.around.entry(folder).or_insert_with(find) {
            outside::add(&mut self.counts[*place], (path, says));
        }
    }

    /// Adds it to all that are in a folder, wherever that path is.
    fn add_below(&mut self, folder: &Path, path: &Path, says: &[u8]) {
        for (_, place) in self.places.iter().filter(|it| it.0.starts_with(folder)) {
            outside::add(&mut self.counts[*place], (path, says));
        }
    }

    fn names(self) -> impl Iterator<Item = (PathBuf, String)> {
        let Self { places, counts, .. } = self;
        places.into_iter().map(move |(package, place)| (package, outside::hash(&counts[place])))
    }
}

/// The same with the [variables that Cargo gives](GIVEN).
fn all_names(
    desk: &Desk,
    question: &Question,
    snapshot: &Snapshot,
    data: Option<&[(&Path, Vec<u8>)]>,
) -> Result<Names, String> {
    let mut names = names(snapshot, data);
    names.extend(desk.given_variables(question)?.map(|it| (PathBuf::from(GIVEN), it.to_string())));
    Ok(names)
}

/// The [settings of Clippy](OF_CLIPPY) that there are, if any: in the source, and from the top of the worktree up.
/// There Git may ignore them.
fn of_clippy(root: &Path, snapshot: &Snapshot) -> Option<(PathBuf, String)> {
    const FILES: [&str; 2] = [".clippy.toml", "clippy.toml"];
    let inside = snapshot.names().map(|it| it.0).filter(|it| FILES.iter().any(|name| it.ends_with(name)));
    let above = root.ancestors().flat_map(|it| FILES.map(|name| it.join(name))).filter(|it| it.is_file());
    let all: Vec<_> = inside.map(Path::to_owned).chain(above).collect();
    (!all.is_empty()).then(|| (OF_CLIPPY.into(), format!("{all:?}")))
}

/// What counts in a source for stock Cargo, before it [builds](Self::forget_older). What it says is believed in every
/// worktree with the same source, so here all the files count, because a macro can look at what there is in a folder.
/// And so do [the data](data), also where a package only [names](outside) them.
///
/// In a large project it takes as long to look at all that as Cargo needs to say [where it builds](of_stock). So
/// whoever waits for an answer has both done at once.
pub struct ForStock<'a> {
    desk: &'a Desk,
    question: &'a Question,
    snapshot: &'a Snapshot,
    data: Vec<(&'a Path, Vec<u8>)>,
    names: Names,
}

impl<'a> ForStock<'a> {
    /// Looks at the source of a snapshot. In a copy, the question is about that one.
    pub fn of(desk: &'a Desk, question: &'a Question, snapshot: &'a Snapshot) -> Result<Self, String> {
        // In a copy nobody else builds, and the dates of the source are those of the files where they work.
        let habits = (question.root == desk.root()).then(|| desk.habits());
        let data = data(snapshot, habits.as_ref());
        let mut names = all_names(desk, question, snapshot, Some(&data))?;
        // In a copy too. Stock Rust answers there about Clippy if nobody can look at all that Git ignores where they
        // work.
        names.extend(of_clippy(desk.root(), snapshot));
        Ok(Self { desk, question, snapshot, data, names })
    }

    /// Has Cargo make again what [does not fit](fits) where it is going to `build`, and what has come to this source
    /// with an older date. It goes by dates and would not see that.
    ///
    /// If another Cargo is building there for the same profile, such as the one of an editor, this waits until it is
    /// done, as stock Cargo would. Nobody touches what there is for the others. If somebody is building that, they have
    /// noted when they started, and without that nobody could tell what they have read. So each profile has a note of
    /// its own, and whoever asks about one goes by what has changed since somebody asked about that one. In a copy
    /// nobody else builds, so there all of them go together.
    pub fn forget_older(&self, build: &Path, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Result<(), String> {
        let Self { desk, question, snapshot, data, names } = self;
        let asked = if question.root == desk.root() {
            let chosen = chosen(&question.dir, &question.args, "profile").map_err(|error| error.to_string())?;
            asked_profiles(&question.args, chosen.as_deref())
        } else {
            // Every path ends with nothing, so this is all of them.
            [String::new()].into()
        };
        let there = |name: &String| profiles(build).into_iter().filter(|it| it.ends_with(name)).collect::<Vec<_>>();
        let _alone = alone(&asked.iter().flat_map(there).collect::<Vec<_>>(), stop, say);
        let since = here_since(desk, &question.root, build);
        let ignored = snapshot.older_ignored().map_err(|error| error.to_string())?;
        for profile in &asked {
            // Whoever we have waited for may have made one more.
            let (note, there) = (memory(desk, &build.join(profile)).with_extension("made"), there(profile));
            let before = Known::read(&note, since);
            let mut names = names.clone();
            names.extend(outside::hashes(&question.root, snapshot, data, &before.names));
            let why = |error| format!("in {} there may be something of before: {error}", build.join(profile).display());
            make_again(&question.root, &there, snapshot, [&before.names, &names]).map_err(why)?;
            // What has come since then is another thing in each place. If the clock was ahead once, others come now
            // that seem to be from before.
            let last = before.last.filter(|it| *it <= SystemTime::now());
            let (packages, ignored) = (snapshot.packages(), ignored.iter().cloned());
            let last = chispa_engine::forget_older(&question.root, &there, packages, snapshot.older(), ignored, last);
            let now = Known { since, names, last };
            if now != before {
                now.write(&note);
            }
        }
        Ok(())
    }
}

/// Where they have built in the project itself, for everybody who has asked in the worktree at `root`, which has its
/// diary in this directory. Only what says that it can be made again.
pub fn inside(root: &Path, diary: &Path) -> BTreeSet<PathBuf> {
    let targets = Diary::places(diary).filter_map(|it| notes::read::<Option<PathBuf>>(&it)?);
    targets.filter(|it| is_in(it, root)).map(|it| it.join(OURS)).filter(|it| has_tag(it)).collect()
}

/// Whether a directory says that it can be made again, whoever has made it.
pub(crate) fn has_tag(dir: &Path) -> bool {
    let tag = fs::read_to_string(dir.join(TAG_NAME));
    tag.is_ok_and(|it| it.lines().next() == Some(SIGNATURE))
}

/// Where it is remembered for whoever asks from this directory with these variables.
fn memory(desk: &Desk, dir: &Path) -> PathBuf {
    let asker = format!("{:?}", (dir, VARIABLES.map(env::var_os)));
    desk.diary.place(&blake3::hash(asker.as_bytes()).to_hex()[..16])
}

/// Whether we can build where Cargo does. With the cache on another disk everything would have to be copied, so we stay
/// there too.
fn is_for_us(places: &[PathBuf; 2], root: &Path, cache: &Path) -> bool {
    let disk = |it: &Path| it.ancestors().find_map(|it| fs::metadata(it).ok()).map(|it| it.dev());
    places.iter().all(|it| is_in(it, root) && is_ignored(it, root)) && disk(root) == disk(cache)
}

/// Whether something is below the top of a worktree, also if there are links on the way.
fn is_in(path: &Path, root: &Path) -> bool {
    let real = path.ancestors().find_map(|it| it.canonicalize().ok());
    path != root && path.starts_with(root) && real.is_some_and(|it| it.starts_with(root))
}

/// Whether Git does not see what is in a directory, which does not have to exist.
fn is_ignored(directory: &Path, root: &Path) -> bool {
    let git = Command::new("git").args(["check-ignore", "-q"]).arg(directory.join(OURS)).current_dir(root).output();
    git.is_ok_and(|it| it.status.success())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::home::Home;

    /// A repository that ignores `target`, with its real path, and a place for a cache that nobody has created yet.
    fn repository() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let [root, cache] = ["project", "cache"].map(|it| dir.path().canonicalize().unwrap().join(it));
        fs::create_dir(&root).unwrap();
        assert!(chispa_process::command("git").args(["init", "-q"]).current_dir(&root).status().unwrap().success());
        fs::write(root.join(".gitignore"), "/target/\n/inner/target\n").unwrap();
        (dir, root, cache)
    }

    #[test]
    fn it_has_to_be_in_the_worktree_and_ignored() {
        let (dir, root, cache) = repository();
        let fits = |target: &str, build: &str| is_for_us(&[target, build].map(|it| root.join(it)), &root, &cache);
        assert!(fits("target", "target") && fits("inner/target", "inner/target"));
        for (target, build) in [("other", "other"), ("target", "other"), ("", ""), ("target", "/fast"), ("/x", "/x")] {
            assert!(!fits(target, build), "{target} {build}");
        }
        assert!(!is_in(&root, &root), "it would be among the sources");
        symlink(dir.path(), root.join("target")).unwrap();
        assert!(!fits("target", "target"), "it is not really there");
        assert!(!is_for_us(&["inner/target"; 2].map(|it| root.join(it)), &root, Path::new("/dev")), "another disk");
    }

    #[test]
    fn each_engine_has_a_directory_of_its_own() {
        let (_dir, root, cache) = repository();
        let desk = Desk::open(&root, Home::new(cache.join("state"), cache)).unwrap();
        let places = || ["quick", "ohm", "forge"].map(|it| find(&desk, it).unwrap().to_path_buf());
        // Nobody knows where this project builds, because it is none.
        let [ours, ohm, forge] = places();
        assert!(ours.starts_with(desk.home.quick()));
        assert_eq!([ohm, forge], ["ohm", "forge"].map(|it| ours.join("engines").join(it)));

        fs::write(memory(&desk, &desk.dir()), serde_json::to_vec(&root.join("target")).unwrap()).unwrap();
        let ours = root.join("target/chispa");
        assert_eq!(places(), [ours.clone(), ours.join("engines/ohm"), ours.join("engines/forge")]);
        let diary =
            desk.home.worktrees().join(desk.worktree.place_in(&desk.home.quick()).unwrap().file_name().unwrap());
        let all = || inside(&root, &diary);
        assert_eq!(all(), [ours.clone()].into(), "all of it goes away together, whoever has built");
        fs::remove_file(ours.join(TAG_NAME)).unwrap();
        assert!(all().is_empty() && places()[0] == ours);
        assert_eq!(all(), [ours].into(), "whoever builds there says again that it can go");
    }

    #[test]
    fn for_stock_rust_an_edit_counts_that_cargo_does_not_see() {
        let (_dir, root, cache) = repository();
        let desk = Desk::open(&root, Home::new(cache.join("state"), cache)).unwrap();
        let names_with = |file: &str, says: &str, all: bool| {
            write(&root.join(file), says);
            let snapshot = desk.worktree.snapshot().unwrap();
            names(&snapshot, all.then(|| data(&snapshot, None)).as_deref())
        };
        for manifest in ["one/Cargo.toml", "one/tests/project/Cargo.toml", "two/Cargo.toml"] {
            names_with(manifest, "", true);
        }
        let are_others = |file: &str, all: bool| {
            let (before, now) = (names_with(file, "right", all), names_with(file, "wrong", all));
            others(&before, &now).map(Path::to_owned).collect::<Vec<_>>()
        };
        let [one, project, two] = ["one", "one/tests/project", "two"].map(Path::new);
        assert_eq!(are_others("one/data/schema.json", true), [one]);
        assert_eq!(are_others("one/tests/project/data/words.txt", true), [one, project], "one is inside of the other");
        assert_eq!(are_others("one/.sqlx/query.json", true), [one, project]);
        assert_eq!(are_others("one/build.rs", true), [one], "what the one of before has made is still there");
        assert_eq!(are_others(".sqlx/query.json", true), [one, project, two]);
        assert!(are_others("one/data/schema.json", false).is_empty(), "stock says so later");
        for file in [
            "one/src/lib.rs",
            "one/src/build.rs",
            "one/Cargo.toml",
            "one/Cargo.lock",
            "one/rust-toolchain",
            "README.md",
        ] {
            assert!(are_others(file, true).is_empty(), "{file}");
        }
    }

    /// Without the one that counts, Cargo makes every package again.
    #[test]
    fn the_link_that_emacs_leaves_next_to_a_file_does_not_count_for_an_engine() {
        let (_dir, root, cache) = repository();
        let desk = Desk::open(&root, Home::new(cache.join("state"), cache)).unwrap();
        write(&root.join("one/Cargo.toml"), "");
        let names = |all: bool| {
            let snapshot = desk.worktree.snapshot().unwrap();
            names(&snapshot, all.then(|| data(&snapshot, None)).as_deref())
        };
        let before = [false, true].map(names);
        symlink("somebody@somewhere.1234:1766650000", root.join("one/.#lib.rs")).unwrap();
        assert_eq!(names(false), before[0]);
        assert_ne!(names(true), before[1], "a macro can see it");
        symlink("nothing", root.join("one/link")).unwrap();
        assert_ne!(names(false), before[0]);
    }

    #[test]
    fn what_a_package_names_counts_for_it_wherever_that_is() {
        let (_dir, root, cache) = repository();
        let desk = Desk::open(&root, Home::new(cache.join("state"), cache)).unwrap();
        for (file, says) in [
            ("db/Cargo.toml", "[package]\nreadme = \"../README.md\"\n"),
            (
                "db/src/deep/embeds.rs",
                "migrate!(\"../migrations\"); template!(\"../../../pages/one.html\"); cd(\"..\"); \
                 files(\"../cases/**/*.json\");",
            ),
            ("web/Cargo.toml", "[package]\n"),
            ("web/askama.toml", "[general]\ndirs = [\"templates\", \"../db/data\"]\n"),
            ("web/src/lib.rs", ""),
            ("other/Cargo.toml", "[package]\n"),
            ("migrations/1.sql", "one"),
        ] {
            write(&root.join(file), says);
        }
        symlink("../shared/assets", root.join("web/assets")).unwrap();
        let hashes = |before: &Names| {
            let snapshot = desk.worktree.snapshot().unwrap();
            outside::hashes(&root, &snapshot, &data(&snapshot, None), before)
        };
        let mut last = hashes(&Names::new());
        let mut others_after = |file: &str, says: &str| {
            write(&root.join(file), says);
            let now = hashes(&last);
            let packages: Vec<_> =
                others(&last, &now).filter(|it| it.is_relative()).map(|it| it.to_str().unwrap().to_owned()).collect();
            last = now;
            packages.join(" ")
        };
        for (file, expected) in [
            ("migrations/2.sql", "db"),
            ("migrations/deep/3.sql", "db"),
            ("pages/one.html", "db"),
            ("cases/deep/one.json", "db"),
            ("db/data/words.txt", "web"),
            ("shared/assets/logo.svg", "web"),
            ("README.md", ""),
            ("shared/words.txt", ""),
            ("migrations/build.rs", ""),
        ] {
            assert_eq!(others_after(file, "right"), expected, "{file} comes");
            assert_eq!(others_after(file, "wrong"), expected, "{file} says something else");
        }
        assert_eq!(others_after("web/src/lib.rs", "migrate!(\"../migrations\");"), "", "Cargo sees that by itself");
        assert_eq!(others_after("migrations/2.sql", "more"), "db web");
    }

    /// Where people work, somebody can be building for another one.
    #[test]
    fn only_in_a_copy_all_the_profiles_are_brought_to_the_source() {
        let (dir, root, cache) = repository();
        let desk = Desk::open(&root, Home::new(cache.join("state"), cache)).unwrap();
        for (place, expected) in [(root, [true, false]), (dir.path().join("copy"), [true, true])] {
            write(&place.join("Cargo.toml"), "[package]\nname = \"leaf\"\n");
            let note = |it: &str| place.join(format!("target/{it}/.fingerprint/leaf-0123456789abcdef/lib-leaf"));
            let notes = ["debug", "release"].map(note);
            notes.iter().for_each(|it| write(it, ""));
            let command = chispa_verdict::verdict::Command { dir: String::new(), args: vec!["check".into()] };
            let question = crate::desk::question(&command, &place).unwrap();
            let (snapshot, stop) = (desk.worktree.snapshot().unwrap(), AtomicBool::new(false));
            let counts = ForStock::of(&desk, &question, &snapshot).unwrap();
            counts.forget_older(&place.join("target"), &stop, &mut |_| ()).unwrap();
            assert_eq!(notes.map(|it| !it.exists()), expected, "{}", place.display());
        }
    }

    /// Whoever has built meanwhile has read the edit, and nobody else knows.
    #[test]
    fn where_people_work_it_counts_that_somebody_has_taken_an_edit_back() {
        let (dir, root, cache) = repository();
        let desk = Desk::open(&root, Home::new(cache.join("state"), cache)).unwrap();
        let [words, other, source] = ["data/words.txt", "data/more/other.txt", "src/lib.rs"].map(|it| root.join(it));
        let is_made_again = |place: &Path, what: &dyn Fn()| {
            let note = place.join("target/debug/.fingerprint/leaf-0123456789abcdef/lib-leaf");
            write(&note, "");
            what();
            let command = chispa_verdict::verdict::Command { dir: String::new(), args: vec!["check".into()] };
            let question = crate::desk::question(&command, place).unwrap();
            let (snapshot, stop) = (desk.worktree.snapshot().unwrap(), AtomicBool::new(false));
            let counts = ForStock::of(&desk, &question, &snapshot).unwrap();
            counts.forget_older(&place.join("target"), &stop, &mut |_| ()).unwrap();
            !note.exists()
        };
        let take_back = || ["wrong", "right"].iter().for_each(|it| write(&words, it));
        let come_and_go = |file: &Path| {
            write(file, "for a moment");
            fs::remove_file(file).unwrap();
        };
        [&words, &source].iter().for_each(|it| write(it, "right"));
        for (place, expected) in [(root.clone(), true), (dir.path().join("copy"), false)] {
            write(&place.join("Cargo.toml"), "[package]\nname = \"leaf\"\n");
            assert!(is_made_again(&place, &|| ()), "nobody knows what there was");
            assert!(!is_made_again(&place, &|| ()));
            assert_eq!(is_made_again(&place, &take_back), expected);
            assert_eq!(is_made_again(&place, &|| come_and_go(&other)), expected);
            assert!(!is_made_again(&place, &|| come_and_go(&source.with_extension("tmp"))), "each save would do it");
        }
        desk.remember_habits(vec!["data/words.txt".into()]);
        is_made_again(&root, &|| ());
        assert!(!is_made_again(&root, &take_back), "each run of the tests does it");
        assert!(is_made_again(&root, &|| write(&words, "wrong")));
    }

    /// As when somebody moves a project away and brings another one with all that was built in it.
    #[test]
    fn what_was_known_of_a_directory_does_not_count_if_it_was_for_another_place() {
        let (_dir, root, cache) = repository();
        let desk = Desk::open(&root, Home::new(cache.join("state"), cache.clone())).unwrap();
        let (target, note) = (root.join("target"), root.join("note"));
        let since = here_since(&desk, &root, &target);
        assert!(since.is_some() && here_since(&desk, &root, &target) == since);
        let known = Known { since, names: [("leaf".into(), "1".into())].into(), last: None };
        known.write(&note);
        assert_eq!(Known::read(&note, since), known);
        // On Linux the clock that dates the files stands still for some milliseconds.
        thread::sleep(Duration::from_millis(20));
        fs::write(target.join(MADE_FOR), "/another/place").unwrap();
        let since = here_since(&desk, &root, &target);
        assert_eq!(fs::read_to_string(target.join(MADE_FOR)).unwrap(), root.to_str().unwrap());
        assert_eq!([since, None].map(|it| Known::read(&note, it)), [(); 2].map(|()| Known::default()));
    }

    /// As on a full disk, or if a folder has a name that is no text.
    #[test]
    fn what_was_known_goes_if_what_there_is_now_cannot_be_noted() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("note");
        let write = |package: &[u8]| {
            let names = [(Path::new(OsStr::from_bytes(package)).into(), "1".into())].into();
            Known { names, ..Known::default() }.write(&note);
            note.exists()
        };
        assert_eq!([b"leaf", b"\xffeaf"].map(|it| write(it)), [true, false]);
    }

    fn write(file: &Path, says: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, says).unwrap();
    }
}
