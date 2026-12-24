//! What test programs said before, for our own engine. It is in the cache that every worktree shares.

use std::path::PathBuf;
use std::process::Command;

use chispa_cache::{Run, Runs};
use chispa_engine::{Keep, Launch, Past, Question, Test};

/// The past of all the worktrees.
pub struct Shared(Runs);

impl Shared {
    /// What is in the cache of that directory.
    pub fn new(cache: PathBuf) -> Self {
        Self(Runs::new(cache, chispa_snapshot::matters))
    }
}

impl Past for Shared {
    fn known(&self, question: &Question, launch: &Launch) -> Option<Vec<Test>> {
        self.0.known(&run(question, launch))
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
        Some(Box::new(move |tests| self.0.keep(&run, look, &tests, tests.is_empty())))
    }
}

fn run<'a>(question: &'a Question, launch: &'a Launch) -> Run<'a> {
    let Launch { program, args, dir, variables } = launch;
    let (made, temporary) = (launch.made(), question.temporary.as_deref());
    Run { program, made, args, dir, variables, worktree: &question.root, temporary }
}
