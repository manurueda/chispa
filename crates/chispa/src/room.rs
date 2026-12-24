//! Keeps what we build from filling the disk.
//!
//! For each worktree we may build the whole project several times: where stock Rust confirms, in the shadow copy, and
//! where each of the other engines does ([`place`]). It can all be made again, so together it has a limit, and what was
//! used longest ago goes first. What somebody is using stays, whatever it takes.
//!
//! The shared cache is apart from this and has a limit of its own. Many of these files are copies of what is in it, and
//! on a disk with copy-on-write those take almost nothing. Here each one counts whole.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::iter;
use std::path::{Path, PathBuf};

use chispa_snapshot::{Claim, Kept};
use rustix::fs::statvfs;

use crate::home::Home;
use crate::place;
use crate::sharing::variables;

/// How many bytes all of it can take. A person can say how many gigabytes.
pub fn limit() -> u64 {
    // A guess. A worktree of this repository takes about 2 of them, and one of a large project may take 16.
    chispa_cache::gigabytes(&variables(), "CHISPA_BUILDS_LIMIT", 50)
}

/// How many bytes all of it takes.
pub fn taken(home: &Home) -> Result<u64, String> {
    Ok(builds(home)?.iter().map(|it| it.bytes).sum())
}

/// Takes away what was used longest ago, until all of it takes no more than `limit` bytes. What cannot be taken away
/// does not stop the rest.
pub fn make(home: &Home, limit: u64) -> Result<(), String> {
    let mut builds = builds(home)?;
    let mut taken = builds.iter().map(|it| it.bytes).sum();
    if taken == 0 {
        return Ok(());
    }
    let free = statvfs(&home.cache).map(|it| it.f_bavail * it.f_frsize).map_err(|error| error.to_string())?;
    let most = most(limit, taken, free);
    builds.sort_by_key(|it| it.kept.used);
    let mut result = Ok(());
    for build in builds {
        if taken <= most {
            break;
        }
        match build.discard() {
            Ok(true) => taken -= build.bytes,
            Ok(false) => {}
            Err(error) => result = result.and(Err(error)),
        }
    }
    result
}

/// How much may stay. On a disk that is almost full that is less than the limit: as much as is free then.
fn most(limit: u64, taken: u64, free: u64) -> u64 {
    limit.min((taken + free) / 2)
}

/// What is built for one worktree in one of our directories.
struct Build {
    kept: Kept,
    /// The rest of it, in the project itself.
    inside: BTreeSet<PathBuf>,
    bytes: u64,
}

impl Build {
    fn new(kept: Kept, inside: BTreeSet<PathBuf>) -> Self {
        let bytes = iter::once(&kept.dir).chain(&inside).map(|it| bytes(it)).sum();
        Self { kept, inside, bytes }
    }

    /// Takes it away, and says no if somebody is using it.
    fn discard(&self) -> Result<bool, String> {
        let Some(ours) = Claim::of_nobody(&self.kept.dir).map_err(|error| error.to_string())? else {
            return Ok(false);
        };
        for (at, place) in self.inside.iter().enumerate() {
            // Both are on the same disk, so it goes in one step, and nobody ever finds half of it in a project.
            match fs::rename(place, ours.dir().join(format!("inside-{at}"))) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(format!("{}: {error}", place.display()));
                }
                _ => {}
            }
        }
        ours.discard().map(|()| true).map_err(|error| error.to_string())
    }
}

/// All that we have built, in every worktree.
fn builds(home: &Home) -> Result<Vec<Build>, String> {
    Ok(home.all().iter().map(builds_in).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect())
}

/// The same for the worktrees that have this home.
fn builds_in(home: &Home) -> Result<Vec<Build>, String> {
    let all = |home: &Path| Claim::all(home).map_err(|error| error.to_string());
    let copies = all(&home.copies())?.into_iter().map(|it| Build::new(it, BTreeSet::new()));
    let quick = all(&home.quick())?.into_iter().map(|it| {
        let diary = home.worktrees().join(it.dir.file_name().unwrap_or_default());
        let inside = place::inside(&it.root, &diary);
        Build::new(it, inside)
    });
    Ok(copies.chain(quick).collect())
}

/// How much the files below a directory take. Somebody may be writing or deleting them, and what nobody can look at
/// does not count.
fn bytes(dir: &Path) -> u64 {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let size = |it: fs::DirEntry| match it.metadata() {
        Ok(about) if about.is_dir() => bytes(&it.path()),
        Ok(about) if about.is_file() => about.len(),
        _ => 0,
    };
    entries.map(size).sum()
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::os::unix::fs::symlink;
    use std::process::Command;
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::desk::Desk;
    use crate::review;

    const MEGABYTE: u64 = 1 << 20;

    /// Somebody with a worktree for each of these names.
    struct Person {
        dir: tempfile::TempDir,
        home: Home,
        desks: Vec<Desk>,
    }

    fn person(names: &[&str]) -> Person {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().join("state"), dir.path().join("cache"));
        let open = |name: &&str| {
            let root = dir.path().join(name);
            fs::create_dir(&root).unwrap();
            assert!(Command::new("git").args(["init", "-q"]).current_dir(&root).status().unwrap().success());
            Desk::open(&root, home.clone()).unwrap()
        };
        let desks = names.iter().map(open).collect();
        Person { dir, home, desks }
    }

    impl Person {
        /// Somebody builds a megabyte for a worktree in one of our homes, and does not use it for some hours.
        fn builds(&self, desk: usize, home: &Path, hours: u64) -> PathBuf {
            let dir = self.desks[desk].worktree.place_in(home).unwrap();
            large(&dir.join("target"));
            let used = SystemTime::now() - Duration::from_secs(hours * 60 * 60);
            File::options().write(true).open(dir.join("worktree")).unwrap().set_modified(used).unwrap();
            dir
        }

        /// What we remember after an engine has built in this target directory.
        fn remembers(&self, desk: usize, target: &Path) {
            fs::write(self.desks[desk].diary.place("somebody"), serde_json::to_vec(&Some(target)).unwrap()).unwrap();
        }
    }

    /// A directory with a file of a megabyte.
    fn large(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        File::create(dir.join("program")).unwrap().set_len(MEGABYTE).unwrap();
    }

    #[test]
    fn what_was_used_longest_ago_goes_first_and_only_as_much_as_it_takes() {
        let person = person(&["one", "two"]);
        let home = &person.home;
        assert_eq!((taken(home), make(home, 0)), (Ok(0), Ok(())), "there is nothing yet");
        let built = [(0, home.copies(), 1), (0, home.quick(), 9), (1, home.copies(), 5), (1, home.quick(), 2)];
        let built = built.map(|(desk, home, hours)| person.builds(desk, &home, hours));
        let left = |limit| {
            make(home, limit).unwrap();
            built.each_ref().map(|it| it.exists())
        };
        assert!(taken(home).unwrap() >= 4 * MEGABYTE);
        assert_eq!(left(5 * MEGABYTE), [true; 4]);
        // There are some bytes more, for what says which worktree each one is for.
        assert_eq!(left(3 * MEGABYTE), [true, false, false, true]);
        assert_eq!(left(0), [false; 4]);
        assert_eq!(taken(home), Ok(0));
    }

    #[test]
    fn what_is_built_under_review_counts_with_the_rest() {
        let mut person = person(&["ours", "theirs"]);
        let theirs = person.desks[1].root().to_owned();
        review::begin(&theirs, person.home.clone()).unwrap();
        person.desks[1] = Desk::open(&theirs, person.home.clone()).unwrap();
        let (home, own) = (person.home.clone(), person.desks[1].home.clone());
        let built = [(0, home.copies(), 1), (1, own.copies(), 5), (1, own.quick(), 9)];
        let built = built.map(|(desk, home, hours)| person.builds(desk, &home, hours));
        let inside = theirs.join("target/chispa");
        large(&inside);
        fs::write(inside.join("CACHEDIR.TAG"), "").unwrap();
        person.remembers(1, &theirs.join("target"));
        fs::write(home.cache.join("review/.DS_Store"), "of Finder").unwrap();

        assert!((3 * MEGABYTE..4 * MEGABYTE).contains(&taken(&own).unwrap()));
        assert!((4 * MEGABYTE..5 * MEGABYTE).contains(&taken(&home).unwrap()));
        make(&home, 3 * MEGABYTE).unwrap();
        assert_eq!(built.each_ref().map(|it| it.exists()), [true, true, false]);
        assert!(!inside.exists());
        make(&home, 2 * MEGABYTE).unwrap();
        assert_eq!(built.each_ref().map(|it| it.exists()), [true, false, false]);
    }

    #[test]
    fn what_somebody_is_using_stays() {
        let person = person(&["one", "two"]);
        let quick = person.home.quick();
        let [ours, theirs] = [person.builds(0, &quick, 1), person.builds(1, &quick, 9)];
        let using = person.desks[1].worktree.share_in(&quick).unwrap();
        make(&person.home, 0).unwrap();
        assert_eq!([ours.exists(), theirs.join("target/program").exists()], [false, true]);
        drop(using);
        make(&person.home, 0).unwrap();
        assert!(!theirs.exists());
    }

    #[test]
    fn what_engines_build_in_a_project_counts_and_goes_with_the_rest() {
        let person = person(&["one"]);
        let target = person.desks[0].root().join("target");
        person.builds(0, &person.home.quick(), 1);
        person.remembers(0, &target);
        large(&target.join("debug"));
        ["chispa/debug", "chispa/engines/ohm/debug"].iter().for_each(|it| large(&target.join(it)));
        assert!(taken(&person.home).unwrap() < 2 * MEGABYTE, "nothing says that it can be made again");
        fs::write(target.join("chispa/CACHEDIR.TAG"), "").unwrap();
        assert!(taken(&person.home).unwrap() >= 3 * MEGABYTE);
        make(&person.home, 0).unwrap();
        assert_eq!(
            ["debug/program", "chispa"].map(|it| target.join(it).exists()),
            [true, false],
            "the rest is not ours"
        );
        assert_eq!(fs::read_dir(person.home.quick()).unwrap().count(), 0);
    }

    #[test]
    fn what_is_outside_of_the_project_is_not_ours() {
        let person = person(&["one"]);
        let shared = person.dir.path().join("shared");
        large(&shared.join("chispa"));
        fs::write(shared.join("chispa/CACHEDIR.TAG"), "").unwrap();
        symlink(&shared, person.desks[0].root().join("target")).unwrap();
        person.builds(0, &person.home.quick(), 1);
        for target in [person.desks[0].root().join("target"), shared.clone()] {
            person.remembers(0, &target);
            person.builds(0, &person.home.quick(), 1);
            make(&person.home, 0).unwrap();
            assert!(shared.join("chispa/program").exists(), "{}", target.display());
        }
    }

    #[test]
    fn on_a_disk_that_is_almost_full_there_is_less_room() {
        assert_eq!(most(50, 20, 1000), 50);
        assert_eq!(most(50, 20, 20), 20);
        assert_eq!(most(50, 20, 10), 15, "and then 15 are free, or almost");
    }
}
