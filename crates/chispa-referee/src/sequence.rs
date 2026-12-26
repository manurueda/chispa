//! Steps made from a seed.

use crate::errand::Errand;
use crate::project::Project as _;
use crate::rng::Rng;
use crate::specimen::{Change, Specimen, Version};
use crate::step::{Moment, PATIENCE_MS, Part, Signal, Step};

/// A sequence of steps, always the same for one seed. `without` has the names of the kinds to leave out.
///
/// The kinds are dealt from a shuffled deck and not drawn one by one, so that a sequence as long as the
/// deck has some of everything already.
pub fn sequence(project: &Specimen, seed: u64, length: usize, without: &[String]) -> Vec<Step<Change>> {
    let kinds = DECK.into_iter().filter(|(kind, _)| !without.iter().any(|name| name == kind));
    let cards: Vec<_> = kinds.flat_map(|(kind, count)| std::iter::repeat_n(kind, count)).collect();
    let (rng, seen) = (Rng::new(seed), vec![project.start()]);
    let mut dealer = Dealer { project, rng, seen, other: None, is_first: true, errands: vec![] };
    let (mut steps, mut deck) = (Vec::new(), Vec::new());
    while steps.len() < length && !cards.is_empty() {
        if deck.is_empty() {
            deck.clone_from(&cards);
        }
        let card = usize::try_from(dealer.rng.below(deck.len() as u64)).unwrap_or(0);
        steps.push(dealer.step(deck.swap_remove(card)));
    }
    steps
}

/// The kinds of steps, by the name that [`Step::kind`] gives them, and how many times each one is in the deck.
pub(crate) const DECK: [(&str, usize); 19] = [
    ("edit", 8),
    ("disguised", 3),
    ("during-build", 2),
    ("killed", 3),
    ("clean", 2),
    ("move", 1),
    ("switch", 2),
    ("together", 2),
    ("damage", 2),
    ("full-disk", 1),
    ("errand", 6),
    ("abandoned", 2),
    ("cleared", 1),
    ("gone", 1),
    ("there-and-back", 2),
    ("side-by-side", 2),
    ("made-again", 1),
    ("pruned", 1),
    ("in-parts", 2),
];

/// It follows both worktrees, because what makes a good edit depends on what is there.
struct Dealer<'a> {
    project: &'a Specimen,
    rng: Rng,
    /// Every version there was, and at the end the one in this worktree.
    seen: Vec<Version>,
    /// The one in the other worktree, once there is another one.
    other: Option<Version>,
    /// Whether we are in the first worktree, which nobody can make again.
    is_first: bool,
    /// The errands that have not come yet, before all of them start again.
    errands: Vec<Errand>,
}

impl Dealer<'_> {
    fn step(&mut self, kind: &str) -> Step<Change> {
        match kind {
            "disguised" => self.shown(Step::Disguised),
            "during-build" => {
                let (edit, then) = self.two_edits();
                let patience = if self.rng.below(2) == 0 { PATIENCE_MS } else { self.milliseconds() };
                Step::DuringBuild { edit, then, after_ms: patience, disguised: self.rng.below(3) == 0 }
            }
            "killed" => Step::Killed { when: self.moment(), by: self.one_of(Signal::ALL), edit: self.edit() },
            "clean" => Step::Clean,
            "move" => Step::Move,
            "switch" => {
                let here = self.here();
                let there = self.other.replace(here.clone()).unwrap_or(here);
                self.seen.push(there);
                self.is_first = !self.is_first;
                Step::Switch
            }
            "together" => {
                let there = self.other.take().unwrap_or_else(|| self.here());
                let edit = self.edit();
                self.other = Some(self.project.after(&there, &edit));
                Step::Together(edit)
            }
            "full-disk" => Step::FullDisk(self.edit()),
            "errand" => {
                let edit = self.edit();
                let errand = self.project.shown_by(&edit).unwrap_or_else(|| self.errand());
                let at_once = errand.can_be_at_once() && self.rng.below(3) == 0;
                Step::Errand { edit, errand, at_once }
            }
            "abandoned" => {
                let (edit, then) = self.two_edits();
                Step::Abandoned { edit, then }
            }
            "cleared" => Step::Cleared { when: self.moment(), edit: self.edit() },
            "gone" => Step::Gone(self.edit()),
            "there-and-back" => {
                let before = self.here();
                let edit = self.edit();
                self.seen.push(before);
                Step::ThereAndBack { edit, built: self.rng.below(2) == 0 }
            }
            "side-by-side" => self.side_by_side(),
            "made-again" => {
                if std::mem::take(&mut self.is_first) {
                    self.other = Some(self.here());
                }
                Step::MadeAgain(self.edit())
            }
            "pruned" => Step::Pruned { part: self.one_of(Part::ALL), edit: self.edit() },
            "in-parts" => {
                let edit = self.project.propose_below(&self.seen, &mut self.rng);
                Step::InParts(self.done(edit))
            }
            "damage" => Step::Damage(1 + self.rng.below(1000)),
            _ => self.shown(Step::Edit),
        }
    }

    /// An edit in each worktree. The one in the other is a good one for what is there.
    fn side_by_side(&mut self) -> Step<Change> {
        let other = self.other.take().unwrap_or_else(|| self.here());
        self.seen.push(other.clone());
        let there = self.project.propose(&self.seen, &mut self.rng);
        self.seen.pop();
        self.other = Some(self.project.after(&other, &there));
        Step::SideBySide { here: self.edit(), there }
    }

    fn one_of<T: Copy, const N: usize>(&mut self, all: [T; N]) -> T {
        all[usize::try_from(self.rng.below(N as u64)).unwrap_or(0)]
    }

    /// The step with an edit, unless no build shows what the edit does. Then there is a command in it that does.
    fn shown(&mut self, step: impl FnOnce(Change) -> Step<Change>) -> Step<Change> {
        let edit = self.edit();
        match self.project.shown_by(&edit) {
            Some(errand) => Step::Errand { edit, errand, at_once: false },
            None => step(edit),
        }
    }

    fn here(&self) -> Version {
        self.seen.last().cloned().unwrap_or_else(|| self.project.start())
    }

    fn edit(&mut self) -> Change {
        let edit = self.project.propose(&self.seen, &mut self.rng);
        self.done(edit)
    }

    /// An edit, and another one that arrives while that one is being built.
    fn two_edits(&mut self) -> (Change, Change) {
        let edit = self.edit();
        let then = self.project.propose_again(&self.seen, &edit, &mut self.rng);
        (edit, self.done(then))
    }

    /// Another command. All of them come before any of them comes again.
    fn errand(&mut self) -> Errand {
        if self.errands.is_empty() {
            self.errands = Errand::all().collect();
        }
        let index = usize::try_from(self.rng.below(self.errands.len() as u64)).unwrap_or(0);
        self.errands.swap_remove(index)
    }

    fn done(&mut self, edit: Change) -> Change {
        self.seen.push(self.project.after(&self.here(), &edit));
        edit
    }

    /// Some moment in a build.
    fn moment(&mut self) -> Moment {
        // What a slow machine has not begun to save yet cannot be left half done.
        let by_the_clock = self.rng.below(4) == 0;
        if by_the_clock { Moment::Ms(self.milliseconds()) } else { Moment::Files(1 + self.rng.below(6)) }
    }

    /// Some time in a build that takes less than a second.
    fn milliseconds(&mut self) -> u64 {
        50 + self.rng.below(750)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::specimen::Knob;

    // What a seed gives is something else after each new step, knob or errand. So these tests say what holds for any
    // seed, or what so many steps show that chance has nothing to say, and count in decks and not in steps.

    fn steps(seed: u64, length: usize) -> Vec<Step<Change>> {
        sequence(&Specimen::default(), seed, length, &[])
    }

    /// How many steps there are until every card has come.
    fn deck() -> usize {
        DECK.iter().map(|(_, count)| count).sum()
    }

    /// The specimen with these knobs and no other.
    fn only(is_there: impl Fn(Knob) -> bool) -> Specimen {
        Specimen { without: Knob::all().filter(|knob| !is_there(*knob)).collect(), ..Specimen::default() }
    }

    #[test]
    fn a_seed_always_gives_the_same_steps() {
        assert_eq!(steps(7, 40), steps(7, 40));
        assert_ne!(steps(7, 40), steps(8, 40));
        assert_eq!(steps(7, 40)[..10], steps(7, 10));
        assert_eq!(steps(7, 40).len(), 40);
    }

    #[test]
    fn every_deck_has_each_kind_as_many_times_as_it_says() {
        // Where Clippy has to show an edit, the step is another one.
        let specimen = only(|knob| knob != Knob::Clippy);
        for seed in 0..20 {
            for dealt in sequence(&specimen, seed, 3 * deck(), &[]).chunks(deck()) {
                let count = |kind: &str| dealt.iter().filter(|step| step.kind() == kind).count();
                assert_eq!(DECK.map(|(kind, _)| (kind, count(kind))), DECK, "with seed {seed}");
            }
        }
    }

    #[test]
    fn every_errand_comes_before_any_comes_again_and_some_do_not_wait() {
        let mut all_at_once = Vec::new();
        for seed in 0..20 {
            let errands = steps(seed, 10 * deck()).into_iter().filter_map(|step| match step {
                Step::Errand { errand, at_once, .. } => Some((errand, at_once)),
                _ => None,
            });
            let (errands, at_once): (Vec<_>, Vec<_>) = errands.unzip();
            // Besides those that come because of what they show.
            let (_, others): (Vec<_>, Vec<_>) = errands.into_iter().partition(|it| *it == Errand::Clippy);
            let kinds = Errand::all().count() - 1;
            let all =
                |errands: &[Errand]| errands.iter().map(ToString::to_string).collect::<BTreeSet<_>>().len() == kinds;
            assert!(others.chunks_exact(kinds).all(all), "{others:?} with seed {seed}");
            all_at_once.extend(at_once);
        }
        let (at_once, waiting): (Vec<_>, Vec<_>) = all_at_once.into_iter().partition(|at_once| *at_once);
        assert!(waiting.len() > at_once.len() && !at_once.is_empty(), "{} and {}", waiting.len(), at_once.len());
    }

    #[test]
    fn what_only_clippy_shows_comes_with_clippy() {
        let specimen = only(|knob| knob == Knob::Clippy);
        for step in (0..20).flat_map(|seed| sequence(&specimen, seed, deck(), &[])) {
            assert!(!matches!(step, Step::Edit(_) | Step::Disguised(_)), "{step}");
            assert!(!matches!(step, Step::Errand { errand, .. } if errand != Errand::Clippy), "{step}");
        }
    }

    #[test]
    fn what_is_built_in_parts_is_often_new_only_for_the_linker() {
        let parts = (0..30).flat_map(|seed| steps(seed, 3 * deck())).filter_map(|step| match step {
            Step::InParts(edit) => Some(edit.touches().eq([Knob::Native])),
            _ => None,
        });
        let (native, other): (Vec<_>, Vec<_>) = parts.partition(|is_native| *is_native);
        assert!(8 * native.len() > other.len() && other.len() > native.len(), "{} and {}", native.len(), other.len());
    }

    #[test]
    fn what_is_left_out_does_not_appear() {
        let without = ["damage", "together", "move"];
        let specimen = only(|knob| knob != Knob::Clippy);
        let steps = sequence(&specimen, 1, deck(), &without.map(String::from));
        let kinds: BTreeSet<_> = steps.iter().map(Step::kind).collect();
        let others: BTreeSet<_> = DECK.iter().map(|(kind, _)| *kind).filter(|kind| !without.contains(kind)).collect();
        assert_eq!(kinds, others);
    }

    #[test]
    fn builds_die_mostly_while_something_is_being_saved() {
        let many = (0..30).flat_map(|seed| steps(seed, 3 * deck())).filter_map(|step| match step {
            Step::Killed { when, .. } => Some(matches!(when, Moment::Files(1..=6))),
            _ => None,
        });
        let (saving, other): (Vec<_>, Vec<_>) = many.partition(|is_saving| *is_saving);
        assert!(saving.len() > other.len() && !other.is_empty(), "{} and {}", saving.len(), other.len());
    }

    /// Goes through the steps with nothing but the numbers, as the worktrees do with files.
    #[test]
    fn it_knows_what_there_is_in_each_worktree() {
        let project = Specimen::default();
        for seed in 0..20 {
            let (mut here, mut there, mut is_first) = (Version::default(), None, true);
            let mut both_changed = 0;
            for step in steps(seed, 4 * deck()) {
                let edit = |version: &mut Version, edit: &Change| {
                    let after = project.after(version, edit);
                    assert_ne!(after, *version, "{step} changes nothing with seed {seed}");
                    *version = after;
                };
                match &step {
                    Step::Clean | Step::Move | Step::Damage(_) | Step::ThereAndBack { .. } => {}
                    Step::Switch => {
                        let other = there.take().unwrap_or_else(|| here.clone());
                        there = Some(std::mem::replace(&mut here, other));
                        is_first = !is_first;
                    }
                    Step::Together(change) => {
                        there = Some(project.after(there.as_ref().unwrap_or(&here), change));
                        edit(&mut here, change);
                    }
                    Step::SideBySide { here: one, there: other } => {
                        edit(there.get_or_insert_with(|| here.clone()), other);
                        edit(&mut here, one);
                        both_changed += 1;
                    }
                    Step::MadeAgain(change) => {
                        if std::mem::take(&mut is_first) {
                            there = Some(here.clone());
                        }
                        edit(&mut here, change);
                    }
                    Step::DuringBuild { edit: one, then, .. } | Step::Abandoned { edit: one, then } => {
                        edit(&mut here, one);
                        edit(&mut here, then);
                    }
                    Step::Edit(change) | Step::Disguised(change) | Step::FullDisk(change) => edit(&mut here, change),
                    Step::Killed { edit: change, .. }
                    | Step::Errand { edit: change, .. }
                    | Step::Cleared { edit: change, .. }
                    | Step::Pruned { edit: change, .. }
                    | Step::InParts(change)
                    | Step::Gone(change) => edit(&mut here, change),
                }
            }
            assert!(both_changed > 0, "with seed {seed}");
        }
    }

    #[test]
    fn the_second_edit_often_changes_what_is_being_compiled() {
        let during = (0..30).flat_map(|seed| steps(seed, deck())).filter_map(|step| match step {
            Step::DuringBuild { edit, then, .. } | Step::Abandoned { edit, then } => {
                Some(edit.touches().any(|knob| then.touches().any(|it| it == knob)))
            }
            _ => None,
        });
        let (same, other): (Vec<_>, Vec<_>) = during.partition(|same| *same);
        assert!(same.len() > other.len(), "{} and {}", same.len(), other.len());
        assert!(!other.is_empty());
    }
}
