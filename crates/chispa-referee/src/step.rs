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

/// One thing that happens. Every step ends with a build and its tests, and after each one stock Cargo is
/// right.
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
    },
    /// An edit whose build is killed. Then it builds again.
    Killed {
        /// The one that is being compiled.
        edit: E,
        /// When it dies.
        when: Moment,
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
}

/// How long to wait for a compiler that says when it has read the files.
pub const PATIENCE_MS: u64 = 5000;

impl<E> Step<E> {
    /// Names of the kinds of step.
    pub const KINDS: [&str; 14] = [
        "edit",
        "disguised",
        "during-build",
        "killed",
        "clean",
        "move",
        "switch",
        "together",
        "damage",
        "full-disk",
        "errand",
        "abandoned",
        "cleared",
        "gone",
    ];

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
            Self::Abandoned { .. } | Self::Cleared { .. } | Self::Gone(_) => true,
            Self::Errand { at_once, .. } => *at_once,
            Self::Edit(_) | Self::Disguised(_) | Self::Clean | Self::Move | Self::Switch => false,
            Self::Damage(_) | Self::FullDisk(_) => false,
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
            Self::DuringBuild { edit, then, after_ms } => {
                let after_ms = *after_ms;
                with(edit, &|edit| Self::DuringBuild { edit, then: then.clone(), after_ms });
                with(then, &|then| Self::DuringBuild { edit: edit.clone(), then, after_ms });
            }
            Self::Killed { edit, when } => with(edit, &|edit| Self::Killed { edit, when: *when }),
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
            Self::Clean | Self::Move | Self::Switch | Self::Damage(_) => {}
        }
        forms
    }

    /// The same edits, if there are any, with less happening at the same time.
    fn with_less_around(&self) -> Vec<Self> {
        match self {
            Self::Edit(_) | Self::Clean => vec![],
            Self::Disguised(edit) => vec![Self::Clean, Self::Edit(edit.clone())],
            Self::FullDisk(edit) | Self::Cleared { edit, .. } | Self::Gone(edit) => {
                vec![Self::Clean, Self::Edit(edit.clone())]
            }
            Self::Errand { edit, at_once: false, .. } => vec![Self::Edit(edit.clone())],
            Self::Errand { edit, errand, at_once: true } => {
                vec![Self::Edit(edit.clone()), Self::Errand { edit: edit.clone(), errand: *errand, at_once: false }]
            }
            Self::Abandoned { edit, then } => vec![Self::Edit(then.clone()), Self::Edit(edit.clone())],
            Self::Killed { edit, when } => {
                let better: &[u64] = match when {
                    Moment::Ms(_) => &[1, 2, 4, 8],
                    Moment::Files(1) => &[],
                    Moment::Files(_) => &[1],
                };
                let killed = |files: &u64| Self::Killed { edit: edit.clone(), when: Moment::Files(*files) };
                std::iter::once(Self::Edit(edit.clone())).chain(better.iter().map(killed)).collect()
            }
            Self::DuringBuild { edit, then, after_ms } => {
                let mut forms = vec![Self::Edit(then.clone()), Self::Edit(edit.clone())];
                if *after_ms < PATIENCE_MS {
                    forms.push(Self::DuringBuild { edit: edit.clone(), then: then.clone(), after_ms: PATIENCE_MS });
                }
                forms
            }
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
            Self::DuringBuild { edit, then, .. } => write!(f, "{edit}, and {then} while it was being compiled"),
            Self::Killed { edit, when: Moment::Ms(ms) } => write!(f, "{edit}, and its build killed after {ms} ms"),
            Self::Killed { edit, when: Moment::Files(files) } => {
                write!(f, "{edit}, and its build killed when there were {files} files more in the store")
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

    #[test]
    fn it_reads_like_something_that_happened() {
        let show = |step: Step<&str>| step.to_string();
        assert_eq!(show(Step::Edit("generic = 7")), "generic = 7");
        assert_eq!(
            show(Step::Disguised("generic = 7")),
            "generic = 7, with the same size and time, and an empty target directory"
        );
        assert_eq!(
            show(Step::DuringBuild { edit: "generic = 1", then: "generic = 7", after_ms: 50 }),
            "generic = 1, and generic = 7 while it was being compiled"
        );
        let killed = |when| show(Step::Killed { edit: "generic = 7", when });
        assert_eq!(killed(Moment::Ms(50)), "generic = 7, and its build killed after 50 ms");
        assert_eq!(
            killed(Moment::Files(3)),
            "generic = 7, and its build killed when there were 3 files more in the store"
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
        let during = |after_ms| Step::DuringBuild { edit: 1, then: 2, after_ms };
        assert_eq!(simpler(during(5)), [Step::Edit(2), Step::Edit(1), during(PATIENCE_MS)]);
        assert_eq!(simpler(during(PATIENCE_MS)), [Step::Edit(2), Step::Edit(1)]);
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
    }

    #[test]
    fn a_smaller_edit_is_simpler_whatever_happens_around_it() {
        let half = |edit: &u8| if *edit > 1 { vec![edit / 2] } else { vec![] };
        assert_eq!(Step::Edit(8).simpler(half), [Step::Edit(4)]);
        assert_eq!(Step::Disguised(8).simpler(half), [Step::Clean, Step::Edit(8), Step::Disguised(4)]);
        let during = |edit, then| Step::DuringBuild { edit, then, after_ms: PATIENCE_MS };
        assert_eq!(during(8, 6).simpler(half)[2..], [during(4, 6), during(8, 3)]);
        assert_eq!(during(1, 6).simpler(half)[2..], [during(1, 3)]);
        let killed = |edit| Step::Killed { edit, when: Moment::Files(1) };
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
        let killed = |when| Step::Killed { edit: 1, when };
        let files = |files| killed(Moment::Files(files));
        assert_eq!(simpler(killed(Moment::Ms(9))), [Step::Edit(1), files(1), files(2), files(4), files(8)]);
        assert_eq!(simpler(files(8)), [Step::Edit(1), files(1)]);
        assert_eq!(simpler(files(1)), [Step::Edit(1)]);
    }

    #[test]
    fn its_kind_is_the_name_it_is_written_with() {
        let steps = [
            Step::Edit(1),
            Step::Disguised(1),
            Step::DuringBuild { edit: 1, then: 2, after_ms: 3 },
            Step::Killed { edit: 1, when: Moment::Files(3) },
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
        ];
        assert_eq!(steps.each_ref().map(Step::kind), Step::<i32>::KINDS);
        for step in steps {
            assert!(serde_json::to_string(&step).unwrap().contains(&format!("\"{}\"", step.kind())), "{step}");
        }
    }

    #[test]
    fn it_survives_being_written_down() {
        let steps = [Step::Edit(1), Step::Clean, Step::Damage(9), Step::Killed { edit: 2, when: Moment::Ms(3) }];
        let text = serde_json::to_string(&steps).unwrap();
        assert_eq!(text, r#"[{"edit":1},"clean",{"damage":9},{"killed":{"edit":2,"when":{"ms":3}}}]"#);
        assert_eq!(serde_json::from_str::<Vec<Step<i32>>>(&text).unwrap(), steps);
    }
}
