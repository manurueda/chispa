//! What Cargo found out about a question, and all that it depends on.
//!
//! Before Cargo knows what there is to do it reads every manifest, chooses packages and looks at everything that was
//! built. This is what it knew in the end, so it is right while what it looked at is the same. There is one plan for
//! each question. What many questions share is next to what was built: how each [`Part`] is, in its [`Unit`], and how
//! it is made, in its [`Recipe`].

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use super::above::above_ours;
use super::apart::{Apart, Seen};
use super::build::Start;
use super::by_cargo::{Did, Words};
use super::files::{Files, Stamp, Still};
use super::launch::{Launch, Variables};
use super::names::{self, is_called};
use super::part::{self, Part};
use super::reason::Reason;
use super::recipe::Recipe;
use super::unit::{Found, Moment, Unit, Units};
use super::watch::{Ran, Watch};
use super::{lock, many, notes};
use crate::cargo::{self, Artifact, Script};

/// How the title of a program starts if Cargo says all that it is told, and not only where it is.
const WHOLE: &str = "     Running `";

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Plan {
    /// The directories where Cargo builds.
    pub places: BTreeSet<PathBuf>,
    /// The files that say what there is to build, and how. Once somebody has [checked](Self::check) it, as they are
    /// now.
    pub settings: Still,
    /// The [names](names::names) that Cargo goes by, as one hash.
    names: String,
    /// Where it only goes [by some](names::only_modules).
    modules: BTreeSet<PathBuf>,
    watches: Vec<Watch>,
    /// What those of the parts that Cargo has downloaded saw in the variables that are not in the name of the question.
    seen: Seen,
    /// What Cargo left that no edit can have made again, as it was when it ended. If any of it is another one now,
    /// somebody has built it since then, and what was made with the old one may still be here.
    left: Still,
    /// The rest, each one after those that it is made with.
    pub parts: Vec<Part>,
    starts: Vec<Written>,
    pub words: Words,
    /// What rustc had told [only Cargo](Units::aside) when Cargo thought of those words.
    pub aside: String,
}

/// A test program that can start, without what is in the variables of the person, and without the words that the tests
/// are told, which are others each time.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Written {
    launch: String,
    /// Where those words go.
    told_at: usize,
    name: String,
    title: String,
    rerun: String,
}

impl Plan {
    /// The one in a file. If there is none, why.
    pub fn read(file: &Path) -> Result<Self, Reason> {
        notes::read::<Result<Self, Reason>>(file).unwrap_or(Err(Reason::New))
    }

    /// Writes one down, or why there cannot be any.
    pub fn write(file: &Path, plan: &Result<Self, Reason>) -> io::Result<()> {
        notes::write_among(file, plan)
    }

    /// What Cargo did for a question, given how everything was before. What says how to build has to be [settled].
    pub fn learn(did: &Did, starts: Vec<Written>, then: &Moment) -> Result<Self, Reason> {
        let files = then.files;
        if let Some(link) = files.links().find(|it| leads_away(it, files)) {
            return Err(Reason::Outside(link.into()));
        }
        // Cargo has chosen something else, and what it builds the next time can be somewhere else.
        if let Some(lock) = inner_settings(files).map(|it| it.0).find(|it| is_lock(it) && !files.is_still(it)) {
            return Err(Reason::Setting(lock.into()));
        }
        let all: Still = did.artifacts.iter().map(|it| &it.1).chain(did.scripts.iter().map(|it| &it.1)).collect();
        let above = above_ours(did, files)?;
        let is_part = |it: &Artifact| is_part(it, &above);
        let parts = parts(did, &all, files, is_part)?;
        let mut units = Units::default();
        for (at, part) in parts.iter().enumerate() {
            let with = units.with(part).ok_or_else(|| Reason::Unread(part.name()))?;
            units.add(at, Unit::learn(part, &all, with, then)?);
        }
        let watches = did.scripts.iter().map(|it| watch(did, it, then)).collect::<Result<Vec<_>, _>>()?;
        let mut words = did.words.clone();
        words.forget(units.iter().flat_map(|it| &it.1.said));
        // If nobody knows what one of the parts is made with, it can be with any of the others.
        let is_known = parts.iter().all(|it| it.below.is_some());
        let others = did.artifacts.iter().filter(|it| !is_known || !is_part(&it.0));
        let modules = names::only_modules(files);
        Ok(Self {
            places: lock::places(all.iter().map(|it| it.0)),
            settings: settings(files),
            names: names::names(files, &modules),
            modules,
            watches: watches.into_iter().flatten().collect(),
            seen: then.apart.seen(&variables_of_others(did)?),
            left: others.map(|it| &it.1).chain(did.scripts.iter().map(|it| &it.1)).collect(),
            aside: units.aside(),
            parts,
            starts,
            words,
        })
    }

    /// Whether Cargo would look for the same as then. If not, why.
    pub fn check(&self, files: &Files, apart: &Apart) -> Result<(), Reason> {
        if let Some(setting) = settings(files).difference(&self.settings) {
            return Err(Reason::Setting(setting.into()));
        }
        if names::names(files, &self.modules) != self.names {
            return Err(Reason::Names);
        }
        if let Some(variable) = apart.changed(&self.seen) {
            return Err(Reason::Variable(variable.into()));
        }
        self.watches.iter().find_map(|it| it.changed(files, apart)).map_or(Ok(()), Err)
    }

    /// Has Cargo make again what was made with something else than what there is now, if it would not see that.
    pub fn forget(&self, files: &Files) {
        self.watches.iter().for_each(|it| it.forget(files));
        self.forget_links(files);
    }

    /// Of a link that is gone, or that leads somewhere else now, Cargo only knows what was behind it. So it does not
    /// see that a file has taken its place.
    fn forget_links(&self, files: &Files) {
        let now = settings(files);
        let mut links = self.settings.iter().filter(|it| !is_setting(it.0));
        if links.any(|(link, then)| now.get(link) != then) {
            let is_old = |it: &&Part| Unit::read(&it.home).is_some_and(|it| !it.has_its_sources(files));
            self.parts.iter().filter(is_old).for_each(|it| _ = it.forget());
        }
    }

    /// What came out the last time that each part was made, if anybody ended it. It is an error if somebody has built
    /// something since then without telling us.
    pub fn before(&self, now: &Moment) -> Result<Vec<Option<Found>>, Reason> {
        let found = many::each(self.parts.iter(), |it| Found::read(&it.home, now));
        match self.left.touched().or_else(|| found.iter().flatten().find_map(|it| it.touched.clone())) {
            Some(touched) => Err(Reason::Output(touched)),
            None => Ok(found),
        }
    }

    /// The programs that tests may run.
    pub fn programs(&self) -> Vec<PathBuf> {
        let programs = self.parts.iter().map(|it| it.built(false)).filter(|it| it.is_program);
        programs.flat_map(|it| it.files).cloned().collect()
    }

    /// The test programs, told these [words](super::asked::words), with `ours` as they are now.
    pub fn starts(&self, ours: &Variables, words: &[&OsStr]) -> Option<Vec<Start>> {
        many::each(self.starts.iter(), |it| it.read(ours.clone(), words)).into_iter().collect()
    }
}

impl Written {
    /// Nothing if it cannot be written, or was not told these words, or has them in its title too, where people would
    /// read those of another day.
    pub fn new(start: &Start, ours: &Variables, words: &[&OsStr]) -> Option<Self> {
        if !words.is_empty() && start.title.starts_with(WHOLE) {
            return None;
        }
        let [name, title, rerun] = [&start.name, &start.title, &start.rerun].map(String::clone);
        let (launch, told_at) = start.launch.without(words)?;
        Some(Self { launch: launch.written(ours)?, told_at, name, title, rerun })
    }

    fn read(&self, ours: Variables, words: &[&OsStr]) -> Option<Start> {
        let launch = Launch::from_written(&self.launch, ours)?.with(words, self.told_at)?;
        let [name, title, rerun] = [&self.name, &self.title, &self.rerun].map(String::clone);
        // Whoever does without Cargo has one that tells a test about all of them.
        Some(Start { launch, name, title, rerun, untold: Vec::new() })
    }
}

/// Whether an edit can have this made again: it is of the person, or [made with something](above_ours) that is.
fn is_part(artifact: &Artifact, above: &HashSet<String>) -> bool {
    cargo::is_local(&artifact.package_id) || above.contains(&part::label(&artifact.package_id))
}

/// What an edit can have made again, each thing after those that it is made with. `all` is what Cargo has left.
fn parts(did: &Did, all: &Still, files: &Files, is_part: impl Fn(&Artifact) -> bool) -> Result<Vec<Part>, Reason> {
    let mut parts = Vec::new();
    for (artifact, left) in &did.artifacts {
        let is_here = files.get(&artifact.manifest_path).is_some();
        if !is_here && !cargo::is_downloaded(&artifact.manifest_path) {
            return Err(Reason::Outside(artifact.manifest_path.clone()));
        }
        if is_part(artifact) {
            parts.push(Part::find(artifact, left).ok_or_else(|| Reason::Unread(part::name(artifact)))?);
        }
    }
    let mut names = HashSet::new();
    if let Some(twice) = parts.iter().flat_map(Part::names).find(|it| !names.insert(*it)) {
        // Each one takes the place of the other, and only Cargo knows in which order.
        return Err(Reason::Output(twice.into()));
    }
    let homes = parts.iter().map(|it| it.home.join("out"));
    let folders: HashSet<_> = homes.chain(all.iter().filter_map(|it| Some(it.0.parent()?.to_owned()))).collect();
    let below = |it: &Part| {
        // Cargo has told us about all that it needed. If there is more, we do not understand how it is made.
        let below = Recipe::check(&it.home)?.folders?;
        below.iter().all(|it| folders.contains(it)).then_some(below)
    };
    let below: Vec<_> = parts.iter().map(below).collect();
    Ok(part::in_order(parts.into_iter().zip(below).collect()))
}

/// The variables that the sources ask for that Cargo has downloaded.
fn variables_of_others(did: &Did) -> Result<Vec<String>, Reason> {
    let others = did.artifacts.iter().filter(|it| !cargo::is_local(&it.0.package_id));
    let variables = |(artifact, left): &(Artifact, Still)| {
        part::variables(artifact, left).ok_or_else(|| Reason::Unread(part::name(artifact)))
    };
    Ok(others.map(variables).collect::<Result<Vec<_>, _>>()?.concat())
}

/// What a build script looks at, if anything of that can change.
fn watch(did: &Did, (script, left): &(Script, Still), then: &Moment) -> Result<Option<Watch>, Reason> {
    let who = part::package(&script.package_id);
    let restless = || Reason::Restless(who.into());
    let (file, at) = left.iter().next().and_then(|(path, at)| Some((path, at?))).ok_or_else(restless)?;
    let said = fs::read(file).map_err(|_| restless())?;
    let manifest = did.artifacts.iter().find(|it| it.0.package_id == script.package_id).map(|it| &it.0.manifest_path);
    let package = manifest.and_then(|it| it.parent()).ok_or_else(restless)?;
    let is_ours = cargo::is_local(&script.package_id);
    let local = did.artifacts.iter().map(|it| &it.0).filter(|it| cargo::is_local(&it.package_id));
    let others =
        local.filter_map(|it| it.manifest_path.parent()).filter(|it| it.starts_with(package) && *it != package);
    let inside = others.map(Path::to_owned).collect();
    let said = &String::from_utf8_lossy(&said);
    Watch::new(&Ran { who, package, inside, is_ours, said, file, at }, then.files, then.apart)
}

/// All that says what there is to build, or how, and where each link leads.
pub(super) fn settings(files: &Files) -> Still {
    let inside = inner_settings(files).map(|(path, stamp)| (path, Some(stamp)));
    inside.chain(files.above().iter()).map(|(path, stamp)| (path.to_owned(), stamp)).collect()
}

/// The same, if nobody has changed them in the meantime. Then Cargo may have read one before that, or after. Cargo
/// itself changes the lock files.
pub(super) fn settled(files: &Files) -> Result<Still, Reason> {
    match inner_settings(files).map(|it| it.0).find(|it| !is_lock(it) && !files.is_still(it)) {
        Some(changed) => Err(Reason::Setting(changed.into())),
        None => Ok(settings(files)),
    }
}

fn is_lock(path: &Path) -> bool {
    path.ends_with("Cargo.lock")
}

fn inner_settings(files: &Files) -> impl Iterator<Item = (&Path, Stamp)> {
    files.iter().filter(|(path, _)| is_setting(path) || files.is_link(path))
}

/// Whether this is a manifest, a lock file, or something that configures Cargo or chooses a toolchain.
fn is_setting(path: &Path) -> bool {
    path.extension().is_some_and(|it| it.eq_ignore_ascii_case("toml"))
        || is_called(path, &["Cargo.lock", "rust-toolchain", ".cargo-checksum.json"])
        || is_called(path, &["config"]) && path.parent().is_some_and(|it| is_called(it, &[".cargo"]))
}

/// Whether a link leads out of what we see, to a setting or to where Cargo looks for programs.
fn leads_away(link: &Path, files: &Files) -> bool {
    let is_place = |it: &Path| is_called(it, &["benches", "bin", "examples", "src", "tests"]);
    let Ok(there) = link.canonicalize() else { return is_setting(link) };
    is_setting(link) && !(is_setting(&there) && files.get(&there).is_some())
        || there.is_dir() && link.ancestors().take(2).any(is_place) && !files.directories().contains(&there)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use chispa_vandal::read_damaged;

    use super::super::apart::testing::apart;
    use super::super::dep_info::testing::written;
    use super::super::part::testing::{Place, above};
    use super::*;

    struct Worktree(tempfile::TempDir);

    impl Worktree {
        fn new() -> Self {
            let it = Self(tempfile::tempdir().unwrap());
            for path in ["Cargo.toml", "Cargo.lock", "leaf/Cargo.toml", "leaf/src/lib.rs", "leaf/data/in.txt", "notes"]
            {
                it.write(path, path);
            }
            it
        }

        fn path(&self, path: &str) -> PathBuf {
            self.0.path().canonicalize().unwrap().join(path)
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.path(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn files(&self) -> Files {
            Files::read(&self.path(""))
        }

        /// What Cargo has found out about a question for which there is nothing to build.
        fn plan(&self) -> Result<Plan, Reason> {
            self.plan_since(&self.files())
        }

        /// The same, if Cargo began when the worktree was like this.
        fn plan_since(&self, files: &Files) -> Result<Plan, Reason> {
            Plan::learn(&Did::default(), Vec::new(), &Moment { world: String::new(), apart: &apart(&[]), files })
        }

        /// What it means for whoever has a plan that somebody does this.
        fn after(&self, edit: impl FnOnce(&Self)) -> Result<(), Reason> {
            let plan = self.plan().unwrap();
            assert_eq!(plan.check(&self.files(), &apart(&[])), Ok(()));
            edit(self);
            plan.check(&self.files(), &apart(&[]))
        }
    }

    #[test]
    fn what_says_how_to_build_counts_wherever_it_is() {
        for path in [
            "Cargo.toml",
            "Cargo.lock",
            "leaf/Cargo.toml",
            "leaf/new/Cargo.toml",
            "rust-toolchain",
            "leaf/rust-toolchain.toml",
            ".cargo/config",
            "leaf/.cargo/config.toml",
            "leaf/clippy.toml",
            "leaf/.cargo-checksum.json",
            "leaf/new/CARGO.TOML",
            "leaf/cargo.lock",
            "leaf/.Cargo/Config",
        ] {
            let it = Worktree::new();
            let reason = it.after(|it| it.write(path, "something longer than any path"));
            assert_eq!(reason, Err(Reason::Setting(it.path(path))), "{path}");
        }
        let it = Worktree::new();
        assert_eq!(
            it.after(|it| fs::remove_file(it.path("Cargo.lock")).unwrap()),
            Err(Reason::Setting(it.path("Cargo.lock")))
        );
    }

    #[test]
    fn what_changes_while_cargo_builds_is_not_learned() {
        let it = Worktree::new();
        let files = it.files();
        it.write("Cargo.lock", "what Cargo has just chosen");
        assert!(settled(&files).is_ok(), "it was Cargo, so it knows");
        assert_eq!(it.plan_since(&files).unwrap_err(), Reason::Setting(it.path("Cargo.lock")));
        it.write("leaf/Cargo.toml", "[lib]\ntest = false\n");
        // Whoever puts back the one from before would find what comes from another one.
        assert_eq!(settled(&files), Err(Reason::Setting(it.path("leaf/Cargo.toml"))));
    }

    #[test]
    fn what_changes_which_programs_there_are_counts() {
        for path in ["leaf/tests/new.rs", "leaf/README.md", "leaf/readme", "leaf/data/new/file", "empty/file"] {
            let it = Worktree::new();
            assert_eq!(it.after(|it| it.write(path, "")), Err(Reason::Names), "{path}");
        }
        let it = Worktree::new();
        assert_eq!(it.after(|it| fs::remove_file(it.path("leaf/src/lib.rs")).unwrap()), Err(Reason::Names));
        // Whoever compiles or watches this says so somewhere else.
        for path in ["leaf/src/lib.rs", "leaf/data/in.txt", "leaf/data/new.txt", "notes"] {
            assert_eq!(Worktree::new().after(|it| it.write(path, "something longer than any path")), Ok(()), "{path}");
        }
    }

    #[test]
    fn what_emacs_leaves_next_to_a_file_that_nobody_has_saved_does_not_count() {
        let after = |link: &str| Worktree::new().after(|it| symlink(link, it.path("leaf/src/.#lib.rs")).unwrap());
        assert_eq!(after("somebody@somewhere.1234:1766650000"), Ok(()));
        assert!(after("lib.rs").is_err(), "whoever has one that leads somewhere means it");
    }

    #[test]
    fn what_cargo_has_downloaded_can_look_at_the_terminal_too() {
        let place = Place::new();
        place.library("debug/build/leaf/1");
        place.write("leaf/Cargo.toml", "");
        place.write("leaf/Cargo.lock", "[[package]]\nname = \"leaf\"\nversion = \"0.1.0\"\n");
        let (list, files) = ("debug/build/leaf/1/out/leaf-1.d", Files::read(&place.path("leaf")));
        let mut artifact = place.artifact("lib", "leaf", false, &["debug/build/leaf/1/out/libleaf-1.rlib"]);
        artifact.package_id = "registry+https://x/index#leaf@0.1.0".into();
        let left = Still::built(artifact.filenames.clone());
        let did = Did { artifacts: vec![(artifact, left)], ..Did::default() };
        let learn = || {
            let apart = apart(&[("level", "1"), ("CC", "cc")]);
            Plan::learn(&did, Vec::new(), &Moment { world: String::new(), apart: &apart, files: &files })
        };
        let variables = "\n# env-dep:level=1\n# env-dep:CC=cc\n";
        place.write(list, &(written("debug/build/leaf/1/out", &["src/lib.rs"]) + variables));
        let plan = learn().unwrap();
        let check = |level: &str| plan.check(&files, &apart(&[("level", level), ("term", level)]));
        assert_eq!((check("1"), check("2")), (Ok(()), Err(Reason::Variable("level".into()))));
        fs::remove_file(place.path(list)).unwrap();
        assert_eq!(learn().unwrap_err(), Reason::Unread("`leaf` (lib)".into()));
    }

    /// What there is to learn if Cargo has built only these in a place.
    fn learned(place: &Place, artifacts: Vec<Artifact>) -> Result<Plan, Reason> {
        place.write("leaf/Cargo.toml", "");
        let artifacts = artifacts.into_iter().map(|it| {
            let left = Still::built(it.filenames.clone());
            (it, left)
        });
        let (did, files) = (Did { artifacts: artifacts.collect(), ..Did::default() }, Files::read(&place.path("leaf")));
        Plan::learn(&did, Vec::new(), &Moment { world: String::new(), apart: &apart(&[]), files: &files })
    }

    #[test]
    fn what_cargo_has_not_told_us_about_is_not_forgotten() {
        let place = Place::new();
        let homes = ["debug/build/leaf/1", "debug/build/leaf/2"];
        homes.iter().for_each(|it| _ = place.library(it));
        let artifacts = || homes.map(|it| place.artifact("lib", "leaf", false, &[&format!("{it}/out/libleaf-1.rlib")]));
        let below = |folder: &str| {
            let [out, folder] = [homes[1], folder].map(|it| place.path(it).join("out").display().to_string());
            let args = ["--out-dir", &out, "-L", &format!("dependency={folder}")].map(Into::into).into();
            let mut launch = Launch { program: "rustc".into(), args, dir: "/".into(), variables: Variables::new() };
            Recipe::date(&mut launch);
            Recipe::write(&launch, "", &Variables::new());
            let plan = learned(&place, artifacts().into()).unwrap();
            plan.parts.into_iter().find(|it| it.home == place.path(homes[1])).unwrap().below
        };
        assert!(below(homes[0]).is_some_and(|it| it.len() == 1));
        assert_eq!(below("debug/build/other/1"), None);
    }

    #[test]
    fn of_two_with_the_same_name_only_cargo_knows_which_one_stays() {
        let place = Place::new();
        let one = |number: usize| {
            place.program(&format!("debug/build/leaf/{number}"), "bin", "my_app", "debug/my-app");
            place.artifact("bin", "my-app", false, &["debug/my-app"])
        };
        assert!(matches!(learned(&place, vec![one(1), one(2)]), Err(Reason::Output(_))));
    }

    #[test]
    fn tests_may_run_the_programs_and_the_examples() {
        let place = Place::new();
        let library = above(&[], place.library("debug/build/leaf/1"));
        let copies = [("bin", "debug/my-app"), ("example", "debug/examples/my-app")];
        let program = |(kind, copy)| place.program(&format!("debug/build/leaf/{kind}"), kind, "my_app", copy);
        let programs = copies.map(program);
        let plan = Plan { parts: [library].into_iter().chain(programs).collect(), ..Worktree::new().plan().unwrap() };
        assert_eq!(plan.programs(), [place.path("debug/my-app"), place.path("debug/examples/my-app")]);
    }

    #[test]
    fn a_link_is_good_while_it_leads_to_what_we_see() {
        let elsewhere = Worktree::new();
        let link = |to: &Path, at: &str| {
            let it = Worktree::new();
            fs::create_dir_all(it.path(at).parent().unwrap()).unwrap();
            symlink(to, it.path(at)).unwrap();
            (it.plan().map(drop), it.path(at))
        };
        for (to, at) in [
            (elsewhere.path("leaf/Cargo.toml"), "other/Cargo.toml"),
            (elsewhere.path("nothing"), "rust-toolchain"),
            ("../../notes".into(), "leaf/.cargo/config.toml"),
            (elsewhere.path("leaf/src"), "leaf/tests"),
            (elsewhere.path("leaf/src"), "leaf/src/bin"),
            (elsewhere.path("leaf/src"), "leaf/tests/deep"),
            (elsewhere.path("leaf/src"), "leaf/Tests"),
        ] {
            let (plan, at) = link(&to, at);
            assert_eq!(plan, Err(Reason::Outside(at)), "{to:?}");
        }
        for (to, at) in [
            ("../leaf/Cargo.toml".into(), "other/Cargo.toml"),
            ("src".into(), "leaf/tests"),
            // Whoever compiles or watches this says so somewhere else.
            (elsewhere.path("leaf/src/lib.rs"), "leaf/src/other.rs"),
            (elsewhere.path("leaf/data"), "leaf/more"),
            (elsewhere.path("nothing"), "leaf/data/nothing"),
        ] {
            assert_eq!(link(&to, at).0, Ok(()), "{to:?}");
        }
        let it = Worktree::new();
        symlink("../notes", it.path("leaf/link")).unwrap();
        let moves = |it: &Worktree| {
            fs::remove_file(it.path("leaf/link")).unwrap();
            symlink("../Cargo.lock", it.path("leaf/link")).unwrap();
        };
        assert_eq!(it.after(moves), Err(Reason::Setting(it.path("leaf/link"))), "it leads to something else now");
    }

    #[test]
    fn the_plans_that_nobody_uses_go_away() {
        let it = Worktree::new();
        it.write("target/plans/of somebody else", "");
        let place = |number: usize| it.path("target/plans").join(format!("{number:016x}"));
        assert_eq!(Plan::read(&place(0)).unwrap_err(), Reason::New);
        for number in 0..notes::MOST + 3 {
            Plan::write(&place(number), &it.plan()).unwrap();
        }
        assert_eq!(fs::read_dir(it.path("target/plans")).unwrap().count(), notes::MOST + 1);
        assert!(it.path("target/plans/of somebody else").exists());
        assert!(Plan::read(&place(notes::MOST + 2)).is_ok());
        // That there cannot be one is worth knowing too.
        Plan::write(&place(100), &Err(Reason::Restless("leaf".into()))).unwrap();
        assert_eq!(Plan::read(&place(100)).unwrap_err(), Reason::Restless("leaf".into()));
    }

    /// Cargo has ended, and somebody runs `cargo clean` while the tests are running.
    #[test]
    fn a_plan_does_not_bring_back_what_somebody_has_deleted() {
        let it = Worktree::new();
        let (target, place) = (it.path("target"), it.path("target/plans").join("0".repeat(16)));
        assert!(Plan::write(&place, &it.plan()).is_err() && !target.exists());
        fs::create_dir(&target).unwrap();
        Plan::write(&place, &it.plan()).unwrap();
        assert!(Plan::read(&place).is_ok());
    }

    #[test]
    fn nobody_reads_the_words_of_another_day_in_a_title() {
        let is_kept = |title: &str, words: &[&str]| {
            let args = words.iter().map(Into::into).collect();
            let launch = Launch { program: "/t/leaf-1".into(), args, dir: "/".into(), variables: Variables::new() };
            let [name, title, rerun] = ["leaf", title, "-p leaf --lib"].map(Into::into);
            let start = Start { launch, name, title, rerun, untold: Vec::new() };
            Written::new(&start, &Variables::new(), &words.iter().map(OsStr::new).collect::<Vec<_>>()).is_some()
        };
        assert!(is_kept("     Running unittests src/adds.rs (t/leaf-1)", &["adds"]));
        // As with `CARGO_TERM_VERBOSE`.
        assert!(!is_kept("     Running `/t/leaf-1 adds`", &["adds"]) && is_kept("     Running `/t/leaf-1`", &[]));
    }

    #[test]
    fn a_damaged_plan_is_not_there_or_is_looked_at_as_any_other() {
        let (it, place) = (Worktree::new(), Place::new());
        let launch = Launch {
            program: "/bin/one".into(),
            args: vec!["a".into()],
            dir: "/work".into(),
            variables: Variables::new(),
        };
        let [name, title, rerun] = ["leaf", "Running leaf", "-p leaf --lib"].map(Into::into);
        let start = Start { launch, name, title, rerun, untold: Vec::new() };
        let part = above(&[0], place.library("debug/build/leaf/1"));
        let plan = Plan {
            places: [place.path("debug")].into(),
            left: part.outputs(),
            starts: Written::new(&start, &Variables::new(), &[OsStr::new("a")]).into_iter().collect(),
            parts: vec![part],
            ..it.plan().unwrap()
        };
        let files = it.files();
        let look = move |text: &[u8]| {
            let Ok(Ok(plan)) = serde_json::from_slice::<Result<Plan, Reason>>(text) else { return false };
            let now = Moment { world: String::new(), apart: &apart(&[]), files: &files };
            let is_good = plan.check(&files, now.apart).is_ok() && plan.before(&now).is_ok();
            let units = Units::default();
            plan.parts.iter().for_each(|it| _ = (units.with(it), it.name(), it.face()));
            is_good && plan.starts(&Variables::new(), &[OsStr::new("b")]).is_some_and(|it| !it.is_empty())
        };
        let text = serde_json::to_vec(&Ok::<_, Reason>(plan)).unwrap();
        assert!(look(&text));
        read_damaged(&[text], move |text| _ = (look(text), &it, &place));
    }
}
