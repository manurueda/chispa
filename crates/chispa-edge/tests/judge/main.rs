//! rustc says whether the digests tell the truth.
//!
//! Each sample is a small library and a crate that uses all of it. We change the library. If the digest of its
//! interface stays the same, rustc has to write the same machine code for the other crate, and the program that
//! has the old crate and the new library has to print what a normal build prints.
//!
//! `CHISPA_EDGE_EDITS=1000 cargo test -p chispa-edge --test judge` tries that many edits at random in each sample,
//! and not only a few. The same number always tries the same edits, and any other number tries different ones.

mod assembly;
mod chance;
mod edits;
mod judge;
mod rustc;
mod sample;

use chispa_referee::Rng;
use judge::{Judge, Ruling};
use sample::{Same, Sample};

/// How many edits at random, if nobody says it.
const FEW: u64 = 12;

/// How many edits go one on top of another, more or less, before we start again.
const STEPS: u64 = 8;

fn try_sample(name: &str, edits: &[edits::Edit]) {
    let judge = Judge::new(Sample::read(name));
    for edit in edits {
        let after = edit.apply(&judge.sample.files);
        assert_eq!(judge.answer(&after), Some(edit.leaves), "{name}: {edit:?}");
        match judge.check(&after) {
            Ruling::Right => {}
            Ruling::NotRust(said) => panic!("{name}: {edit:?} does not compile:\n{said}"),
            Ruling::Noticed(said) | Ruling::Wrong(said) => panic!("{name}: {edit:?}\n{said}"),
        }
    }
    try_at_random(&judge);
}

fn try_at_random(judge: &Judge) {
    let count = std::env::var("CHISPA_EDGE_EDITS").map_or(FEW, |it| it.parse().unwrap());
    let mut rng = Rng::named(count, judge.sample.name.as_bytes());
    let mut now = judge.sample.files.clone();
    let (mut placed, mut code, mut interface, mut different, mut not_rust, mut noticed) = (0, 0, 0, 0, 0, 0);
    for _ in 0..count {
        let after = chance::edit(&now, &mut rng);
        let Some(answer) = judge.answer(&after) else {
            not_rust += 1;
            continue;
        };
        if answer == Same::Nothing {
            different += 1;
            continue;
        }
        match judge.check(&after) {
            Ruling::Right => {
                *match answer {
                    Same::Placed => &mut placed,
                    Same::Code => &mut code,
                    _ => &mut interface,
                } += 1;
                // Several edits can do together what none of them does alone.
                now = if rng.below(STEPS) == 0 { judge.sample.files.clone() } else { after };
            }
            Ruling::NotRust(_) => not_rust += 1,
            Ruling::Noticed(_) => noticed += 1,
            Ruling::Wrong(said) => panic!("{}\n{said}", judge.sample.show(&after)),
        }
    }
    println!(
        "{}: {count} edits, {placed} with everything in its place, {code} with the same code, {interface} with the same \
         interface, {different} different, {noticed} that do not link, {not_rust} that rustc does not accept",
        judge.sample.name
    );
}

#[test]
fn what_others_compile_again() {
    try_sample("generic", edits::GENERIC);
}

#[test]
fn a_program_can_need_a_copy_that_is_not_there_any_more() {
    let judge = Judge::new(Sample::read("opaque"));
    let after = edits::LAST_USE.apply(&judge.sample.files);
    assert_eq!(judge.answer(&after), Some(edits::LAST_USE.leaves));
    assert!(matches!(judge.check(&after), Ruling::Noticed(_)));
}

#[test]
fn types_with_private_parts() {
    try_sample("types", edits::TYPES);
}

#[test]
fn names_that_travel_through_modules() {
    try_sample("modules", edits::MODULES);
}

#[test]
fn values_that_others_know() {
    try_sample("values", edits::VALUES);
}

#[test]
fn more_than_what_a_signature_says() {
    try_sample("opaque", edits::OPAQUE);
}

#[test]
fn what_is_imported() {
    try_sample("imports", edits::IMPORTS);
}

#[test]
fn traits_that_nobody_mentions() {
    try_sample("traits", edits::TRAITS);
}

#[test]
fn macros_that_come_out_of_other_ones() {
    try_sample("macros", edits::MACROS);
}
