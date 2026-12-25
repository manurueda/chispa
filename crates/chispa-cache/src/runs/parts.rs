//! What is known of some tests of a program, when others of it have to run.
//!
//! After an edit a program is another one, and most of its tests would do what they did. What a test says depends on
//! what it can reach in the program, on what it finds outside, and on what other tests leave for it in the same
//! process. All that a test can reach has a name, and whoever could leave something for another one is in its group
//! ([`groups`]). So when a program passes we keep what each group said under that name, with what the program looked
//! at. The next program only has to run the groups that nobody has seen pass.
//!
//! We only see what a whole program looks at outside, and not which test did. So if some of that changes, all those run
//! again that ran in the same process.
//!
//! None of this is for a program that looks at itself, because then the rest of it matters too. That is what happens if
//! a test panics and somebody wants to know from where.
//!
//! [`groups`]: super::groups

use std::collections::BTreeMap;
use std::time::Instant;

use chispa_reach::RULES;
use chispa_store::Digest;
use chispa_witness::Seen;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::groups::Group;
use super::{Look, Run, Runs, Scene, text};
use crate::arguments::Reason;
use crate::inputs::Inputs;
use crate::journal::Outcome;
use crate::key::Key;
use crate::stamp::Stamp;

/// What is known of a program of which not everything is known.
pub struct Parts<T> {
    /// How some of its tests would end, by their names.
    pub known: Vec<(String, T)>,
    /// The names of the others.
    pub unknown: Vec<String>,
}

/// What the tests said that ran in the same process, and what they looked at outside of it.
#[derive(Serialize, Deserialize)]
struct Together<T> {
    inputs: Inputs,
    /// How all that was.
    state: Digest,
    /// By the names of their groups, in the order of the tests.
    said: BTreeMap<Digest, Vec<T>>,
    /// How long the process ran, in milliseconds.
    took: u64,
}

impl Runs {
    /// What is known of the tests of a program that reach nothing that has changed since they passed. Nothing if all of
    /// them have to run.
    pub fn partly_known<T: DeserializeOwned>(&self, run: &Run) -> Option<Parts<T>> {
        let started = Instant::now();
        let (parts, took) = self.find_parts(run)?;
        if parts.unknown.is_empty() {
            self.note(run, Outcome::Reused, None, started.elapsed(), took);
        }
        Some(parts)
    }

    /// The same, and how long the longest of those processes ran.
    pub(super) fn find_parts<T: DeserializeOwned>(&self, run: &Run) -> Option<(Parts<T>, u64)> {
        let scene = has_parts(run).then(|| Scene::new(self, run).ok())??.of_parts();
        let records: Vec<_> = scene.cache.records::<Together<T>>(scene.key).map(|it| it.1).collect();
        // It takes a while to see what its tests reach, so not for one of which nothing is known.
        let whole = records.iter().map(|it| it.took).max()?;
        let groups = (self.groups)(run.program, whole).ok()?;
        let mut open: BTreeMap<_, _> = groups.into_iter().map(|it| (it.name, it.tests)).collect();
        let (here, mut known, mut longest) = (scene.here(), Vec::new(), 0);
        for Together { inputs, state, mut said, took } in records {
            said.retain(|name, said| open.get(name).is_some_and(|it| it.len() == said.len()));
            if said.is_empty() || inputs.state(&here) != state {
                continue;
            }
            for (name, said) in said {
                known.extend(open.remove(&name).into_iter().flatten().zip(said));
            }
            longest = took.max(longest);
        }
        let _ = here.notes.save();
        let unknown = open.into_values().flatten().collect();
        (!known.is_empty()).then_some((Parts { known, unknown }, longest))
    }

    /// Keeps how the tests of a program ended that has passed, for others in which they reach the same. If it
    /// `is_whole`, all of them ran. If not, somebody has already seen that it pays to look at what they reach.
    pub(super) fn keep_parts<T: Serialize>(
        &self,
        run: &Run,
        look: &Look,
        seen: Seen,
        tests: &[(Option<&str>, T)],
        took: u64,
        is_whole: bool,
    ) -> Result<(), Reason> {
        let scene = self.after(run, look, &seen)?;
        let own = scene.roots.name(text(run.program.as_os_str())?);
        let watched = scene.watched(seen, false)?;
        if [&watched.files, &watched.sizes, &watched.programs].iter().any(|it| it.contains(&own)) {
            return Err("it looks at itself".into());
        }
        let scene = scene.of_parts();
        let here = scene.here();
        let (inputs, state) = Inputs::take(watched, &here, look.since)?;
        let said = by_group((self.groups)(run.program, if is_whole { took } else { u64::MAX })?, tests)?;
        if !Stamp::of(run.program).is_ok_and(|it| it.is_older_than(look.since)) {
            return Err("somebody changed it while it was running".into());
        }
        let _ = here.notes.save();
        let kept = scene.cache.store.record(&scene.key, &Together { inputs, state, said, took }, &[]);
        kept.map_err(|error| format!("it cannot be stored: {error}"))
    }
}

impl Scene {
    /// The same program, for what is known of its groups.
    fn of_parts(self) -> Self {
        let mut key = Key::new("parts of a run");
        key.add("run", &self.key.to_string());
        key.add("rules", RULES);
        Self { key: key.digest(), notes: self.notes.with_extension("parts"), ..self }
    }
}

/// Whether one can tell a program to run only some of its tests, and it has no other words that say which ones.
pub(super) fn has_parts(run: &Run) -> bool {
    !run.is_documentation() && run.args.is_empty()
}

/// What each group said, if all of it ran. It is an error if there are tests that we know nothing of, because then this
/// is not the program that we think.
fn by_group<'a, T>(groups: Vec<Group>, tests: &'a [(Option<&str>, T)]) -> Result<BTreeMap<Digest, Vec<&'a T>>, Reason> {
    let mut said: BTreeMap<_, _> = tests.iter().filter_map(|(name, it)| Some(((*name)?, it))).collect();
    let mut all = BTreeMap::new();
    for Group { name, tests } in groups {
        let of_group: Vec<_> = tests.iter().filter_map(|it| said.remove(&**it)).collect();
        if of_group.len() == tests.len() {
            all.insert(name, of_group);
        }
    }
    match said.keys().next() {
        Some(other) => Err(format!("we cannot see what {other} reaches")),
        None if all.is_empty() => Err("it does not say how its tests ended".into()),
        None => Ok(all),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::thread::sleep;
    use std::time::Duration;

    use super::super::tests::{Desk, PROGRAM};
    use super::super::{SHORT, Said};
    use super::*;

    /// Reads a program that is a list of groups: `x:a+b` are two tests, and the name of what they reach is `x`.
    fn groups(program: &Path, _: u64) -> Result<Vec<Group>, Reason> {
        let text = fs::read_to_string(program).unwrap();
        let group = |it: &str| -> Result<Group, Reason> {
            let (name, tests) = it.split_once(':').ok_or("nobody can read that")?;
            Ok(Group { name: Digest::of(name.as_bytes()), tests: tests.split('+').map(Into::into).collect() })
        };
        text.split_whitespace().map(group).collect()
    }

    /// Two worktrees with the same program.
    fn desk() -> Desk {
        let mut desk = Desk::new();
        desk.runs.groups = groups;
        desk.builds("one", "x:a+b y:c z:d");
        desk.builds("two", "x:a+b y:c z:d");
        desk
    }

    impl Desk {
        fn builds(&self, worktree: &str, groups: &str) {
            self.write(worktree, PROGRAM, groups);
            // What is as new as the start of a program can have changed while it was running.
            sleep(Duration::from_millis(20));
        }

        /// Keeps how these tests ended in a program that looked at all this. Those with a `!` were ignored.
        fn ends(&self, worktree: &str, seen: Seen, tests: &str) -> Result<(), Reason> {
            let ended = |it| match str::strip_suffix(it, '!') {
                Some(name) => (Some(name), "ignored"),
                None => (Some(it), "ok"),
            };
            let tests: Vec<_> = tests.split(' ').map(ended).collect();
            self.run(worktree, &[], |run| {
                let look = Look::new(&self.runs, run).unwrap();
                self.runs.keep_parts(run, &look, seen, &tests, 1500, true)
            })
        }

        /// The tests that are known, and after a line those that have to run.
        fn parts(&self, worktree: &str) -> String {
            let parts = self.run(worktree, &[], |run| {
                let parts = self.runs.partly_known::<String>(run);
                assert!(self.runs.holds(run) || parts.as_ref().is_none_or(|it| !it.unknown.is_empty()));
                parts
            });
            let Some(Parts { mut known, mut unknown }) = parts else { return "nothing".into() };
            known.sort();
            unknown.sort();
            let known: Vec<_> = known.into_iter().map(|(name, said)| format!("{name} {said}")).collect();
            format!("{} | {}", known.join(", "), unknown.join(", "))
        }
    }

    #[test]
    fn after_an_edit_only_the_tests_that_reach_it_are_unknown() {
        let desk = desk();
        assert_eq!(desk.parts("one"), "nothing");
        desk.ends("one", desk.seen("one"), "a b c d!").unwrap();
        for worktree in ["one", "two"] {
            assert_eq!(desk.parts(worktree), "a ok, b ok, c ok, d ignored | ", "{worktree}");
        }
        desk.builds("two", "x:a+b new:c z:d other:e");
        assert_eq!(desk.parts("two"), "a ok, b ok, d ignored | c, e");
        assert!(!desk.run("two", &[], |run| desk.runs.holds(run)));
        desk.ends("two", desk.seen("two"), "c e").unwrap();
        assert_eq!(desk.parts("two"), "a ok, b ok, c ok, d ignored, e ok | ");
        desk.builds("one", "another:a+b new:c");
        assert_eq!(desk.parts("one"), "c ok | a, b", "what others have run counts, and those that share go together");
        desk.builds("one", "x:a+b+c");
        assert_eq!(desk.parts("one"), "nothing", "nobody has seen such a group");
    }

    #[test]
    fn what_they_look_at_outside_counts_for_all_that_ran_together() {
        let desk = desk();
        desk.ends("one", desk.seen("one"), "a b c d").unwrap();
        desk.write("two", "leaf/data/in.txt", "1 2 4");
        assert_eq!(desk.parts("two"), "nothing");
        sleep(Duration::from_millis(20));
        desk.ends("two", desk.seen("two"), "c").unwrap();
        assert_eq!(desk.parts("two"), "c ok | a, b, d");
        assert_eq!(desk.parts("one"), "a ok, b ok, c ok, d ok | ");
    }

    #[test]
    fn what_we_cannot_be_sure_of_is_not_kept() {
        let desk = desk();
        let refused = |change: &dyn Fn(&mut Seen), tests: &str| {
            let mut seen = desk.seen("one");
            change(&mut seen);
            let why = desk.ends("one", seen, tests).unwrap_err();
            assert_eq!(desk.parts("one"), "nothing", "{why}");
            why
        };
        let own = || desk.root("one").join(PROGRAM);
        assert!(refused(&|seen| _ = seen.files.insert(own()), "a b c d").contains("at itself"));
        assert!(refused(&|seen| _ = seen.dated.insert(own()), "a b c d").contains("at itself"));
        assert!(refused(&|seen| _ = seen.programs.insert(own()), "a b c d").contains("at itself"));
        assert!(refused(&|seen| _ = seen.written.insert(own()), "a b c d").contains("behind"));
        assert!(refused(&|_| (), "a b c d e").contains("what e reaches"), "it is not the program that we have read");
        assert!(refused(&|_| (), "a").contains("how its tests ended"), "one of a group says nothing of the others");
        desk.builds("one", "unreadable");
        assert!(refused(&|_| (), "a b c d").contains("nobody can read"));
    }

    #[test]
    fn a_program_that_somebody_builds_while_it_runs_says_nothing_of_the_new_one() {
        let desk = desk();
        let kept = desk.run("one", &[], |run| {
            let look = Look::new(&desk.runs, run).unwrap();
            sleep(Duration::from_millis(20));
            desk.write("one", PROGRAM, "x:a+b new:c z:d");
            desk.runs.keep_parts(run, &look, desk.seen("one"), &[(Some("c"), "ok")], 1500, true)
        });
        assert!(kept.unwrap_err().contains("changed it while"));
    }

    #[test]
    fn it_is_only_for_long_programs_that_run_all_that_they_have() {
        for (args, whole, took, expected) in [
            (&[][..], Some("all"), SHORT, "a ok, b ok, c ok, d ok | "),
            (&[], Some("all"), SHORT - 1, "nothing"),
            (&["--ignored"], Some("all"), SHORT, "nothing"),
            (&[], None, 1, "a ok, b ok, c ok, d ok | "),
        ] {
            let desk = desk();
            let kept = desk.run("one", args, |run| {
                let look = Look::new(&desk.runs, run).unwrap();
                let tests = ["a", "b", "c", "d"].map(|it| (Some(it), "ok")).into();
                desk.runs.keep_both(run, &look, desk.seen("one"), &Said { whole: whole.as_ref(), tests }, took)
            });
            assert_eq!(kept, Ok(()));
            assert_eq!(desk.parts("one"), expected, "{args:?} {whole:?} {took}");
            let known = desk.run("one", args, |run| desk.runs.known::<String>(run));
            assert_eq!(known.as_deref(), whole, "only what ran whole is known as a whole");
        }
    }

    #[test]
    fn whoever_looks_at_what_they_reach_knows_how_long_all_of_them_take() {
        let mut desk = desk();
        desk.runs.groups =
            |program, whole| if whole < 1500 { Err("not worth it".into()) } else { groups(program, whole) };
        let keep = |whole: Option<&&str>, tests: &[&'static str], took| {
            desk.run("one", &[], |run| {
                let look = Look::new(&desk.runs, run).unwrap();
                let tests = tests.iter().map(|it| (Some(*it), "ok")).collect();
                desk.runs.keep_both(run, &look, desk.seen("one"), &Said { whole, tests }, took).unwrap();
            });
        };
        keep(Some(&"all"), &["a", "b", "c", "d"], SHORT);
        assert_eq!(desk.parts("one"), "nothing");
        keep(Some(&"all"), &["a", "b", "c", "d"], 1500);
        desk.builds("one", "x:a+b new:c z:d");
        assert_eq!(desk.parts("one"), "a ok, b ok, d ok | c");
        keep(None, &["c"], 1);
        assert_eq!(desk.parts("one"), "a ok, b ok, c ok, d ok | ", "what a few of them take says nothing of the rest");
    }
}
