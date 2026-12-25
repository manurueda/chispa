//! Decides between an engine and stock Rust, with patience for tests that change their mind.
//!
//! When a test ends in one way with the engine and in another with stock Rust, it may be wrong code, an unstable test
//! or a real difference, such as timing. One run of each cannot tell, and if every unstable test raised an alarm,
//! soon nobody would listen to them. So both sides run it again, up to [`ROUNDS`] times:
//!
//! - If it changes its mind on either side, it is **unstable**. That is no evidence against the engine, nor in favour.
//! - If each side always says the same, and not the same as the other, the engine is **contradicted**.
//!
//! A test only changes its mind if one of them says both things in the same place and in the same way:
//!
//! - **The place.** The first answer comes from where somebody asked, and the others from a copy. Some tests always end
//!   in another way there, as with a socket whose path is too long. If stock Rust fails one in the copy, that counts,
//!   and whoever asked hears that it passes where they work. If it only fails where they work, stock Rust has not seen
//!   it fail, and nobody can say that it passes. So the engine runs it there once more. If it fails again, **it depends
//!   on the place**, and the verdict stays as it was.
//! - **The way.** What runs again are only the tests in doubt, because that is cheaper. Some fail only after others,
//!   which leave something behind. What was asked is how the whole command ends. So if stock Rust says something else
//!   about a test on its own, from then on everything runs again.
//!
//! What an engine remembers from another source (`cached`) is not a run of this one. So if it runs now and says
//! something else, and always the same, it has not changed its mind: what it remembered was wrong.
//!
//! What stock Rust says in the end is what counts for whoever asked. **It only passes if everything ran once and
//! nothing failed that time.** `cargo test` stops at the first program with a test that fails, so until then nobody
//! knows about the tests after it. If one of those ends in two ways when they run at last, it is one more in doubt,
//! with rounds of its own. A test that never passed fails, also if it is unstable: that mark can take the blame off an
//! engine, and it can never turn a failure into a pass.
//!
//! What a compiler refuses is not tried again. Compilers do not change their mind.
//!
//! Cargo can take an old program for a new one. Then stock Rust says the same each time, and it is wrong, and nobody
//! sees that from here. So before the engine or the place gets the blame, whoever asks has stock Rust do it all again
//! from an empty target directory, and comes back with what it says then and with nothing of before.

use std::collections::BTreeSet;
use std::iter;

use chispa_engine::{Answer, Outcome, Test, TestResult};

use crate::command::Command;
use crate::compare::{Comparison, Difference, TestName, compare, says_nothing};
use crate::kept::Kept;
use crate::time::Time;
use crate::verdict::{Record, Refused, State, Stock, Subject, Verdict};

/// How often both sides run a test again before we believe that they differ. The worst case is a test that fails half
/// of the time: it looks stable, and different, once in 64.
pub(crate) const ROUNDS: usize = 3;

/// How often they run again in all, if each time that everything runs another test ends in two ways.
const MOST: usize = 2 * ROUNDS;

/// Both sides once more. The command may be a smaller one, if it includes the tests in doubt.
#[derive(Debug, Clone)]
pub struct Rerun {
    /// What the same engine says now.
    pub engine: Answer,
    /// What stock Rust says now.
    pub stock: Stock,
    /// What the engine says now where somebody asked, if that [matters](Ruling::RunWhereAsked).
    pub where_asked: Option<Answer>,
}

/// What to do about a verdict.
#[derive(Debug, Clone, PartialEq)]
pub enum Ruling {
    /// Run these again with both, add that to the earlier [`Rerun`]s, and judge once more. Use the same copy of the
    /// source for both: a test that needs a file that Git ignores is then seen to depend on the place, and the engine
    /// is not blamed for it.
    RunAgain(Vec<TestName>),
    /// The same with the whole command, because of these. On its own, one of them ends in another way with stock Rust.
    RunAllAgain(Vec<TestName>),
    /// These failed where somebody asked, and they pass in the copy. Run the whole command there again with the engine,
    /// add that to the last [`Rerun`], and judge once more.
    RunWhereAsked(Vec<TestName>),
    /// It is over.
    Settled {
        /// Confirmed or contradicted.
        verdict: Verdict,
        /// The tests that changed their mind just now, for [`Flaky`](crate::flaky::Flaky) to remember.
        flipped: Vec<TestName>,
    },
    /// These always fail where somebody asked, and never in the copy. Stock Rust has not seen them fail, and what it
    /// says in the copy is not what it would say there, so the verdict stays as it was.
    DependsOnThePlace(Vec<TestName>),
    /// We know as much as before, for this reason. The verdict stays as it was.
    StillUnknown(String),
}

/// Decides about a verdict that is waiting, from everything that both sides have said. `known` are the tests that
/// were unstable before.
pub fn judge(
    verdict: &Verdict,
    stock: &Stock,
    reruns: &[Rerun],
    known: &BTreeSet<TestName>,
    at: Time,
) -> Result<Ruling, Refused> {
    let engine = match &verdict.0.state {
        State::Provisional { engine } | State::Unanswered { engine } => engine,
        _ => return Err(Refused::NotFrom(verdict.word())),
    };
    let subject = &verdict.0.subject;
    if stock.subject != *subject || !reruns.iter().all(|it| it.is_about(subject, &engine.0)) {
        return Err(Refused::SomethingElse);
    }
    if let Some(reason) = says_nothing(&stock.answer) {
        return Ok(Ruling::StillUnknown(reason));
    }

    let settled = |state, flipped| {
        let (at, is_unasked) = (verdict.0.at, verdict.0.is_unasked);
        let verdict = Verdict::new(Record { subject: subject.clone(), at, state, is_unasked });
        Ok(Ruling::Settled { verdict, flipped })
    };
    let confirmed = |stock, comparison, unstable, failed_only_in_copy| State::Confirmed {
        engine: Some(engine.clone()),
        stock: Kept(stock),
        comparison,
        unstable,
        failed_only_in_copy,
        at,
    };
    let contradicted =
        |stock, comparison| State::Contradicted { engine: engine.clone(), stock: Kept(stock), comparison, at };

    let answer = stock.answer.clone();
    if matches!(engine.0.outcome, Outcome::Unanswered(_)) {
        return settled(confirmed(answer, None, Vec::new(), Vec::new()), Vec::new());
    }
    match compare(&engine.0, &answer) {
        Comparison::DifferentBehaviour { .. } => {}
        Comparison::NotComparable { reason } => return Ok(Ruling::StillUnknown(reason)),
        same @ (Comparison::Agreement | Comparison::SameConclusion { .. }) => {
            return settled(confirmed(answer, Some(same), Vec::new(), Vec::new()), Vec::new());
        }
        wrong @ (Comparison::TooPermissive { .. } | Comparison::TooStrict { .. }) => {
            return settled(contradicted(answer, wrong), Vec::new());
        }
    }

    let said = Said { engine: &engine.0, stock, reruns, known };
    let (doubts, answer) = (said.doubts(), said.in_the_end());
    if let Some(ruling) = doubts.what_is_missing(&answer, reruns) {
        return Ok(ruling);
    }
    // If everything were remembered as unstable, nothing would ever count again.
    let flipped = doubts.names(|it| it.flipped && !it.difference.test.is_everything());
    let (unstable, moved) = (doubts.names(|it| it.unstable), doubts.names(|it| it.is_moved));
    let only_in_copy = doubts.names(|it| it.is_moved && it.difference.stock == Some(TestResult::Failed));
    let is_real = |it: &Doubt| !it.unstable && !it.is_moved;
    let tests: Vec<_> = doubts.0.into_iter().filter(is_real).map(|it| it.difference).collect();
    if tests.is_empty() {
        let why = explain(&unstable, &moved);
        settled(confirmed(answer, Some(Comparison::SameConclusion { why }), unstable, only_in_copy), flipped)
    } else {
        settled(contradicted(answer, Comparison::DifferentBehaviour { tests }), flipped)
    }
}

impl Rerun {
    /// Whether it is about this source, and from this engine.
    fn is_about(&self, subject: &Subject, engine: &Answer) -> bool {
        // One that died before saying who it was is of no use, but it is not somebody else.
        let is_from_it = |it: &Answer| it.engine.is_none() || it.engine == engine.engine;
        let Subject { snapshot, environment, left, .. } = self.stock.subject;
        (snapshot, environment, left) == (subject.snapshot, subject.environment, subject.left)
            && is_from_it(&self.engine)
            && self.where_asked.as_ref().is_none_or(is_from_it)
    }
}

/// Why it is nobody's fault that these ended in two ways.
fn explain(unstable: &[TestName], moved: &[TestName]) -> String {
    let count = |tests: &[TestName], one: &str, many: &str| match tests {
        [] => None,
        [it] => Some(format!("{it} {one}")),
        all => Some(format!("{} tests {many}", all.len())),
    };
    let unstable = count(unstable, "changes its mind on the same source", "change their mind on the same source");
    let place = "in another way in the copy than where somebody asked";
    let moved = count(moved, &format!("ends {place}"), &format!("end {place}"));
    unstable.into_iter().chain(moved).collect::<Vec<_>>().join(", and ")
}

/// All that both sides have said about one question.
struct Said<'a> {
    /// At first, where somebody asked.
    engine: &'a Answer,
    /// At first, in the copy.
    stock: &'a Stock,
    reruns: &'a [Rerun],
    known: &'a BTreeSet<TestName>,
}

impl<'a> Said<'a> {
    /// What stock Rust said each time that it ran everything, after so many reruns. If it died, or did not get to the
    /// tests, it has said nothing.
    fn whole_runs(&self) -> impl Iterator<Item = (usize, &'a Answer)> {
        let all = iter::once(self.stock).chain(self.reruns.iter().map(|it| &it.stock)).enumerate();
        let whole = all.filter(move |(_, it)| it.subject.command == self.stock.subject.command);
        whole
            .map(|(after, it)| (after, &it.answer))
            .filter(|(_, it)| it.errors.is_empty() && says_nothing(it).is_none())
    }

    /// The tests that ended in two ways, in the order in which that was seen.
    fn doubts(&self) -> Doubts {
        let mut found: Vec<(usize, Difference)> = Vec::new();
        for (after, stock) in self.whole_runs() {
            let Comparison::DifferentBehaviour { tests } = compare(self.engine, stock) else { continue };
            for it in tests {
                if !found.iter().any(|(_, other)| other.test.meets(&it.test)) {
                    found.push((after, it));
                }
            }
        }
        Doubts(found.into_iter().map(|(after, it)| self.doubt(it, after)).collect())
    }

    /// What is known about a test that ended in two ways for the first time after so many reruns.
    fn doubt(&self, difference: Difference, after: usize) -> Doubt {
        let test = &difference.test;
        let in_copy = |side| InCopy::new(test, &self.stock.subject.command, self.reruns, side);
        let (engine, mut stock) = (in_copy(|it| &it.engine), in_copy(|it| &it.stock.answer));
        // It was in the copy from the beginning.
        stock.whole.insert(0, test.result_in(&self.stock.answer));

        let rounds = &self.reruns[after..];
        let ran = |first: Option<_>, side: fn(&Rerun) -> &Answer| {
            first.is_none() || rounds.iter().take(ROUNDS).all(|it| test.result_in(side(it)).is_some())
        };
        let ran_every_time = ran(difference.engine, |it| &it.engine) && ran(difference.stock, |it| &it.stock.answer);

        // What somebody only remembers did not happen there now.
        let ran_there = |answer: &Answer, end: Option<_>| end.filter(|_| !test.was_remembered_in(answer));
        let later = self.reruns.iter().filter_map(|it| it.where_asked.as_ref());
        let later = later.map(|it| ran_there(it, test.result_in(it)));
        let there: Ends = iter::once(ran_there(self.engine, difference.engine)).chain(later).collect();
        let flipped = changes(&there) || engine.changes() || stock.changes();
        let here = if engine.whole.is_empty() { engine.alone } else { engine.whole };
        // Once everything has passed together, a test that passed at all has passed. Until then the last time counts.
        let has_passed = stock.whole.contains(&Some(TestResult::Passed));
        let have_all = self.whole_runs().any(|(_, it)| it.outcome == Outcome::Passed);
        let failed_last = stock.whole.iter().flatten().last() == Some(&TestResult::Failed);
        Doubt {
            flipped,
            unstable: flipped || self.known.contains(test),
            is_moved: !flipped && changes(&[there, here].concat()),
            needs_others: difference.stock.is_some() && changes(&[stock.alone, vec![difference.stock]].concat()),
            fails: failed_last && !(has_passed && have_all),
            has_more_rounds: rounds.len() < ROUNDS,
            ran_every_time,
            difference,
        }
    }

    /// What stock Rust says in the end. What has failed and never passed fails. If there is nothing like that, it is
    /// what it said the first time that everything passed together, or the last time if there is none.
    fn in_the_end(&self) -> Answer {
        let has_passed = |test: &Test| {
            let name = TestName::from(test);
            self.whole_runs().any(|(_, it)| name.result_in(it) == Some(TestResult::Passed))
        };
        let has_failed = |it: &Test| it.result == TestResult::Failed;
        let fails = |it: &Test| has_failed(it) && !has_passed(it);
        if let Some((_, answer)) = self.whole_runs().find(|(_, it)| it.tests.iter().any(fails)) {
            let mut answer = answer.clone();
            for test in &mut answer.tests {
                if has_failed(test) && has_passed(test) {
                    test.result = TestResult::Passed;
                }
            }
            return answer;
        }
        let better = |best: &'a Answer, (_, next)| if best.outcome == Outcome::Passed { best } else { next };
        self.whole_runs().fold(&self.stock.answer, better).clone()
    }
}

/// A test that ended in two ways, and what running it again has shown.
struct Doubt {
    difference: Difference,
    /// One side has said both things about it, just now, in the same place and in the same way.
    flipped: bool,
    /// The same, now or some time ago.
    unstable: bool,
    /// The engine always says one thing about it where somebody asked, and the other one in the copy.
    is_moved: bool,
    /// On its own it ends in another way with stock Rust than when everything runs.
    needs_others: bool,
    /// As things stand, stock Rust fails it.
    fails: bool,
    /// It has not run again as often as it should.
    has_more_rounds: bool,
    /// It ran again each of those times, on each side where it had run.
    ran_every_time: bool,
}

/// All of them.
struct Doubts(Vec<Doubt>);

impl Doubts {
    fn names(&self, which: fn(&Doubt) -> bool) -> Vec<TestName> {
        self.0.iter().filter(|it| which(it)).map(|it| it.difference.test.clone()).collect()
    }

    /// What has to run before anybody can decide, or why nobody can. `answer` is what stock Rust says in the end.
    fn what_is_missing(&self, answer: &Answer, reruns: &[Rerun]) -> Option<Ruling> {
        let open = self.names(|it| it.is_open() && it.has_more_rounds);
        if !open.is_empty() && reruns.len() < MOST {
            let needs_all = self.0.iter().any(|it| it.is_open() && it.has_more_rounds && it.needs_others);
            return Some(if needs_all { Ruling::RunAllAgain(open) } else { Ruling::RunAgain(open) });
        }
        let is_unknown = |it: &&Doubt| it.is_open() && !it.unstable && (it.has_more_rounds || !it.ran_every_time);
        if let Some(it) = self.0.iter().find(is_unknown) {
            let why = format!("{} did not run again often enough on both sides", it.difference.test);
            return Some(Ruling::StillUnknown(why));
        }
        let moved = self.names(|it| it.is_moved);
        if answer.outcome != Outcome::Passed || moved.is_empty() {
            return None;
        }
        let is_sure = reruns.iter().any(|it| it.where_asked.is_some());
        Some(if is_sure { Ruling::DependsOnThePlace(moved) } else { Ruling::RunWhereAsked(moved) })
    }
}

impl Doubt {
    /// Whether running it again in the copy could still change what we say.
    fn is_open(&self) -> bool {
        self.fails || !self.unstable && !self.is_moved
    }
}

/// How a test ended each time in one place and in one way. `None` means that it did not run.
type Ends = Vec<Option<TestResult>>;

fn changes(ends: &Ends) -> bool {
    [TestResult::Passed, TestResult::Failed].iter().all(|it| ends.contains(&Some(*it)))
}

/// How a test ended each time that one side ran it in the copy.
struct InCopy {
    /// Without those of which nobody doubts.
    alone: Ends,
    /// With all that somebody asked for.
    whole: Ends,
}

impl InCopy {
    fn new(test: &TestName, command: &Command, reruns: &[Rerun], side: fn(&Rerun) -> &Answer) -> Self {
        let ends = |is_whole: bool| {
            let these = reruns.iter().filter(|it| (it.stock.subject.command == *command) == is_whole);
            these.map(|it| test.result_in(side(it))).collect()
        };
        Self { alone: ends(false), whole: ends(true) }
    }

    fn changes(&self) -> bool {
        changes(&self.alone) || changes(&self.whole)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::examples::{about, at, says};
    use crate::verdict::{STOCK, Word};

    fn stock(words: &str) -> Stock {
        let (command, words) = words.strip_prefix("alone ").map_or(("test", words), |it| ("test one", it));
        Stock::new(about(command), says(STOCK, words), "1.0").unwrap()
    }

    fn name(text: &str) -> TestName {
        TestName::from(&says("fast", &format!("{text}+")).tests[0])
    }

    /// What is decided after these reruns, each one as `engine | stock`, or `engine | stock | engine where they asked`.
    /// With `alone` before what stock says, only the tests in doubt ran.
    fn ruling(engine: &str, stock_says: &str, reruns: &[&str], known: &[&str]) -> Ruling {
        let verdict = Verdict::answered(about("test"), says("fast", engine), at(1));
        let rerun = |it: &&str| {
            let words: Vec<_> = it.split('|').map(str::trim).collect();
            let where_asked = words.get(2).map(|it| says("fast", it));
            Rerun { engine: says("fast", words[0]), stock: stock(words[1]), where_asked }
        };
        let reruns: Vec<_> = reruns.iter().map(rerun).collect();
        let known = known.iter().map(|it| name(it)).collect();
        judge(&verdict, &stock(stock_says), &reruns, &known, at(2)).unwrap()
    }

    fn settled(ruling: Ruling) -> (Verdict, Vec<TestName>) {
        match ruling {
            Ruling::Settled { verdict, flipped } => (verdict, flipped),
            other => panic!("expected an end, got {other:?}"),
        }
    }

    fn word(ruling: Ruling) -> Word {
        settled(ruling).0.word()
    }

    #[test]
    fn what_agrees_is_confirmed() {
        let (verdict, flipped) = settled(ruling("a+ b-", "a+ b-", &[], &[]));
        assert_eq!(verdict.word(), Word::ConfirmedFail);
        assert_eq!(verdict.comparison(), Some(&Comparison::Agreement));
        assert_eq!((verdict.answered_at(), verdict.settled_at()), (at(1), Some(at(2))));
        assert_eq!(verdict.last(), &says(STOCK, "a+ b-"), "in the words of stock Rust");
        assert!(flipped.is_empty());
        assert_eq!(word(ruling("a+", "a+", &[], &[])), Word::ConfirmedPass);
        assert_eq!(word(ruling("a+", "a+ b+", &[], &[])), Word::ConfirmedPass, "what the engine leaves out passes");
        for stock in ["E0308@lib.rs:3", "E0308@lib.rs:3 E0382@lib.rs:8", "E0502@lib.rs:9"] {
            assert_eq!(word(ruling("E0308@lib.rs:3", stock, &[], &[])), Word::ConfirmedFail, "{stock}");
        }
    }

    #[test]
    fn a_compiler_is_not_asked_twice() {
        for (engine, stock) in [("a+", "E0502@lib.rs:9"), ("a-", "E0502@lib.rs:9"), ("E0308@lib.rs:3", "a+")] {
            let (verdict, _) = settled(ruling(engine, stock, &[], &[]));
            assert_eq!(verdict.word(), Word::Contradicted);
            assert_eq!(verdict.last(), &says(STOCK, stock));
        }
    }

    #[test]
    fn a_difference_between_tests_needs_every_round() {
        let same = "a+ b+ | a+ b-";
        for reruns in [&[][..], &[same], &[same, same]] {
            assert_eq!(ruling("a+ b+", "a+ b-", reruns, &[]), Ruling::RunAgain(vec![name("b")]));
        }
        let (verdict, flipped) = settled(ruling("a+ b+", "a+ b-", &[same; 3], &[]));
        assert_eq!(verdict.word(), Word::Contradicted);
        assert_eq!(verdict.why().as_deref(), Some("b passes with fast and fails with stock Rust"));
        assert!(flipped.is_empty());
        assert_eq!(word(ruling("a+ b-", "a+", &["b- |"; 3], &[])), Word::Contradicted, "stock never runs it");
        for (what, engine, stock) in [
            ("it only fails with the engine", "a+ b-", "a+ b+"),
            ("the engine leaves out one that fails", "a+", "a+ b-"),
            ("the engine goes on remembering that it passed", "a+ b=", "a+ b-"),
            ("a program only crashes with the engine", "lib/*- cli/c+", "lib/a+ lib/b+ cli/c+"),
        ] {
            let same = format!("{engine} | {stock}");
            assert_eq!(word(ruling(engine, stock, &[same.as_str(); 3], &[])), Word::Contradicted, "{what}");
        }
    }

    #[test]
    fn a_test_that_changes_its_mind_is_nobodys_fault() {
        for (engine, stock, rerun) in [
            ("a+ b+", "a+ b-", "b+ | b+"),
            ("a+ b+", "a+ b-", "b- | b+"),
            ("a+ b-", "a+ b+", "b+ | b+ | b+"),
            ("a+ b-", "a+ b+", "b- | b-"),
        ] {
            let (verdict, flipped) = settled(ruling(engine, stock, &[rerun], &[]));
            assert_eq!(verdict.word(), Word::ConfirmedPass, "{engine}, {stock}, {rerun}");
            assert_eq!((verdict.unstable(), &flipped[..]), (&[name("b")][..], &[name("b")][..]));
            assert_eq!(verdict.why().as_deref(), Some("b changes its mind on the same source"));
            assert!(verdict.last().tests.iter().all(|it| it.result == TestResult::Passed), "it did pass once");
            assert!(matches!(verdict.comparison(), Some(Comparison::SameConclusion { .. })), "and it proves nothing");
        }
    }

    #[test]
    fn what_only_fails_in_the_copy_fails_and_says_so() {
        for rerun in ["b- | b-", "b- | alone b-"] {
            assert_eq!(ruling("a+ b+", "a+ b-", &[rerun], &[]), Ruling::RunAgain(vec![name("b")]), "it may pass yet");
            let (verdict, flipped) = settled(ruling("a+ b+", "a+ b-", &[rerun; 3], &[]));
            assert_eq!((verdict.word(), verdict.last()), (Word::ConfirmedFail, &says(STOCK, "a+ b-")));
            assert_eq!(verdict.failed_only_in_copy(), [name("b")]);
            let nobody_changed = (&flipped[..], verdict.unstable(), verdict.badly_remembered());
            assert_eq!(nobody_changed, (&[][..], &[][..], vec![]), "or it would be hidden from now on");
            assert_eq!(verdict.why().unwrap(), "b ends in another way in the copy than where somebody asked");
            assert!(matches!(verdict.comparison(), Some(Comparison::SameConclusion { .. })), "it is nobody's fault");
            assert!(verdict.misled(Word::ProvisionalPass), "whoever believed that it passed has to know");
        }
        let (verdict, _) = settled(ruling("a+ b+", "a- b-", &["a+ b- | a- b-"; 3], &[]));
        assert_eq!(verdict.why().unwrap(), "a passes with fast and fails with stock Rust", "that one is its fault");
        let (verdict, _) = settled(ruling("a+ b+ c+", "a- b- c-", &["a+ b- c- | a+ b- c-"; 3], &[]));
        let place = "2 tests end in another way in the copy than where somebody asked";
        assert_eq!(verdict.why().unwrap(), format!("a changes its mind on the same source, and {place}"));
    }

    /// Stock Rust has not seen it fail, and it does not pass where somebody works.
    #[test]
    fn what_only_fails_where_somebody_asked_is_not_decided_in_the_copy() {
        for passes in ["b+ | b+", "b+ | alone b+"] {
            let then = |it: &str| ruling("a+ b-", "a+ b+", &[&format!("{passes} | {it}")], &[]);
            assert_eq!(ruling("a+ b-", "a+ b+", &[passes], &[]), Ruling::RunWhereAsked(vec![name("b")]));
            for again in ["a+ b-", "?killed", "a+ b="] {
                assert_eq!(then(again), Ruling::DependsOnThePlace(vec![name("b")]), "{again}");
            }
            let (verdict, flipped) = settled(then("a+ b+"));
            assert_eq!((verdict.word(), flipped), (Word::ConfirmedPass, vec![name("b")]), "it changed there");
        }
        let (verdict, flipped) = settled(ruling("a- b-", "a- b+", &["a- b+ | a- b+"], &[]));
        assert_eq!((verdict.word(), flipped), (Word::ConfirmedFail, vec![]), "whatever happens with that one");
        assert_eq!(verdict.failed_only_in_copy(), []);
    }

    /// Another test leaves something behind, for example. What was asked is how all of them end together.
    #[test]
    fn a_test_only_changes_its_mind_in_one_way() {
        let after = |reruns: &[&str], known: &[&str]| ruling("a+ b+", "a+ b-", reruns, known);
        let (alone, both, only_stock) = ("b+ | alone b+", "a+ b- | a+ b-", "a+ b+ | a+ b-");
        for known in [&[][..], &["b"]] {
            for reruns in [&[alone][..], &[alone, both], &[alone, only_stock]] {
                assert_eq!(after(reruns, known), Ruling::RunAllAgain(vec![name("b")]), "{reruns:?}");
            }
            let (verdict, flipped) = settled(after(&[alone, "a+ b+ | a+ b+"], known));
            assert_eq!((verdict.word(), flipped), (Word::ConfirmedPass, vec![name("b")]), "now it did");
        }
        let (verdict, flipped) = settled(after(&[alone, only_stock, only_stock], &[]));
        assert_eq!((verdict.word(), flipped), (Word::Contradicted, vec![]), "it fails, and the engine hides that");
        assert_eq!(verdict.last().outcome, Outcome::Failed);
        let (verdict, flipped) = settled(after(&[alone, both, both], &[]));
        assert_eq!((verdict.word(), flipped), (Word::ConfirmedFail, vec![]));
        assert_eq!(verdict.failed_only_in_copy(), [name("b")]);
        let (verdict, flipped) = settled(after(&["b- | alone b-", "b- | alone b+", both], &[]));
        assert_eq!((verdict.word(), flipped), (Word::ConfirmedFail, vec![name("b")]), "on its own it changes its mind");

        let after = |reruns: &[&str]| ruling("a+ b-", "a+ b+", reruns, &[]);
        let alone = "b- | alone b-";
        assert_eq!(after(&[alone]), Ruling::RunAllAgain(vec![name("b")]), "it needs what another one leaves");
        assert_eq!(after(&[alone, "a+ b+ | a+ b+"]), Ruling::RunWhereAsked(vec![name("b")]));
        assert_eq!(word(after(&[alone, "a+ b- | a+ b+", "a+ b- | a+ b+"])), Word::Contradicted);
    }

    #[test]
    fn an_unstable_test_that_stock_never_passes_fails() {
        let reruns = ["b- | b-", "b+ | b-", "b- | b-"];
        assert_eq!(ruling("a+ b+", "a+ b-", &reruns[..2], &[]), Ruling::RunAgain(vec![name("b")]), "it may pass yet");
        let (verdict, flipped) = settled(ruling("a+ b+", "a+ b-", &reruns, &[]));
        assert_eq!(verdict.word(), Word::ConfirmedFail);
        assert_eq!(flipped, [name("b")]);
        assert!(verdict.misled(Word::ProvisionalPass), "whoever believed that it passed has to know");
    }

    /// It said how the test had ended with another source.
    #[test]
    fn what_an_engine_remembers_is_no_change_of_mind() {
        let (verdict, flipped) = settled(ruling("a+ b=", "a+ b-", &["b- | b-"; 3], &[]));
        assert_eq!((verdict.word(), flipped), (Word::Contradicted, vec![]), "it was wrong, and nobody changed");
        assert_eq!(verdict.badly_remembered(), [name("b")]);
        let (verdict, flipped) = settled(ruling("a+ b=", "a+ b-", &["b- | b+"], &[]));
        assert_eq!((verdict.word(), flipped), (Word::ConfirmedPass, vec![name("b")]), "stock Rust changed");
        let (verdict, flipped) = settled(ruling("a+ b=", "a+ b-", &["b- | b-", "b+ | b-", "b- | b-"], &[]));
        assert_eq!((verdict.word(), flipped), (Word::ConfirmedFail, vec![name("b")]), "the engine changed");
        assert_eq!(verdict.badly_remembered(), []);
        let (verdict, _) = settled(ruling("a= b+", "a+ b-", &["b+ | b-"; 3], &[]));
        assert_eq!((verdict.word(), verdict.badly_remembered()), (Word::Contradicted, vec![]), "nothing to remember");
        let never = Ruling::StillUnknown("b did not run again often enough on both sides".into());
        assert_eq!(ruling("a+ b=", "a+ b-", &["?killed | b-"; 3], &[]), never);
    }

    #[test]
    fn a_test_known_to_be_unstable_is_no_evidence() {
        assert_eq!(word(ruling("a+ b-", "a+ b+", &[], &["b"])), Word::ConfirmedPass, "stock passed it at once");
        assert_eq!(ruling("a+ b+", "a+ b-", &[], &["b"]), Ruling::RunAgain(vec![name("b")]));
        let (verdict, flipped) = settled(ruling("a+ b+", "a+ b-", &["b+ | b+"], &["b"]));
        assert_eq!((verdict.word(), flipped), (Word::ConfirmedPass, vec![name("b")]));
        let (verdict, flipped) = settled(ruling("a+ b+", "a+ b-", &["b+ | b-"; 3], &["b"]));
        assert_eq!(verdict.word(), Word::ConfirmedFail, "not contradicted, and not a pass either");
        assert!(flipped.is_empty(), "nothing new about it");
        assert_eq!(verdict.failed_only_in_copy(), [], "nobody knows where it fails");
        assert_eq!(word(ruling("a+ b-", "a+", &[], &["b"])), Word::ConfirmedPass, "stock never runs it");
    }

    #[test]
    fn a_failure_that_both_see_counts_even_if_the_test_is_unstable() {
        assert_eq!(word(ruling("a+ b-", "a+ b-", &[], &["b"])), Word::ConfirmedFail);
        assert_eq!(word(ruling("a- b-", "a+ b-", &["a+ b- | a+ b- | a+ b-"], &["b"])), Word::ConfirmedFail);
    }

    #[test]
    fn an_unstable_test_does_not_hide_another() {
        let (verdict, flipped) = settled(ruling("a+ b+", "a- b-", &["a+ b- | a- b+", "a+ | a-", "a+ | a-"], &[]));
        assert_eq!(verdict.word(), Word::Contradicted);
        assert_eq!(verdict.why().as_deref(), Some("a passes with fast and fails with stock Rust"));
        assert_eq!(flipped, [name("b")]);
        let again = ruling("a+ b+", "a- b-", &["a+ b- | a- b+"], &[]);
        assert_eq!(again, Ruling::RunAgain(vec![name("a")]), "only what is still in doubt");
    }

    #[test]
    fn whole_programs_and_whole_runs_can_change_their_mind_too() {
        let (verdict, flipped) = settled(ruling("lib/*- cli/c+", "lib/a+ cli/c+", &["lib/*+ | lib/a+ | lib/*+"], &[]));
        assert_eq!((verdict.word(), flipped), (Word::ConfirmedPass, vec![name("lib/*")]));
        let (verdict, flipped) = settled(ruling("a+", "a+ !", &["a+ | a+"], &[]));
        assert_eq!(verdict.word(), Word::ConfirmedPass);
        assert!(flipped.is_empty(), "remembering that everything is unstable would hide everything");
    }

    #[test]
    fn a_program_that_crashes_when_a_test_runs_again_fails_it() {
        assert_eq!(word(ruling("lib/a+", "lib/a-", &["lib/a+ | lib/*-"; 3], &[])), Word::Contradicted);
    }

    #[test]
    fn what_could_not_run_again_decides_nothing() {
        for again in ["b+ | ?killed", "?killed | b-", "?killed | ?killed", "b+ | a+", "E0308@lib.rs:3 | b-"] {
            let expected = Ruling::StillUnknown("b did not run again often enough on both sides".into());
            assert_eq!(ruling("a+ b+", "a+ b-", &[again; 3], &[]), expected, "{again}");
        }
    }

    #[test]
    fn one_time_that_it_could_not_run_again_is_enough_to_decide_nothing() {
        let never = Ruling::StillUnknown("b did not run again often enough on both sides".into());
        for (runs, cannot) in [("b+ | alone b-", "?killed | alone b-"), ("b+ | b-", "?killed | b-")] {
            for at in 0..3 {
                let mut reruns = [runs; 3];
                reruns[at] = cannot;
                assert_eq!(ruling("a+ b+", "a+ b-", &reruns, &[]), never, "{reruns:?}");
            }
        }
        // There is no doubt about the first one.
        assert_eq!(ruling("a+ b+", "a- b-", &["a+ | a- b-"; 3], &[]), never);
    }

    #[test]
    fn what_was_asked_in_the_end_where_somebody_works_counts() {
        let then = |it: &str| ruling("a+ b-", "a+ b+", &["b- | alone b-", &format!("a+ b+ | a+ b+ | {it}")], &[]);
        assert_eq!(then("a+ b-"), Ruling::DependsOnThePlace(vec![name("b")]));
        let (verdict, flipped) = settled(then("a+ b+"));
        assert_eq!((verdict.word(), flipped), (Word::ConfirmedPass, vec![name("b")]), "it changed there");
    }

    #[test]
    fn one_that_needs_the_others_is_enough_to_run_them_all() {
        let both = Ruling::RunAllAgain(vec![name("a"), name("b")]);
        assert_eq!(ruling("a+ b+", "a- b-", &["a+ b+ | alone a- b+"], &[]), both);
    }

    #[test]
    fn stock_rust_fails_for_as_long_as_one_test_never_passed() {
        assert_eq!(word(ruling("a+ b+", "a- b+", &["a+ | a+"], &[])), Word::ConfirmedPass, "the first one did");
        for (engine, stock) in [("a- b+", "a- b-"), ("b+ c-", "b- c-")] {
            let (verdict, _) = settled(ruling(engine, stock, &[&format!("{engine} | {engine}")], &[]));
            assert_eq!((verdict.word(), verdict.last()), (Word::ConfirmedFail, &says(STOCK, engine)));
        }
        // It is not there any more, and nobody has seen it pass.
        assert_eq!(word(ruling("a+ b+", "a- b-", &["b+ | b+"; 3], &["a"])), Word::ConfirmedFail);
        assert_eq!(
            ruling("a+ b+", "a- b-", &["b+ | b+"], &["a"]),
            Ruling::RunAgain(vec![name("a")]),
            "it may pass yet"
        );
    }

    #[test]
    fn an_ignored_test_does_not_take_a_pass_away() {
        let (verdict, _) = settled(ruling("a+ b~", "a- b~", &["a+ b~ | a+ b~"], &[]));
        assert_eq!((verdict.word(), verdict.last()), (Word::ConfirmedPass, &says(STOCK, "a+ b~")));
    }

    /// Whoever asked wants to know which tests failed, and not that somebody ended the last run.
    #[test]
    fn a_run_that_got_to_no_test_is_not_what_stock_rust_says_in_the_end() {
        for nothing in ["?killed", "E0308@lib.rs:3"] {
            let again = format!("a+ b+ | {nothing}");
            let reruns = ["a+ b+ | a+ b-", &again, &again, &again];
            let (verdict, _) = settled(ruling("a+ b+", "a- b+", &reruns, &[]));
            assert_eq!((verdict.word(), verdict.last()), (Word::ConfirmedFail, &says(STOCK, "a+ b-")), "{nothing}");
        }
    }

    #[test]
    fn a_round_for_another_test_is_none_of_its_own() {
        let both = "one/a+ two/b+ | one/a- two/b-";
        let reruns = [both, both, both, "two/b+ | alone two/b-"];
        let (verdict, _) = settled(ruling("one/a+ two/b+", "one/a-", &reruns, &[]));
        assert_eq!(verdict.word(), Word::Contradicted);
        assert_eq!(verdict.why().unwrap(), "one: a passes with fast and fails with stock Rust, and 1 more differ");
    }

    /// `cargo test` stops at the first program with a test that fails. Those after it run for the first time when
    /// everything runs again.
    #[test]
    fn what_stock_rust_only_sees_later_counts_too() {
        let after = |engine: &str, reruns: &[&str]| ruling(engine, "one/a-", reruns, &[]);
        let alone = "one/a+ | alone one/a+";
        let (verdict, flipped) = settled(after("one/a+ two/b-", &[alone, "one/a+ two/b- | one/a+ two/b-"]));
        assert_eq!((verdict.word(), flipped), (Word::ConfirmedFail, vec![name("one/a")]), "both have seen it fail");
        assert_eq!(verdict.last(), &says(STOCK, "one/a+ two/b-"));

        for (engine, stock, passes) in [("+", "-", false), ("-", "+", true)] {
            let (first, all) = (format!("one/a+ two/b{engine}"), format!("one/a+ two/b{stock}"));
            let (again, only) = (format!("{first} | {all}"), format!("two/b{engine} | alone two/b{stock}"));
            let mut reruns = vec![alone, &again];
            for _ in 0..ROUNDS {
                assert_eq!(after(&first, &reruns), Ruling::RunAgain(vec![name("two/b")]), "with rounds of its own");
                reruns.push(&only);
            }
            let (verdict, flipped) = settled(after(&first, &reruns));
            assert_eq!((verdict.word(), flipped), (Word::Contradicted, vec![name("one/a")]));
            assert!(verdict.why().unwrap().starts_with("two: b "), "{:?}", verdict.why());
            assert_eq!((verdict.last(), verdict.last().outcome == Outcome::Passed), (&says(STOCK, &all), passes));
        }
    }

    /// Nobody has seen the command pass if each time another one fails.
    #[test]
    fn a_pass_is_one_run_of_stock_rust_in_which_everything_passed() {
        let after = |reruns: &[&str]| ruling("a+ b+", "a- b+", reruns, &[]);
        let both = vec![name("a"), name("b")];
        let (alone, other, alone_too) = ("a+ | alone a+", "a+ b+ | a+ b-", "b+ | alone b+");
        assert_eq!(after(&[alone, other]), Ruling::RunAgain(vec![name("b")]));
        assert_eq!(after(&[alone, other, alone_too]), Ruling::RunAllAgain(vec![name("b")]));
        let (verdict, flipped) = settled(after(&[alone, other, alone_too, "a+ b+ | a+ b+"]));
        assert_eq!((verdict.word(), verdict.last()), (Word::ConfirmedPass, &says(STOCK, "a+ b+")));
        assert_eq!((verdict.unstable(), flipped), (&both[..], both.clone()));

        let (verdict, flipped) = settled(after(&[alone, other, alone_too, "a+ b+ | a- b+"]));
        assert_eq!((verdict.word(), verdict.last()), (Word::ConfirmedFail, &says(STOCK, "a- b+")));
        assert_eq!((verdict.why().unwrap(), flipped), ("2 tests change their mind on the same source".into(), both));
    }

    #[test]
    fn if_each_time_another_test_fails_it_ends_too() {
        let programs = ["one", "two", "three", "four"];
        let until = |last: usize| {
            let passes = |it: &&str| format!("{it}/a+ ");
            let passed: String = programs[..last].iter().map(passes).collect();
            format!("{passed}{}/a-", programs[last])
        };
        let all: String = programs.iter().map(|it| format!("{it}/a+ ")).collect();
        let mut reruns = Vec::new();
        for (at, program) in programs.iter().enumerate().take(MOST / 2) {
            let after = |reruns: &[String]| {
                let reruns: Vec<_> = reruns.iter().map(String::as_str).collect();
                ruling(&all, &until(0), &reruns, &[])
            };
            let test = vec![name(&format!("{program}/a"))];
            assert_eq!(after(&reruns), Ruling::RunAgain(test.clone()));
            reruns.push(format!("{program}/a+ | alone {program}/a+"));
            assert_eq!(after(&reruns), Ruling::RunAllAgain(test));
            reruns.push(format!("{all} | {}", until(at + 1)));
        }
        let reruns: Vec<_> = reruns.iter().map(String::as_str).collect();
        let too_few = Ruling::StillUnknown("four: a did not run again often enough on both sides".into());
        assert_eq!(ruling(&all, &until(0), &reruns, &[]), too_few);
    }

    /// Whoever runs again only for another one does not have to have it.
    #[test]
    fn what_is_decided_does_not_have_to_run_again() {
        let then = |it: &str| {
            let reruns = ["a- b+ | alone a+ b+", "a- | alone a+", &format!("a- | alone a+{it}")];
            ruling("a- b-", "a+ b+", &reruns, &[])
        };
        assert_eq!(then(""), Ruling::RunWhereAsked(vec![name("b")]), "it passes in the copy");
        assert_eq!(then(" | a- b-"), Ruling::DependsOnThePlace(vec![name("b")]));
        assert_eq!(word(then(" | a- b+")), Word::Contradicted, "the other one always fails");
    }

    #[test]
    fn two_programs_can_have_tests_with_the_same_name() {
        let same = "one/a- two/a+ | one/a- two/a-";
        let (verdict, flipped) = settled(ruling("one/a- two/a+", "one/a- two/a-", &[same; 3], &[]));
        assert_eq!(
            (verdict.word(), flipped),
            (Word::Contradicted, vec![]),
            "the second one never failed with the engine"
        );
    }

    #[test]
    fn without_an_answer_from_stock_everything_stays_as_it_was() {
        for engine in ["a+", "?crashed"] {
            assert_eq!(
                ruling(engine, "?killed", &[], &[]),
                Ruling::StillUnknown("stock Rust did not answer: killed".into())
            );
        }
    }

    #[test]
    fn what_no_engine_could_answer_is_confirmed_by_stock_alone() {
        let (verdict, _) = settled(ruling("?crashed", "a+ b-", &[], &[]));
        assert_eq!((verdict.word(), verdict.comparison()), (Word::ConfirmedFail, None));
        assert_eq!(verdict.engine().unwrap().outcome, Outcome::Unanswered("crashed".into()));
    }

    #[test]
    fn nothing_is_settled_twice() {
        let (verdict, _) = settled(ruling("a+", "a+", &[], &[]));
        let again = judge(&verdict, &stock("a-"), &[], &BTreeSet::new(), at(3));
        assert_eq!(again, Err(Refused::NotFrom(Word::ConfirmedPass)));
    }

    #[test]
    fn an_answer_about_something_else_settles_nothing() {
        let verdict = Verdict::answered(about("test"), says("fast", "a+"), at(1));
        let judged = |stock: Stock, reruns: &[Rerun]| judge(&verdict, &stock, reruns, &BTreeSet::new(), at(2));
        let narrow = Stock::new(about("test one"), says(STOCK, "a+"), "1.0").unwrap();
        assert_eq!(judged(narrow.clone(), &[]), Err(Refused::SomethingElse), "part of the tests is not the tests");

        let rerun = Rerun { engine: says("fast", "a+"), stock: narrow, where_asked: None };
        assert!(judged(stock("a-"), std::slice::from_ref(&rerun)).is_ok(), "to run again, a smaller command will do");
        let nobody = Answer { engine: None, ..says("fast", "?killed") };
        for nameless in [
            Rerun { engine: nobody.clone(), ..rerun.clone() },
            Rerun { where_asked: Some(nobody.clone()), ..rerun.clone() },
        ] {
            assert!(judged(stock("a-"), &[nameless]).is_ok(), "it died before it said who it was");
        }
        assert_eq!(
            judged(stock("a-"), &[Rerun { engine: says("other", "a+"), ..rerun.clone() }]),
            Err(Refused::SomethingElse)
        );
        assert_eq!(
            judged(stock("a-"), &[Rerun { where_asked: Some(says("other", "a+")), ..rerun.clone() }]),
            Err(Refused::SomethingElse)
        );
        let mut elsewhere = rerun.clone();
        elsewhere.stock.subject.snapshot = about("test").environment;
        for reruns in [vec![elsewhere.clone()], vec![rerun.clone(), elsewhere.clone()], vec![elsewhere, rerun]] {
            assert_eq!(judged(stock("a-"), &reruns), Err(Refused::SomethingElse));
        }
    }
}
