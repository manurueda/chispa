//! What test programs said before, for our own engine. It is in the cache that every worktree shares.

use std::path::PathBuf;
use std::process::Command;

use chispa_cache::{Parts, Run, Runs, Said};
use chispa_engine::{Keep, Launch, Partly, Past, Question, Test};

/// The past of all the worktrees.
pub struct Shared(Runs);

impl Shared {
    /// What is in the cache of that directory. Nothing on a machine where nobody can see what a program looks at.
    pub fn new(cache: PathBuf) -> Option<Self> {
        Runs::are_kept().then(|| Self(Runs::new(cache, chispa_snapshot::matters)))
    }
}

impl Past for Shared {
    fn known(&self, question: &Question, launch: &Launch) -> Option<Vec<Test>> {
        self.0.known(&run(question, launch))
    }

    fn partly_known(&self, question: &Question, launch: &Launch) -> Option<Partly> {
        let Parts { known, unknown } = self.0.partly_known(&run(question, launch))?;
        let test = |(name, result)| Test { program: None, name: Some(name), result, cached: true };
        Some(Partly { known: known.into_iter().map(test).collect(), unknown })
    }

    fn holds(&self, question: &Question, launch: &Launch) -> bool {
        self.0.holds(&run(question, launch))
    }

    fn has_seen(&self, question: &Question, launch: &Launch) -> bool {
        self.0.has_seen(&run(question, launch))
    }

    fn watch<'a>(&'a self, question: &'a Question, launch: &'a Launch, program: &mut Command) -> Option<Keep<'a>> {
        let run = run(question, launch);
        let look = self.0.watch(&run, program)?;
        Some(Box::new(move |tests, is_whole| {
            let each = tests.iter().map(|it| (it.name.as_deref(), it.result)).collect();
            self.0.keep(&run, look, &Said { whole: is_whole.then_some(&tests), tests: each })
        }))
    }
}

fn run<'a>(question: &'a Question, launch: &'a Launch) -> Run<'a> {
    let Launch { program, args, dir, variables } = launch;
    let (made, temporary) = (launch.made(), question.temporary.as_deref());
    Run { program, made, args, dir, variables, worktree: &question.root, temporary }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// There every program that nobody touched would look for itself in vain, and so would the documentation.
    #[test]
    fn there_is_no_past_where_nobody_can_see_what_a_program_looks_at() {
        let can_look = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        assert_eq!(Shared::new("cache".into()).is_some(), can_look);
    }
}
