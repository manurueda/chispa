//! What Cargo does not see, because it goes by dates.
//!
//! A file can come to its place with an older date than what was made without it. Somebody keeps a copy, tries
//! something and moves the copy back, or `rsync` brings an edit from another computer. Then Cargo finds nothing to do,
//! and the tests are those of the source from before. But the system knows when each file came, and no program can
//! change that. Of one that came with its whole directory it only knows when the directory did, until somebody puts
//! something else in it.
//!
//! What was made with such a file is made again. That is all that there is of the package where it is, and whatever has
//! read it from another one. Of what Git ignores only what has read it: it changes all the time, and most of it has
//! nothing to do with Rust.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chispa_process::files::if_there;
use toml::Table;

use super::{asked, noted};

/// Two moments of a file, by the clock that dates files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Moments {
    /// When somebody wrote it, or what a program says about that.
    written: SystemTime,
    /// When it became as it is in this place.
    came: SystemTime,
}

impl Moments {
    fn of(it: &Metadata) -> Self {
        let time = |seconds: i64, rest: i64| UNIX_EPOCH + Duration::new(seconds.max(0).cast_unsigned(), rest as u32);
        Self { written: time(it.mtime(), it.mtime_nsec()), came: time(it.ctime(), it.ctime_nsec()) }
    }

    /// Whether Cargo believes that something that was made then was made with this one, and it was not.
    fn misleads(&self, made: Self) -> bool {
        // If what was made has come from somewhere else after this one, whoever brought both means it.
        self.written <= made.written && made.came < self.came
    }
}

/// What somebody finds at a path, and since when.
struct Arrival {
    /// The moments of the link, if it is one. Cargo only looks at what is behind it. So it never sees another link,
    /// however new it is.
    link: Option<Moments>,
    /// The file, or what is behind the link, which came with that. Nothing if it leads nowhere.
    found: Option<(Moments, Metadata)>,
}

impl Arrival {
    fn moments(&self) -> impl Iterator<Item = Moments> {
        self.link.into_iter().chain(self.found.iter().map(|it| it.0))
    }
}

/// When what there is in a worktree came to its place.
struct Arrivals<'a> {
    root: &'a Path,
    /// The last time that somebody moved each directory, or one above it.
    moved: HashMap<PathBuf, Option<SystemTime>>,
}

impl<'a> Arrivals<'a> {
    fn of(root: &'a Path) -> Self {
        Self { root, moved: HashMap::new() }
    }

    fn at(&mut self, path: &Path) -> Option<Arrival> {
        let own = fs::symlink_metadata(path).ok()?;
        let with = path.parent().and_then(|it| self.with(it));
        let came = with.unwrap_or(UNIX_EPOCH).max(Moments::of(&own).came);
        let link = own.is_symlink().then_some(Moments { written: UNIX_EPOCH, came });
        let found = if link.is_some() { fs::metadata(path).ok() } else { Some(own) };
        let since = |it: &Metadata| Moments { came: came.max(Moments::of(it).came), ..Moments::of(it) };
        Some(Arrival { link, found: found.map(|it| (since(&it), it)) })
    }

    /// When a directory came with all that is in it, if somebody has moved it or one above it.
    fn with(&mut self, directory: &Path) -> Option<SystemTime> {
        if directory == self.root || !directory.starts_with(self.root) {
            return None;
        }
        if let Some(known) = self.moved.get(directory) {
            return *known;
        }
        // Whoever puts something in it or takes it away changes both of its dates.
        let own = fs::symlink_metadata(directory).ok().map(|it| Moments::of(&it)).filter(|it| it.written < it.came);
        let came = own.map(|it| it.came).max(self.with(directory.parent()?));
        self.moved.insert(directory.into(), came);
        came
    }
}

/// A file of a worktree that may look older there than it is.
struct Older<'a> {
    arrival: Arrival,
    /// The directory of the package where it is.
    package: Option<&'a Path>,
    /// The folder where it really is, if Git ignores it.
    ignored_in: Option<PathBuf>,
}

impl<'a> Older<'a> {
    fn all(root: &Path, files: &'a [PathBuf], is_ignored: bool) -> Vec<Self> {
        let (mut nearest, mut folders, mut arrivals) = (HashMap::new(), HashMap::new(), Arrivals::of(root));
        let one = |path: &'a PathBuf| {
            let arrival = arrivals.at(path)?;
            // A link can lead to a whole package.
            let is_folder = arrival.found.as_ref().is_some_and(|it| it.1.is_dir());
            let directory = if is_folder { Some(path.as_path()) } else { path.parent() };
            let find = || directory?.ancestors().find(|it| it.join("Cargo.toml").exists());
            // In a copy they can be all, and most of them have others next to them.
            let package = *nearest.entry(directory).or_insert_with(find);
            let folder = path.parent().filter(|_| is_ignored);
            let ignored_in = folders.entry(folder).or_insert_with(|| folder?.canonicalize().ok()).clone();
            Some(Self { arrival, package, ignored_in })
        };
        files.iter().filter_map(one).collect()
    }

    fn misleads(&self, made: Moments) -> bool {
        self.arrival.moments().any(|it| it.misleads(made))
    }

    /// Whether this is what somebody finds there, by whichever way.
    fn is(&self, other: &Metadata) -> bool {
        self.arrival.found.as_ref().is_some_and(|(_, it)| (it.dev(), it.ino()) == (other.dev(), other.ino()))
    }

    /// Whether it can count for whoever has looked at a folder that is really here. In doubt a file does, because there
    /// can be links in the folder. But what Git ignores changes all the time.
    fn may_be_in(&self, folder: &Path) -> bool {
        self.ignored_in.as_ref().is_none_or(|it| it.starts_with(folder))
    }
}

/// Something that Cargo has made of a package.
struct Made<'a> {
    /// The directories of the packages with that name. If there are several workspaces in a worktree, two can have the
    /// same.
    packages: &'a BTreeSet<PathBuf>,
    /// Where Cargo notes what it was made with.
    notes: PathBuf,
    /// Where a build script has run, if it is what that has done.
    run: PathBuf,
}

impl Made<'_> {
    /// When somebody started to make it. The first file is from then.
    fn since(&self) -> Option<Moments> {
        self.moments().min()
    }

    /// Whether some of it is from a moment that is still to come.
    fn is_ahead_of(&self, now: SystemTime) -> bool {
        self.moments().any(|it| it.written > now)
    }

    fn moments(&self) -> impl Iterator<Item = Moments> {
        // The notes of what a build script has done are from when it ended, and Cargo goes by when it started.
        let started = self.run.join("invoked.timestamp");
        inside(&self.notes).chain([started]).filter_map(|it| Some(Moments::of(&it.metadata().ok()?)))
    }

    /// Whether one of these can be in it. They can be of another package or of none, as with
    /// `include_str!("../../words.txt")`, or if a build script looks at a folder for several packages.
    fn is_with(&self, files: &[&Older<'_>]) -> bool {
        // A macro can look at whatever there is in its package, and nobody notes that.
        let is_here = |it: &&Older<'_>| {
            let counts = it.ignored_in.is_none() || it.arrival.link.is_some();
            counts && it.package.is_some_and(|it| self.packages.contains(it))
        };
        // Nobody knows where a link led before. Of a file of the workspace Cargo only notes where it really is, and not
        // that it has found it through a link.
        let has_link = files.iter().any(|it| it.arrival.link.is_some());
        let may_have_led = |package: &Path, path: &Path| {
            has_link && (!path.starts_with(package) || path.ancestors().any(Path::is_symlink))
        };
        // If one is not there any more, Cargo sees that.
        let is_one = |package: &Path, path: &Path| {
            path.metadata().is_ok_and(|now| {
                // If nobody can tell where it is, that is nothing, and everything is in it.
                let folder = now.is_dir().then(|| path.canonicalize().unwrap_or_default());
                let is_it =
                    |it: &&Older<'_>| folder.as_ref().map_or_else(|| it.is(&now), |folder| it.may_be_in(folder));
                files.iter().any(is_it) || may_have_led(package, path)
            })
        };
        // In doubt it is.
        let has_read = |package: &PathBuf| {
            noted::read(package, &self.notes).is_none_or(|it| it.iter().any(|it| is_one(package, it)))
        };
        !files.is_empty() && (files.iter().any(is_here) || self.packages.iter().any(has_read))
    }

    /// What a build script has left that does not have to come back when it runs again, if this is what that has done.
    /// That is all of it. But if another tool goes on from what it keeps in a folder there, the folders stay: from
    /// nothing that one can take minutes, each time that somebody edits something in the package.
    fn left(&self) -> Vec<PathBuf> {
        // Until 1.100 it is next to what the script has said. Since then each thing has such a folder, also what is no
        // script.
        let left = if self.run.ends_with("run") { self.run.with_file_name("out") } else { self.run.join("out") };
        let all = inside(&left).filter(|_| self.run.is_dir());
        let (folders, mut goes): (Vec<_>, Vec<_>) = all.partition(|it| is_folder(it));
        if !folders.iter().any(|it| OF_TOOLS.iter().any(|name| it.join(name).exists())) {
            goes.extend(folders);
        }
        goes
    }

    /// Has Cargo make it again, and whatever was made with it.
    fn forget(&self) -> io::Result<()> {
        // Without its notes Cargo makes it again. But it only does the same with what was made with it if it does not
        // find what rustc has read, or what a build script has said, which had another name before 1.100. So if
        // somebody kills us, those have gone first.
        let said = ["output", "stdout"].map(|it| self.run.join(it));
        let (lists, others): (Vec<_>, Vec<_>) = inside(&self.notes).partition(|it| noted::is_list(it));
        let forgotten = said.into_iter().chain(lists).chain(others).map(|it| {
            let told = tell_others(&it);
            // Another Cargo may be tidying up there.
            if_there(fs::remove_file(it)).and(told)
        });
        // If one stays, the others go all the same.
        forgotten.fold(Ok(()), Result::and)?;
        // Cargo never takes this away. What the script does not make any more would still be there for whoever reads
        // it. It goes last, because it only comes back if the script runs again. What a script has closed stays, as
        // with plain Cargo.
        let remove = |it: PathBuf| if is_folder(&it) { fs::remove_dir_all(it) } else { fs::remove_file(it) };
        self.left().into_iter().for_each(|it| _ = remove(it));
        Ok(())
    }
}

/// What says that a tool goes on from what there is in a folder: CMake, Ninja, make, what `configure` has prepared, and
/// Cargo.
const OF_TOOLS: [&str; 5] = ["CMakeCache.txt", "build.ninja", "Makefile", "config.status", "CACHEDIR.TAG"];

fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|it| it.is_dir())
}

/// Has whoever else has this file run their build script again, if it is what says that they do not have to. With `cp
/// -l` the files that the script left are theirs too, and here it is about to write in them. Empty is what a build
/// leaves that did not end. When Cargo has another one here, nobody can find theirs any more.
fn tell_others(note: &Path) -> io::Result<()> {
    let is_one = note.file_name().is_some_and(|it| it.to_string_lossy().starts_with("run-build-script-"));
    if is_one && fs::symlink_metadata(note).is_ok_and(|it| it.is_file() && it.nlink() > 1) {
        File::options().write(true).truncate(true).open(note)?;
    }
    Ok(())
}

/// The same as [`forget`], before somebody else who may be a Cargo builds there. The `packages`, the `files` and what
/// Git has `ignored` are relative to the `root` of the worktree, and what came until `last` has had its turn. Says when
/// the last one came.
///
/// Editors that write a file somewhere else and move it to its place leave an older date each time, by very little.
/// They count too, because a build can end between both.
///
/// If the clock was ahead when somebody built, Cargo takes all that people write until that moment for something older.
/// So what seems to be from then is made again too.
pub fn forget_older(
    root: &Path,
    profiles: &[PathBuf],
    packages: impl Iterator<Item = PathBuf>,
    files: impl Iterator<Item = PathBuf>,
    ignored: impl Iterator<Item = PathBuf>,
    last: Option<SystemTime>,
) -> Option<SystemTime> {
    let mut arrivals = Arrivals::of(root);
    let is_older = |it: &Moments| it.written < it.came;
    let mut later = |it: PathBuf| {
        let it = root.join(it);
        let came = arrivals.at(&it)?.moments().filter(is_older).map(|it| it.came).max()?;
        (last < Some(came)).then_some((came, it))
    };
    let (came, files): (Vec<_>, Vec<_>) = files.filter_map(&mut later).unzip();
    let (came_too, ignored): (Vec<_>, Vec<_>) = ignored.filter_map(&mut later).unzip();
    let packages: Vec<_> = packages.map(|it| root.join(it)).collect();
    let (names, now) = (by_name(packages.iter().cloned()), SystemTime::now());
    made(profiles, &names).iter().filter(|it| it.is_ahead_of(now)).for_each(|it| _ = it.forget());
    forget(root, profiles, packages.into_iter(), &files, &ignored);
    came.into_iter().chain(came_too).max().or(last)
}

/// Has Cargo make again what it has made in the directories of these `profiles` of these packages of a worktree with
/// one of these files, or with something that Git has `ignored`, if that has come since then with an older date. If
/// that is not possible, it is as with plain Cargo.
pub(super) fn forget(
    root: &Path,
    profiles: &[PathBuf],
    packages: impl Iterator<Item = PathBuf>,
    files: &[PathBuf],
    ignored: &[PathBuf],
) {
    let mut older = Older::all(root, files, false);
    older.extend(Older::all(root, ignored, true));
    let Some(last) = older.iter().flat_map(|it| it.arrival.moments()).map(|it| it.came).max() else { return };
    // A link can lead to a whole package, and Git can ignore one.
    let theirs = older.iter().filter_map(|it| it.package).map(Path::to_owned);
    let packages: BTreeSet<_> = packages.chain(theirs).collect();
    for made in made(profiles, &by_name(packages.into_iter())) {
        // In a copy all the files look older, and nearly always everything was made since then.
        let Some(since) = made.since().filter(|it| it.came < last) else { continue };
        let misleading: Vec<_> = older.iter().filter(|it| it.misleads(since)).collect();
        if made.is_with(&misleading) {
            _ = made.forget();
        }
    }
}

/// Has Cargo make again all that it has made in the directories of these `profiles` of the packages in these others.
/// Whoever does without Cargo there has to ask it too: they may have looked at the source after whatever has changed,
/// and before anybody knew that something was to be made again.
pub fn forget_made(profiles: &[PathBuf], packages: impl Iterator<Item = PathBuf>) -> io::Result<()> {
    asked::forget_plans(profiles)?;
    made(profiles, &by_name(packages)).iter().try_for_each(Made::forget)
}

/// The same for what was made with something that is in none of these packages. When a link is gone, or something else
/// is in its place, nobody can ask it any more where it led. Since 1.101 Cargo only notes that place, and there nothing
/// has changed.
pub fn forget_made_with_others(profiles: &[PathBuf], packages: impl Iterator<Item = PathBuf>) -> io::Result<()> {
    let is_with_others = |made: &&Made<'_>| {
        let is_other = |package: &PathBuf| {
            noted::read(package, &made.notes).is_none_or(|it| it.iter().any(|it| !it.starts_with(package)))
        };
        made.packages.iter().any(is_other)
    };
    made(profiles, &by_name(packages)).iter().filter(is_with_others).try_for_each(Made::forget)
}

/// The directories of some packages by the name of each one.
type Names = BTreeMap<String, BTreeSet<PathBuf>>;

fn by_name(packages: impl Iterator<Item = PathBuf>) -> Names {
    let mut names = Names::new();
    for (name, package) in packages.filter_map(|it| Some((name(&it)?, it))) {
        names.entry(name).or_default().insert(package);
    }
    names
}

/// The name of the package in a directory, if there is one. Cargo still knows the old name of the table that says it.
fn name(package: &Path) -> Option<String> {
    let manifest: Table = fs::read_to_string(package.join("Cargo.toml")).ok()?.parse().ok()?;
    let about = manifest.get("package").or_else(|| manifest.get("project"))?;
    Some(about.get("name")?.as_str()?.to_owned())
}

/// What Cargo has made of some packages in each of these directories.
fn made<'a>(profiles: &[PathBuf], names: &'a Names) -> Vec<Made<'a>> {
    let of_profile = |profile: &PathBuf| {
        let (build, mut all) = (profile.join("build"), Vec::new());
        for (name, packages) in names.iter().take_while(|_| build.is_dir()) {
            let one = |it: PathBuf| Made { packages, notes: it.join("fingerprint"), run: it.join("run") };
            all.extend(inside(&build.join(name)).map(one));
        }
        // Until 1.100 all the notes are together, and each one has the name of the package and a number.
        all.extend(inside(&profile.join(".fingerprint")).filter_map(|notes| {
            let name = notes.file_name()?.to_str()?;
            Some(Made { packages: names.get(name.rsplit_once('-')?.0)?, run: build.join(name), notes })
        }));
        all
    };
    profiles.iter().flat_map(of_profile).collect()
}

pub(super) fn inside(directory: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(directory).into_iter().flatten().flatten().map(|it| it.path())
}

#[cfg(test)]
mod tests {
    use std::iter;
    use std::os::unix::fs::symlink;

    use super::super::files::Files;
    use super::super::noted::testing::list;
    use super::super::part::testing::{Place, tick};
    use super::*;

    const NOTES: [&str; 4] = [
        "target/debug/build/leaf/7f10ab/fingerprint",
        "target/there/release/build/leaf/7f10ab/fingerprint",
        "target/debug/.fingerprint/leaf-0123456789abcdef",
        "target/debug/.fingerprint/leaf-more-0123456789abcdef",
    ];

    /// What a build script has said, if that is what each of them is about.
    const SAID: [&str; 4] = [
        "target/debug/build/leaf/7f10ab/run/stdout",
        "target/there/release/build/leaf/7f10ab/run/stdout",
        "target/debug/build/leaf-0123456789abcdef/output",
        "target/debug/build/leaf-more-0123456789abcdef/output",
    ];

    /// And what it has made.
    const MADE: [&str; 4] = [
        "target/debug/build/leaf/7f10ab/out/words.rs",
        "target/there/release/build/leaf/7f10ab/out/words.rs",
        "target/debug/build/leaf-0123456789abcdef/out/words.rs",
        "target/debug/build/leaf-more-0123456789abcdef/out/words.rs",
    ];

    fn profiles(place: &Place) -> Vec<PathBuf> {
        super::super::profiles::profiles(&place.path("target"))
    }

    /// Writes down that somebody has made each of them with its own source, and nothing else.
    fn make(place: &Place) {
        for said in SAID.iter().chain(&MADE) {
            place.write(said, "cargo:rustc-env=WORDS=right");
        }
        for (file, text) in [("invoked.timestamp", vec![]), ("dep-lib-leaf", list(&[(0, "src/lib.rs")]))] {
            tick();
            for notes in NOTES.map(|it| place.path(it)) {
                fs::create_dir_all(&notes).unwrap();
                fs::write(notes.join(file), &text).unwrap();
            }
        }
        tick();
    }

    /// Those that are left if this happens after everything was made.
    fn left(happens: impl FnOnce(&Place)) -> Vec<usize> {
        let place = Place::new();
        place.write("Cargo.toml", "[workspace]");
        for package in ["leaf", "leaf-more", "leaf/inner", "other/leaf"] {
            let name = package.rsplit('/').next().unwrap();
            place.write(&format!("{package}/Cargo.toml"), &format!("[package]\nname = \"{name}\""));
        }
        place.write("copy", "");
        place.write("folder/deep/lib.rs", "");
        make(&place);
        happens(&place);
        let (root, files) = (place.path(""), Files::read(&place.path("")));
        // As if Git ignored all that is in the folders with that name.
        let is_ignored = |it: &PathBuf| it.iter().any(|it| it == "ignored");
        let (ignored, known): (Vec<_>, Vec<_>) = files.older().iter().cloned().partition(is_ignored);
        forget(&root, &profiles(&place), files.packages(), &known, &ignored);
        let is_there = |at: &usize| {
            let is_there = inside(&place.path(NOTES[*at])).count() > 0;
            assert_eq!(place.path(SAID[*at]).exists(), is_there, "Cargo would leave what was made with it");
            assert_eq!(place.path(MADE[*at]).exists(), is_there, "the next script may not make it any more");
            is_there
        };
        (0..NOTES.len()).filter(is_there).collect()
    }

    /// The same if somebody replaces the file at this path by one with an older date, and this happens before that.
    fn left_without(path: &str, before: impl FnOnce(&Place)) -> Vec<usize> {
        left(|place| {
            place.write(path, "");
            before(place);
            tick();
            fs::rename(place.path("copy"), place.path(path)).unwrap();
        })
    }

    /// Writes down that rustc has read this for the second one too.
    fn read(place: &Place, start: u8, path: &str) {
        fs::write(place.path(NOTES[1]).join("dep-lib-leaf"), list(&[(0, "src/lib.rs"), (start, path)])).unwrap();
    }

    #[test]
    fn what_comes_later_and_looks_older_is_not_in_what_was_made() {
        let come = |to: &'static str| move |it: &Place| fs::rename(it.path("copy"), it.path(to)).unwrap();
        assert_eq!(left(come("leaf/build.rs")), [3]);
        assert_eq!(left(come("leaf-more/data")), [0, 1, 2]);
        assert_eq!(left(come("other/leaf/data")), [3], "nobody knows which of the two it is");
        let link = |to: &'static str| move |it: &Place| symlink(it.path("copy"), it.path(to)).unwrap();
        assert_eq!(left(link("leaf/build.rs")), [3], "it leads to one from before");
        let folder = |it: &Place| fs::rename(it.path("folder"), it.path("leaf/src")).unwrap();
        assert_eq!(left(folder), [3], "what is in it keeps both dates");
        let both = |it: &Place| {
            it.write("new", "");
            symlink(it.path("new"), it.path("leaf/build.rs")).unwrap();
        };
        assert_eq!(left(|it| symlink("nowhere", it.path("leaf/build.rs")).unwrap()), [3], "it leads nowhere");
        assert_eq!(left(both), [3], "Cargo looks at what the link led to before");
        let all = [0, 1, 2, 3];
        assert_eq!(left(come("of-no-package")), all);
        assert_eq!(left(|_| ()), all);
        assert_eq!(left(|it| _ = it.write("leaf/build.rs", "")), all, "Cargo sees this one");
        let new = |it: &Place| {
            it.write("new", "");
            tick();
            fs::rename(it.path("new"), it.path("leaf/build.rs")).unwrap();
        };
        assert_eq!(left(new), all, "and this one, which is newer than what was made");
        let two = |it: &Place| {
            come("leaf/data")(it);
            fs::rename(it.path("folder/deep/lib.rs"), it.path("leaf-more/data")).unwrap();
        };
        assert!(left(two).is_empty());
    }

    #[test]
    fn what_was_there_before_is_in_what_was_made() {
        let come = |place: &Place| {
            fs::rename(place.path("copy"), place.path("leaf/data")).unwrap();
            tick();
            make(place);
            // The directory where it is has changed since then, and it has not come with that.
            place.write("leaf/new", "");
            fs::rename(place.path("folder/deep/lib.rs"), place.path("leaf-more/data")).unwrap();
        };
        assert_eq!(left(come), [0, 1, 2]);
    }

    #[test]
    fn a_link_can_lead_out_of_the_worktree() {
        let away = Place::new();
        away.write("package/Cargo.toml", "[package]\nname = \"leaf-more\"");
        let package = |it: &Place| symlink(away.path("package"), it.path("shared")).unwrap();
        assert_eq!(left(package), [0, 1, 2], "it is one more package with that name");

        let (old, words) = (away.write("old", ""), away.write("words.txt", ""));
        let file = |it: &Place| {
            symlink(&words, it.path("leaf/words.txt")).unwrap();
            tick();
            make(it);
            fs::rename(&old, &words).unwrap();
        };
        assert_eq!(left(file), [3], "the link is from before, and what it leads to is not");
    }

    #[test]
    fn a_date_can_be_from_before_all_dates() {
        let come = |place: &Place| {
            let file = fs::File::options().write(true).open(place.path("copy")).unwrap();
            file.set_modified(UNIX_EPOCH - Duration::from_secs(1)).unwrap();
            fs::rename(place.path("copy"), place.path("leaf/build.rs")).unwrap();
        };
        assert_eq!(left(come), [3]);
    }

    #[test]
    fn what_rustc_has_read_can_be_anywhere() {
        let (all, others) = ([0, 1, 2, 3], [0, 2, 3]);
        let whole = |path: &'static str| move |it: &Place| read(it, 1, it.path(path).to_str().unwrap());
        assert_eq!(left_without("words.txt", whole("leaf/../words.txt")), others);
        assert_eq!(left_without("words.txt", whole("leaf/../Cargo.toml")), all);
        assert_eq!(left_without("words.txt", |_| ()), all);
        assert_eq!(left_without("leaf-more/words.txt", whole("leaf-more/words.txt")), [0, 2]);
        assert_eq!(left_without("leaf/inner/words.txt", |it| read(it, 0, "inner/words.txt")), others);
        assert_eq!(left_without("words.txt", |it| read(it, 2, "words.txt")), others);
        let next_to_the_other = |it: &Place| read(it, 0, "../words.txt");
        assert_eq!(left_without("other/words.txt", next_to_the_other), others, "two packages have that name");
        let unknown = |it: &Place| fs::write(it.path(NOTES[1]).join("dep-lib-leaf"), "").unwrap();
        assert_eq!(left_without("words.txt", unknown), others, "in doubt it is made again");
        let link = |it: &Place| {
            it.write("second/words.txt", "");
            symlink("second", it.path("shared")).unwrap();
            read(it, 1, it.path("shared/words.txt").to_str().unwrap());
        };
        assert_eq!(left(link), others, "before that there can have been another one");
        let link = |it: &Place| {
            it.write("one.txt", "");
            read(it, 2, "one.txt");
            tick();
            symlink("copy", it.path("words.txt")).unwrap();
        };
        assert_eq!(left(link), others, "before that it can have led to that one, and nobody has noted by which way");
    }

    #[test]
    fn what_git_ignores_only_counts_for_whoever_has_read_it() {
        let (all, others) = ([0, 1, 2, 3], [0, 2, 3]);
        assert_eq!(left_without("ignored/words.txt", |it| read(it, 2, "ignored/words.txt")), others);
        assert_eq!(left_without("leaf/ignored/words.txt", |it| read(it, 0, "ignored/words.txt")), others);
        assert_eq!(left_without("leaf/ignored/words.txt", |_| ()), all);
        let link = |it: &Place| {
            it.write("leaf/ignored/one.txt", "");
            tick();
            symlink("one.txt", it.path("leaf/ignored/words.txt")).unwrap();
        };
        assert_eq!(left(link), [3], "for Cargo what it led to was a file as any other in the package");
    }

    /// Whether a note is still there after somebody has put a file with an older date at a path that Git ignores.
    fn is_left(note: &str, text: &str, packages: &[&str], ignored: &str) -> bool {
        let place = Place::new();
        for (file, text) in [("leaf/Cargo.toml", "[package]\nname = \"leaf\""), ("there/words.txt", ""), ("copy", "")] {
            place.write(file, text);
        }
        symlink("there", place.path("linked")).unwrap();
        let note = place.write(&format!("{}/{note}", NOTES[0]), text);
        tick();
        fs::rename(place.path("copy"), place.path(ignored)).unwrap();
        let (packages, ignored) = (packages.iter().map(PathBuf::from), [PathBuf::from(ignored)].into_iter());
        forget_older(&place.path(""), &profiles(&place), packages, iter::empty(), ignored, None);
        note.exists()
    }

    #[test]
    fn git_can_ignore_a_whole_package_or_a_link_to_a_folder() {
        assert!(!is_left("dep-lib-leaf", "nobody can read this", &[], "leaf/lib.rs"));
        for (folder, is_the_same) in [("../linked", true), ("../there", true), ("../leaf", false)] {
            let note = format!(r#"{{"local":[{{"RerunIfChanged":{{"output":"","paths":["{folder}"]}}}}]}}"#);
            assert_eq!(is_left("run.json", &note, &["leaf"], "linked/words.txt"), !is_the_same, "{folder}");
        }
    }

    #[test]
    fn a_build_script_can_look_anywhere_too() {
        let looks = |path: &'static str| {
            move |it: &Place| {
                let note = format!(r#"{{"local":[{{"RerunIfChanged":{{"output":"","paths":["{path}"]}}}}]}}"#);
                fs::write(it.path(NOTES[1]).join("run-build-script-build-script-build.json"), note).unwrap();
            }
        };
        assert_eq!(left_without("shared/words.txt", looks("../shared/words.txt")), [0, 2, 3]);
        assert_eq!(left_without("shared/deep/words.txt", looks("../shared")), [0, 2, 3]);
        assert_eq!(left_without("shared/words.txt", looks("../Cargo.toml")), [0, 1, 2, 3]);
        assert_eq!(left_without("shared/ignored/words.txt", looks("../shared")), [0, 2, 3]);
        assert_eq!(left_without("leaf/ignored/words.txt", looks("../leaf-more")), [0, 1, 2, 3], "it is not in there");
    }

    #[test]
    fn whoever_has_the_same_files_runs_their_build_script_again() {
        let place = Place::new();
        place.write("leaf/Cargo.toml", "[package]\nname = \"leaf\"");
        let names = ["run-build-script-build-script-build", "dep-lib-leaf"];
        let [notes, theirs] = [NOTES[0], "theirs"].map(|it| names.map(|name| place.path(it).join(name)));
        fs::create_dir_all(place.path("theirs")).unwrap();
        for (note, other) in notes.iter().zip(&theirs) {
            fs::create_dir_all(note.parent().unwrap()).unwrap();
            fs::write(note, "how it was").unwrap();
            fs::hard_link(note, other).unwrap();
        }
        forget_made(&profiles(&place), [place.path("leaf")].into_iter()).unwrap();
        assert!(!notes.iter().any(|it| it.exists()));
        assert_eq!(theirs.map(|it| fs::read_to_string(it).unwrap()), ["", "how it was"]);
    }

    #[test]
    fn what_comes_while_a_build_script_runs_counts_too() {
        let comes = |place: &Place| {
            for run in ["leaf/7f10ab/run", "leaf-0123456789abcdef"] {
                place.write(&format!("target/debug/build/{run}/invoked.timestamp"), "");
            }
            tick();
            fs::rename(place.path("copy"), place.path("leaf/data")).unwrap();
            tick();
            // There are only notes when it has ended.
            NOTES.iter().flat_map(|it| inside(&place.path(it))).for_each(|it| fs::remove_file(it).unwrap());
            make(place);
        };
        assert_eq!(left(comes), [1, 3]);
    }

    #[test]
    fn what_comes_a_moment_after_somebody_wrote_it_counts_too() {
        let place = Place::new();
        place.write("leaf/Cargo.toml", "[package]\nname = \"leaf\"");
        place.write("copy", "");
        let note = place.write(&format!("{}/invoked.timestamp", NOTES[0]), "");
        let forget = |last| {
            let [packages, files] = ["leaf", "leaf/build.rs"].map(|it| [PathBuf::from(it)].into_iter());
            forget_older(&place.path(""), &profiles(&place), packages, files, iter::empty(), last)
        };
        // On a Mac an empty one comes a moment after it was written.
        place.write("leaf/build.rs", "fn main() {}");
        assert_eq!(forget(None), None, "it is as new as it looks");
        tick();
        fs::rename(place.path("copy"), place.path("leaf/build.rs")).unwrap();
        let last = forget(None);
        assert!(last.is_some() && !note.exists(), "{last:?}");
        assert_eq!(forget(last), last, "it has had its turn");
    }

    /// Until then Cargo takes every edit for something older than that.
    #[test]
    fn what_was_made_while_the_clock_was_ahead_is_made_again() {
        let place = Place::new();
        place.write("leaf/Cargo.toml", "[package]\nname = \"leaf\"");
        let write = |file: &str| place.write(&format!("{}/{file}", NOTES[0]), "");
        let [started, list] = ["invoked.timestamp", "dep-lib-leaf"].map(write);
        let is_left = || {
            let packages = [PathBuf::from("leaf")].into_iter();
            forget_older(&place.path(""), &profiles(&place), packages, iter::empty(), iter::empty(), None);
            started.exists()
        };
        assert!(is_left());
        let file = fs::File::options().write(true).open(&list).unwrap();
        file.set_modified(SystemTime::now() + Duration::from_secs(60 * 60)).unwrap();
        assert!(!is_left());
    }

    #[test]
    fn all_that_was_made_of_a_package_can_be_forgotten() {
        let forget =
            |it: &Place| forget_made(&profiles(it), [it.path("leaf"), it.path("nothing")].into_iter()).unwrap();
        let with_an_old_manifest = |it: &Place| {
            it.write("leaf/Cargo.toml", "[project]\nname = \"leaf\"");
            forget(it);
        };
        assert_eq!((left(forget), left(with_an_old_manifest)), (vec![3], vec![3]));
    }

    #[test]
    fn what_a_tool_keeps_for_a_build_script_stays() {
        for at in [0, 2] {
            for tool in [None, Some("CMakeCache.txt"), Some("Makefile")] {
                let place = Place::new();
                place.write("leaf/Cargo.toml", "[package]\nname = \"leaf\"");
                make(&place);
                let write = |it: &str| place.write(&MADE[at].replace("words.rs", it), "");
                let files = ["words.rs", "lib/libwords.a", "build/words.o"].map(write);
                tool.iter().for_each(|it| _ = write(&format!("build/{it}")));
                forget_made(&profiles(&place), [place.path("leaf")].into_iter()).unwrap();
                let stays = tool.is_some();
                assert_eq!(files.map(|it| it.exists()), [false, stays, stays], "{}, {tool:?}", MADE[at]);
            }
        }
    }

    #[test]
    fn what_an_editor_builds_in_a_folder_of_the_same_directory_stays() {
        let forget = |it: &Place| forget_made(&profiles(it), [it.path("leaf")].into_iter()).unwrap();
        let of_editor = |it: &Place| {
            // The one where somebody has asked for another machine has this at the top, and not in the folder of that
            // one.
            it.write("target/.rustc_info.json", "{}");
            it.write("target/there/.rustc_info.json", "{}");
            forget(it);
        };
        assert_eq!((left(forget), left(of_editor)), (vec![3], vec![1, 3]));
    }

    /// Whoever asks for it wants to know, because those tests would be the ones from before.
    #[test]
    fn if_something_cannot_be_forgotten_the_rest_is_and_somebody_hears_it() {
        let place = Place::new();
        place.write("leaf/Cargo.toml", "[package]\nname = \"leaf\"");
        let stays = place.write(&format!("{}/dep-directory/file", NOTES[0]), "");
        let others = ["dep-lib-leaf", "lib-leaf"].map(|it| place.write(&format!("{}/{it}", NOTES[0]), ""));
        assert!(forget_made(&profiles(&place), [place.path("leaf")].into_iter()).is_err());
        assert!(stays.exists() && !others.iter().any(|it| it.exists()));
    }

    #[test]
    fn what_was_made_only_with_its_own_package_can_stay() {
        let forget = |it: &Place| {
            read(it, 2, "words.txt");
            forget_made_with_others(&profiles(it), ["leaf", "leaf-more"].map(|name| it.path(name)).into_iter())
                .unwrap();
        };
        assert_eq!(left(forget), [0, 2, 3]);
    }

    #[test]
    fn what_was_made_can_come_from_somewhere_else_too() {
        // As a machine that only lives for a while does, which keeps what was made for the next one.
        let come = |it: &Place| {
            fs::rename(it.path("copy"), it.path("leaf/build.rs")).unwrap();
            tick();
            for notes in NOTES.map(|it| format!("{it}/invoked.timestamp")) {
                let date = fs::metadata(it.path(&notes)).unwrap().modified().unwrap();
                let file = fs::File::options().write(true).open(it.path(&notes)).unwrap();
                file.set_modified(date).unwrap();
            }
        };
        assert_eq!(left(come), [0, 1, 2, 3]);
    }
}
