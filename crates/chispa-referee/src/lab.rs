//! A private place to build in, where nothing is yours and everything can be broken.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt;
use std::path::{self, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use tempfile::TempDir;

use crate::disk::Disk;
use crate::layout::{DISK, Layout};
use crate::rng::Rng;
use crate::system::System;
use crate::tree::{self, Times, Tree};

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// Well.
    Passed,
    /// Badly.
    Failed,
    /// It was still running when its time was over, and we killed it.
    Killed,
}

/// What a build is given besides the files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Given {
    /// Variables of the environment.
    pub env: BTreeMap<String, String>,
    /// More arguments for the command.
    pub arguments: Vec<String>,
}

impl Given {
    /// All of both.
    pub fn with(&self, more: &Self) -> Self {
        let mut all = self.clone();
        all.env.extend(more.env.clone());
        all.arguments.extend_from_slice(&more.arguments);
        all
    }
}

/// A new directory for a lab, which disappears with what it returns.
///
/// Its path ends up in what is built and in the names of what a cache keeps, and which bits go bad depends
/// on those names. So the same name is always the same path, unless somebody is using it.
pub fn place(name: &str) -> io::Result<TempDir> {
    let mut named = tempfile::Builder::new();
    named.prefix(name).rand_bytes(0).tempdir().or_else(|_| named.rand_bytes(6).tempdir())
}

/// Whether to kill a command that has been running for so long.
pub type Until<'a> = &'a (dyn Fn(Duration) -> bool + Sync);

/// Directories, and an environment with nothing in it that we did not put there.
#[derive(Debug)]
pub struct Lab {
    root: PathBuf,
    cargo_home: PathBuf,
    /// The longest that any command may take.
    limit: Duration,
    /// Set when nobody wants to wait any more.
    stop: Arc<AtomicBool>,
    /// Where the worktrees go.
    layout: Layout,
    /// The other disk, if they go there.
    disk: Option<Disk>,
}

impl Lab {
    /// Uses an empty directory. The home of Cargo is another one inside, unless there is one with
    /// what a project has to download.
    pub fn new(root: &Path, cargo_home: Option<&Path>, limit: Duration) -> io::Result<Self> {
        let root = fs::canonicalize(root)?;
        let cargo_home = cargo_home.map_or(Ok(root.join("cargo")), path::absolute)?;
        fs::create_dir_all(&cargo_home)?;
        let lab = Self { root, cargo_home, limit, stop: Arc::default(), layout: Layout::default(), disk: None };
        lab.reset()?;
        Ok(lab)
    }

    /// Stops in the middle of whatever it is doing when the flag is set.
    pub fn until_told(self, stop: Arc<AtomicBool>) -> Self {
        Self { stop, ..self }
    }

    /// The same one with its worktrees in other places.
    pub fn with_layout(self, layout: Layout) -> io::Result<Self> {
        let disk = (layout == Layout::OldDisk).then(|| Disk::large(&self.path(DISK))).transpose()?;
        Ok(Self { layout, disk, ..self })
    }

    /// Where the worktrees go.
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// Forgets everything, as if nobody had ever built anything here.
    pub fn reset(&self) -> io::Result<()> {
        for folder in std::iter::once(self.root.as_path()).chain(self.disk.as_ref().map(Disk::place)) {
            for entry in fs::read_dir(folder)? {
                let path = entry?.path();
                let has_the_disk = self.disk.as_ref().is_some_and(|it| it.place().starts_with(&path));
                // What the system keeps on a disk has a name that starts with a dot.
                let is_ours = !path.file_name().is_some_and(|it| it.as_bytes().starts_with(b"."));
                match path.is_dir() {
                    _ if path == self.cargo_home || has_the_disk || !is_ours => {}
                    true => remove(&path)?,
                    false => fs::remove_file(&path)?,
                }
            }
        }
        [self.store(), self.path("tmp")].iter().try_for_each(fs::create_dir_all)
    }

    /// Leaves in the home of Cargo what it would have downloaded. If that home is somebody else's, we do not write in it.
    pub fn download(&self, files: &Tree) -> io::Result<()> {
        if files.is_empty() {
            return Ok(());
        }
        if !self.cargo_home.starts_with(&self.root) {
            return Err(io::Error::other(
                "this project brings its own downloads, so it cannot use another home of Cargo",
            ));
        }
        tree::change(&self.cargo_home, &Tree::new(), files, Times::New)
    }

    /// Everything a system can write to and should be empty when it starts, its store included.
    pub fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn store(&self) -> PathBuf {
        self.home().join("store")
    }

    /// The path of something in it.
    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// The real path of something that a command named.
    pub fn real(&self, named: &Path) -> PathBuf {
        named.strip_prefix(NAME).map_or(named.into(), |inside| self.root.join(inside))
    }

    /// A text in which the lab has its name instead of its path, so that it does not depend on where it is.
    pub fn neutral(&self, text: &str) -> String {
        text.replace(&*self.root.to_string_lossy(), NAME)
    }

    fn environment(&self) -> Vec<(&'static str, OsString)> {
        let rustup =
            env::var_os("RUSTUP_HOME").or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".rustup").into()));
        let ours = [("PATH", env::var_os("PATH")), ("RUSTUP_HOME", rustup)];
        let fixed = [
            ("HOME", self.home().into()),
            ("TMPDIR", self.path("tmp").into()),
            ("CARGO_HOME", self.cargo_home.clone().into()),
            ("CARGO_NET_OFFLINE", "true".into()),
            ("CARGO_BUILD_JOBS", "2".into()),
            ("RUSTUP_AUTO_INSTALL", "0".into()),
        ];
        ours.into_iter().filter_map(|(name, value)| Some((name, value?))).chain(fixed).collect()
    }

    /// One of the commands of a system in a directory.
    fn command(&self, system: &System, words: &[String], directory: &Path, given: &Given) -> io::Result<Command> {
        let store = self.store();
        let fill = |text: &String| text.replace("{store}", &store.to_string_lossy());
        let mut words = words.iter().map(fill).chain(given.arguments.iter().cloned());
        let mut command = Command::new(words.next().ok_or(io::ErrorKind::InvalidInput)?);
        command.args(words).current_dir(directory).env_clear().envs(self.environment());
        command.envs(system.env.iter().map(|(name, value)| (name, fill(value)))).envs(&given.env);
        Ok(command)
    }

    /// Runs a command and hands over its lines, in which the lab is called `{lab}`.
    pub fn run(
        &self,
        system: &System,
        command: &[String],
        directory: &Path,
        given: &Given,
        until: Until<'_>,
        line: &mut dyn FnMut(&str),
    ) -> io::Result<End> {
        let command = self.command(system, command, directory, given)?;
        let stop = &AtomicBool::new(false);
        let (alive, silence) = mpsc::channel::<()>();
        let ended = thread::scope(|scope| {
            scope.spawn(move || {
                let started = Instant::now();
                while silence.recv_timeout(Duration::from_millis(2)) == Err(RecvTimeoutError::Timeout) {
                    if until(started.elapsed()) || self.stop.load(Ordering::Relaxed) {
                        return stop.store(true, Ordering::Relaxed);
                    }
                }
            });
            let ended = chispa_process::run(command, stop, &mut |text| line(&self.neutral(text)));
            drop(alive);
            ended
        })?;
        if self.stop.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(match ended.status.success() {
            true => End::Passed,
            false if stop.load(Ordering::Relaxed) => End::Killed,
            false => End::Failed,
        })
    }

    /// Starts a command whose first process can die alone.
    pub fn start(&self, system: &System, command: &[String], directory: &Path, given: &Given) -> io::Result<Family> {
        fn quiet(command: &mut Command) -> &mut Command {
            command.stdout(Stdio::null()).stderr(Stdio::null())
        }
        let mut command = self.command(system, command, directory, given)?;
        let keeper = quiet(&mut Command::new("cat")).stdin(Stdio::piped()).process_group(0).spawn()?;
        let group = i32::try_from(keeper.id()).map_err(io::Error::other)?;
        let first = quiet(&mut command).stdin(Stdio::null()).process_group(group).spawn()?;
        Ok(Family { keeper, first })
    }

    /// Waits until something happens, but no longer than this. Says whether it did.
    pub fn wait(&self, patience: Duration, mut has_happened: impl FnMut() -> bool) -> io::Result<bool> {
        let started = Instant::now();
        while !has_happened() {
            if self.stop.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if started.elapsed() >= patience {
                return Ok(false);
            }
            thread::sleep(Duration::from_millis(1));
        }
        Ok(true)
    }

    /// Whether nobody would wait any longer for a command.
    pub fn is_too_long(&self, time: Duration) -> bool {
        time >= self.limit
    }

    /// How many files there are in the home, as far as we can see while others are working.
    pub fn count(&self) -> u64 {
        files(&self.home()).map_or(0, |files| files.len() as u64)
    }

    /// Removes everything in the home, whoever is using it, as a person does who wants the space. What somebody writes
    /// in the meantime can stay.
    pub fn empty_home(&self) -> io::Result<()> {
        let _ = fs::remove_dir_all(self.home());
        fs::create_dir_all(self.store())
    }

    /// Does something with an empty home, and then brings back the one there was.
    pub fn with_an_empty_home<T>(&self, work: impl FnOnce() -> T) -> io::Result<T> {
        let (home, kept) = (self.home(), self.path("home.kept"));
        fs::rename(&home, &kept)?;
        fs::create_dir_all(self.store())?;
        let done = work();
        remove(&home)?;
        fs::rename(&kept, &home)?;
        Ok(done)
    }

    /// Does something while the home is on a disk where almost nothing more fits, and keeps what is in
    /// the home at the end.
    pub fn with_a_full_disk<T>(&self, work: impl FnOnce() -> T) -> io::Result<T> {
        let (home, aside) = (self.home(), self.path("home.aside"));
        let size = |path: &PathBuf| Ok(if_there(fs::metadata(path))?.map_or(0, |it| it.len()));
        let sizes = files(&home)?.iter().map(size).sum::<io::Result<u64>>()?;
        let place = self.path("disk");
        let disk = Disk::small(&place, sizes)?;
        let small = place.join("home");
        copy(&home, &small)?;
        fs::rename(&home, &aside)?;
        symlink(&small, &home)?;
        let ballast = disk.fill()?;
        let done = work();
        fs::remove_file(ballast)?;
        fs::remove_file(&home)?;
        copy(&small, &home)?;
        remove(&aside)?;
        Ok(done)
    }

    /// Changes one bit in about half of the files of the home, or in all of them if the number is zero.
    /// Which ones, and which bit, depends only on the number and on the name of each file.
    pub fn damage(&self, half: u64) -> io::Result<usize> {
        let mut damaged = 0;
        for path in files(&self.home())? {
            let mut rng = Rng::named(half, path.strip_prefix(&self.root).unwrap_or(&path).as_os_str().as_bytes());
            let read = fs::metadata(&path).and_then(|known| Ok((known, fs::read(&path)?)));
            let Some((known, mut content)) = if_there(read)? else { continue };
            let bit = rng.below(known.len() * 8);
            let Some(byte) = content.get_mut(usize::try_from(bit / 8).unwrap_or(usize::MAX)) else { continue };
            if half > 0 && rng.below(2) == 0 {
                continue;
            }
            *byte ^= 1 << (bit % 8);
            // Another file with the same name, size and time. If it is linked from a target directory,
            // that one is not in the store and stays well.
            if if_there(fs::remove_file(&path))?.is_none() {
                continue;
            }
            fs::write(&path, content)?;
            fs::File::options().write(true).open(&path)?.set_modified(known.modified()?)?;
            fs::set_permissions(&path, known.permissions())?;
            damaged += 1;
        }
        Ok(damaged)
    }
}

/// A process and those that it started, which are a group of their own. When this goes, so do they.
///
/// A group has the number of the process that began it. When nobody is left there, the system gives the number to whoever
/// comes next, which on a busy machine is within a minute, and then we would kill a stranger. So the one that begins it is
/// ours, does nothing and is there until the end.
#[derive(Debug)]
pub struct Family {
    /// It waits for an input that never comes. If somebody kills us, the input is over and so is it.
    keeper: Child,
    first: Child,
}

impl Family {
    /// Whether the first one has ended.
    pub fn is_over(&mut self) -> bool {
        self.first.try_wait().is_ok_and(|ended| ended.is_some())
    }

    /// Kills the first one, and nobody else.
    pub fn kill_the_first(&mut self) -> io::Result<()> {
        self.first.kill()?;
        self.first.wait().map(drop)
    }

    /// Whether any of them is still there.
    pub fn is_anybody_left(&self) -> bool {
        let list = Command::new("ps").args(["-A", "-o", "pgid=,pid=,stat="]).output();
        let keeper = self.keeper.id().to_string();
        let is_one = |line: &str| match line.split_whitespace().collect::<Vec<_>>()[..] {
            // One that has ended is a Z until its parent asks how it went.
            [group, process, state] => group == keeper && process != keeper && !state.starts_with('Z'),
            _ => false,
        };
        list.is_ok_and(|it| String::from_utf8_lossy(&it.stdout).lines().any(is_one))
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        // The standard library only has a way to reach one process.
        let group = format!("-{}", self.keeper.id());
        let _ = Command::new("kill").args(["-KILL", "--", &group]).stderr(Stdio::null()).status();
        let _ = self.first.wait();
        let _ = self.keeper.wait();
    }
}

/// How the lines of a command call the lab.
pub const NAME: &str = "{lab}";

/// Removes a directory if it is there. Something that has just been killed may still be writing in it.
pub fn remove(directory: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::remove_dir_all(directory) {
            Err(_) if !directory.exists() => return Ok(()),
            Err(_) if tries < 50 => tries += 1,
            done => return done,
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Copies a directory with the times and the permissions of its files. If one goes in the meantime, it starts again.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..5 {
        remove(to)?;
        let output = Command::new("cp").arg("-Rp").args([from, to]).output()?;
        match String::from_utf8_lossy(&output.stderr) {
            _ if output.status.success() => return Ok(()),
            why if why.contains("No such file") => thread::sleep(Duration::from_millis(100)),
            why => return Err(io::Error::other(why.trim())),
        }
    }
    Err(io::Error::other(format!("there is always somebody working in {}", from.display())))
}

/// Every file under a directory, in order.
fn files(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = if_there(fs::read_dir(directory))?.into_iter().flatten();
    let mut entries = entries.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::path);
    let mut found = Vec::new();
    for entry in entries {
        match if_there(entry.file_type())? {
            Some(kind) if kind.is_dir() => found.extend(files(&entry.path())?),
            Some(kind) if kind.is_file() => found.push(entry.path()),
            _ => {}
        }
    }
    Ok(found)
}

/// It is not an error that something is not there. Some systems go on for a moment when a build is over, and what they
/// have not finished has a name that does not last.
fn if_there<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lab() -> (tempfile::TempDir, Lab) {
        let root = tempfile::tempdir().unwrap();
        let lab = Lab::new(root.path(), None, Duration::from_secs(20)).unwrap();
        (root, lab)
    }

    fn sh(lab: &Lab, script: &str, given: &Given, limit: Duration) -> (End, Vec<String>) {
        let mut system = System::stock();
        system.env = BTreeMap::from([("CACHE".into(), "{store}/x".into())]);
        let command = ["sh", "-c", script, "{store}"].map(String::from);
        let mut lines = Vec::new();
        let until = |time| time >= limit;
        let end = lab.run(&system, &command, &lab.home(), given, &until, &mut |line| lines.push(line.into())).unwrap();
        (end, lines)
    }

    #[test]
    fn a_place_has_the_same_path_every_time_unless_somebody_is_there() {
        let name = format!("chispa-referee-test-{}", std::process::id());
        let first = place(&name).unwrap();
        let path = first.path().to_owned();
        assert!(path.ends_with(&name));
        assert_ne!(place(&name).unwrap().path(), path);
        drop(first);
        assert_eq!(place(&name).unwrap().path(), path);
    }

    #[test]
    fn a_command_sees_nothing_of_ours_and_does_not_know_where_it_is() {
        let (_root, lab) = lab();
        let given = Given { env: BTreeMap::from([("MORE".into(), "7".into())]), arguments: vec!["last".into()] };
        let script =
            r#"echo "$HOME $0 $CACHE $MORE $1 ${USER-nobody} ${CARGO_PKG_NAME-nothing} $CARGO_NET_OFFLINE"; exit 3"#;
        let (end, lines) = sh(&lab, script, &given, lab.limit);
        assert_eq!(end, End::Failed);
        assert_eq!(lines, ["{lab}/home {lab}/home/store {lab}/home/store/x 7 last nobody nothing true"]);
    }

    #[test]
    fn nobody_downloads_anything_into_the_home_of_somebody_else() {
        let files = Tree::from([("registry/lib.rs".into(), tree::Entry::File(b"one".into()))]);
        let (_root, lab) = lab();
        lab.download(&files).unwrap();
        assert_eq!(fs::read(lab.path("cargo/registry/lib.rs")).unwrap(), b"one");
        lab.reset().unwrap();
        assert!(lab.path("cargo/registry/lib.rs").exists(), "it is for all the worktrees");

        let (root, theirs) = [(); 2].map(|()| tempfile::tempdir().unwrap()).into();
        let lab = Lab::new(root.path(), Some(theirs.path()), Duration::from_secs(20)).unwrap();
        lab.download(&Tree::new()).unwrap();
        assert!(lab.download(&files).is_err());
        assert_eq!(fs::read_dir(theirs.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_command_that_takes_too_long_is_killed() {
        let (_root, lab) = lab();
        let started = Instant::now();
        assert_eq!(sh(&lab, "sleep 30", &Given::default(), Duration::from_millis(100)).0, End::Killed);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(sh(&lab, "true", &Given::default(), lab.limit).0, End::Passed);
    }

    #[test]
    fn once_somebody_says_stop_nothing_ends_and_nothing_starts() {
        let (_root, lab) = lab();
        let stop = Arc::new(AtomicBool::new(false));
        let lab = lab.until_told(Arc::clone(&stop));
        let run = |command: &str| {
            let words: Vec<_> = command.split(' ').map(String::from).collect();
            lab.run(&System::stock(), &words, &lab.home(), &Given::default(), &|_| false, &mut |_| {})
        };
        let started = Instant::now();
        assert_eq!(run("true").unwrap(), End::Passed);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(100));
                stop.store(true, Ordering::Relaxed);
            });
            assert_eq!(run("sleep 30").unwrap_err().kind(), io::ErrorKind::Interrupted);
        });
        assert_eq!(run("sleep 30").unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn whoever_starts_others_can_die_alone() {
        let (_root, lab) = lab();
        let command = ["sh", "-c", "sleep 30 & echo $! > other.tmp; mv other.tmp other; wait"].map(String::from);
        let mut family = lab.start(&System::stock(), &command, &lab.home(), &Given::default()).unwrap();
        let other = lab.home().join("other");
        assert!(lab.wait(lab.limit, || other.exists()).unwrap());
        assert!(!family.is_over() && family.is_anybody_left());
        family.kill_the_first().unwrap();
        assert!(family.is_over() && family.is_anybody_left());
        // Nobody stays when we no longer look at them.
        drop(family);
        let other = fs::read_to_string(other).unwrap();
        let is_there = || {
            let kill = Command::new("kill").args(["-0", other.trim()]).stderr(Stdio::null()).status();
            kill.unwrap().success()
        };
        assert!(lab.wait(lab.limit, || !is_there()).unwrap());
        assert!(!lab.wait(Duration::from_millis(5), || false).unwrap());
    }

    /// The system gives a number to somebody else once nobody has it, and then we would kill a stranger.
    #[test]
    fn a_group_that_we_are_going_to_kill_keeps_its_number() {
        let (_root, lab) = lab();
        let list = || Command::new("ps").args(["-A", "-o", "pid="]).output().unwrap().stdout;
        let is_there =
            |number: u32| String::from_utf8(list()).unwrap().lines().any(|it| it.trim() == number.to_string());
        let command = ["sleep", "30"].map(String::from);
        let mut family = lab.start(&System::stock(), &command, &lab.home(), &Given::default()).unwrap();
        let (group, first) = (family.keeper.id(), family.first.id());
        assert!(is_there(group) && is_there(first));
        family.kill_the_first().unwrap();
        // Whoever looks for it sees that it is dead.
        assert!(!is_there(first) && !family.is_anybody_left());
        assert!(is_there(group));
        drop(family);
        assert!(!is_there(group));
    }

    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "mounts a disk image"]
    fn on_a_full_disk_small_things_fit_and_large_ones_do_not() {
        let (_root, lab) = lab();
        let store = lab.home().join("store");
        let old = vec![7; 400_000];
        fs::write(store.join("old"), &old).unwrap();
        let (small, large) = lab
            .with_a_full_disk(|| {
                assert_eq!(fs::read(store.join("old")).unwrap(), old);
                (fs::write(store.join("small"), "x"), fs::write(store.join("large"), &old))
            })
            .unwrap();
        assert!(small.is_ok());
        assert_eq!(large.unwrap_err().kind(), io::ErrorKind::StorageFull);
        // Everything is where it was, and there is space again.
        assert_eq!(fs::read(store.join("old")).unwrap(), old);
        assert_eq!(fs::read(store.join("small")).unwrap(), b"x");
        assert!(fs::metadata(store.join("large")).unwrap().len() < 400_000);
        assert!(!lab.home().is_symlink());
        fs::write(store.join("large"), &old).unwrap();
        lab.reset().unwrap();
    }

    #[test]
    fn damage_is_one_bit_in_some_files_and_always_the_same_ones() {
        let (_root, lab) = lab();
        let store = lab.home().join("store/deep");
        let names: Vec<_> = (0..40).map(|number| store.join(number.to_string())).collect();
        let damaged = |half| {
            fs::create_dir_all(&store).unwrap();
            names.iter().for_each(|name| fs::write(name, [0_u8; 100]).unwrap());
            let damaged = lab.damage(half).unwrap();
            let ones = |name| fs::read(name).unwrap().iter().map(|byte| byte.count_ones()).sum::<u32>();
            let bits: Vec<_> = names.iter().map(ones).collect();
            assert_eq!(bits.iter().filter(|bits| **bits == 1).count(), damaged);
            assert_eq!(bits.iter().filter(|bits| **bits == 0).count(), names.len() - damaged);
            bits
        };
        let first = damaged(1);
        assert!((8..32).contains(&first.iter().sum::<u32>()), "{first:?}");
        assert_eq!(first, damaged(1));
        assert_ne!(first, damaged(2));
        assert_eq!(damaged(0), [1; 40]);
    }
}
