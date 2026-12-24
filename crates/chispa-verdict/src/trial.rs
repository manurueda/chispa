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
//! What an engine remembers from another source (`cached`) is not a run of this one. So if it runs now and says something
//! else, and always the same, it has not changed its mind: what it remembered was wrong.
//!
//! What stock Rust says in the end is what counts for whoever asked. A test that it passed at least once passes, as
//! with other tools that try again, if everything ran that time. One that it never passed fails, also if it is unstable:
//! that mark can take the blame off an engine, and it can never turn a failure into a pass.
//!
//! What a compiler refuses is not tried again. Compilers do not change their mind.

use std::collections::BTreeSet;

use chispa_engine::{Answer, Outcome, TestResult};

use crate::compare::{Comparison, Difference, TestName, compare, says_nothing};
use crate::kept::Kept;
use crate::time::Time;
use crate::verdict::{Command, Record, Refused, State, Stock, Verdict};

/// How often both sides run a test again before we believe that they differ. The worst case is a test that fails half
/// of the time: it looks stable, and different, once in 64.
pub const ROUNDS: usize = 3;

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
    let fits = |it: &Rerun| {
        let source = (it.stock.subject.snapshot, it.stock.subject.environment);
        // One that died before saying who it was is of no use, but it is not somebody else.
        source == (subject.snapshot, subject.environment)
            && it.where_asked.iter().chain([&it.engine]).all(|it| it.engine.is_none() || it.engine == engine.0.engine)
    };
    if stock.subject != *subject || !reruns.iter().all(fits) {
        return Err(Refused::SomethingElse);
    }
    if let Some(reason) = says_nothing(&stock.answer) {
        return Ok(Ruling::StillUnknown(reason));
    }

    let settled = |state, flipped| {
        let verdict = Verdict::new(Record { subject: subject.clone(), at: verdict.0.at, state });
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
    let differences = match compare(&engine.0, &answer) {
        Comparison::DifferentBehaviour { tests } => tests,
        Comparison::NotComparable { reason } => return Ok(Ruling::StillUnknown(reason)),
        same @ (Comparison::Agreement | Comparison::SameConclusion { .. }) => {
            return settled(confirmed(answer, Some(same), Vec::new(), Vec::new()), Vec::new());
        }
        wrong @ (Comparison::TooPermissive { .. } | Comparison::TooStrict { .. }) => {
            return settled(contradicted(answer, wrong), Vec::new());
        }
    };

    let doubt = |it| Doubt::new(it, &engine.0, &subject.command, reruns, known);
    let doubts: Vec<_> = differences.into_iter().map(doubt).collect();
    let names = |which: fn(&Doubt) -> bool| -> Vec<TestName> {
        doubts.iter().filter(|it| which(it)).map(|it| it.difference.test.clone()).collect()
    };
    let open = names(Doubt::is_open);
    if !open.is_empty() && reruns.len() < ROUNDS {
        let needs_all = doubts.iter().any(|it| it.is_open() && it.needs_others);
        return Ok(if needs_all { Ruling::RunAllAgain(open) } else { Ruling::RunAgain(open) });
    }
    if let Some(it) = doubts.iter().find(|it| !it.unstable && !it.complete) {
        return Ok(Ruling::StillUnknown(format!("{} could not run again on both sides", it.difference.test)));
    }
    let answer = in_the_end(answer, &names(|it| it.passed));
    let (unstable, moved) = (names(|it| it.unstable), names(|it| it.is_moved));
    if answer.outcome == Outcome::Passed && !moved.is_empty() {
        let is_sure = reruns.iter().any(|it| it.where_asked.is_some());
        return Ok(if is_sure { Ruling::DependsOnThePlace(moved) } else { Ruling::RunWhereAsked(moved) });
    }
    // If everything were remembered as unstable, nothing would ever count again.
    let flipped = names(|it| it.flipped && !it.difference.test.is_everything());
    let only_in_copy = names(|it| it.is_moved && it.difference.stock == Some(TestResult::Failed));
    let is_real = |it: &Doubt| !it.unstable && !it.is_moved;
    let tests: Vec<_> = doubts.into_iter().filter(is_real).map(|it| it.difference).collect();
    if tests.is_empty() {
        let why = explain(&unstable, &moved);
        settled(confirmed(answer, Some(Comparison::SameConclusion { why }), unstable, only_in_copy), flipped)
    } else {
        settled(contradicted(answer, Comparison::DifferentBehaviour { tests }), flipped)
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
    /// Stock Rust has passed it at least once when everything ran.
    passed: bool,
    /// It ran again every time, on each side where it had run.
    complete: bool,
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

    fn ran_every_time(&self) -> bool {
        self.alone.iter().chain(&self.whole).all(Option::is_some)
    }

    fn changes(&self) -> bool {
        changes(&self.alone) || changes(&self.whole)
    }
}

impl Doubt {
    fn new(
        difference: Difference,
        first: &Answer,
        command: &Command,
        reruns: &[Rerun],
        known: &BTreeSet<TestName>,
    ) -> Self {
        let test = &difference.test;
        let in_copy = |side| InCopy::new(test, command, reruns, side);
        let (engine, mut stock) = (in_copy(|it| &it.engine), in_copy(|it| &it.stock.answer));
        let is_complete = |first: Option<_>, later: &InCopy| first.is_none() || later.ran_every_time();
        let complete = is_complete(difference.engine, &engine) && is_complete(difference.stock, &stock);
        // It was in the copy from the beginning.
        stock.whole.push(difference.stock);

        // What somebody only remembers did not happen there now.
        let ran = |answer: &Answer, end: Option<_>| end.filter(|_| !test.was_remembered_in(answer));
        let later = reruns.iter().filter_map(|it| it.where_asked.as_ref()).map(|it| ran(it, test.result_in(it)));
        let there: Ends = [ran(first, difference.engine)].into_iter().chain(later).collect();
        let flipped = changes(&there) || engine.changes() || stock.changes();
        let here = if engine.whole.is_empty() { engine.alone } else { engine.whole };
        Self {
            flipped,
            unstable: flipped || known.contains(test),
            is_moved: !flipped && changes(&[there, here].concat()),
            needs_others: difference.stock.is_some() && changes(&[stock.alone, vec![difference.stock]].concat()),
            passed: stock.whole.contains(&Some(TestResult::Passed)),
            complete,
            difference,
        }
    }

    /// Whether running it again in the copy could still change what we say.
    fn is_open(&self) -> bool {
        let may_pass_yet = self.difference.stock == Some(TestResult::Failed) && !self.passed;
        may_pass_yet || !self.unstable && !self.is_moved
    }
}

/// What stock Rust says in the end, if these passed at least once.
fn in_the_end(mut answer: Answer, passed: &[TestName]) -> Answer {
    let fails = |it: &Answer| it.tests.iter().any(|it| it.result == TestResult::Failed);
    let has_a_reason = fails(&answer) || passed.iter().any(TestName::is_everything);
    for test in &mut answer.tests {
        if test.result == TestResult::Failed && passed.iter().any(|it| it.covers(test)) {
            test.result = TestResult::Passed;
        }
    }
    if answer.outcome == Outcome::Failed && has_a_reason && !fails(&answer) {
        answer.outcome = Outcome::Passed;
        // No command has ended like this.
        answer.exit_code = None;
    }
    answer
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
        assert_eq!(word(ruling("E0308@lib.rs:3", "E0502@lib.rs:9", &[], &[])), Word::ConfirmedFail);
    }

    #[test]
    fn a_compiler_is_not_asked_twice() {
        for (engine, stock) in [("a+", "E0502@lib.rs:9"), ("E0308@lib.rs:3", "a+")] {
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
        let (verdict, flipped) = settled(ruling("a- b-", "a- b+", &["b+ | b+"], &[]));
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
        let never = Ruling::StillUnknown("b could not run again on both sides".into());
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
    }

    #[test]
    fn a_failure_that_both_see_counts_even_if_the_test_is_unstable() {
        assert_eq!(word(ruling("a+ b-", "a+ b-", &[], &["b"])), Word::ConfirmedFail);
        assert_eq!(word(ruling("a- b-", "a+ b-", &["a+ | a+ | a+"], &["b"])), Word::ConfirmedFail);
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
        for reruns in [["b+ | ?killed"; 3], ["?killed | b-"; 3], ["b+ | a+"; 3], ["E0308@lib.rs:3 | b-"; 3]] {
            let expected = Ruling::StillUnknown("b could not run again on both sides".into());
            assert_eq!(ruling("a+ b+", "a+ b-", &reruns, &[]), expected, "{reruns:?}");
        }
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
        assert_eq!(
            judged(stock("a-"), &[Rerun { engine: says("other", "a+"), ..rerun.clone() }]),
            Err(Refused::SomethingElse)
        );
        assert_eq!(
            judged(stock("a-"), &[Rerun { where_asked: Some(says("other", "a+")), ..rerun.clone() }]),
            Err(Refused::SomethingElse)
        );
        let mut elsewhere = rerun;
        elsewhere.stock.subject.snapshot = about("test").environment;
        assert_eq!(judged(stock("a-"), &[elsewhere]), Err(Refused::SomethingElse));
    }
}
