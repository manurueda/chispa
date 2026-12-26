//! `chispa clean`: says what Cargo has left behind, and takes it away for whoever says yes.
//!
//! What can go is decided in [`targets`]. Here it goes. While Cargo's own locks say that nobody builds there, it gets a
//! name that Cargo does not know, and only then is it deleted. So a Cargo that comes at that moment finds nothing, and
//! not half of it.
//!
//! It is in the projects of people, so only a person asks for it: nothing of ours starts this by itself. The copy where
//! stock Rust confirms is ours, and there [it goes](empty) without asking.

use std::cmp::Reverse;
use std::fmt;
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use chispa_engine::Lock;
use chispa_process::files::if_there;
use serde::Serialize;

use crate::cache::size;
use crate::home::Home;
use crate::place::TAG_NAME;
use crate::show::{how_long, some_of};
use crate::targets::{self, ASIDE, Left, Why, is_folder, is_note};
use crate::voice::text;

/// What there is to take away, or what has become of it.
#[derive(Debug, Serialize)]
pub struct Report {
    schema: u32,
    /// For how many days nobody has to have built in one.
    days: u32,
    /// How many bytes would come back if all of it went.
    bytes: u64,
    /// How many have come back. Nothing if nobody has said yes.
    freed: Option<u64>,
    /// What takes most goes first.
    folders: Vec<Folder>,
}

#[derive(Debug, Serialize)]
struct Folder {
    #[serde(flatten)]
    left: Left,
    bytes: u64,
    /// Why something of it had to stay.
    #[serde(skip_serializing_if = "Option::is_none")]
    why_not: Option<String>,
}

/// Looks at what nobody needs any more after so many days. Before it measures anything it says how much there is to
/// look at, because that can take a while.
pub fn look(home: &Home, days: u32, say: &mut dyn FnMut(&str)) -> Result<Report, String> {
    let left = targets::left(home, days)?;
    if !left.is_empty() {
        say(&format!("chispa: looking at every file in {}", how_many(left.len())));
    }
    let measure = |left: Left| Folder { bytes: left.size(), left, why_not: None };
    let mut folders: Vec<_> = left.into_iter().map(measure).collect();
    folders.sort_by_key(|it| Reverse(it.bytes));
    Ok(Report { schema: 1, days, bytes: folders.iter().map(|it| it.bytes).sum(), freed: None, folders })
}

fn how_many(folders: usize) -> String {
    if folders == 1 { "one folder".into() } else { format!("{folders} folders") }
}

impl Report {
    /// Takes all of it away. What cannot go does not stop the rest, and whoever wants us to stop waits for one
    /// directory at most.
    pub fn take_away(mut self, home: &Home, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Self {
        let mut folders: Vec<_> = self.folders.iter_mut().collect();
        // One that is in another one goes before it, because the other one may go whole.
        folders.sort_by(|one, other| other.left.dir.cmp(&one.left.dir));
        for it in folders {
            if stop.load(Ordering::Relaxed) {
                it.why_not = Some("somebody stopped this".into());
                continue;
            }
            say(&format!("chispa: deleting {} in {}", size(it.bytes), it.left.dir.display()));
            it.why_not = take_away(&it.left, home, self.days).err();
        }
        self.freed = Some(self.folders.iter().filter(|it| it.why_not.is_none()).map(|it| it.bytes).sum());
        self
    }

    /// Whether something came back.
    pub fn has_freed(&self) -> bool {
        self.freed.is_some_and(|it| it > 0)
    }

    /// Whether something had to stay.
    pub fn is_unfinished(&self) -> bool {
        self.folders.iter().any(|it| it.why_not.is_some())
    }
}

/// Takes away what can go from one directory, or says why something of it stays.
fn take_away(left: &Left, home: &Home, days: u32) -> Result<(), String> {
    let lock = alone(&left.dir)?;
    if !left.is_still_so(home, days) {
        return Err("somebody has been there while we looked".into());
    }
    let mut done = vec![put_aside(&left.dir, &left.goes)];
    // Whoever has been waiting for it finds nothing there. They do not have to wait until that is deleted.
    drop(lock);
    // What cannot go does not keep the rest.
    done.extend(targets::asides(&left.dir).iter().map(|it| chispa_cache::remove(it)));
    done.into_iter().collect::<io::Result<()>>().map_err(text)?;
    if left.why == Why::Gone { finish(left).map_err(text) } else { Ok(()) }
}

/// Takes away all that Cargo has built in a target directory of ours, so that the next one begins from nothing. What
/// the source has there stays.
///
/// `ours` is the folder with everything that is ours. A link can lead from there to where somebody works.
pub(crate) fn empty(target: &Path, ours: &Path, is_of_source: impl Fn(&Path) -> bool) -> Result<(), String> {
    let Some(target) = if_there(target.canonicalize()).map_err(text)? else { return Ok(()) };
    if !target.starts_with(ours.canonicalize().map_err(text)?) {
        return Err(format!("a link leads to {}, and that is not ours", target.display()));
    }
    let lock = alone(&target)?;
    put_aside(&target, &targets::what_is_built(&target, is_of_source)).map_err(text)?;
    drop(lock);
    // Cargo does not find it any more. If some of it cannot be deleted, the next one tries again.
    targets::asides(&target).iter().for_each(|it| _ = chispa_cache::remove(it));
    Ok(())
}

/// Nobody builds in a directory while this is there. Cargo waits for it.
fn alone(dir: &Path) -> Result<Lock, String> {
    Lock::take_all(&targets::profiles(dir)).map_err(|error| match error {
        TryLockError::WouldBlock => "somebody is building there now".into(),
        TryLockError::Error(error) => format!("nobody can say whether somebody is building there: {error}"),
    })
}

/// Puts what goes where Cargo does not look. A folder gets another name in the target directory, and a file goes at
/// once. That makes nothing new, because there may be no room for it. Git ignores it there, and if somebody kills us
/// here, the next one finds it. A `cargo clean` asks nobody, so something may be gone already.
fn put_aside(target: &Path, goes: &[PathBuf]) -> io::Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    (now..).zip(goes).try_for_each(|(number, it)| {
        let aside = target.join(format!("{ASIDE}{}-{number}", process::id()));
        let take_out = || if is_folder(it) { fs::rename(it, aside) } else { fs::remove_file(it) };
        if_there(without_a_trace(it, take_out)).map(drop)
    })
}

/// Takes something out of a folder, and leaves no trace of that in its date. It says when somebody built, and whoever
/// finds the rest has to know that too.
fn without_a_trace(path: &Path, take_out: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let folder = File::open(path.parent().ok_or(ErrorKind::NotFound)?)?;
    let date = folder.metadata()?.modified()?;
    take_out()?;
    folder.set_modified(date)
}

/// Takes away the directory itself, if nothing is left in it but what Cargo notes for itself. The folders in it go
/// first.
///
/// Somebody may have come since we let go of the locks, and then it stays. A Cargo that is opening one of them at this
/// very moment goes on without it, as it does during a `cargo clean`.
fn finish(left: &Left) -> io::Result<()> {
    let Ok(_lock) = alone(&left.dir) else { return Ok(()) };
    let done = targets::frame(&left.dir).iter().try_for_each(|it| take_away_empty(it));
    // If it is still there, nobody has built in it since then, and the next one has to see that.
    _ = File::open(&left.dir).and_then(|it| it.set_modified(left.built));
    done
}

/// Takes away a folder that has only notes in it.
fn take_away_empty(folder: &Path) -> io::Result<()> {
    let entries = if_there(fs::read_dir(folder))?.into_iter().flatten();
    let mut notes = entries.map(|it| it.map(|it| it.path())).collect::<io::Result<Vec<_>>>()?;
    if !notes.iter().all(|it| is_note(it)) {
        return Ok(());
    }
    // Without the one that says that all of it can be made again, nobody would find the rest.
    let tag = folder.join(TAG_NAME);
    let said = if_there(fs::read(&tag))?;
    notes.sort_by_key(|it| it.ends_with(TAG_NAME));
    notes.iter().try_for_each(|it| if_there(fs::remove_file(it)).map(drop))?;
    let Err(error) = if_there(fs::remove_dir(folder)) else { return Ok(()) };
    // It can be the top of a disk, or in a folder where we may not write. Cargo only writes that one when it makes the
    // directory, so without this nobody would ever find what comes there later.
    said.map_or(Ok(()), |it| fs::write(tag, it))?;
    // Or somebody has just put something there.
    if error.kind() == ErrorKind::DirectoryNotEmpty { Ok(()) } else { Err(error) }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.folders.is_empty() {
            return f.write_str(
                "There is nothing to clean. Chispa only knows the target directories where it has seen somebody build.",
            );
        }
        self.folders.iter().try_for_each(|it| writeln!(f, "{it}"))?;
        let all = size(self.bytes);
        match self.freed {
            None => write!(f, "\n{all} would come back. Nothing has been deleted: `chispa clean --yes` does that."),
            Some(0) => f.write_str("\nNothing has come back."),
            Some(freed) => write!(f, "\n{} have come back.", size(freed)),
        }
    }
}

impl fmt::Display for Folder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Left { dir, why, worktrees, built, stays, .. } = &self.left;
        write!(f, "{:>6}  {}\n        ", size(self.bytes), dir.display())?;
        match (why, &worktrees[..]) {
            (Why::Gone, [one]) => write!(f, "its worktree is gone: {}", one.display()),
            (Why::Gone, several) => write!(f, "its worktrees are gone: {}", some_of(several)),
            (Why::Unused, _) => {
                write!(f, "nothing has been compiled there for {}", how_long(built.elapsed().unwrap_or_default()))
            }
            (Why::Unfinished, _) => f.write_str("somebody was deleting this, and was stopped"),
        }?;
        // Next to each program there is what it is made of, and nobody has to read that twice.
        let is_about_another = |it: &String| {
            let program = it.strip_suffix(".d").map(Path::new);
            program.is_some_and(|program| {
                stays.iter().any(|other| other != it && Path::new(other).with_extension("") == program)
            })
        };
        let stays: Vec<_> = stays.iter().filter(|it| !is_about_another(it)).collect();
        if !stays.is_empty() {
            write!(f, "\n        what stays there: {}", some_of(&stays))?;
        }
        self.why_not.as_ref().map_or(Ok(()), |it| write!(f, "\n        it is still there, because {it}"))
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::thread;
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::targets::DAYS;
    use crate::targets::kit::{DAY, HOUR, Person, about, date, set_back};

    fn list(person: &Person) -> Report {
        look(&person.home, DAYS, &mut |_| {}).unwrap()
    }

    fn clean(person: &Person) -> Report {
        list(person).take_away(&person.home, &AtomicBool::new(false), &mut |_| {})
    }

    /// Says yes, and why something had to stay.
    fn why_not(person: &Person) -> Vec<String> {
        clean(person).folders.into_iter().filter_map(|it| it.why_not).collect()
    }

    /// Two directories of the same worktree. One is in it.
    fn person(ago: Duration) -> Person {
        let person = Person::new();
        ["work/one/target", "targets/one"].iter().for_each(|it| person.builds("work/one", it, ago));
        person
    }

    #[test]
    fn nothing_goes_until_somebody_says_yes() {
        let person = person(8 * DAY);
        let before = person.files("");
        let report = list(&person);
        assert_eq!((report.folders.len(), report.freed, report.is_unfinished()), (2, None, false));
        assert_eq!(person.files(""), before);
        let report = clean(&person);
        assert_eq!(report.freed, Some(report.bytes));
        assert!(report.has_freed() && !report.is_unfinished());
        assert_eq!(person.left(), [""; 0]);
    }

    #[test]
    fn what_cargo_makes_again_goes_and_everything_else_stays() {
        let person = person(8 * DAY);
        let own = [
            "criterion/report.html",
            "debug/app",
            "debug/app.d",
            "debug/deps.old/libleaf.rlib",
            "deps/libleaf.rlib",
            "release/app",
            "tmp/file",
        ];
        own.iter().for_each(|it| person.write(&format!("targets/one/{it}"), ""));
        person.builds("work/two", "targets/one-two", HOUR);
        person.write("targets/mine/debug/deps/libleaf.rlib", "");
        set_back(&person.path("targets/one"), 8 * DAY);
        let others = || ["targets/one-two", "targets/mine"].map(|it| person.files(it));
        let before = others();
        assert_eq!(why_not(&person), [""; 0]);
        let notes = [".rustc_info.json", "CACHEDIR.TAG", "debug/.cargo-lock", "release/.cargo-lock"];
        let mut stays = [&own[..], &notes].concat();
        stays.sort_unstable();
        assert_eq!(person.files("targets/one"), stays);
        assert_eq!(others(), before);
        assert_eq!(person.files("work/one/target"), notes);
        assert!(person.path("work/one/.git").exists());
    }

    /// Empties one of ours. The source has there what is called `mine`.
    fn empty(person: &Person, target: &str) -> Result<(), String> {
        super::empty(&person.path(target), &person.home.copies(), |it| it.ends_with("mine"))
    }

    /// Somebody has built it a moment ago, and that is no reason to leave it.
    #[test]
    fn one_of_ours_is_emptied_of_what_cargo_has_built() {
        let person = Person::new();
        let (copy, target) = ("cache/copies/1/source", "cache/copies/1/source/target");
        person.builds(copy, target, Duration::ZERO);
        // The project has them there, or a test has written them.
        let own = ["criterion/report.html", "debug/mine", "debug/schema.json", "tmp/file"];
        // Next to a program that only a test needs, Cargo does not write what it is made of.
        let built = ["debug/app", "debug/app.d", "debug/tool", "release/app", "release/examples/demo"];
        own.iter().chain(&built).for_each(|it| person.write(&format!("{target}/{it}"), ""));
        for _ in 0..2 {
            empty(&person, target).unwrap();
            let notes = [".rustc_info.json", "CACHEDIR.TAG", "debug/.cargo-lock", "release/.cargo-lock"];
            let mut stays = [&own[..], &notes].concat();
            stays.sort_unstable();
            assert_eq!(person.files(target), stays);
        }
        fs::remove_dir_all(person.path(target)).unwrap();
        empty(&person, target).unwrap();
        assert!(!person.path(target).exists(), "nobody has built anything");
    }

    /// Cargo has no locks there, so whoever only tidies up leaves it alone. But nobody else builds in one of ours.
    #[test]
    fn one_of_ours_on_a_network_disk_is_emptied_too() {
        let person = Person::new();
        let (copy, target) = ("cache/copies/1/source", "cache/copies/1/source/target");
        person.builds(copy, target, Duration::ZERO);
        person.write(&format!("{target}/release/build/leaf/2bc67de9803cd479/fingerprint/lib-leaf"), "");
        person.write(&format!("{target}/mine/build/schema.json"), "");
        let locks = ["debug", "release"].map(|it| person.path(target).join(it).join(".cargo-lock"));
        locks.iter().for_each(|it| fs::remove_file(it).unwrap());
        assert!(targets::what_goes(&person.path(target), Why::Gone).is_empty());
        empty(&person, target).unwrap();
        assert_eq!(person.files(target), [".rustc_info.json", "CACHEDIR.TAG", "mine/build/schema.json"]);
    }

    #[test]
    fn nothing_goes_where_a_link_leads_out_of_what_is_ours() {
        let person = Person::new();
        person.builds("work/one", "work/one/target", HOUR);
        fs::create_dir_all(person.path("cache/copies/1/source")).unwrap();
        let link = "cache/copies/1/source/target";
        symlink(person.path("work/one/target"), person.path(link)).unwrap();
        let before = person.files("work");
        let why_not = empty(&person, link).unwrap_err();
        assert!(why_not.contains("a link leads to") && why_not.contains("work/one/target"), "{why_not}");
        assert_eq!(person.files("work"), before);
    }

    #[test]
    fn a_directory_goes_whole_with_its_worktree() {
        let person = person(HOUR);
        let machine = "targets/one/aarch64-apple-darwin";
        let tag = fs::read_to_string(person.path("targets/one/CACHEDIR.TAG")).unwrap();
        for (name, text) in
            [("CACHEDIR.TAG", &*tag), ("debug/.cargo-lock", ""), ("debug/app", ""), ("debug/app.d", &*about("app.d"))]
        {
            person.write(&format!("{machine}/{name}"), text);
        }
        // The shared cache leaves the first two, and `chispa test` the last one.
        ["debug/.chispa-digests-3", "debug/.chispa-4711-0", "chispa-made-for"]
            .iter()
            .for_each(|it| person.write(&format!("targets/one/{it}"), ""));
        ["tmp", "aarch64-apple-darwin/tmp", "debug/examples", "release/examples"].iter().for_each(|it| {
            fs::create_dir(person.path("targets/one").join(it)).unwrap();
        });
        person.write("targets/of mine", "");
        fs::remove_dir_all(person.path("work/one")).unwrap();
        assert_eq!(person.left(), ["targets/one, without a worktree"]);
        assert_eq!(why_not(&person), [""; 0]);
        assert_eq!(person.files("targets"), ["of mine"]);
        assert!(!person.path("targets/one").exists());
    }

    #[test]
    fn what_somebody_keeps_there_stays_also_without_the_worktree() {
        let person = person(HOUR);
        let own = ["criterion/report.html", "debug/app.toml", "release/app"];
        own.iter().for_each(|it| person.write(&format!("targets/one/{it}"), ""));
        fs::remove_dir_all(person.path("work/one")).unwrap();
        let report = clean(&person);
        assert_eq!(report.folders[0].left.stays, ["criterion", "debug/app.toml", "release/app"]);
        let left = person.files("targets/one");
        assert!(own.iter().all(|it| left.iter().any(|left| left == it)), "{left:?}");
        assert_eq!(person.left(), [""; 0], "there is nothing else to say about it");
        // When they have taken it, so does the rest go.
        own.iter().for_each(|it| fs::remove_file(person.path("targets/one").join(it)).unwrap());
        fs::remove_dir(person.path("targets/one/criterion")).unwrap();
        assert_eq!(why_not(&person), [""; 0]);
        assert!(!person.path("targets/one").exists());
    }

    #[test]
    fn what_is_behind_a_link_stays() {
        let person = person(HOUR);
        person.write("mine/file", "");
        fs::create_dir(person.path("empty")).unwrap();
        for (link, to) in [
            ("debug/deps/mine", "mine"),
            ("debug/incremental", "mine"),
            ("release/deps", "mine"),
            ("profiling", "mine"),
            ("tmp", "empty"),
        ] {
            symlink(person.path(to), person.path("targets/one").join(link)).unwrap();
        }
        fs::remove_dir_all(person.path("work/one")).unwrap();
        assert_eq!(why_not(&person), [""; 0]);
        let links = person.files("targets/one");
        assert!(
            ["debug/incremental", "profiling", "release/deps", "tmp"]
                .iter()
                .all(|it| links.iter().any(|link| link == it))
        );
        assert!(!person.path("targets/one/debug/deps").exists());
        assert_eq!(person.files("mine"), ["file"]);
        assert!(person.path("empty").exists());
    }

    #[test]
    fn where_somebody_builds_everything_stays_and_the_others_go() {
        for lock in ["debug/.cargo-lock", "release/.cargo-build-lock"] {
            let person = person(8 * DAY);
            let cargo = File::create(person.path("targets/one").join(lock)).unwrap();
            cargo.lock().unwrap();
            set_back(&person.path("targets/one"), 8 * DAY);
            let before = person.files("targets/one");
            assert_eq!(why_not(&person), ["somebody is building there now"]);
            assert_eq!(person.files("targets/one"), before);
            assert!(!person.path("work/one/target/debug/deps").exists());
            cargo.unlock().unwrap();
            assert_eq!(why_not(&person), [""; 0]);
            assert!(!person.path("targets/one/debug/deps").exists());
        }
    }

    #[test]
    fn whoever_builds_while_we_look_keeps_it() {
        let person = person(8 * DAY);
        let clean = |report: Report| report.take_away(&person.home, &AtomicBool::new(false), &mut |_| {});
        let report = list(&person);
        date(&person.path("targets/one/debug/deps"), SystemTime::now());
        let before = person.files("targets/one");
        let report = clean(report);
        let stays: Vec<_> = report.folders.iter().filter(|it| it.why_not.is_some()).map(|it| &it.left.dir).collect();
        assert_eq!(stays, [&person.path("targets/one")]);
        assert_eq!(person.files("targets/one"), before);
        assert_eq!(report.freed, Some(report.bytes / 2));
        // The worktree was gone, and somebody has made it again.
        person.builds("work/one", "targets/one", HOUR);
        fs::remove_dir_all(person.path("work/one")).unwrap();
        let report = list(&person);
        assert_eq!(report.folders[0].left.why, Why::Gone);
        fs::create_dir_all(person.path("work/one")).unwrap();
        assert!(clean(report).is_unfinished());
        assert_eq!(person.files("targets/one"), before);
    }

    /// Without the notes of the first folder, Cargo takes the rest for nothing. So whatever it finds, it is not half.
    #[test]
    fn a_cargo_that_comes_at_that_moment_finds_nothing() {
        let person = person(8 * DAY);
        let left = targets::left(&person.home, DAYS).unwrap().remove(0);
        let at = |name: &str| left.goes.iter().position(|it| it.ends_with(name)).unwrap();
        assert!(at("debug/.fingerprint") < at("debug/deps"));
        put_aside(&left.dir, &left.goes).unwrap();
        assert!(left.goes.iter().all(|it| !it.exists()));
        assert_eq!(targets::asides(&left.dir).len(), left.goes.len(), "a disk that is full has no room for more");
        assert!(left.dir.join("debug/.cargo-lock").exists(), "it is the one that Cargo waits for");
        assert_eq!(person.left().len(), 2, "nobody has built there");
    }

    #[test]
    fn it_does_not_matter_if_somebody_else_deletes_the_same() {
        let person = person(8 * DAY);
        let left = targets::left(&person.home, DAYS).unwrap().remove(0);
        fs::remove_dir_all(&left.goes[0]).unwrap();
        put_aside(&left.dir, &left.goes).unwrap();
        assert!(left.goes.iter().all(|it| !it.exists()));
        fs::remove_dir_all(&left.dir).unwrap();
        put_aside(&left.dir, &left.goes).and_then(|()| finish(&left)).unwrap();
        assert!(!left.dir.exists());
    }

    #[test]
    fn whoever_is_killed_leaves_the_rest_to_the_next_one() {
        for (moved, has_worktree) in (0..=5).flat_map(|it| [(it, true), (it, false)]) {
            let person = Person::new();
            let ago = if has_worktree { 8 * DAY } else { HOUR };
            person.builds("work", "targets/one", ago);
            // Only the second one says that the first one is of Cargo.
            for (name, text) in [("app", "a program"), ("app.d", &*about("app.d"))] {
                person.write(&format!("targets/one/debug/{name}"), text);
            }
            set_back(&person.path("targets/one"), ago);
            if !has_worktree {
                fs::remove_dir_all(person.path("work")).unwrap();
            }
            let mut left = targets::left(&person.home, DAYS).unwrap().remove(0);
            assert_eq!(left.goes.len(), if has_worktree { 3 } else { 5 });
            left.goes.truncate(moved);
            put_aside(&left.dir, &left.goes).unwrap();
            // They had begun to delete it.
            targets::asides(&left.dir).iter().take(1).for_each(|it| fs::remove_dir_all(it).unwrap());
            assert_eq!(person.left().len(), 1);
            assert_eq!(why_not(&person), [""; 0]);
            assert_eq!(person.path("targets/one").exists(), has_worktree);
            assert!(targets::asides(&left.dir).is_empty() && person.left().is_empty());
        }
    }

    #[test]
    fn whoever_is_killed_at_the_end_leaves_that_to_the_next_one_too() {
        for done in 0..3 {
            let person = person(HOUR);
            fs::remove_dir_all(person.path("work/one")).unwrap();
            let left = targets::left(&person.home, DAYS).unwrap().remove(0);
            put_aside(&left.dir, &left.goes).unwrap();
            targets::asides(&left.dir).iter().for_each(|it| fs::remove_dir_all(it).unwrap());
            targets::frame(&left.dir).iter().take(done).for_each(|it| take_away_empty(it).unwrap());
            assert_eq!(person.left(), ["targets/one, without a worktree"]);
            assert_eq!(why_not(&person), [""; 0]);
            assert!(!left.dir.exists());
        }
    }

    #[test]
    fn what_says_that_all_of_it_can_be_made_again_goes_last() {
        for number in 0..20 {
            let dir = tempfile::tempdir().unwrap();
            let tag = dir.path().join(TAG_NAME);
            // Which one a disk says first can depend on the names, or on which one is older.
            if number % 2 == 0 {
                fs::write(&tag, "").unwrap();
            }
            // This one does not go, because it is not a file.
            fs::create_dir(dir.path().join(format!(".chispa-{number}"))).unwrap();
            fs::write(&tag, "").unwrap();
            assert!(take_away_empty(dir.path()).is_err() && tag.exists());
        }
    }

    #[test]
    fn what_was_being_deleted_goes_also_when_somebody_builds_there_again() {
        let person = person(8 * DAY);
        let left = targets::left(&person.home, DAYS).unwrap().remove(0);
        put_aside(&left.dir, &left.goes).unwrap();
        person.builds("work/one", "targets/one", HOUR);
        let before = person.files("targets/one/debug");
        assert_eq!(person.left()[0], "targets/one, in use");
        assert_eq!(why_not(&person), [""; 0]);
        assert!(targets::asides(&left.dir).is_empty());
        assert_eq!(person.files("targets/one/debug"), before);
    }

    #[test]
    fn two_can_clean_at_the_same_time() {
        let person = Person::new();
        (0..20).for_each(|it| person.builds("work", &format!("targets/{it}"), HOUR));
        fs::remove_dir_all(person.path("work")).unwrap();
        let both = thread::scope(|scope| [0; 2].map(|_| scope.spawn(|| why_not(&person))).map(|it| it.join().unwrap()));
        // What one of them has, the other one leaves.
        let known = ["somebody is building there now", "somebody has been there while we looked"];
        assert!(both.iter().flatten().all(|it| known.contains(&&**it)), "{both:?}");
        assert_eq!(why_not(&person), [""; 0]);
        assert!(person.files("targets").is_empty() && fs::read_dir(person.path("targets")).unwrap().next().is_none());
    }

    #[test]
    fn one_in_another_one_goes_first() {
        let person = person(HOUR);
        person.builds("work/one", "targets/one/editor", HOUR);
        fs::remove_dir_all(person.path("work/one")).unwrap();
        assert_eq!(why_not(&person), [""; 0]);
        assert!(!person.path("targets/one").exists());
    }

    #[test]
    fn whoever_stops_us_keeps_the_rest() {
        let person = person(8 * DAY);
        let before = person.files("");
        let report = list(&person).take_away(&person.home, &AtomicBool::new(true), &mut |_| panic!("nothing to say"));
        assert!(report.is_unfinished() && !report.has_freed());
        assert_eq!(person.files(""), before);
    }

    #[test]
    fn what_nobody_can_delete_is_said_and_the_rest_goes() {
        let person = person(8 * DAY);
        let folder = person.path("targets/one/debug/deps/locked");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("file"), "").unwrap();
        let allow = |folder: &Path, mode| fs::set_permissions(folder, Permissions::from_mode(mode)).unwrap();
        allow(&folder, 0o500);
        // For an administrator nothing is locked.
        let is_locked = fs::write(folder.join("another"), "").is_err();
        set_back(&person.path("targets/one"), 8 * DAY);
        let why_not = why_not(&person);
        assert!(!person.path("work/one/target/debug/deps").exists());
        if is_locked {
            assert!(why_not.len() == 1 && why_not[0].contains("denied"), "{why_not:?}");
            assert_eq!(person.left(), ["targets/one"], "the next one finds it");
            let rest = person.files("targets/one").into_iter().find(|it| it.ends_with("locked/file")).unwrap();
            allow(person.path("targets/one").join(rest).parent().unwrap(), 0o700);
            assert_eq!(self::why_not(&person), [""; 0]);
        }
        assert!(person.files("targets/one").iter().all(|it| !it.ends_with("locked/file")));
    }

    #[test]
    fn a_directory_that_cannot_go_itself_is_found_the_next_time() {
        let person = Person::new();
        person.builds("work", "locked/one", 5 * HOUR);
        fs::remove_dir_all(person.path("work")).unwrap();
        let allow = |mode| fs::set_permissions(person.path("locked"), Permissions::from_mode(mode)).unwrap();
        allow(0o500);
        // For an administrator nothing is locked.
        let is_locked = fs::write(person.path("locked/another"), "").is_err();
        for _ in 0..2 {
            let why_not = why_not(&person);
            if is_locked {
                assert!(why_not.len() == 1 && why_not[0].contains("denied"), "{why_not:?}");
                assert_eq!(person.files("locked/one"), [TAG_NAME]);
                assert_eq!(person.left(), ["locked/one, without a worktree"]);
            }
        }
        allow(0o700);
        assert_eq!(why_not(&person), [""; 0]);
        assert!(!person.path("locked/one").exists());
    }

    /// One that takes 20 GB, whose worktree is gone, and one that takes 12 GB.
    fn example() -> Report {
        let left = |dir: &str, why, worktrees: &[&str], stays: &[&str]| Left {
            dir: dir.into(),
            why,
            worktrees: worktrees.iter().map(PathBuf::from).collect(),
            built: SystemTime::now() - 12 * DAY,
            stays: stays.iter().map(|it| (*it).to_owned()).collect(),
            goes: Vec::new(),
        };
        let gone = left("/a/targets/parser", Why::Gone, &["/a/work/parser"], &[]);
        let stays = ["criterion", "debug/site", "debug/site.d", "debug/trace.d"];
        let unused = left("/a/work/site/target", Why::Unused, &["/a/work/site"], &stays);
        let folders = [(gone, 20 << 30), (unused, 12 << 30)].map(|(left, bytes)| Folder { left, bytes, why_not: None });
        Report { schema: 1, days: 7, bytes: 32 << 30, freed: None, folders: folders.into() }
    }

    #[test]
    fn people_read_why_each_one_can_go_and_what_stays() {
        let mut report = example();
        let list = " 20 GB  /a/targets/parser
        its worktree is gone: /a/work/parser
 12 GB  /a/work/site/target
        nothing has been compiled there for 12 days
        what stays there: criterion, debug/site, debug/trace.d
";
        let end = "\n32 GB would come back. Nothing has been deleted: `chispa clean --yes` does that.";
        assert_eq!(report.to_string(), format!("{list}{end}"));

        report.freed = Some(20 << 30);
        report.folders[1].why_not = Some("somebody is building there now".into());
        let why_not = "        it is still there, because somebody is building there now\n";
        assert_eq!(report.to_string(), format!("{list}{why_not}\n20 GB have come back."));
        report.freed = Some(0);
        assert!(report.to_string().ends_with("\n\nNothing has come back."));

        report.folders[0].left.worktrees = ["one", "two", "three", "four"].map(PathBuf::from).into();
        assert!(report.to_string().contains("its worktrees are gone: one, two, three and 1 more\n"));
        report.folders[0].left.why = Why::Unfinished;
        assert!(report.to_string().contains("\n        somebody was deleting this, and was stopped\n"));
        report.folders.clear();
        assert!(report.to_string().starts_with("There is nothing to clean."));
    }

    #[test]
    fn programs_read_the_same() {
        let mut report = example();
        report.folders[0].why_not = Some("somebody is building there now".into());
        let mut said = serde_json::to_value(&report).unwrap();
        let built = said["folders"][0]["built"].take().as_u64().unwrap();
        assert!(UNIX_EPOCH + Duration::from_secs(built) <= report.folders[0].left.built);
        let expected = json!({
            "schema": 1, "days": 7, "bytes": 32_u64 << 30, "freed": null, "folders": [{
                "dir": "/a/targets/parser", "why": "gone", "worktrees": ["/a/work/parser"], "built": null, "stays": [],
                "bytes": 20_u64 << 30, "why_not": "somebody is building there now",
            }, {
                "dir": "/a/work/site/target", "why": "unused", "worktrees": ["/a/work/site"],
                "built": said["folders"][1]["built"],
                "stays": ["criterion", "debug/site", "debug/site.d", "debug/trace.d"], "bytes": 12_u64 << 30,
            }],
        });
        assert_eq!(said, expected);
    }
}
