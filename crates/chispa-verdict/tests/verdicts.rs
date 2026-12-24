//! Many situations and what has to be said in each one. If a rule changes, this table is where it shows.

use std::collections::BTreeSet;

// `examples` finds `time` and `verdict` here too.
use chispa_verdict::{compare, time, trial, verdict};
use compare::{Comparison, TestName};
use examples::{about, at, says};
use trial::{ROUNDS, Rerun, Ruling, judge};
use verdict::{STOCK, Stock, Verdict, Word};

#[path = "../src/examples.rs"]
#[allow(dead_code, reason = "the other tests need more of it")]
mod examples;

/// What happens, in the notation of `examples`, and what we say.
struct Situation {
    name: &'static str,
    /// What the fast engine says, and stock Rust behind it.
    engine: &'static str,
    stock: &'static str,
    /// What both say each time that they run again: the same as before, if this is empty.
    again: (&'static str, &'static str),
    /// What both say when only the tests in doubt run, if that is something else.
    alone: (&'static str, &'static str),
    /// What the engine says where somebody asked, if it has to run there again: the same as before, if this is empty.
    where_asked: &'static str,
    /// Tests that were unstable before today.
    unstable: &'static [&'static str],
    /// What we say in the end, what it means for the engine, and whether it can be committed.
    word: Word,
    means: &'static str,
    commit: bool,
}

/// The one of all the others: both pass the same test.
const USUAL: Situation = Situation {
    name: "",
    engine: "a+",
    stock: "a+",
    again: ("", ""),
    alone: ("", ""),
    where_asked: "",
    unstable: &[],
    word: Word::ConfirmedPass,
    means: "agreement",
    commit: true,
};

#[rustfmt::skip]
const SITUATIONS: [Situation; 24] = [
    Situation { name: "everything passes with both",
        engine: "lib/a+ lib/b+ cli/c+", stock: "lib/a+ lib/b+ cli/c+", ..USUAL },
    Situation { name: "the same test fails with both",
        engine: "a+ b-", stock: "a+ b-", word: Word::ConfirmedFail, commit: false, ..USUAL },
    Situation { name: "both see the same type error, and say it in other words",
        engine: "E0308@lib.rs:3", stock: "E0308@lib.rs:3", word: Word::ConfirmedFail, commit: false, ..USUAL },
    Situation { name: "the engine stops at the first error and rustc finds one more",
        engine: "E0308@lib.rs:3", stock: "E0308@lib.rs:3 E0382@lib.rs:8",
        word: Word::ConfirmedFail, commit: false, ..USUAL },
    Situation { name: "both refuse it, each one for its own reason",
        engine: "E0425@lib.rs:3", stock: "E0502@main.rs:9",
        word: Word::ConfirmedFail, means: "same conclusion", commit: false, ..USUAL },
    Situation { name: "an engine without a borrow checker accepts a use after move",
        stock: "E0382@lib.rs:8", word: Word::Contradicted, means: "too permissive", commit: false, ..USUAL },
    Situation { name: "a test fails with an engine that should not even have built it",
        engine: "a-", stock: "E0382@lib.rs:8",
        word: Word::Contradicted, means: "too permissive", commit: false, ..USUAL },
    Situation { name: "the engine does not know a feature of the language",
        engine: "E0658@lib.rs:1", word: Word::Contradicted, means: "too strict", ..USUAL },
    Situation { name: "wrong code: a test fails only with the engine, always",
        engine: "a+ b-", stock: "a+ b+", word: Word::Contradicted, means: "different behaviour", ..USUAL },
    Situation { name: "wrong code hides a bug: a test passes only with the engine, always",
        engine: "a+ b+", stock: "a+ b-",
        word: Word::Contradicted, means: "different behaviour", commit: false, ..USUAL },
    Situation { name: "a test program crashes only with the engine",
        engine: "lib/*- cli/c+", stock: "lib/a+ lib/b+ cli/c+",
        word: Word::Contradicted, means: "different behaviour", ..USUAL },
    Situation { name: "a test that depends on time failed once",
        engine: "a+ b-", stock: "a+ b+", again: ("b+", "b+"), where_asked: "b+", means: "same conclusion", ..USUAL },
    Situation { name: "a test always fails where somebody asked, and never in the copy",
        engine: "a+ b-", stock: "a+ b+", again: ("b+", "b+"),
        word: Word::ProvisionalFail, means: "nothing to compare", commit: false, ..USUAL },
    Situation { name: "a test always fails in the copy, and never where somebody asked",
        engine: "a+ b+", stock: "a+ b-", again: ("b-", "b-"),
        word: Word::ConfirmedFail, means: "same conclusion", commit: false, ..USUAL },
    Situation { name: "a test always fails after another one, and passes on its own",
        engine: "a+ b+", stock: "a+ b-", alone: ("b+", "b+"),
        word: Word::Contradicted, means: "different behaviour", commit: false, ..USUAL },
    Situation { name: "a test failed once after another one, and passes on its own",
        engine: "a+ b+", stock: "a+ b-", alone: ("b+", "b+"), again: ("a+ b+", "a+ b+"),
        means: "same conclusion", ..USUAL },
    Situation { name: "a test known to be unstable fails again, only with the engine",
        engine: "a+ b-", stock: "a+ b+", unstable: &["b"], means: "same conclusion", ..USUAL },
    Situation { name: "a test known to be unstable is now really broken",
        engine: "a+ b+", stock: "a+ b-", unstable: &["b"],
        word: Word::ConfirmedFail, means: "same conclusion", commit: false, ..USUAL },
    Situation { name: "the engine skips a test without saying so, and it passes",
        stock: "a+ b+", means: "same conclusion", ..USUAL },
    Situation { name: "the engine skips a test without saying so, and it fails",
        stock: "a+ b-", word: Word::Contradicted, means: "different behaviour", commit: false, ..USUAL },
    Situation { name: "the engine reused a result that is no longer true",
        engine: "a+ b=", stock: "a+ b-", again: ("b=", "b-"),
        word: Word::Contradicted, means: "different behaviour", commit: false, ..USUAL },
    Situation { name: "the engine cannot tell, and rustc can",
        engine: "?inline-assembly", means: "nothing to compare", ..USUAL },
    Situation { name: "the disk is full, and rustc cannot run",
        stock: "?no-space-left", word: Word::ProvisionalPass, means: "nothing to compare", commit: false, ..USUAL },
    Situation { name: "a test fails with rustc, and then it cannot run again",
        stock: "a-", again: ("?killed", "?killed"),
        word: Word::ProvisionalPass, means: "nothing to compare", commit: false, ..USUAL },
];

/// Goes through a whole confirmation, as the command does.
fn confirm(it: &Situation) -> Verdict {
    let stock = |command, words| Stock::new(about(command), says(STOCK, words), "1.0").unwrap();
    let verdict = Verdict::answered(about("test"), says("fast", it.engine), at(1));
    let unstable: BTreeSet<_> =
        it.unstable.iter().map(|it| TestName { program: None, name: Some((*it).into()) }).collect();
    let run = |command, (engine, again)| Rerun {
        engine: says("fast", engine),
        stock: stock(command, again),
        where_asked: None,
    };
    let again = if it.again == ("", "") { (it.engine, it.stock) } else { it.again };
    let alone = if it.alone == ("", "") { again } else { it.alone };
    let mut reruns = Vec::new();
    loop {
        assert!(reruns.len() <= ROUNDS, "{}: this has no end", it.name);
        match judge(&verdict, &stock("test", it.stock), &reruns, &unstable, at(2)).unwrap() {
            Ruling::Settled { verdict, .. } => return verdict,
            Ruling::DependsOnThePlace(_) | Ruling::StillUnknown(_) => return verdict,
            Ruling::RunWhereAsked(_) => {
                let words = if it.where_asked.is_empty() { it.engine } else { it.where_asked };
                reruns.last_mut().unwrap().where_asked = Some(says("fast", words));
            }
            Ruling::RunAgain(_) => reruns.push(run("test b", alone)),
            Ruling::RunAllAgain(_) => reruns.push(run("test", again)),
        }
    }
}

#[test]
fn each_situation_gets_its_word() {
    for it in &SITUATIONS {
        let verdict = confirm(it);
        let means = match verdict.comparison() {
            Some(Comparison::Agreement) => "agreement",
            Some(Comparison::SameConclusion { .. }) => "same conclusion",
            Some(Comparison::TooPermissive { .. }) => "too permissive",
            Some(Comparison::TooStrict { .. }) => "too strict",
            Some(Comparison::DifferentBehaviour { .. }) => "different behaviour",
            Some(Comparison::NotComparable { .. }) | None => "nothing to compare",
        };
        let commit = verdict.allows_commit(&about("test").snapshot);
        assert_eq!((verdict.word(), means, commit), (it.word, it.means, it.commit), "{}: {verdict:#?}", it.name);
    }
}
