//! Performs steps with a system and compares what it answers with a clean build.

use std::fmt::{self, Display};
use std::io;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::answer::{Answer, Site};
use crate::errand::Errand;
use crate::facts::Difference;
use crate::lab::Lab;
use crate::oracle::Oracle;
use crate::project::Project;
use crate::step::Step;
use crate::system::System;
use crate::worktree::{Done, Worktrees};

/// Why there is no verdict.
#[derive(Debug)]
pub enum CannotJudge {
    /// Something of ours did not work.
    Broken(io::Error),
    /// A clean build does not work, so nobody knows what is right.
    Unclear(String),
}

impl From<io::Error> for CannotJudge {
    fn from(error: io::Error) -> Self {
        Self::Broken(error)
    }
}

impl Display for CannotJudge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Broken(error) => write!(f, "{error}"),
            Self::Unclear(why) => write!(f, "a clean build with the stock tools does not work: {why}"),
        }
    }
}

/// The first comparison that went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// After how many steps. Zero is the first build, before any of them.
    pub after: usize,
    /// What a clean build does not agree with.
    pub differences: Vec<Difference>,
    /// The last lines of the build, or of the tests if those went wrong.
    pub said: Vec<String>,
}

/// How long a step took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// Which one. Zero is the first build, before any of them.
    pub after: usize,
    /// The system, to do it.
    pub system: Duration,
    /// Us, to know whether that is right. Most of it is a clean build.
    pub judge: Duration,
}

/// Who knows which bytes a system has to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Bytes {
    /// The stock tools, because it makes the same ones.
    Stock,
    /// Itself with nothing in its store. It makes others than the stock tools, as when it hides the
    /// path, but always the same ones.
    Itself,
    /// Nobody: they change even if everything is right, as in an incremental build.
    Nobody,
}

/// Compares a system with the stock tools.
pub struct Referee<'a, P: Project> {
    project: &'a P,
    lab: &'a Lab,
    system: &'a System,
    oracle: Oracle<'a, P>,
    itself: Oracle<'a, P>,
    /// Its first build says it.
    bytes: Option<Bytes>,
    judged: usize,
    doubts: Vec<String>,
}

impl<'a, P: Project> Referee<'a, P> {
    /// `stock` is right by definition, as long as it starts from nothing.
    pub fn new(project: &'a P, lab: &'a Lab, stock: &'a System, system: &'a System) -> Self {
        let (oracle, itself) = (Oracle::new(project, lab, stock), Oracle::new(project, lab, system));
        Self { project, lab, system, oracle, itself, bytes: None, judged: 0, doubts: vec![] }
    }

    /// Has another system do the steps from now on. What it knows about clean builds is still true.
    pub fn turn_to(&mut self, system: &'a System) {
        (self.system, self.itself, self.bytes) = (system, Oracle::new(self.project, self.lab, system), None);
    }

    /// Who says which bytes are right, once it has compared anything.
    pub fn bytes(&self) -> Bytes {
        self.bytes.unwrap_or(Bytes::Nobody)
    }

    /// How many comparisons the last replay made.
    pub fn judged(&self) -> usize {
        self.judged
    }

    /// Why it could not make the others.
    pub fn doubts(&self) -> &[String] {
        &self.doubts
    }

    /// Performs the steps from the beginning, and compares after those that `is_checked` says.
    pub fn replay(
        &mut self,
        steps: &[Step<P::Edit>],
        is_checked: &dyn Fn(usize) -> bool,
    ) -> Result<Option<Finding>, CannotJudge> {
        self.replay_and_tell(steps, is_checked, &mut |_| {})
    }

    /// The same, and somebody hears of each step when it is over.
    pub fn replay_and_tell(
        &mut self,
        steps: &[Step<P::Edit>],
        is_checked: &dyn Fn(usize) -> bool,
        tell: &mut dyn FnMut(Pace),
    ) -> Result<Option<Finding>, CannotJudge> {
        (self.judged, self.doubts) = (0, vec![]);
        let started = Instant::now();
        let mut worktrees = Worktrees::new(self.project, self.lab, self.system)?;
        let first = worktrees.work()?;
        let system = started.elapsed();
        self.can_build_it(&first)?;
        let mut finding = self.judge(0, &[first], is_checked)?;
        tell(Pace { after: 0, system, judge: started.elapsed().saturating_sub(system) });
        for (step, after) in steps.iter().zip(1..) {
            if finding.is_some() {
                break;
            }
            let started = Instant::now();
            let all_done = worktrees.perform(step)?;
            let system = started.elapsed();
            finding = self.judge(after, &all_done, is_checked)?;
            tell(Pace { after, system, judge: started.elapsed().saturating_sub(system) });
        }
        // The first build always compares something. Without a network, say, that would be all there is to "nothing
        // differs".
        match self.doubts.first() {
            Some(why) if self.doubts.len() > self.judged && finding.is_none() => Err(CannotJudge::Unclear(why.clone())),
            _ => Ok(finding),
        }
    }

    /// If nobody can build the first version, all of them would fail in the same way, and that looks as if everybody
    /// agreed.
    fn can_build_it(&mut self, first: &Done<P::Version>) -> Result<(), CannotJudge> {
        let clean = self.oracle.ask(&first.place, &first.version, None)?;
        let why = || CannotJudge::Unclear("it cannot build the first version".into());
        clean.behaviour.passes().then_some(()).ok_or_else(why)
    }

    /// Compares everything that was done in a step, until something is wrong. The first time that it compares anything
    /// it learns who knows the bytes, so that one always counts.
    fn judge(
        &mut self,
        after: usize,
        all_done: &[Done<P::Version>],
        is_checked: &dyn Fn(usize) -> bool,
    ) -> Result<Option<Finding>, CannotJudge> {
        if !is_checked(after) && self.bytes.is_some() {
            return Ok(None);
        }
        for done in all_done {
            match self.compare(done) {
                Ok(differences) if differences.is_empty() => self.judged += 1,
                Ok(differences) => return Ok(Some(Finding { after, differences, said: done.work.said().to_vec() })),
                Err(CannotJudge::Unclear(why)) => self.doubts.push(why),
                Err(broken) => return Err(broken),
            }
        }
        Ok(None)
    }

    fn compare(&mut self, done: &Done<P::Version>) -> Result<Vec<Difference>, CannotJudge> {
        let Done { place, version, errand, work, seen } = done;
        let given = self.project.given(version);
        let site = Site { lab: self.lab, system: self.system, place: place.clone(), given };
        let answer = match seen {
            Some(answer) => answer.clone(),
            None => site.look(work)?,
        };
        let clean = self.oracle.ask(place, version, *errand)?;
        let differences = self.unknown(*errand, answer.behaviour.against(&clean.behaviour));
        if differences.is_empty() { self.compare_bytes(done, &answer, &clean) } else { Ok(differences) }
    }

    /// Compares what it made, once we know that it does the right thing.
    fn compare_bytes(
        &mut self,
        done: &Done<P::Version>,
        answer: &Answer,
        clean: &Answer,
    ) -> Result<Vec<Difference>, CannotJudge> {
        let Done { place, version, errand, .. } = done;
        let bytes = match self.bytes {
            Some(bytes) => bytes,
            None => self.who_knows(answer, clean, done)?,
        };
        self.bytes = Some(bytes);
        let judge = match bytes {
            // See `who_knows`: here it is only this command that is incremental.
            _ if *errand == Some(Errand::Pieces) => return Ok(vec![]),
            Bytes::Stock => &mut self.oracle,
            Bytes::Itself => &mut self.itself,
            Bytes::Nobody => return Ok(vec![]),
        };
        let differences = answer.bytes.against(&judge.ask(place, version, *errand)?.bytes);
        if differences.is_empty() || judge.is_steady(place, version, *errand)? {
            return Ok(self.unknown(*errand, differences));
        }
        self.bytes = Some(Bytes::Nobody);
        Ok(vec![])
    }

    /// Those that nobody told us about. If it was not the usual build, their names say which command it was.
    fn unknown(&self, errand: Option<Errand>, mut differences: Vec<Difference>) -> Vec<Difference> {
        for difference in &mut differences {
            difference.what = errand.map_or_else(String::new, |it| format!("{it}: ")) + &difference.what;
        }
        let is_known = |what: &str| self.system.known.iter().any(|it| it.split(' ').all(|word| what.contains(word)));
        differences.retain(|it| !is_known(&it.what));
        differences
    }

    fn who_knows(&mut self, answer: &Answer, clean: &Answer, done: &Done<P::Version>) -> Result<Bytes, CannotJudge> {
        if self.system.is_incremental() {
            // It may give other bytes and be right, even if the first ones were the same.
            Ok(Bytes::Nobody)
        } else if answer.bytes == clean.bytes {
            Ok(Bytes::Stock)
        } else if answer.bytes == self.itself.ask(&done.place, &done.version, None)?.bytes {
            Ok(Bytes::Itself)
        } else {
            Ok(Bytes::Nobody)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::layout::Layout;
    use crate::step::{Moment, Part, Signal};
    use crate::toy::{self, ANYWHERE, BY_TIME, IN_PLACE, LATE, NEVER_AGAIN, ONE_NAME, TRUSTING, Toy};

    fn replay_with(system: &System, steps: &[Step<u32>]) -> Option<Finding> {
        replay_in(Layout::Plain, system, steps)
    }

    fn replay_in(layout: Layout, system: &System, steps: &[Step<u32>]) -> Option<Finding> {
        let root = tempfile::tempdir().unwrap();
        let lab = Lab::new(root.path(), Duration::from_secs(60)).unwrap().with_layout(layout).unwrap();
        Referee::new(&Toy, &lab, &toy::stock(), system).replay(steps, &|_| true).unwrap()
    }

    /// The names of what differs and after which step, if anything does.
    fn wrong(system: &System, steps: &[Step<u32>]) -> Option<(usize, Vec<String>)> {
        let finding = replay_with(system, steps)?;
        Some((finding.after, finding.differences.into_iter().map(|difference| difference.what).collect()))
    }

    fn some(after: usize, what: &[&str]) -> Option<(usize, Vec<String>)> {
        Some((after, what.iter().map(|what| (*what).into()).collect()))
    }

    fn during() -> Step<u32> {
        Step::DuringBuild { edit: 1, then: 2, after_ms: 20_000, disguised: false }
    }

    fn check(edit: u32) -> Step<u32> {
        Step::Errand { edit, errand: Errand::Check, at_once: false }
    }

    /// Some of everything, but for what needs another disk.
    fn everything() -> Vec<Step<u32>> {
        vec![
            Step::Edit(1),
            Step::Disguised(2),
            Step::Clean,
            Step::Switch,
            Step::Edit(3),
            Step::Together(7),
            Step::Move,
            Step::DuringBuild { edit: 4, then: 5, after_ms: 20_000, disguised: false },
            Step::Killed { edit: 6, when: Moment::Ms(20), by: Signal::Kill },
            Step::Killed { edit: 8, when: Moment::Files(1), by: Signal::Kill },
            Step::Damage(0),
            Step::Switch,
            Step::Damage(1),
            check(9),
            Step::Errand { edit: 10, errand: Errand::Tests, at_once: true },
            Step::Move,
            Step::Abandoned { edit: 11, then: 12 },
            Step::Cleared { edit: 13, when: Moment::Files(1) },
            Step::Switch,
            Step::Gone(14),
            Step::ThereAndBack { edit: 15, built: true },
            Step::ThereAndBack { edit: 16, built: false },
            Step::SideBySide { here: 17, there: 18 },
            Step::MadeAgain(19),
            Step::Killed { edit: 20, when: Moment::Ms(20), by: Signal::Interrupt },
            Step::Killed { edit: 21, when: Moment::Files(1), by: Signal::Terminate },
            Step::DuringBuild { edit: 22, then: 23, after_ms: 20_000, disguised: true },
            Step::Pruned { edit: 24, part: Part::Products },
            Step::Edit(0),
        ]
    }

    #[test]
    fn a_good_cache_survives_everything() {
        assert_eq!(replay_with(&toy::cache(""), &everything()), None);
    }

    /// The steps that go from one worktree to the other, move them, or write where the target directory is.
    fn around_the_worktrees() -> Vec<Step<u32>> {
        let abandoned = Step::Abandoned { edit: 4, then: 5 };
        vec![Step::Switch, check(1), Step::Move, Step::Together(2), Step::Switch, Step::Move, abandoned, Step::Clean]
    }

    #[test]
    fn a_good_cache_does_not_care_whether_a_worktree_is_inside_another() {
        assert_eq!(replay_in(Layout::Nested, &toy::cache(""), &around_the_worktrees()), None);
    }

    #[test]
    fn a_good_cache_does_not_care_where_the_target_directory_is() {
        assert_eq!(replay_in(Layout::Far, &toy::cache(""), &around_the_worktrees()), None);
    }

    #[test]
    fn a_good_cache_does_not_care_how_cargo_hears_of_the_worktree() {
        assert_eq!(replay_in(Layout::Linked, &toy::cache(""), &around_the_worktrees()), None);
    }

    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "mounts a disk image"]
    fn a_good_cache_survives_everything_on_an_old_disk_too() {
        assert_eq!(replay_in(Layout::OldDisk, &toy::cache(""), &everything()), None);
    }

    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "mounts a disk image"]
    fn an_old_disk_does_not_say_what_came_first() {
        // It believes that what is not newer than the beginning was there at the beginning.
        let believes = r#"
            echo > target/started
            changed() { stat -f %Fm "$1"; }
            is_still_right() { [ "$(changed number)" \> "$(changed target/started)" ] || key=$(key); }
        "#;
        // The edit has to come in the same second, so there are some chances. What was built before comes from the
        // store, so each of them has its own numbers.
        let during =
            |it: u32| Step::DuringBuild { edit: 2 * it + 1, then: 2 * it + 2, after_ms: 20_000, disguised: false };
        let steps: Vec<_> = (0..8).map(during).collect();
        assert_eq!(replay_with(&toy::cache(believes), &steps), None);
        assert!(replay_in(Layout::OldDisk, &toy::cache(believes), &steps).is_some());
    }

    #[test]
    fn nobody_is_right_about_what_cannot_be_built() {
        let root = tempfile::tempdir().unwrap();
        let lab = Lab::new(root.path(), Duration::from_secs(60)).unwrap();
        let error = r#"{"reason":"compiler-message","message":{"level":"error","message":"no"}}"#;
        let stock = toy::system("stock", &format!("echo '{error}'; exit 1"));
        let verdict = Referee::new(&Toy, &lab, &stock, &stock).replay(&[Step::Edit(1)], &|_| true);
        assert!(matches!(verdict, Err(CannotJudge::Unclear(why)) if why.contains("first version")));
    }

    #[test]
    fn another_command_has_to_be_right_too() {
        let mut system = toy::stock();
        assert_eq!(wrong(&system, &[check(1)]), None);
        // It does what it did before the edit.
        system.cargo = toy::script("[ -e target/checked ] || compile > target/checked; cat target/checked");
        assert_eq!(wrong(&system, &[check(1)]), some(1, &["cargo check --workspace --keep-going: test number"]));
        // Some systems can only build.
        system.cargo.clear();
        assert_eq!(wrong(&system, &[check(1)]), None);
    }

    #[test]
    fn what_another_command_made_is_not_what_a_build_makes() {
        let mut system = toy::cache("");
        system.cargo = toy::script(r#"compile; compile | sed 's/$/ checked/' > target/app; save "$(key)""#);
        assert_eq!(wrong(&system, &[check(1)]), some(1, &["test number", "test place"]));
        let at_once = Step::Errand { edit: 1, errand: Errand::Check, at_once: true };
        assert!(wrong(&system, &[at_once, Step::Clean]).is_some());
    }

    #[test]
    fn a_compiler_whose_cargo_died_does_not_write_over_the_next_build() {
        // It compiles in another process, and only if the number is not the last one.
        let system = |and_then: &str| {
            let compile = format!("compile > target/new.$$; {and_then} cp target/new.$$ target/app");
            let build = format!("cat number > target/of; ({compile}) & wait");
            toy::system("toy", &format!(r#"[ "$(cat target/of)" = "$(cat number)" ] || {{ {build}; }}; say"#))
        };
        let abandoned = Step::Abandoned { edit: 1, then: 2 };
        assert_eq!(wrong(&system("kill -0 $$ &&"), std::slice::from_ref(&abandoned)), None);
        assert_eq!(wrong(&system(""), &[abandoned]), some(1, &["test number"]));
    }

    #[test]
    fn a_store_can_be_emptied_in_the_middle_of_a_build() {
        // It believes that what it has just written is still there.
        let believes = r#"save() { cp target/app "$STORE/$1"; sleep 1; mv "$STORE/$1" target/app || exit 1; }"#;
        let steps = [Step::Cleared { edit: 1, when: Moment::Files(1) }];
        assert_eq!(wrong(&toy::cache(&format!("{believes}\n")), &steps), some(1, &["build"]));
    }

    #[test]
    fn a_build_that_somebody_interrupts_leaves_nothing_half_done_either() {
        // When it is told to end it saves what it has, and it is slow enough for that the first time.
        let saves_it = r#"
            trap 'echo half > target/app; save "$key"; exit 1' INT
            is_still_right() { [ $key = 0000-one ] || [ -e "$STORE/slow" ] || { : > "$STORE/slow"; sleep 10; }; }
        "#;
        let killed = |by| Step::Killed { edit: 1, when: Moment::Files(1), by };
        assert_eq!(wrong(&toy::cache(saves_it), &[killed(Signal::Kill)]), None);
        assert_eq!(wrong(&toy::cache(saves_it), &[killed(Signal::Terminate)]), None);
        assert_eq!(wrong(&toy::cache(saves_it), &[killed(Signal::Interrupt)]), some(1, &["test number", "test place"]));
    }

    #[test]
    fn what_was_there_before_is_not_there_only_because_it_was_built_once() {
        // It has built every number of the list, but only the last one is there.
        let once =
            "read -r number < number; [ -e target/$number ] || { compile > target/app; : > target/$number; }; say";
        let back = |built| [Step::ThereAndBack { edit: 1, built }];
        assert_eq!(wrong(&toy::system("toy", once), &back(false)), None);
        assert_eq!(wrong(&toy::system("toy", once), &back(true)), some(1, &["test number"]));
    }

    #[test]
    fn what_is_gone_from_the_target_directory_has_to_be_made_again() {
        // The place never changes, so it is only made once, and nobody looks whether it is there.
        let trusts = r#"
            cd target; mkdir -p debug/deps debug/.fingerprint; cd ..
            [ -e target/debug/.fingerprint/place ] || compile | sed -n 2p > target/debug/deps/place
            : > target/debug/.fingerprint/place
            { compile | sed 2d; cat target/debug/deps/place; } > target/app
            say
        "#;
        let pruned = |part| [Step::Pruned { edit: 1, part }];
        assert_eq!(wrong(&toy::system("toy", trusts), &pruned(Part::Fingerprints)), None);
        assert_eq!(wrong(&toy::system("toy", trusts), &pruned(Part::Products)), some(1, &["test place"]));
    }

    #[test]
    fn a_file_that_changes_during_a_build_can_look_as_it_did() {
        // It keeps the result for what is there at the end, if that looks as it did at the beginning.
        let looks = r#"
            changed() { stat -c %y number 2>/dev/null || stat -f %Fm number; }
            started=$(changed)
            is_still_right() { [ "$(changed)" = "$started" ] && key=$(key); }
        "#;
        let during = |disguised| [Step::DuringBuild { edit: 1, then: 2, after_ms: 20_000, disguised }];
        assert_eq!(wrong(&toy::cache(looks), &during(false)), None);
        assert_eq!(wrong(&toy::cache(looks), &during(true)), some(1, &["test number"]));
    }

    #[test]
    fn a_target_directory_that_somebody_removed_does_not_come_back() {
        let late = "compile > target/app; say; (sleep 1; mkdir -p target; : > target/late) > /dev/null 2>&1 &";
        let what = "the target directory after somebody removed it";
        assert_eq!(wrong(&toy::system("toy", late), &[Step::Gone(1)]), some(1, &[what]));
    }

    #[test]
    fn one_that_never_builds_again_is_wrong_after_an_edit() {
        let system = toy::system("toy", NEVER_AGAIN);
        assert_eq!(wrong(&system, &[Step::Clean, Step::Edit(7), Step::Edit(8)]), some(2, &["test number"]));
        let finding = replay_with(&system, &[Step::Edit(7)]).unwrap();
        assert_eq!(finding.differences[0].clean.as_deref(), Some("0007"));
        assert_eq!(finding.differences[0].system.as_deref(), Some("0000"));
    }

    #[test]
    fn one_that_is_always_wrong_is_wrong_from_the_beginning() {
        let system = toy::system("toy", "compile | sed 's/number ... 0000/number ... 0001/' > target/app; say");
        assert_eq!(wrong(&system, &[]), some(0, &["test number"]));
    }

    #[test]
    fn bytes_count_only_if_they_were_always_the_same() {
        // Neither of them does anything that can be seen.
        let odd = "read -r number < number; [ $number = 0001 ] && echo more >> target/app; say";
        let later = toy::system("toy", &format!("compile > target/app; {odd}"));
        assert_eq!(wrong(&later, &[Step::Edit(1)]), some(1, &["bytes of target/app"]));
        let never_the_same = toy::system("toy", &format!("compile > target/app; echo $$ >> target/app; {odd}"));
        assert_eq!(wrong(&never_the_same, &[Step::Edit(1)]), None);
    }

    #[test]
    fn a_system_with_bytes_of_its_own_has_to_agree_with_itself() {
        // It signs everything it makes, so it never has the bytes of the stock tools.
        let signs = |what_comes_back: &str| {
            let make = r##"compile > target/app; echo "# mine" >> target/app; cp target/app "$STORE/$number""##;
            let reuse = format!(r#"[ -e "$STORE/$number" ] && cp "$STORE/$number" target/app {what_comes_back}"#);
            let build = format!(r#"{reuse} || {{ {make}; }}; echo "$number" > target/of"#);
            let script =
                format!(r#"read -r number < number; [ "$(cat target/of)" = "$number" ] || {{ {build}; }}; say"#);
            toy::system("signs", &script)
        };
        assert_eq!(wrong(&signs(""), &[Step::Edit(1), Step::Clean, Step::Edit(0), Step::Clean]), None);
        // What comes from the store is not what it would make now, and nobody can see it.
        let system = signs(r##"&& echo "# old" >> target/app"##);
        assert_eq!(wrong(&system, &[Step::Edit(1), Step::Clean]), some(2, &["bytes of target/app"]));
    }

    #[test]
    fn what_we_already_know_does_not_hide_the_next_mistake() {
        let mut system = toy::cache("key() { echo always; }\n");
        let steps = [Step::Edit(1), Step::Move];
        assert_eq!(wrong(&system, &steps), some(1, &["test number"]));
        system.known = ["number", "bytes /app", "bytes place"].map(String::from).to_vec();
        assert_eq!(wrong(&system, &steps), some(2, &["test place"]));
        system.known.push("place test".into());
        assert_eq!(wrong(&system, &steps), None);
    }

    #[test]
    fn a_disguised_edit_is_only_seen_by_those_who_read() {
        assert_eq!(wrong(&toy::cache(BY_TIME), &[Step::Edit(1), Step::Clean]), None);
        assert_eq!(wrong(&toy::cache(BY_TIME), &[Step::Disguised(1)]), some(1, &["test number"]));
    }

    #[test]
    fn what_another_worktree_made_is_not_always_ours() {
        assert_eq!(wrong(&toy::cache(ANYWHERE), &[Step::Edit(1), Step::Clean, Step::Edit(0)]), None);
        assert_eq!(wrong(&toy::cache(ANYWHERE), &[Step::Switch]), some(1, &["test place"]));
        assert_eq!(wrong(&toy::cache(ANYWHERE), &[Step::Move]), some(1, &["test place"]));
    }

    #[test]
    fn a_store_can_go_bad() {
        assert!(wrong(&toy::cache(TRUSTING), &[Step::Edit(1), Step::Damage(0)]).is_some());
        let halves = (1..9).filter(|half| wrong(&toy::cache(TRUSTING), &[Step::Damage(*half)]).is_some()).count();
        assert!((1..8).contains(&halves), "{halves} of 8");
    }

    #[test]
    fn a_result_is_of_what_was_read_and_not_of_what_is_there_now() {
        assert_eq!(wrong(&toy::cache(LATE), &[Step::Edit(1), Step::Edit(2), Step::Clean]), None);
        assert_eq!(wrong(&toy::cache(LATE), &[during()]), some(1, &["test number"]));
    }

    #[test]
    fn a_build_that_dies_leaves_nothing_half_done() {
        assert_eq!(wrong(&toy::cache(IN_PLACE), &[Step::Clean]), None);
        let killed = Step::Killed { edit: 1, when: Moment::Files(1), by: Signal::Kill };
        assert_eq!(wrong(&toy::cache(IN_PLACE), &[killed]), some(1, &["test number", "test place"]));
    }

    #[test]
    #[ignore = "mounts a disk"]
    fn what_does_not_fit_is_not_saved() {
        // A program that is larger than what fits, made of something that does not get smaller.
        let large = r#"compile() { read -r number < number; printf 'test number ... %s\n' "$number"
            i=0; while [ $i -lt 400 ]; do printf '%01000d\n' $i; i=$((i + 1)); done; echo test end ... ok; }"#;
        let stock = toy::system("stock", &format!("{large}\ncompile > target/app; say"));
        let wrong = |flaw: &str, steps: &[Step<u32>]| {
            let root = tempfile::tempdir().unwrap();
            let lab = Lab::new(root.path(), Duration::from_secs(60)).unwrap();
            let cache = toy::cache(&format!("{large}\n{flaw}"));
            Referee::new(&Toy, &lab, &stock, &cache).replay(steps, &|_| true).unwrap().map(|finding| finding.after)
        };
        let steps = [Step::FullDisk(1), Step::Clean];
        assert_eq!(wrong("", &steps), None);
        // The second build of the same step already takes what was cut short.
        assert_eq!(wrong(TRUSTING, &steps), Some(1));
        let strict = r#"save() { cp target/app "$STORE/$1" && cksum < target/app > "$STORE/$1.sum" || exit 1; }"#;
        assert_eq!(wrong(strict, &steps), Some(1));
    }

    #[test]
    fn two_at_once_do_not_step_on_each_other() {
        let one_by_one = [Step::Edit(1), Step::Switch, Step::Clean];
        assert_eq!(wrong(&toy::cache(ONE_NAME), &one_by_one), None);
        for at_once in [Step::Together(1), Step::SideBySide { here: 1, there: 2 }] {
            let steps = [at_once, Step::Clean, Step::Switch, Step::Clean];
            assert!(wrong(&toy::cache(ONE_NAME), &steps).is_some(), "{}", steps[0]);
        }
    }

    #[test]
    fn a_version_that_nobody_can_build_is_left_aside() {
        let root = tempfile::tempdir().unwrap();
        let lab = Lab::new(root.path(), Duration::from_secs(20)).unwrap();
        let picky =
            "read -r number < number; [ $number != 0002 ] || { echo no network; exit 1; }; compile > target/app; say";
        let (picky, system) = (toy::system("stock", picky), toy::system("toy", NEVER_AGAIN));
        let mut referee = Referee::new(&Toy, &lab, &picky, &system);
        assert_eq!(referee.replay(&[Step::Edit(2)], &|_| true).unwrap(), None);
        assert_eq!((referee.judged(), referee.doubts().len()), (1, 1));
        assert!(referee.doubts()[0].contains("no network"));
        assert!(referee.replay(&[Step::Edit(2), Step::Edit(3)], &|_| true).unwrap().is_some());
    }

    #[test]
    fn a_first_build_alone_does_not_say_that_nothing_differs() {
        let root = tempfile::tempdir().unwrap();
        let lab = Lab::new(root.path(), Duration::from_secs(20)).unwrap();
        let picky =
            "read -r number < number; [ $number = 0000 ] || { echo no network; exit 1; }; compile > target/app; say";
        let (picky, system) = (toy::system("stock", picky), toy::system("toy", NEVER_AGAIN));
        let mut referee = Referee::new(&Toy, &lab, &picky, &system);
        let verdict = referee.replay(&[Step::Edit(1), Step::Edit(2)], &|_| true);
        assert!(matches!(verdict, Err(CannotJudge::Unclear(why)) if why.contains("no network")));
        assert_eq!((referee.judged(), referee.doubts().len()), (1, 2));
    }

    #[test]
    fn without_a_clean_build_there_is_no_verdict() {
        let root = tempfile::tempdir().unwrap();
        let lab = Lab::new(root.path(), Duration::from_secs(20)).unwrap();
        let (broken, system) = (toy::system("stock", "echo no network; exit 1"), toy::stock());
        let verdict = Referee::new(&Toy, &lab, &broken, &system).replay(&[], &|_| true);
        assert!(verdict.unwrap_err().to_string().contains("no network"));
    }
}
