//! Two worktrees that share a store, and what happens to them.

use std::fs::File;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::ScopedJoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, io, mem, thread};

use crate::answer::{Answer, Site, Work};
use crate::errand::Errand;
use crate::git;
use crate::lab::{self, Given, Lab};
use crate::layout::{Layout, Place};
use crate::project::{HERE, Project, UNTIL};
use crate::step::{Moment, PATIENCE_MS, Step};
use crate::system::System;
use crate::tree::{self, Times, Tree};

/// A directory with one version of the project.
#[derive(Debug, Clone)]
struct Worktree<V> {
    name: &'static str,
    /// Where it is now.
    root: PathBuf,
    /// What is in it.
    version: V,
}

/// Something that a system has done, for whoever compares.
#[derive(Debug)]
pub struct Done<V> {
    /// Where.
    pub place: Place,
    /// What was there.
    pub version: V,
    /// The command, if it was not the usual build.
    pub errand: Option<Errand>,
    /// How it went.
    pub work: Work,
    /// What there was to see, if nobody can see it any more.
    pub seen: Option<Answer>,
}

/// A system at work: it does what the steps say, and builds after each one.
pub struct Worktrees<'a, P: Project> {
    project: &'a P,
    lab: &'a Lab,
    system: &'a System,
    /// The one where we are.
    here: Worktree<P::Version>,
    /// The other one, if there is another one already.
    there: Option<Worktree<P::Version>>,
    /// How many target directories have gone as soon as they were built.
    gone: u32,
}

/// How long a target directory has to stay away.
const AWAY: Duration = Duration::from_secs(3);

/// How long a cache has to end the compilers of a Cargo that is gone, if it does.
const ORPHANED: Duration = Duration::from_secs(3);

/// How long an abandoned compiler can go on, once nothing holds it.
const ABANDONED: Duration = Duration::from_secs(30);

/// The name of the first worktree, which is the one that has the repository.
const FIRST: &str = "one";

impl<'a, P: Project> Worktrees<'a, P> {
    /// One worktree with the first version, in a lab that forgets everything else.
    pub fn new(project: &'a P, lab: &'a Lab, system: &'a System) -> io::Result<Self> {
        lab.reset()?;
        lab.download(&project.downloads())?;
        let here = Worktree { name: FIRST, root: lab.layout().first(lab), version: project.start() };
        if lab.layout().has_git() {
            git::init(&here.root)?;
        }
        let worktrees = Self { project, lab, system, here, there: None, gone: 0 };
        worktrees.fill(&worktrees.here)?;
        Ok(worktrees)
    }

    /// Where we are.
    pub fn place(&self) -> Place {
        self.place_of(&self.here)
    }

    /// Builds and tests where we are.
    pub fn work(&self) -> io::Result<Done<P::Version>> {
        self.work_until(&|_| {})
    }

    /// Does what a step says, builds and tests. If something else had to do its work well too, its answer comes with
    /// that of the build.
    pub fn perform(&mut self, step: &Step<P::Edit>) -> io::Result<Vec<Done<P::Version>>> {
        match step {
            Step::Edit(edit) => self.edit(edit, Times::New)?,
            Step::Disguised(edit) => {
                self.edit(edit, Times::Kept)?;
                self.clean(&self.here)?;
            }
            Step::DuringBuild { edit, then, after_ms } => {
                self.edit(edit, Times::New)?;
                self.edit_while_building(then, Duration::from_millis(*after_ms))?;
            }
            Step::Killed { edit, when } => {
                self.edit(edit, Times::New)?;
                self.build_until(self.moment(*when))?;
            }
            Step::Clean => self.clean(&self.here)?,
            Step::Move => self.rename()?,
            Step::Switch => self.switch()?,
            Step::Together(edit) => return self.work_in_both(edit),
            Step::Damage(half) => {
                self.clean(&self.here)?;
                self.lab.damage(*half)?;
            }
            Step::FullDisk(edit) => {
                self.edit(edit, Times::New)?;
                self.clean(&self.here)?;
                return Ok(vec![self.lab.with_a_full_disk(|| self.work())??]);
            }
            Step::Errand { edit, errand, at_once } => {
                // Then what it did before the edit is there, and it can be wrong afterwards.
                let (place, given) = (self.place(), self.project.given(&self.here.version));
                self.site(&place, &given).errand(*errand)?;
                self.edit(edit, Times::New)?;
                return self.work_and(*errand, *at_once);
            }
            Step::Abandoned { edit, then } => {
                self.edit(edit, Times::New)?;
                self.abandon(then)?;
            }
            Step::Cleared { edit, when } => {
                self.edit(edit, Times::New)?;
                self.clean(&self.here)?;
                return Ok(vec![self.work_and_empty_the_home(self.moment(*when))?]);
            }
            Step::Gone(edit) => {
                self.edit(edit, Times::New)?;
                self.build_with_new_options()?;
                return self.work_after_somebody_cleans();
            }
        }
        Ok(vec![self.work()?])
    }

    fn place_of(&self, worktree: &Worktree<P::Version>) -> Place {
        self.lab.layout().place(self.lab, worktree.name, &worktree.root, self.project.workspace())
    }

    fn site<'s>(&'s self, place: &'s Place, given: &'s Given) -> Site<'s> {
        Site { lab: self.lab, system: self.system, place, given }
    }

    /// Something that was done in one of the worktrees, and that can still be seen.
    fn done(&self, worktree: &Worktree<P::Version>, work: Work) -> Done<P::Version> {
        let version = worktree.version.clone();
        Done { place: self.place_of(worktree), version, errand: None, work, seen: None }
    }

    /// Works where we are, and tells somebody all the time for how long the present command has been running.
    fn work_until(&self, tell: &(dyn Fn(Duration) + Sync)) -> io::Result<Done<P::Version>> {
        let (place, given) = (self.place(), self.project.given(&self.here.version));
        let work = self.site(&place, &given).work(&|time| {
            tell(time);
            self.lab.is_too_long(time)
        })?;
        Ok(self.done(&self.here, work))
    }

    /// Builds, unless it is time to stop.
    fn build_until(&self, is_time: impl Fn(Duration) -> bool + Sync) -> io::Result<()> {
        let (place, given) = (self.place(), self.project.given(&self.here.version));
        self.site(&place, &given).build(&|time| is_time(time) || self.lab.is_too_long(time)).map(drop)
    }

    /// Builds with options that nobody has had. What a cache leaves for later it does for what is new, and most of what
    /// is built here is not.
    fn build_with_new_options(&mut self) -> io::Result<()> {
        self.gone += 1;
        let options =
            Given { env: [("RUSTFLAGS".into(), format!("--cfg=gone_{}", self.gone))].into(), ..Given::default() };
        let (place, given) = (self.place(), self.project.given(&self.here.version).with(&options));
        self.site(&place, &given).build(&|time| self.lab.is_too_long(time)).map(drop)
    }

    /// Whether a moment has come in what starts now.
    fn moment(&self, when: Moment) -> impl Fn(Duration) -> bool + Sync {
        let (lab, before) = (self.lab, self.lab.count());
        move |time| match when {
            Moment::Ms(ms) => time >= Duration::from_millis(ms),
            Moment::Files(files) => lab.count() >= before + files,
        }
    }

    fn clean(&self, worktree: &Worktree<P::Version>) -> io::Result<()> {
        self.site(&self.place_of(worktree), &Given::default()).clean()
    }

    /// Puts the files of its version in a new worktree, and around it what it finds there.
    fn fill(&self, worktree: &Worktree<P::Version>) -> io::Result<()> {
        tree::change(&worktree.root, &Tree::new(), &self.project.tree(&worktree.version)?, Times::New)?;
        let folder = worktree.root.parent().unwrap_or(&worktree.root);
        let around = self.project.around(folder.strip_prefix(self.lab.path("")).unwrap_or(folder));
        tree::change(folder, &Tree::new(), &around, Times::New)?;
        self.link(worktree)
    }

    /// Has its link lead to where a worktree is, if this layout has links.
    fn link(&self, worktree: &Worktree<P::Version>) -> io::Result<()> {
        let Some(link) = self.lab.layout().link(self.lab, worktree.name) else { return Ok(()) };
        fs::create_dir_all(link.parent().unwrap_or(&link))?;
        let _ = fs::remove_file(&link);
        symlink(&worktree.root, link)
    }

    /// Changes the files, and says whether Cargo will not notice.
    fn write(&mut self, edit: &P::Edit, times: Times) -> io::Result<bool> {
        let after = self.project.after(&self.here.version, edit);
        let trees = (self.project.tree(&self.here.version)?, self.project.tree(&after)?);
        tree::change(&self.here.root, &trees.0, &trees.1, times)?;
        let before = mem::replace(&mut self.here.version, after);
        Ok(self.project.is_hidden(&before, &self.here.version))
    }

    fn switch(&mut self) -> io::Result<()> {
        let there = self.other()?;
        self.there = Some(mem::replace(&mut self.here, there));
        Ok(())
    }

    fn edit(&mut self, edit: &P::Edit, times: Times) -> io::Result<()> {
        if self.lab.layout() == Layout::OldDisk {
            // Cargo does not see there what changes in the same second in which it looked.
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            thread::sleep(Duration::from_secs(1) - Duration::from_nanos(now.subsec_nanos().into()));
        }
        if self.write(edit, times)? {
            self.clean(&self.here)?;
        }
        Ok(())
    }

    /// Builds, and makes an edit when the compiler says that it has read the files, or when our
    /// patience ends if it does not say it.
    fn edit_while_building(&mut self, edit: &P::Edit, patience: Duration) -> io::Result<()> {
        let (place, given) = (self.place(), self.project.given(&self.here.version));
        let site = Site { lab: self.lab, system: self.system, place: &place, given: &given };
        let pause = &Pause::new(&place)?;
        let hidden = thread::scope(|scope| {
            let build = scope.spawn(move || site.build(&|time| site.lab.is_too_long(time)));
            self.lab.wait(patience, || build.is_finished() || pause.has_begun())?;
            let hidden = self.write(edit, Times::NewToo);
            pause.end();
            joined(build)?;
            hidden
        })?;
        // See `edit`: this one may have come in the same second, and it could not wait.
        let is_too_soon = self.lab.layout() == Layout::OldDisk;
        if hidden || is_too_soon { self.clean(&self.here) } else { Ok(()) }
    }

    /// Builds, and when the compiler says that it has read the files somebody kills whoever started it, and nobody
    /// else. Then another edit comes and is built, and only after that the first compiler goes on.
    fn abandon(&mut self, then: &P::Edit) -> io::Result<()> {
        let (place, given) = (self.place(), self.project.given(&self.here.version));
        let pause = Pause::new(&place)?;
        let given = place.given.with(&given);
        let mut build = self.lab.start(self.system, &self.system.build, &place.workspace, &given)?;
        self.lab.wait(Duration::from_millis(PATIENCE_MS), || build.is_over() || pause.has_begun())?;
        build.kill_the_first()?;
        // Some caches end whatever works for a Cargo that is gone. Then nobody has the lock, and a compiler of the next
        // build would take it and wait for us, while we wait for that build.
        if self.lab.wait(ORPHANED, || !pause.has_begun())? {
            pause.end();
        }
        self.edit(then, Times::NewToo)?;
        self.build_until(|_| false)?;
        pause.end();
        self.lab.wait(ABANDONED, || !build.is_anybody_left()).map(drop)
    }

    /// Works, and at some moment somebody removes everything in the home.
    fn work_and_empty_the_home(&self, is_time: impl Fn(Duration) -> bool + Sync) -> io::Result<Done<P::Version>> {
        let is_empty = AtomicBool::new(false);
        self.work_until(&|time| {
            if !is_empty.load(Ordering::Relaxed) && is_time(time) {
                is_empty.store(true, Ordering::Relaxed);
                let _ = self.lab.empty_home();
            }
        })
    }

    /// Works after somebody has removed the target directory. Nothing should come back there before.
    fn work_after_somebody_cleans(&self) -> io::Result<Vec<Done<P::Version>>> {
        let back = self.comes_back()?;
        let mut done = self.work()?;
        if let Some(names) = back {
            let given = self.project.given(&done.version);
            let mut answer = self.site(&done.place, &given).look(&done.work, self.project.is_safe_to_run())?;
            answer.behaviour.add("the target directory after somebody removed it", format!("is there again: {names}"));
            done.seen = Some(answer);
        }
        Ok(vec![done])
    }

    /// Removes the target directory, and says what there is afterwards, if there is anything.
    fn comes_back(&self) -> io::Result<Option<String>> {
        let target = self.place().target;
        let gone = target.with_extension("gone");
        if !self.system.clean.is_empty() {
            self.clean(&self.here)?;
        } else if target.exists() {
            // All at once. To go through it takes a while, and who is still writing there may have ended by then.
            fs::rename(&target, &gone)?;
        }
        if target.exists() {
            // The system leaves something when it cleans, and only it knows why.
            return Ok(None);
        }
        let mut names = None;
        self.lab.wait(AWAY, || {
            names = fs::read_dir(&target).ok().map(|entries| {
                let entries = entries.filter_map(Result::ok).map(|it| it.file_name());
                entries.map(|it| it.to_string_lossy().into_owned()).collect::<Vec<_>>().join(", ")
            });
            names.is_some()
        })?;
        lab::remove(&gone)?;
        Ok(names)
    }

    /// Has Cargo do something else, and works after it or at the same time.
    fn work_and(&self, errand: Errand, at_once: bool) -> io::Result<Vec<Done<P::Version>>> {
        let (place, given) = (self.place(), self.project.given(&self.here.version));
        let site = self.site(&place, &given);
        let build = || site.build(&|time| self.lab.is_too_long(time));
        let (other, built) = thread::scope(|scope| {
            let other = scope.spawn(move || site.errand_twice(errand));
            let built = at_once.then(build).transpose();
            Ok::<_, io::Error>((joined(other)?, built?))
        })?;
        // The next command can write in the same places.
        let other = other.map(|work| {
            let seen = site.look(&work, self.project.is_safe_to_run())?;
            Ok::<_, io::Error>(Done { errand: Some(errand), seen: Some(seen), ..self.done(&self.here, work) })
        });
        let work = site.finish(built.map_or_else(build, Ok)?)?;
        Ok(other.transpose()?.into_iter().chain([self.done(&self.here, work)]).collect())
    }

    /// Gives the worktree another name. If the other one is inside, it moves too.
    fn rename(&mut self) -> io::Result<()> {
        self.clean(&self.here)?;
        let (before, name) = (self.here.root.clone(), self.here.name);
        let after = if before.ends_with(name) { format!("{name}-renamed") } else { name.into() };
        let after = before.with_file_name(after);
        if let Some(inside) = self.there.as_ref().filter(|it| it.root.starts_with(&before)) {
            self.clean(inside)?;
        }
        fs::rename(&before, &after)?;
        for worktree in std::iter::once(&mut self.here).chain(&mut self.there) {
            if let Ok(rest) = worktree.root.strip_prefix(&before) {
                worktree.root = if rest.as_os_str().is_empty() { after.clone() } else { after.join(rest) };
            }
        }
        self.link(&self.here)?;
        let there = self.there.as_ref().filter(|_| self.lab.layout().has_git());
        there.map_or(Ok(()), |there| match name {
            FIRST => git::repair(&after, &there.root),
            _ => git::repair(&there.root, &after),
        })
    }

    /// Takes the other worktree, or makes one like this.
    fn other(&mut self) -> io::Result<Worktree<P::Version>> {
        if let Some(there) = self.there.take() {
            return Ok(there);
        }
        let layout = self.lab.layout();
        let root = layout.second(self.lab, &self.here.root);
        let there = Worktree { name: "two", root, version: self.here.version.clone() };
        if layout.has_git() {
            git::add_worktree(&self.here.root, &there.root)?;
        }
        self.fill(&there)?;
        Ok(there)
    }

    fn work_in_both(&mut self, edit: &P::Edit) -> io::Result<Vec<Done<P::Version>>> {
        // Twice, so that we end where we were.
        for _ in 0..2 {
            self.switch()?;
            self.write(edit, Times::New)?;
            self.clean(&self.here)?;
        }
        let both: Vec<_> = std::iter::once(&self.here).chain(&self.there).collect();
        let known: Vec<_> = both.iter().map(|it| (self.place_of(it), self.project.given(&it.version))).collect();
        let until = |time| self.lab.is_too_long(time);
        let worked = thread::scope(|scope| {
            let sites = known.iter().map(|(place, given)| Site { lab: self.lab, system: self.system, place, given });
            let started: Vec<_> = sites.map(|site| scope.spawn(move || site.work(&until))).collect();
            started.into_iter().map(joined).collect::<Vec<_>>()
        });
        both.into_iter().zip(worked).map(|(it, work)| Ok(self.done(it, work?))).collect()
    }
}

/// What a thread that builds has to say at the end.
fn joined<T>(thread: ScopedJoinHandle<'_, io::Result<T>>) -> io::Result<T> {
    thread.join().map_err(|_| io::Error::other("the thread of a build panicked"))?
}

/// Has the first compiler that gets there wait when it has read the files, if the project can do that. Nobody waits any
/// more when this goes.
///
/// All that it takes is to lock two files that are always there. A cache may see what a compiler reads and writes, and
/// whether that is as it was at the end. If this left a trace, nothing that is built meanwhile would be kept.
struct Pause(Option<Locks>);

struct Locks {
    /// The compiler has it while it waits.
    here: File,
    /// We have it while the compiler has to wait.
    until: File,
}

impl Pause {
    fn new(place: &Place) -> io::Result<Self> {
        let file = |name: &str| File::open(place.workspace.join(name)).ok();
        let Some((here, until)) = file(HERE).zip(file(UNTIL)) else { return Ok(Self(None)) };
        until.lock()?;
        Ok(Self(Some(Locks { here, until })))
    }

    /// Whether somebody is waiting.
    fn has_begun(&self) -> bool {
        self.0.as_ref().is_some_and(|locks| {
            let is_free = locks.here.try_lock_shared().is_ok();
            // The compiler goes on without waiting if somebody has it for long.
            let _ = locks.here.unlock();
            !is_free
        })
    }

    fn end(&self) {
        let _ = self.0.as_ref().map(|locks| locks.until.unlock());
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    use super::*;
    use crate::toy::{self, Toy};

    /// The place where we are, once we know that what Cargo is told leads there.
    fn place(worktrees: &Worktrees<Toy>, number: u32) -> String {
        let place = worktrees.place();
        let said = |name: &str| fs::read_to_string(place.root.join(name)).unwrap_or_default();
        assert_eq!(said("number"), format!("{number:04}"));
        if let [_, manifest] = place.given.arguments.as_slice() {
            fs::write(place.root.join("Cargo.toml"), "it is here").unwrap();
            assert_eq!(fs::read_to_string(manifest).unwrap(), "it is here");
        }
        if worktrees.lab.layout().has_git() {
            let top = git::read(git::git(&place.root).args(["rev-parse", "--show-toplevel"])).unwrap();
            assert_eq!(String::from_utf8(top).unwrap().trim(), place.root.to_str().unwrap());
        }
        worktrees.lab.neutral(&place.root.to_string_lossy())
    }

    #[test]
    fn one_compiler_waits_and_leaves_no_trace_and_the_next_one_goes_on() {
        let root = tempfile::tempdir().unwrap();
        let lab = Lab::new(root.path(), None, Duration::from_secs(20)).unwrap();
        let system = toy::stock();
        let place = Worktrees::new(&Toy, &lab, &system).unwrap().place();
        let compiler = || {
            let [program, arguments @ ..] = &*toy::script("compile") else { panic!("it is a command") };
            let mut command = Command::new(program);
            // Whoever runs the tests can have one of those.
            command.args(arguments).env_remove("CARGO_TARGET_DIR").current_dir(&place.root).stdout(Stdio::null());
            command
        };
        compiler().status().unwrap();
        let files = || {
            let entries = fs::read_dir(&place.root).unwrap().map(Result::unwrap);
            entries.map(|it| (it.file_name(), it.metadata().unwrap().modified().unwrap())).collect::<BTreeMap<_, _>>()
        };
        let before = files();
        let pause = Pause::new(&place).unwrap();
        assert!(!pause.has_begun());
        let mut first = compiler().spawn().unwrap();
        assert!(lab.wait(Duration::from_secs(20), || pause.has_begun()).unwrap());
        assert!(compiler().status().unwrap().success(), "somebody waits already");
        assert_eq!((first.try_wait().unwrap(), pause.has_begun(), files()), (None, true, before.clone()));
        pause.end();
        assert!(first.wait().unwrap().success());
        assert_eq!((pause.has_begun(), files()), (false, before));
    }

    /// As our cache does: whatever works for a Cargo that is gone ends too.
    const TIDY: &str = r#"
        compile > target/app & compiler=$!
        (while kill -0 $$; do sleep 0.01; done; pkill -P $compiler; kill $compiler) > /dev/null 2>&1 &
        wait $compiler
        say
    "#;

    #[test]
    fn the_next_build_does_not_wait_if_the_compilers_end_with_cargo() {
        let root = tempfile::tempdir().unwrap();
        let lab = Lab::new(root.path(), None, Duration::from_secs(20)).unwrap();
        let system = toy::system("tidy", TIDY);
        let mut worktrees = Worktrees::new(&Toy, &lab, &system).unwrap();
        let started = Instant::now();
        worktrees.perform(&Step::Abandoned { edit: 1, then: 2 }).unwrap();
        assert!(started.elapsed() < Duration::from_secs(10), "it waited for us, and we for it");
    }

    #[test]
    fn worktrees_are_where_the_layout_says_and_stay_worktrees_when_they_move() {
        for (layout, expected) in [
            (Layout::Plain, ["one", "two", "two-renamed", "one", "one-renamed", "two-renamed"]),
            (Layout::Linked, ["one", "two", "two-renamed", "one", "one-renamed", "two-renamed"]),
            (
                Layout::Nested,
                [
                    "one",
                    "one/.claude/worktrees/two",
                    "one/.claude/worktrees/two-renamed",
                    "one",
                    "one-renamed",
                    "one-renamed/.claude/worktrees/two-renamed",
                ],
            ),
            (
                Layout::Far,
                [
                    "one",
                    "far away/from the other/two",
                    "far away/from the other/two-renamed",
                    "one",
                    "one-renamed",
                    "far away/from the other/two-renamed",
                ],
            ),
        ] {
            let root = tempfile::tempdir().unwrap();
            let lab = Lab::new(root.path(), None, Duration::from_secs(20)).unwrap().with_layout(layout).unwrap();
            let system = toy::stock();
            let mut worktrees = Worktrees::new(&Toy, &lab, &system).unwrap();
            let mut places = vec![place(&worktrees, 0)];
            for (step, number) in [
                (Step::Switch, 0),
                (Step::Move, 0),
                (Step::Switch, 0),
                (Step::Move, 0),
                (Step::Switch, 0),
                (Step::Edit(7), 7),
            ] {
                worktrees.perform(&step).unwrap();
                places.push(place(&worktrees, number));
            }
            places.dedup();
            assert_eq!(places, expected.map(|it| format!("{{lab}}/{it}")), "{}", layout.name());
        }
    }
}
