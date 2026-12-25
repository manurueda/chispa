//! What came out the last time that a [`Part`] was made, and what it was made of.
//!
//! It is written in the home of the part, so every question that needs the part finds it there.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use blake3::Hasher;
use serde::{Deserialize, Serialize};

use super::apart::{Apart, Seen};
use super::files::{Files, Stamp, Still, full_stamp, time};
use super::notes;
use super::part::Part;
use super::reason::Reason;
use crate::cargo::is_for_cargo;

/// Our file in the home of a part. The number is that of its format.
const FILE: &str = "unit-3.chispa";

/// How many worlds are remembered. A person has a few: with a variable and without it, before and after a manifest.
const WORLDS: usize = 4;

/// All that there was around when somebody asked.
pub(super) struct Moment<'a> {
    /// A name for the tools, the variables that matter to them and the settings.
    pub world: String,
    /// The variables that are not in that name.
    pub apart: &'a Apart,
    /// How the worktree was before anybody read a source.
    pub files: &'a Files,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Unit {
    /// Where this is right. Cargo builds in the same place whatever a variable says, and many of them do not matter,
    /// but only Cargo knows for which part one does. The last ones are the newest.
    worlds: Vec<String>,
    /// What rustc read of what people edit here, as it was before that. One that changed later has no stamp, because
    /// nobody knows which of the two it read.
    sources: Still,
    /// What some of them read in the variables that are not in the name of a world.
    seen: Seen,
    /// A name for the other parts that it was made with.
    with: String,
    /// What rustc left.
    outputs: Still,
    /// A name for what others see of it.
    face: String,
    /// What rustc said, which Cargo repeats every time.
    pub said: Vec<String>,
}

impl Unit {
    /// The one that is in a home. There is none from the moment that somebody begins to make the part until they end.
    pub fn read(home: &Path) -> Option<Self> {
        notes::read(&home.join(FILE))
    }

    /// Remembers what Cargo has made, or has found as it has to be. `left` is what there was when it said so, `with`
    /// names the parts below, and `then` is when Cargo began.
    pub fn learn(part: &Part, left: &Still, with: String, then: &Moment) -> Result<Self, Reason> {
        let outputs = part.outputs_in(left);
        let is_known =
            |it: &Self| part.is_fresh() && it.outputs == outputs && it.with == with && it.has_read_the_same(then);
        match Self::read(&part.home).filter(is_known) {
            Some(known) if known.worlds.contains(&then.world) => Ok(known),
            Some(mut known) => {
                known.worlds.push(then.world.clone());
                known.worlds.drain(..known.worlds.len().saturating_sub(WORLDS));
                known.write(part);
                Ok(known)
            }
            None => Self::new(part, outputs, part.said(), with, then),
        }
    }

    /// Remembers what somebody has just made, and what rustc `said`.
    pub fn made(part: &Part, said: Vec<String>, with: String, then: &Moment) -> Result<Self, Reason> {
        Self::new(part, part.outputs(), said, with, then)
    }

    /// Leaves nothing, because somebody is going to make the part. It is an error if that cannot be done.
    pub fn forget(part: &Part) -> io::Result<()> {
        let file = part.home.join(FILE);
        if file.exists() { fs::remove_file(file) } else { Ok(()) }
    }

    fn new(part: &Part, outputs: Still, said: Vec<String>, with: String, then: &Moment) -> Result<Self, Reason> {
        let unread = || Reason::Unread(part.name());
        let (base, read) = part.read().ok_or_else(unread)?;
        let seen = then.apart.seen(&read.variables);
        let started = part.started();
        let before = |it: &Path| now(it, then.files).filter(|it| started.is_some_and(|started| time(*it) < started));
        // Cargo never looks at the others again, so an edit in one does nothing until something else has it made.
        let sources =
            read.sources.into_iter().filter(|_| part.is_local()).flat_map(|it| paths(base.join(it), then.files));
        let sources = sources.map(|it| (it.clone(), before(&it))).collect();
        let face = part.face().map_err(|_| unread())?;
        let it = Self { worlds: vec![then.world.clone()], sources, seen, with, face, outputs, said };
        // Somebody else can be making it by now, and then this is about something that is gone.
        if let Some(touched) = it.touched() {
            return Err(Reason::Output(touched));
        }
        it.write(part);
        Ok(it)
    }

    fn write(&self, part: &Part) {
        // If that is not possible, nobody will find it.
        _ = notes::write(&part.home.join(FILE), self);
    }

    /// Whether the part would come out like this if somebody made it now, `with` these others.
    pub fn is_good(&self, with: &str, now: &Moment) -> bool {
        self.with == with && self.worlds.contains(&now.world) && self.has_read_the_same(now)
    }

    fn has_read_the_same(&self, today: &Moment) -> bool {
        today.apart.changed(&self.seen).is_none() && self.has_its_sources(today.files)
    }

    /// Whether rustc would read the same now, by the names that it used.
    pub fn has_its_sources(&self, files: &Files) -> bool {
        let is_same = |(path, then): (&Path, Option<Stamp>)| then.is_some() && now(path, files) == then;
        self.sources.iter().all(is_same)
    }

    /// The first of its files that is not as rustc left it.
    pub fn touched(&self) -> Option<PathBuf> {
        self.outputs.touched()
    }

    /// Whether this is what others see of it.
    pub fn shows(&self, face: &str) -> bool {
        self.face == face
    }
}

/// One of the last time, and what there is to know of it before anybody looks at the others that it is made with.
/// Nearly all the time goes in this, and each one can be looked at apart.
pub(super) struct Found {
    pub unit: Unit,
    /// Whether it would come out like that now, if those others are the same.
    is_same: bool,
    /// The first of its files that is not as rustc left it.
    pub touched: Option<PathBuf>,
}

impl Found {
    pub fn read(home: &Path, now: &Moment) -> Option<Self> {
        let unit = Unit::read(home)?;
        let is_same = unit.is_good(&unit.with, now);
        Some(Self { is_same, touched: unit.touched(), unit })
    }

    /// Whether the part would come out like that if somebody made it now, `with` these others.
    pub fn is_good(&self, with: &str) -> bool {
        self.is_same && self.unit.with == with
    }
}

/// What there is of the parts of a plan, by their place in it.
#[derive(Default)]
pub(super) struct Units {
    /// What others see of each one. It can be there before the rest.
    faces: BTreeMap<usize, String>,
    whole: BTreeMap<usize, Unit>,
}

impl Units {
    /// Others can already see this one, while the compiler goes on with its code.
    pub fn show(&mut self, at: usize, face: String) {
        self.faces.insert(at, face);
    }

    pub fn add(&mut self, at: usize, unit: Unit) {
        self.show(at, unit.face.clone());
        self.whole.insert(at, unit);
    }

    /// A name for all that a part is made with, as that is now. Nothing if some of it is not there yet.
    ///
    /// Whoever compiles a library only sees what the others show. If it is linked, their code is inside too.
    pub fn with(&self, part: &Part) -> Option<String> {
        let mut key = Hasher::new();
        for at in part.below.iter().flatten() {
            if part.is_linked() {
                self.whole.get(at)?.outputs.add_to(&mut key);
            } else {
                key.update(self.faces.get(at)?.as_bytes());
            }
        }
        Some(key.finalize().to_string())
    }

    /// Those that are whole, in order, each one with its place.
    pub fn iter(&self) -> impl Iterator<Item = (usize, &Unit)> {
        self.whole.iter().map(|(at, unit)| (*at, unit))
    }

    /// A name for what rustc has said about all of them only to Cargo, which goes by it to say something to people.
    pub fn aside(&self) -> String {
        let mut key = Hasher::new();
        for (at, unit) in self.iter() {
            key.update(&(at as u64).to_le_bytes());
            unit.said.iter().filter(|it| is_for_cargo(it)).for_each(|it| _ = key.update(it.as_bytes()).update(b"\n"));
        }
        key.finalize().to_string()
    }
}

/// How a source is. Some are not in the worktree, or are what a build script has written.
fn now(path: &Path, files: &Files) -> Option<Stamp> {
    files.get(path).or_else(|| full_stamp(path))
}

/// Where to look whether a source has changed: at its path, and without links on the way if `files` has that one. Some
/// links are not in the worktree, and nobody would see that they lead somewhere else.
fn paths(path: PathBuf, files: &Files) -> impl Iterator<Item = PathBuf> {
    let is_here = |it: &PathBuf| files.get(it).is_some();
    let real = if is_here(&path) { None } else { path.canonicalize().ok().filter(is_here) };
    [Some(path), real].into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::super::apart::testing::apart;
    use super::super::dep_info::testing::written;
    use super::super::part::testing::{Place, above, tick};
    use super::*;

    const HOME: &str = "debug/build/leaf/1";

    fn made(part: &Part, place: &Place) -> Result<Unit, Reason> {
        in_world("here", place, |now| Unit::made(part, Vec::new(), "with".into(), now))
    }

    fn is_good(unit: &Unit, with: &str, place: &Place) -> bool {
        in_world("here", place, |now| unit.is_good(with, now))
    }

    fn in_world<T>(world: &str, place: &Place, work: impl FnOnce(&Moment) -> T) -> T {
        work(&Moment { world: world.into(), apart: &apart(&[]), files: &Files::read(&place.path("leaf")) })
    }

    #[test]
    fn it_is_good_until_something_that_it_was_made_of_changes() {
        let place = Place::new();
        let part = place.library(HOME);
        let sources = ["leaf/src/lib.rs", "leaf/src/a.txt", "debug/generated.rs"];
        place.write(&format!("{HOME}/out/leaf-1.d"), &written(HOME, &sources));
        sources.iter().for_each(|it| _ = place.write(it, ""));
        part.clear().unwrap();
        place.library(HOME);
        place.write(&format!("{HOME}/out/leaf-1.d"), &written(HOME, &sources));
        let unit = made(&part, &place).unwrap();
        assert!(is_good(&unit, "with", &place) && !is_good(&unit, "with others", &place));
        assert_eq!(Unit::read(&part.home).as_ref(), Some(&unit));
        for source in sources {
            place.write(source, "edited");
            assert!(!is_good(&unit, "with", &place), "{source}");
        }
        fs::remove_file(place.path("debug/generated.rs")).unwrap();
        assert!(!is_good(&unit, "with", &place));

        assert_eq!(unit.touched(), None);
        let output = place.write(&format!("{HOME}/out/libleaf-1.rlib"), "something else");
        assert_eq!(unit.touched(), Some(output));
        Unit::forget(&part).unwrap();
        Unit::forget(&part).unwrap();
        assert_eq!(Unit::read(&part.home), None);
    }

    #[test]
    fn whoever_looks_before_the_others_are_known_sees_the_same() {
        let place = Place::new();
        let part = place.library(HOME);
        let unit = made(&part, &place).unwrap();
        let found = || in_world("here", &place, |now| Found::read(&part.home, now));
        let first = found().unwrap();
        assert!(first.is_good("with") && !first.is_good("with others"));
        assert_eq!((first.unit, first.touched), (unit, None));
        let output = place.write(&format!("{HOME}/out/libleaf-1.rlib"), "something else");
        assert_eq!(found().unwrap().touched, Some(output));
        place.write("leaf/src/lib.rs", "edited");
        assert!(!found().unwrap().is_good("with"));
        Unit::forget(&part).unwrap();
        assert!(found().is_none());
    }

    /// A program can give a file that it has written the date of before. This one is not in the list of the worktree.
    #[test]
    fn a_date_that_somebody_puts_back_hides_no_edit() {
        let place = Place::new();
        let part = place.library(HOME);
        let generated = place.write("debug/generated.rs", "one");
        place.write(&format!("{HOME}/out/leaf-1.d"), &written(HOME, &["leaf/src/lib.rs", "debug/generated.rs"]));
        place.start(HOME);
        let unit = made(&part, &place).unwrap();
        assert!(is_good(&unit, "with", &place));
        let date = fs::metadata(&generated).unwrap().modified().unwrap();
        tick();
        fs::write(&generated, "two").unwrap();
        fs::File::options().write(true).open(&generated).unwrap().set_modified(date).unwrap();
        assert!(!is_good(&unit, "with", &place));
    }

    #[test]
    fn a_source_that_changes_once_rustc_has_started_is_an_edit() {
        let place = Place::new();
        let part = place.library(HOME);
        // Whoever looked at the worktree before did not see this one, because a build script writes it.
        place.write(&format!("{HOME}/out/leaf-1.d"), &written(HOME, &["leaf/src/lib.rs", "debug/generated.rs"]));
        place.write("debug/generated.rs", "nobody knows whether rustc read this or the one from before");
        let unit = made(&part, &place).unwrap();
        assert!(!is_good(&unit, "with", &place));
    }

    #[test]
    fn what_cargo_finds_as_it_was_is_not_looked_at_again() {
        let place = Place::new();
        let mut artifact = place.artifact("lib", "leaf", false, &[&format!("{HOME}/out/libleaf-1.rmeta")]);
        artifact.fresh = true;
        place.library(HOME);
        place.write(&format!("{HOME}/fingerprint/output-lib-leaf"), "one\ntwo\n");
        let left = Still::built(artifact.filenames.clone());
        let part = Part::find(&artifact, &left).unwrap();
        let learn =
            |with: &str| in_world("here", &place, |now| Unit::learn(&part, &left, with.into(), now)).unwrap().said;
        assert_eq!(learn("with"), ["one", "two"]);
        place.write(&format!("{HOME}/fingerprint/output-lib-leaf"), "three\n");
        assert_eq!(learn("with"), ["one", "two"]);
        assert_eq!(learn("with others"), ["three"]);
        place.write("leaf/src/lib.rs", "edited");
        place.write(&format!("{HOME}/fingerprint/output-lib-leaf"), "four\n");
        assert_eq!(learn("with others"), ["four"]);
    }

    #[test]
    fn it_is_good_where_cargo_has_found_it_so() {
        let place = Place::new();
        let mut artifact = place.artifact("lib", "leaf", false, &[&format!("{HOME}/out/libleaf-1.rmeta")]);
        let part = place.library(HOME);
        let good = |unit: &Unit, world: &str| in_world(world, &place, |now| unit.is_good("with", now));
        let unit = made(&part, &place).unwrap();
        assert!(good(&unit, "here") && !good(&unit, "there"));

        // Cargo looks at it in other places, and there is nothing to do there either.
        artifact.fresh = true;
        let left = Still::built(artifact.filenames.clone());
        let part = Part::find(&artifact, &left).unwrap();
        let learn = |world: &str| in_world(world, &place, |now| Unit::learn(&part, &left, "with".into(), now)).unwrap();
        learn("here");
        for world in ["2", "3", "4"] {
            assert!(good(&learn(world), "here"), "{world}");
        }
        assert!(!good(&learn("5"), "here"), "nobody remembers all of them");
        let unit = Unit::read(&part.home).unwrap();
        assert!(["2", "3", "4", "5"].iter().all(|it| good(&unit, it)));

        // Somebody makes it for one of them.
        let unit = in_world("2", &place, |now| Unit::made(&part, Vec::new(), "with".into(), now)).unwrap();
        assert!(good(&unit, "2") && !good(&unit, "3"));
    }

    #[test]
    fn it_is_good_while_the_terminal_says_what_the_source_has_read() {
        let place = Place::new();
        let part = place.library(HOME);
        let read = written(HOME, &["leaf/src/lib.rs"]) + "\n# env-dep:NAME=leaf\n# env-dep:level=1\n";
        place.write(&format!("{HOME}/out/leaf-1.d"), &read);
        let files = Files::read(&place.path("leaf"));
        let with = |level: &str, work: &dyn Fn(&Moment) -> bool| {
            work(&Moment { world: "here".into(), apart: &apart(&[("level", level), ("term", level)]), files: &files })
        };
        assert!(with("1", &|now| Unit::made(&part, Vec::new(), "with".into(), now).is_ok()));
        let unit = Unit::read(&part.home).unwrap();
        assert!(with("1", &|now| unit.is_good("with", now)) && !with("2", &|now| unit.is_good("with", now)));
    }

    #[test]
    fn what_nobody_can_know_is_said() {
        let place = Place::new();
        let part = place.library(HOME);
        fs::remove_file(place.path(&format!("{HOME}/out/leaf-1.d"))).unwrap();
        assert_eq!(made(&part, &place), Err(Reason::Unread("`leaf` (lib)".into())));
    }

    #[test]
    fn who_is_compiled_only_depends_on_what_the_others_show() {
        let place = Place::new();
        let unit = || made(&place.library(HOME), &place).unwrap();
        let mut units = Units::default();
        let library = above(&[0], place.library("debug/build/leaf/2"));
        let program = above(&[0], place.program("debug/build/leaf/3", "bin", "my_app", "debug/my-app"));
        assert_eq!((units.with(&library), units.with(&program)), (None, None));

        let first = unit();
        units.show(0, first.face.clone());
        let shown = units.with(&library);
        assert!(shown.is_some() && units.with(&program).is_none(), "its code is not there yet");
        units.add(0, first);
        assert_eq!(units.with(&library), shown);
        let linked = units.with(&program);

        units.add(0, unit());
        assert_eq!(units.with(&library), shown);
        assert_ne!(units.with(&program), linked, "it is another one, although it shows the same");
        units.show(0, "something else".into());
        assert_ne!(units.with(&library), shown);
    }

    #[test]
    fn what_is_only_for_cargo_is_told_apart() {
        let place = Place::new();
        let part = place.library(HOME);
        let aside = |said: &[&str]| {
            let said = said.iter().map(|it| (*it).to_owned()).collect();
            let mut units = Units::default();
            units.add(0, in_world("here", &place, |now| Unit::made(&part, said, String::new(), now)).unwrap());
            units.aside()
        };
        let [warning, unused] =
            ["diagnostic", "unused_extern"].map(|it| format!(r#"{{"$message_type":"{it}","message":"x"}}"#));
        assert_eq!(aside(&[&warning, "note: something"]), aside(&[]));
        assert_ne!(aside(&[&warning, &unused]), aside(&[]));
    }
}
