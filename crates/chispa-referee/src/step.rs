//! What can happen to a program between two builds.

use std::fmt::{self, Display};

use serde::{Deserialize, Serialize};

use crate::errand::Errand;

/// When something happens to a build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Moment {
    /// After some time, wherever it is by then.
    Ms(u64),
    /// As soon as there are so many files more in the store, which is in the middle of saving something.
    /// Unlike the time, it is the same moment again on another day.
    Files(u64),
}

/// How somebody ends a build and all that it has started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Signal {
    /// Nobody gets to do anything.
    #[default]
    Kill,
    /// Ctrl-C. Whoever wants can still do something.
    Interrupt,
    /// What programs send to those that take too long.
    Terminate,
}

impl Signal {
    /// All of them.
    pub const ALL: [Self; 3] = [Self::Kill, Self::Interrupt, Self::Terminate];

    /// Its name for `kill`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Kill => "KILL",
            Self::Interrupt => "INT",
            Self::Terminate => "TERM",
        }
    }

    fn is_the_usual(&self) -> bool {
        *self == Self::default()
    }
}

/// A part of the target directory that people remove when they want space, or when something looks wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    /// What the compiler remembers.
    Incremental,
    /// What Cargo remembers.
    Fingerprints,
    /// What the compiler makes.
    Products,
    /// What build scripts make. Since Cargo 1.100, everything but what the compiler remembers.
    Scripts,
}

impl Part {
    /// All of them.
    pub const ALL: [Self; 4] = [Self::Incremental, Self::Fingerprints, Self::Products, Self::Scripts];
}

impl Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Incremental => "`incremental`",
            Self::Fingerprints => "what Cargo knows about each crate",
            Self::Products => "what the compiler has made",
            Self::Scripts => "`build`",
        })
    }
}

/// One thing that happens. Every step ends with a build and its tests, and after each one stock Cargo is
/// right, but for what [`Step::InParts`] says.
///
/// That last part shapes them. Cargo looks at the time of the files it knows about, so when a step
/// changes something that Cargo cannot see, it also gives Cargo a reason to compile again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step<E> {
    /// An edit, saved as an editor does it.
    Edit(E),
    /// An edit that leaves the size and the time of the files as they were, and an empty target
    /// directory, because Cargo cannot notice it either.
    Disguised(E),
    /// An edit, and another one that arrives while the compiler is working. Then it builds again.
    DuringBuild {
        /// The one that is being compiled.
        edit: E,
        /// The one that arrives.
        then: E,
        /// How long to wait, at most, for the compiler to have read the files.
        after_ms: u64,
        /// Whether the one that arrives leaves the size and the time of the files as they were, as when somebody moves
        /// a file back. Then the target directory is empty for the second build, because Cargo cannot notice it either.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disguised: bool,
    },
    /// An edit whose build is killed. Then it builds again.
    Killed {
        /// The one that is being compiled.
        edit: E,
        /// When it dies.
        when: Moment,
        /// How.
        #[serde(default, skip_serializing_if = "Signal::is_the_usual")]
        by: Signal,
    },
    /// An empty target directory.
    Clean,
    /// The worktree gets another name, and an empty target directory.
    Move,
    /// The work goes on in the other worktree. The first time, it is made from the version of this one.
    Switch,
    /// An edit in both worktrees, which build at the same time with empty target directories.
    Together(E),
    /// One bit changes in some files of the store, and the target directory is empty. With zero it is
    /// all of them, and any other number is a half of its own.
    Damage(u64),
    /// An edit built with an empty target directory, while there is no space left for the store.
    FullDisk(E),
    /// An edit with another command of Cargo before and after it, and then the build.
    Errand {
        /// What comes between the two.
        edit: E,
        /// The command.
        errand: Errand,
        /// Whether the build does not wait for the second one.
        at_once: bool,
    },
    /// An edit whose Cargo is killed, and nothing of what it had started. Another edit arrives and is built, and only
    /// then the compiler goes on, if it is still there. Then it builds again.
    Abandoned {
        /// The one that is being compiled.
        edit: E,
        /// The one that arrives.
        then: E,
    },
    /// An edit built with an empty target directory, and in the middle somebody removes everything in the store.
    Cleared {
        /// The one that is being compiled.
        edit: E,
        /// When it happens.
        when: Moment,
    },
    /// An edit whose target directory is removed as soon as it is built, and has to stay away. Then it builds again.
    Gone(E),
    /// An edit and then back to what there was, as with `git stash` or a look at another branch. The files are the same
    /// ones and look new.
    ThereAndBack {
        /// The one that does not last.
        edit: E,
        /// Whether somebody builds it.
        built: bool,
    },
    /// An edit in each worktree, which build at the same time with what each of them had.
    SideBySide {
        /// The one where we are.
        here: E,
        /// The one in the other worktree.
        there: E,
    },
    /// The second worktree is removed and made again in the same place, with this version and an edit. The work goes on
    /// there. If its target directory was somewhere else, it is as it was.
    MadeAgain(E),
    /// An edit, and a part of the target directory is gone.
    Pruned {
        /// The edit.
        edit: E,
        /// What is gone.
        part: Part,
    },
    /// An edit, and only the libraries below are built before the rest.
    ///
    /// Stock Cargo is wrong here from Rust 1.90 to 1.101, if it builds incrementally. When a crate shows the same as
    /// before, rustc leaves its metadata with their old date (<https://github.com/rust-lang/rust/issues/148948>), and
    /// for a library above Cargo looks at nothing else (<https://github.com/rust-lang/cargo/pull/17732>). So a program
    /// goes on with the library in C of before.
    InParts(E),
}

/// How long to wait for a compiler that says when it has read the files.
pub const PATIENCE_MS: u64 = 5000;

impl<E> Step<E> {
    /// The name of its kind.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Edit(_) => "edit",
            Self::Disguised(_) => "disguised",
            Self::DuringBuild { .. } => "during-build",
            Self::Killed { .. } => "killed",
            Self::Clean => "clean",
            Self::Move => "move",
            Self::Switch => "switch",
            Self::Together(_) => "together",
            Self::Damage(_) => "damage",
            Self::FullDisk(_) => "full-disk",
            Self::Errand { .. } => "errand",
            Self::Abandoned { .. } => "abandoned",
            Self::Cleared { .. } => "cleared",
            Self::Gone(_) => "gone",
            Self::ThereAndBack { .. } => "there-and-back",
            Self::SideBySide { .. } => "side-by-side",
            Self::MadeAgain(_) => "made-again",
            Self::Pruned { .. } => "pruned",
            Self::InParts(_) => "in-parts",
        }
    }

    /// Whether it breaks files, and not always the same ones. What is wrong afterwards depends on which.
    pub fn is_a_fault(&self) -> bool {
        matches!(self, Self::Killed { .. } | Self::Damage(_) | Self::FullDisk(_) | Self::Cleared { .. })
    }

    /// Whether doing it again may go another way.
    pub fn depends_on_timing(&self) -> bool {
        match self {
            Self::DuringBuild { .. } | Self::Killed { .. } | Self::Together(_) => true,
            Self::Abandoned { .. } | Self::Cleared { .. } | Self::Gone(_) | Self::SideBySide { .. } => true,
            Self::Errand { at_once, .. } => *at_once,
            Self::Edit(_) | Self::Disguised(_) | Self::Clean | Self::Move | Self::Switch => false,
            Self::Damage(_) | Self::FullDisk(_) => false,
            Self::ThereAndBack { .. } | Self::MadeAgain(_) | Self::Pruned { .. } | Self::InParts(_) => false,
        }
    }
}

impl<E: Clone> Step<E> {
    /// Steps that do less, and say more about a failure if they are enough to cause it. `smaller` gives the
    /// edits that do less than another one.
    pub fn simpler(&self, smaller: impl Fn(&E) -> Vec<E>) -> Vec<Self> {
        let mut forms = self.with_less_around();
        let mut with = |edit: &E, step: &dyn Fn(E) -> Self| forms.extend(smaller(edit).into_iter().map(step));
        match self {
            Self::Edit(edit) => with(edit, &Self::Edit),
            Self::Disguised(edit) => with(edit, &Self::Disguised),
            Self::DuringBuild { edit, then, after_ms, disguised } => {
                let (after_ms, disguised) = (*after_ms, *disguised);
                with(edit, &|edit| Self::DuringBuild { edit, then: then.clone(), after_ms, disguised });
                with(then, &|then| Self::DuringBuild { edit: edit.clone(), then, after_ms, disguised });
            }
            Self::Killed { edit, when, by } => with(edit, &|edit| Self::Killed { edit, when: *when, by: *by }),
            Self::Together(edit) => with(edit, &Self::Together),
            Self::FullDisk(edit) => with(edit, &Self::FullDisk),
            Self::Errand { edit, errand, at_once } => {
                with(edit, &|edit| Self::Errand { edit, errand: *errand, at_once: *at_once });
            }
            Self::Abandoned { edit, then } => {
                with(edit, &|edit| Self::Abandoned { edit, then: then.clone() });
                with(then, &|then| Self::Abandoned { edit: edit.clone(), then });
            }
            Self::Cleared { edit, when } => with(edit, &|edit| Self::Cleared { edit, when: *when }),
            Self::Gone(edit) => with(edit, &Self::Gone),
            Self::ThereAndBack { edit, built } => with(edit, &|edit| Self::ThereAndBack { edit, built: *built }),
            Self::SideBySide { here, there } => {
                with(here, &|here| Self::SideBySide { here, there: there.clone() });
                with(there, &|there| Self::SideBySide { here: here.clone(), there });
            }
            Self::MadeAgain(edit) => with(edit, &Self::MadeAgain),
            Self::Pruned { edit, part } => with(edit, &|edit| Self::Pruned { edit, part: *part }),
            Self::InParts(edit) => with(edit, &Self::InParts),
            Self::Clean | Self::Move | Self::Switch | Self::Damage(_) => {}
        }
        forms
    }

    /// The same edits, if there are any, with less happening at the same time.
    fn with_less_around(&self) -> Vec<Self> {
        match self {
            Self::Edit(_) | Self::Clean => vec![],
            Self::Disguised(edit) => vec![Self::Clean, Self::Edit(edit.clone())],
            Self::FullDisk(edit) | Self::Cleared { edit, .. } | Self::Gone(edit) | Self::Pruned { edit, .. } => {
                vec![Self::Clean, Self::Edit(edit.clone())]
            }
            Self::Errand { edit, at_once: false, .. } | Self::InParts(edit) => vec![Self::Edit(edit.clone())],
            Self::Errand { edit, errand, at_once: true } => {
                vec![Self::Edit(edit.clone()), Self::Errand { edit: edit.clone(), errand: *errand, at_once: false }]
            }
            Self::Abandoned { edit, then } => vec![Self::Edit(then.clone()), Self::Edit(edit.clone())],
            Self::Killed { edit, when, by } if *by != Signal::Kill => {
                let killed = Self::Killed { edit: edit.clone(), when: *when, by: Signal::Kill };
                vec![Self::Edit(edit.clone()), killed]
            }
            Self::Killed { edit, when, by } => {
                let better: &[u64] = match when {
                    Moment::Ms(_) => &[1, 2, 4, 8],
                    Moment::Files(1) => &[],
                    Moment::Files(_) => &[1],
                };
                let killed = |files: &u64| Self::Killed { edit: edit.clone(), when: Moment::Files(*files), by: *by };
                std::iter::once(Self::Edit(edit.clone())).chain(better.iter().map(killed)).collect()
            }
            Self::DuringBuild { edit, then, after_ms, disguised } => {
                let during = |after_ms, disguised| {
                    let (edit, then) = (edit.clone(), then.clone());
                    Self::DuringBuild { edit, then, after_ms, disguised }
                };
                let mut forms = vec![Self::Edit(then.clone()), Self::Edit(edit.clone())];
                forms.extend(disguised.then(|| during(*after_ms, false)));
                forms.extend((*after_ms < PATIENCE_MS).then(|| during(PATIENCE_MS, *disguised)));
                forms
            }
            Self::ThereAndBack { edit, built: false } => vec![Self::Edit(edit.clone())],
            Self::ThereAndBack { edit, built: true } => {
                vec![Self::Edit(edit.clone()), Self::ThereAndBack { edit: edit.clone(), built: false }]
            }
            Self::SideBySide { here, there } => {
                vec![Self::Edit(here.clone()), Self::Edit(there.clone()), Self::Switch, Self::Together(here.clone())]
            }
            Self::MadeAgain(edit) => vec![Self::Edit(edit.clone()), Self::Switch],
            Self::Together(edit) => vec![Self::Edit(edit.clone()), Self::Switch],
            Self::Move | Self::Switch | Self::Damage(0) => vec![Self::Clean],
            Self::Damage(_) => vec![Self::Clean, Self::Damage(0)],
        }
    }
}

impl<E: Display> Display for Step<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Edit(edit) => write!(f, "{edit}"),
            Self::Disguised(edit) => {
                write!(f, "{edit}, with the same size and time, and an empty target directory")
            }
            Self::DuringBuild { edit, then, disguised, .. } => {
                write!(f, "{edit}, and {then} while it was being compiled")?;
                f.write_str(if *disguised {
                    ", with the same size and time, and an empty target directory"
                } else {
                    ""
                })
            }
            Self::Killed { edit, when, by } => {
                let how = match by {
                    Signal::Kill => "killed",
                    Signal::Interrupt => "interrupted with Ctrl-C",
                    Signal::Terminate => "told to end",
                };
                write!(f, "{edit}, and its build {how} ")?;
                match when {
                    Moment::Ms(ms) => write!(f, "after {ms} ms"),
                    Moment::Files(files) => write!(f, "when there were {files} files more in the store"),
                }
            }
            Self::Clean => write!(f, "an empty target directory"),
            Self::Move => write!(f, "another name for the worktree, and an empty target directory"),
            Self::Switch => write!(f, "on to the other worktree"),
            Self::Together(edit) => {
                write!(f, "{edit} in both worktrees, which build at the same time with empty target directories")
            }
            Self::FullDisk(edit) => {
                write!(f, "{edit}, built with an empty target directory and no space left for the store")
            }
            Self::Errand { edit, errand, at_once: false } => {
                write!(f, "{edit}, with `{errand}` before and after it, and then the build")
            }
            Self::Errand { edit, errand, at_once: true } => {
                write!(f, "{edit}, with `{errand}` before it and once more at the same time as the build")
            }
            Self::Abandoned { edit, then } => {
                write!(f, "{edit}, whose Cargo was killed and its compilers were not, and {then} built in the meantime")
            }
            Self::Cleared { edit, when } => {
                write!(f, "{edit}, built with an empty target directory while somebody emptied the store ")?;
                match when {
                    Moment::Ms(ms) => write!(f, "after {ms} ms"),
                    Moment::Files(files) => write!(f, "when there were {files} files more in it"),
                }
            }
            Self::Gone(edit) => write!(f, "{edit}, and its target directory removed as soon as it was built"),
            Self::ThereAndBack { edit, built } => {
                write!(f, "{edit}, {} and back to what there was", if *built { "built," } else { "not built," })
            }
            Self::SideBySide { here, there } => {
                write!(f, "{here} here and {there} in the other worktree, which build at the same time")
            }
            Self::MadeAgain(edit) => {
                write!(f, "the second worktree removed and made again with this version, and on there with {edit}")
            }
            Self::Pruned { edit, part } => write!(f, "{edit}, and {part} gone from the target directory"),
            Self::InParts(edit) => write!(f, "{edit}, with `{}` before the build", Errand::Below),
            Self::Damage(0) => write!(f, "a bit changed in every file of the store, and an empty target directory"),
            Self::Damage(half) => {
                write!(
                    f,
                    "a bit changed in half of the files of the store (half {half}), and an empty target directory"
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequence::DECK;

    #[test]
    fn it_reads_like_something_that_happened() {
        let show = |step: Step<&str>| step.to_string();
        assert_eq!(show(Step::Edit("generic = 7")), "generic = 7");
        assert_eq!(
            show(Step::Disguised("generic = 7")),
            "generic = 7, with the same size and time, and an empty target directory"
        );
        assert_eq!(
            show(Step::DuringBuild { edit: "generic = 1", then: "generic = 7", after_ms: 50, disguised: false }),
            "generic = 1, and generic = 7 while it was being compiled"
        );
        assert_eq!(
            show(Step::DuringBuild { edit: "generic = 1", then: "generic = 7", after_ms: 50, disguised: true }),
            "generic = 1, and generic = 7 while it was being compiled, with the same size and time, and an empty target \
             directory"
        );
        let killed = |when| show(Step::Killed { edit: "generic = 7", when, by: Signal::Kill });
        assert_eq!(killed(Moment::Ms(50)), "generic = 7, and its build killed after 50 ms");
        assert_eq!(
            killed(Moment::Files(3)),
            "generic = 7, and its build killed when there were 3 files more in the store"
        );
        assert_eq!(
            show(Step::Killed { edit: "generic = 7", when: Moment::Files(3), by: Signal::Interrupt }),
            "generic = 7, and its build interrupted with Ctrl-C when there were 3 files more in the store"
        );
        assert_eq!(
            show(Step::ThereAndBack { edit: "generic = 7", built: false }),
            "generic = 7, not built, and back to what there was"
        );
        assert_eq!(
            show(Step::SideBySide { here: "generic = 7", there: "macro = 1" }),
            "generic = 7 here and macro = 1 in the other worktree, which build at the same time"
        );
        assert_eq!(
            show(Step::Pruned { edit: "generic = 7", part: Part::Products }),
            "generic = 7, and what the compiler has made gone from the target directory"
        );
        assert_eq!(
            show(Step::InParts("generic = 7")),
            "generic = 7, with `cargo build --package generated --package leaf --package base --keep-going` before the build"
        );
        let errand = |at_once| show(Step::Errand { edit: "generic = 7", errand: Errand::Run, at_once });
        let run = "`cargo run --package app --keep-going`";
        assert_eq!(errand(false), format!("generic = 7, with {run} before and after it, and then the build"));
        let at_once = format!("generic = 7, with {run} before it and once more at the same time as the build");
        assert_eq!(errand(true), at_once);
        assert_eq!(
            show(Step::Abandoned { edit: "generic = 1", then: "generic = 7" }),
            "generic = 1, whose Cargo was killed and its compilers were not, and generic = 7 built in the meantime"
        );
        assert_eq!(
            show(Step::Cleared { edit: "generic = 7", when: Moment::Files(3) }),
            "generic = 7, built with an empty target directory while somebody emptied the store when there were 3 files \
             more in it"
        );
    }

    /// Without any edit that does less than another one.
    fn simpler(step: Step<u8>) -> Vec<Step<u8>> {
        step.simpler(|_| vec![])
    }

    #[test]
    fn simpler_means_the_same_edit_with_less_around_it() {
        assert_eq!(simpler(Step::Edit(1)), []);
        assert_eq!(simpler(Step::Disguised(1)), [Step::Clean, Step::Edit(1)]);
        let during = |after_ms, disguised| Step::DuringBuild { edit: 1, then: 2, after_ms, disguised };
        assert_eq!(simpler(during(5, false)), [Step::Edit(2), Step::Edit(1), during(PATIENCE_MS, false)]);
        assert_eq!(simpler(during(PATIENCE_MS, false)), [Step::Edit(2), Step::Edit(1)]);
        assert_eq!(simpler(during(PATIENCE_MS, true)), [Step::Edit(2), Step::Edit(1), during(PATIENCE_MS, false)]);
        assert_eq!(simpler(Step::Together(1)), [Step::Edit(1), Step::Switch]);
        assert_eq!(simpler(Step::Damage(3)), [Step::Clean, Step::Damage(0)]);
        assert_eq!(simpler(Step::Damage(0)), [Step::Clean]);
        assert_eq!(simpler(Step::Move), [Step::Clean]);
        let errand = |at_once| Step::Errand { edit: 1, errand: Errand::Check, at_once };
        assert_eq!(simpler(errand(true)), [Step::Edit(1), errand(false)]);
        assert_eq!(simpler(errand(false)), [Step::Edit(1)]);
        assert_eq!(simpler(Step::Abandoned { edit: 1, then: 2 }), [Step::Edit(2), Step::Edit(1)]);
        assert_eq!(simpler(Step::Cleared { edit: 1, when: Moment::Ms(3) }), [Step::Clean, Step::Edit(1)]);
        assert_eq!(simpler(Step::Gone(1)), [Step::Clean, Step::Edit(1)]);
        let back = |built| Step::ThereAndBack { edit: 1, built };
        assert_eq!(simpler(back(true)), [Step::Edit(1), back(false)]);
        assert_eq!(simpler(back(false)), [Step::Edit(1)]);
        let both = [Step::Edit(1), Step::Edit(2), Step::Switch, Step::Together(1)];
        assert_eq!(simpler(Step::SideBySide { here: 1, there: 2 }), both);
        assert_eq!(simpler(Step::MadeAgain(1)), [Step::Edit(1), Step::Switch]);
        assert_eq!(simpler(Step::Pruned { edit: 1, part: Part::Scripts }), [Step::Clean, Step::Edit(1)]);
        assert_eq!(simpler(Step::InParts(1)), [Step::Edit(1)]);
    }

    #[test]
    fn a_smaller_edit_is_simpler_whatever_happens_around_it() {
        let half = |edit: &u8| if *edit > 1 { vec![edit / 2] } else { vec![] };
        assert_eq!(Step::Edit(8).simpler(half), [Step::Edit(4)]);
        assert_eq!(Step::Disguised(8).simpler(half), [Step::Clean, Step::Edit(8), Step::Disguised(4)]);
        let during = |edit, then| Step::DuringBuild { edit, then, after_ms: PATIENCE_MS, disguised: false };
        assert_eq!(during(8, 6).simpler(half)[2..], [during(4, 6), during(8, 3)]);
        assert_eq!(during(1, 6).simpler(half)[2..], [during(1, 3)]);
        let side_by_side = |here, there| Step::SideBySide { here, there };
        assert_eq!(side_by_side(8, 6).simpler(half)[4..], [side_by_side(4, 6), side_by_side(8, 3)]);
        let killed = |edit| Step::Killed { edit, when: Moment::Files(1), by: Signal::Kill };
        assert_eq!(killed(8).simpler(half)[1..], [killed(4)]);
        assert_eq!(Step::Together(8).simpler(half)[2..], [Step::Together(4)]);
        assert_eq!(Step::FullDisk(8).simpler(half)[2..], [Step::FullDisk(4)]);
        let abandoned = |edit, then| Step::Abandoned { edit, then };
        assert_eq!(abandoned(8, 6).simpler(half)[2..], [abandoned(4, 6), abandoned(8, 3)]);
        let errand = |edit| Step::Errand { edit, errand: Errand::Check, at_once: false };
        assert_eq!(errand(8).simpler(half)[1..], [errand(4)]);
    }

    #[test]
    fn a_death_that_can_be_repeated_is_better_than_one_by_the_clock() {
        let killed = |when| Step::Killed { edit: 1, when, by: Signal::Kill };
        let files = |files| killed(Moment::Files(files));
        let interrupted = Step::Killed { edit: 1, when: Moment::Files(8), by: Signal::Interrupt };
        assert_eq!(simpler(interrupted), [Step::Edit(1), files(8)]);
        assert_eq!(simpler(killed(Moment::Ms(9))), [Step::Edit(1), files(1), files(2), files(4), files(8)]);
        assert_eq!(simpler(files(8)), [Step::Edit(1), files(1)]);
        assert_eq!(simpler(files(1)), [Step::Edit(1)]);
    }

    #[test]
    fn its_kind_is_the_name_it_is_written_with() {
        let steps = [
            Step::Edit(1),
            Step::Disguised(1),
            Step::DuringBuild { edit: 1, then: 2, after_ms: 3, disguised: false },
            Step::Killed { edit: 1, when: Moment::Files(3), by: Signal::Kill },
            Step::Clean,
            Step::Move,
            Step::Switch,
            Step::Together(1),
            Step::Damage(1),
            Step::FullDisk(1),
            Step::Errand { edit: 1, errand: Errand::Clippy, at_once: true },
            Step::Abandoned { edit: 1, then: 2 },
            Step::Cleared { edit: 1, when: Moment::Files(3) },
            Step::Gone(1),
            Step::ThereAndBack { edit: 1, built: true },
            Step::SideBySide { here: 1, there: 2 },
            Step::MadeAgain(1),
            Step::Pruned { edit: 1, part: Part::Incremental },
            Step::InParts(1),
        ];
        assert_eq!(steps.each_ref().map(Step::kind), DECK.map(|(kind, _)| kind));
        for step in steps {
            assert!(serde_json::to_string(&step).unwrap().contains(&format!("\"{}\"", step.kind())), "{step}");
        }
    }

    #[test]
    fn it_survives_being_written_down() {
        let killed = |by| Step::Killed { edit: 2, when: Moment::Ms(3), by };
        let steps = [Step::Edit(1), Step::Clean, Step::Damage(9), killed(Signal::Kill), killed(Signal::Interrupt)];
        let text = serde_json::to_string(&steps).unwrap();
        // The older reports do not say how a build died, and all of them died like that.
        let expected = r#"[{"edit":1},"clean",{"damage":9},{"killed":{"edit":2,"when":{"ms":3}}},"#;
        assert!(text.starts_with(expected) && text.ends_with(r#""by":"interrupt"}}]"#), "{text}");
        assert_eq!(serde_json::from_str::<Vec<Step<i32>>>(&text).unwrap(), steps);
        let old = r#"{"during-build":{"edit":1,"then":2,"after_ms":3}}"#;
        let during = Step::DuringBuild { edit: 1, then: 2, after_ms: 3, disguised: false };
        assert_eq!((serde_json::from_str(old).unwrap(), serde_json::to_string(&during).unwrap()), (during, old.into()));
    }
}
