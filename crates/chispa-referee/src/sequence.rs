//! Steps made from a seed.

use crate::errand::Errand;
use crate::project::Project;
use crate::rng::Rng;
use crate::step::{Moment, PATIENCE_MS, Step};

/// A sequence of steps, always the same for one seed. `without` has the names of the kinds to leave
/// out, from [`Step::KINDS`].
///
/// The kinds are dealt from a shuffled deck and not drawn one by one, so that a short sequence has
/// some of everything too.
pub fn sequence<P: Project>(project: &P, seed: u64, length: usize, without: &[String]) -> Vec<Step<P::Edit>> {
    let kinds = DECK.into_iter().filter(|(kind, _)| !without.iter().any(|name| name == kind));
    let cards: Vec<_> = kinds.flat_map(|(kind, count)| std::iter::repeat_n(kind, count)).collect();
    let mut dealer = Dealer { project, rng: Rng::new(seed), seen: vec![project.start()], other: None, errands: vec![] };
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

/// How many times each kind is in the deck.
const DECK: [(&str, usize); 14] = [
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
];

/// It follows both worktrees, because what makes a good edit depends on what is there.
struct Dealer<'a, P: Project> {
    project: &'a P,
    rng: Rng,
    /// Every version there was, and at the end the one in this worktree.
    seen: Vec<P::Version>,
    /// The one in the other worktree, once there is another one.
    other: Option<P::Version>,
    /// The errands that have not come yet, before all of them start again.
    errands: Vec<Errand>,
}

impl<P: Project> Dealer<'_, P> {
    fn step(&mut self, kind: &str) -> Step<P::Edit> {
        match kind {
            "disguised" => self.shown(Step::Disguised),
            "during-build" => {
                let (edit, then) = self.two_edits();
                let patience = if self.rng.below(2) == 0 { PATIENCE_MS } else { self.milliseconds() };
                Step::DuringBuild { edit, then, after_ms: patience }
            }
            "killed" => Step::Killed { when: self.moment(), edit: self.edit() },
            "clean" => Step::Clean,
            "move" => Step::Move,
            "switch" => {
                let here = self.here();
                let there = self.other.replace(here.clone()).unwrap_or(here);
                self.seen.push(there);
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
                match self.project.shown_by(&edit).or_else(|| self.errand()) {
                    Some(errand) => {
                        let at_once = errand.can_be_at_once() && self.rng.below(3) == 0;
                        Step::Errand { edit, errand, at_once }
                    }
                    None => Step::Edit(edit),
                }
            }
            "abandoned" => {
                let (edit, then) = self.two_edits();
                Step::Abandoned { edit, then }
            }
            "cleared" => Step::Cleared { when: self.moment(), edit: self.edit() },
            "gone" => Step::Gone(self.edit()),
            "damage" => Step::Damage(1 + self.rng.below(1000)),
            _ => self.shown(Step::Edit),
        }
    }

    /// The step with an edit, unless no build shows what the edit does. Then there is a command in it that does.
    fn shown(&mut self, step: impl FnOnce(P::Edit) -> Step<P::Edit>) -> Step<P::Edit> {
        let edit = self.edit();
        match self.project.shown_by(&edit) {
            Some(errand) => Step::Errand { edit, errand, at_once: false },
            None => step(edit),
        }
    }

    fn here(&self) -> P::Version {
        self.seen.last().cloned().unwrap_or_else(|| self.project.start())
    }

    fn edit(&mut self) -> P::Edit {
        let edit = self.project.propose(&self.seen, &mut self.rng);
        self.done(edit)
    }

    /// An edit, and another one that arrives while that one is being built.
    fn two_edits(&mut self) -> (P::Edit, P::Edit) {
        let edit = self.edit();
        let then = self.project.propose_again(&self.seen, &edit, &mut self.rng);
        (edit, self.done(then))
    }

    /// Another command. All of them come before any of them comes again.
    fn errand(&mut self) -> Option<Errand> {
        if self.errands.is_empty() {
            self.errands = self.project.errands().to_vec();
        }
        let index = usize::try_from(self.rng.below(self.errands.len() as u64)).unwrap_or(0);
        (index < self.errands.len()).then(|| self.errands.swap_remove(index))
    }

    fn done(&mut self, edit: P::Edit) -> P::Edit {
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
    use crate::specimen::{Change, Knob, Specimen};

    fn steps(seed: u64, length: usize, without: &[&str]) -> Vec<Step<Change>> {
        sequence(&Specimen::default(), seed, length, &without.iter().map(|name| (*name).into()).collect::<Vec<_>>())
    }

    #[test]
    fn a_seed_always_gives_the_same_steps() {
        assert_eq!(steps(7, 40, &[]), steps(7, 40, &[]));
        assert_ne!(steps(7, 40, &[]), steps(8, 40, &[]));
        assert_eq!(steps(7, 40, &[])[..10], steps(7, 10, &[]));
        assert_eq!(steps(7, 40, &[]).len(), 40);
    }

    #[test]
    fn a_short_sequence_has_some_of_everything() {
        for seed in 0..20 {
            let kinds: BTreeSet<_> = steps(seed, 40, &[]).iter().map(Step::kind).collect();
            assert_eq!(kinds.len(), Step::<Change>::KINDS.len(), "{kinds:?} with seed {seed}");
        }
    }

    #[test]
    fn every_errand_comes_before_any_comes_again_and_some_do_not_wait() {
        for seed in 0..20 {
            let errands = steps(seed, 400, &[]).into_iter().filter_map(|step| match step {
                Step::Errand { errand, at_once, .. } => Some((errand, at_once)),
                _ => None,
            });
            let (errands, at_once): (Vec<_>, Vec<_>) = errands.unzip();
            // Besides those that come because of what they show.
            let (_, others): (Vec<_>, Vec<_>) = errands.into_iter().partition(|it| *it == Errand::Clippy);
            let kinds = Errand::ALL.len() - 1;
            let all =
                |errands: &[Errand]| errands.iter().map(ToString::to_string).collect::<BTreeSet<_>>().len() == kinds;
            assert!(others.chunks_exact(kinds).all(all), "{others:?} with seed {seed}");
            let count = at_once.iter().filter(|it| **it).count();
            assert!((5..at_once.len() / 2).contains(&count), "{count} of {} with seed {seed}", at_once.len());
        }
    }

    #[test]
    fn what_only_clippy_shows_comes_with_clippy() {
        let mut count = 0;
        for step in (0..20).flat_map(|seed| steps(seed, 40, &[])) {
            let (Step::Edit(edit) | Step::Disguised(edit) | Step::Errand { edit, .. }) = &step else { continue };
            if edit.touches().eq([Knob::Clippy]) {
                assert!(matches!(step, Step::Errand { errand: Errand::Clippy, .. }), "{step}");
                count += 1;
            }
        }
        assert!(count >= 5, "{count}");
    }

    #[test]
    fn what_is_left_out_does_not_appear() {
        let kinds: BTreeSet<_> = steps(1, 100, &["damage", "together", "move"]).iter().map(Step::kind).collect();
        assert_eq!(kinds.len(), Step::<Change>::KINDS.len() - 3);
        assert!(["damage", "together", "move"].iter().all(|kind| !kinds.contains(kind)));
    }

    #[test]
    fn builds_die_often_and_mostly_while_something_is_being_saved() {
        for seed in 0..20 {
            let moments: Vec<_> = steps(seed, 72, &[])
                .into_iter()
                .filter_map(|step| if let Step::Killed { when, .. } = step { Some(when) } else { None })
                .collect();
            assert!(moments.len() >= 6, "{moments:?} with seed {seed}");
        }
        let many = (0..30).flat_map(|seed| steps(seed, 60, &[])).filter_map(|step| match step {
            Step::Killed { when, .. } => Some(matches!(when, Moment::Files(1..=6))),
            _ => None,
        });
        let (saving, other): (Vec<_>, Vec<_>) = many.partition(|is_saving| *is_saving);
        assert!(saving.len() > 2 * other.len() && !other.is_empty(), "{} and {}", saving.len(), other.len());
    }

    #[test]
    fn the_second_edit_often_changes_what_is_being_compiled() {
        let during = (0..30).flat_map(|seed| steps(seed, 40, &[])).filter_map(|step| match step {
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
