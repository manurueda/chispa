//! What every engine can do, whatever it is made of.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use crate::{Answer, Description};

/// Turns one version of the source into an answer.
pub trait Engine: Sync {
    /// Who would answer in this directory, and which version. Builds nothing. The error is a reason for people.
    fn describe(&self, dir: &Path) -> Result<Description, String>;

    /// Answers, and tells `say` what a person would want to read meanwhile. Never changes the source.
    /// Once `stop` is set, it ends soon, with everything it started, and has not answered.
    fn answer(&self, question: &Question, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Answer;

    /// Whether it uses [`Question::rustc_wrapper`], so that each of its compilers asks for a turn on this machine. If
    /// not, somebody has to ask for all that it does together.
    fn takes_wrapper(&self) -> bool {
        false
    }
}

/// What somebody wants to know, about the files that are on disk now.
#[derive(Debug, Clone)]
pub struct Question {
    /// The worktree. The answer names files and programs relative to it.
    pub root: PathBuf,
    /// Where in it the person is. Cargo chooses packages by that.
    pub dir: PathBuf,
    /// What to do.
    pub action: Action,
    /// Passed on as they come: packages, features, test filters.
    pub args: Vec<OsString>,
    /// Where to keep what is built. Without one, wherever the project says.
    pub target_dir: Option<PathBuf>,
    /// Whether to run everything, also what has not changed since the last time.
    pub again: bool,
    /// The test programs that have to run in any case, by the name that they have in an answer. What they said before
    /// was wrong once, or some of their tests change their mind.
    pub doubtful: Vec<String>,
    /// Whether whoever reads what we `say` sees colours.
    pub color: bool,
    /// A program that takes the place of rustc, to reuse what is already compiled. An engine may do without it.
    pub rustc_wrapper: Option<PathBuf>,
    /// Where the tests put what they need for a moment. Without one, where everybody does.
    pub temporary: Option<PathBuf>,
    /// For the compiler and whatever helps it. The tests do not see them, if the engine can avoid it. An engine that
    /// does not take the wrapper also finds here how many things it may do at once, where Cargo and its tests look.
    pub variables: Vec<(OsString, OsString)>,
    /// Whether Cargo has to refuse what the compiler only warns about. It forgets that when it writes in JSON, so
    /// whoever reads that has to do it.
    pub denies_warnings: bool,
    /// What there is around the source, if somebody has looked. Without it, an engine cannot know whether what it
    /// remembers from the last time is still good.
    pub around: Option<Around>,
}

/// What is around a source and changes what is built: the tools, and the settings that are not in it.
#[derive(Clone, Copy)]
pub struct Around {
    /// A name for all of it. With the same one, the same source gives the same.
    ///
    /// It is a secret of the person. An engine can hide with it what nobody may read, and must not write it down.
    pub name: [u8; 32],
    /// Whether that is another one when this variable has another value. The others only say something about the
    /// terminal, the session or the person. A build can read those too, and then the engine has to look at them by
    /// itself.
    pub covers: fn(&str) -> bool,
}

impl fmt::Debug for Around {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Around(a secret)")
    }
}

impl Question {
    /// Asks this at the top of a worktree as plain Cargo would, and nothing else. Whoever wants something more says it.
    pub fn new(root: impl Into<PathBuf>, action: Action, args: impl IntoIterator<Item: Into<OsString>>) -> Self {
        let root = root.into();
        Self {
            dir: root.clone(),
            root,
            action,
            args: args.into_iter().map(Into::into).collect(),
            target_dir: None,
            again: false,
            doubtful: Vec::new(),
            color: false,
            rustc_wrapper: None,
            temporary: None,
            variables: Vec::new(),
            denies_warnings: false,
            around: None,
        }
    }

    /// The variables that whoever answers starts with, besides those that everybody has here.
    pub fn environment(&self) -> impl Iterator<Item = (&OsStr, &OsStr)> {
        let temporary = self.temporary.iter().map(|it| (OsStr::new("TMPDIR"), it.as_os_str()));
        self.variables.iter().map(|(name, value)| (name.as_os_str(), value.as_os_str())).chain(temporary)
    }

    /// A program that answers, where the person is and with [these variables](Self::environment). It gets nothing of
    /// what Git says to a hook, and so neither do the tests.
    pub(crate) fn command(&self, program: &Path) -> Command {
        let mut command = chispa_process::command(program);
        command.current_dir(&self.dir).envs(self.environment());
        command
    }
}

/// How much to find out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Is it valid Rust?
    Check,
    /// The same, and what does Clippy think of it?
    Clippy,
    /// Does it build?
    Build,
    /// Do its tests pass?
    Test,
}

impl Action {
    /// Everything that stock Rust can find out.
    pub const ALL: [Self; 4] = [Self::Check, Self::Clippy, Self::Build, Self::Test];

    /// The word for it, for Cargo and for people.
    pub fn name(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Clippy => "clippy",
            Self::Build => "build",
            Self::Test => "test",
        }
    }
}
