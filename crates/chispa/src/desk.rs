//! One worktree, and everything that Chispa keeps about it.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use std::{io, mem, thread};

use chispa_engine::{Action, Answer, Around, NEWEST_CARGO, Outcome, Question};
use chispa_snapshot::{Environment, Id, Key, LeftOut, Snapshot, Worktree};
use chispa_verdict::book::Book;
use chispa_verdict::costs::Costs;
use chispa_verdict::flaky::Flaky;
use chispa_verdict::ledger::Ledger;
use chispa_verdict::time::Time;
use chispa_verdict::verdict::{Command, Digest, Subject, Verdict, Word};

use crate::answers::Answers;
use crate::confirm::is_waiting;
use crate::diary::Diary;
use crate::home::Home;
use crate::mistakes::{self, Mistake, Mistakes};
use crate::surroundings::Surroundings;
use crate::{review, temporary};

/// One worktree, and everything that Chispa keeps about it.
pub struct Desk {
    /// The files that somebody is working on.
    pub worktree: Worktree,
    /// Every verdict of this user.
    pub book: Book,
    /// How often each engine was right.
    pub ledger: Ledger,
    /// What it cost to know that.
    pub costs: Costs,
    /// The tests of this repository that change their mind.
    pub flaky: Flaky,
    /// The tests of this repository of which somebody remembered something wrong.
    pub stale: Flaky,
    /// What happened in this worktree.
    pub diary: Diary,
    /// What is being answered in it.
    pub answers: Answers,
    /// What Git ignores in it.
    surroundings: Surroundings,
    /// What the shared cache was wrong about.
    mistakes: Mistakes,
    /// Where everything is kept.
    pub home: Home,
    /// The name of this repository in the ledger and among the costs.
    pub repository: String,
    /// Where the person is, from the top of the worktree.
    inside: PathBuf,
    key: Key,
}

/// The source at one moment, and the tools around it.
pub struct Source {
    /// The files.
    pub snapshot: Snapshot,
    /// The tools and the settings that a build started here would use.
    pub environment: Environment,
    /// What Git ignores around the files.
    left_out: LeftOut,
    /// The name of that here.
    surroundings: Option<Digest>,
    /// What the shared cache has been wrong about until now.
    mistakes: BTreeSet<Mistake>,
}

impl Source {
    /// The name of the files.
    pub fn name(&self) -> Digest {
        digest(self.snapshot.id())
    }

    /// The name of the tools, and of what there is around the files. With another `.env` this is another question, and so
    /// it is once we know that a tool of ours was wrong.
    pub fn tools(&self) -> Digest {
        self.tools_with(self.surroundings)
    }

    fn tools_with(&self, surroundings: Option<Digest>) -> Digest {
        let others = [surroundings, mistakes::name(&self.mistakes)];
        others.iter().flatten().fold(digest(self.environment.id()), |all, it| both(&all, it))
    }
}

impl Desk {
    /// Opens the one of the worktree that contains this directory. The error is a reason for people.
    pub fn open(dir: &Path, home: Home) -> Result<Self, String> {
        Self::of(find(dir)?, dir, home)
    }

    /// The same for whoever works behind. The command that sent for them had opened it, so if there is nothing by now,
    /// somebody has taken Chispa away, and nothing of it may come back.
    pub fn open_again(dir: &Path, home: Home) -> Result<Self, String> {
        // First what can take long.
        let worktree = find(dir)?;
        if home.state.is_dir() {
            Self::of(worktree, dir, home)
        } else {
            Err(format!("{} is gone", home.state.display()))
        }
    }

    fn of(worktree: Worktree, dir: &Path, home: Home) -> Result<Self, String> {
        let dir = dir.canonicalize().map_err(|error| error.to_string())?;
        let inside = dir.strip_prefix(worktree.root()).map_err(|_| "Git says that this directory is not in it")?.into();
        // Paths may say who somebody is, and a name is enough here.
        let repository = blake3::hash(worktree.repository().as_os_str().as_encoded_bytes()).to_hex().to_string();
        let home = review::home_of(&worktree, home)?;
        let state = &home.state;
        let failed = |error: std::io::Error| format!("cannot use {}: {error}", state.display());
        let place = worktree.place_in(&home.worktrees()).map_err(|error| error.to_string())?;
        let worktree = worktree.remembering(place.join("names"));
        Ok(Self {
            book: Book::open(state.join("book")).map_err(failed)?,
            ledger: Ledger::open(state.join("ledger")),
            costs: Costs::open(state.join("costs")),
            flaky: Flaky::open(state.join("flaky").join(&repository)),
            stale: Flaky::open(state.join("stale").join(&repository)),
            answers: Answers::open(place.join("answers")),
            surroundings: Surroundings::open(place.join("surroundings")),
            mistakes: Mistakes::open(state.join("mistakes"), place.clone()),
            diary: Diary::open(place).map_err(failed)?,
            key: Key::open(state).map_err(|error| error.to_string())?,
            worktree,
            repository,
            inside,
            home,
        })
    }

    /// The top of the worktree.
    pub fn root(&self) -> &Path {
        self.worktree.root()
    }

    /// The test programs that have to run in any case, by name.
    pub fn doubtful(&self) -> io::Result<Vec<String>> {
        let tests = self.flaky.known(now())?.into_iter().chain(self.stale.known(now())?);
        Ok(tests.filter_map(|it| it.program).collect::<BTreeSet<_>>().into_iter().collect())
    }

    /// Looks at the files and at the tools as they are now.
    pub fn look(&self) -> Result<Source, String> {
        self.look_with(Worktree::snapshot)
    }

    /// The same, for whoever waits until an answer is confirmed. What Git ignores may have changed since they asked,
    /// because a server does not stop writing, and they are still asking about the same.
    pub fn look_back(&self) -> Result<Source, String> {
        let mut source = self.look()?;
        if self.known(&source)?.is_empty() {
            let now = mem::replace(&mut source.surroundings, self.surroundings.in_last_question());
            if !self.known(&source)?.iter().any(is_waiting) {
                source.surroundings = now;
            }
        }
        Ok(source)
    }

    /// Our tests have just answered a question about this source. What they leave behind makes no other question of the
    /// next one, if Git ignores it. Returns what somebody else may have changed meanwhile of all that.
    pub fn leave(&self, source: &Source) -> Result<Vec<PathBuf>, String> {
        let now = self.look_at_left_out()?;
        let first = self.surroundings.leave(source.surroundings, &source.left_out, &now);
        Ok(first.map_err(|error| error.to_string())?.into_iter().map(PathBuf::from).collect())
    }

    /// Copies a source and what Git ignores around it. Returns the name of the tools with what the copy has of that. If
    /// it changes in the middle nobody knows what the copy has, and this is a name that nobody will ask about.
    pub fn tools_while<T>(&self, source: &Source, copy: impl FnOnce() -> T) -> Result<(T, Digest), String> {
        let look = || Ok::<_, String>(source.tools_with(self.surroundings.name(&self.look_at_left_out()?)));
        let before = look()?;
        let copied = copy();
        let after = look()?;
        Ok((copied, if before == after { after } else { both(&before, &after) }))
    }

    fn look_at_left_out(&self) -> Result<LeftOut, String> {
        self.worktree.snapshot().and_then(|it| it.look_at_left_out()).map_err(|error| error.to_string())
    }

    /// Looks at what a commit would contain.
    pub fn look_at_commit(&self) -> Result<Source, String> {
        self.look_with(Worktree::staged)
    }

    /// Looks at what the last commit has.
    pub fn look_at_last_commit(&self) -> Result<Source, String> {
        self.look_with(Worktree::committed)
    }

    fn look_with(&self, files: fn(&Worktree) -> Result<Snapshot, chispa_snapshot::Error>) -> Result<Source, String> {
        thread::scope(|scope| {
            let environment = scope.spawn(|| self.environment());
            let snapshot = files(&self.worktree).map_err(|error| error.to_string())?;
            let left_out = snapshot.look_at_left_out().map_err(|error| error.to_string())?;
            let environment = environment.join().map_err(|_| "looking at the tools failed")??;
            let (surroundings, mistakes) = (self.surroundings.name(&left_out), self.look_at_mistakes()?);
            Ok(Source { snapshot, environment, left_out, surroundings, mistakes })
        })
    }

    fn look_at_mistakes(&self) -> Result<BTreeSet<Mistake>, String> {
        self.mistakes.look(self.home.caches()).map_err(|error| error.to_string())
    }

    /// Whether nobody has found anything wrong in the shared cache since we looked at a source.
    pub fn trusts_cache_as(&self, source: &Source) -> Result<bool, String> {
        Ok(self.look_at_mistakes()? == source.mistakes)
    }

    /// What the shared cache was wrong about, if nobody has said it in this worktree.
    pub fn untold_mistakes(&self, source: &Source) -> Vec<Mistake> {
        self.mistakes.untold(&source.mistakes)
    }

    /// Whoever is here has read all that.
    pub fn told_mistakes(&self, source: &Source) -> Result<(), String> {
        self.mistakes.tell(&source.mistakes).map_err(|error| error.to_string())
    }

    /// The tools and the settings that a build started here would use.
    pub fn environment(&self) -> Result<Environment, String> {
        Environment::observe(&self.dir(), &self.key).map_err(|error| error.to_string())
    }

    /// Whether the tools are still those of a source, according to themselves and not to what we remember of them.
    pub fn has_tools_of(&self, source: &Source) -> Result<bool, String> {
        let tools = Environment::observe_again(&self.dir(), &self.key).map_err(|error| error.to_string())?;
        Ok(tools.id() == source.environment.id())
    }

    /// The tools of a source, with a name for an engine that nobody else knows. Nothing if their Cargo is newer than those
    /// that we have read, because nobody can say when that one builds again. So it is always asked.
    pub fn around(&self, source: &Source) -> Option<Around> {
        let is_known = source.environment.cargo().is_some_and(|it| it <= (1, NEWEST_CARGO));
        // Where Cargo has to forget something, what we remember of it is of no use either.
        let mistakes = mistakes::name(&source.mistakes).map(|it| format!(" {it}")).unwrap_or_default();
        let name = || self.key.for_others(&format!("tools {}{mistakes}", source.environment.id()));
        is_known.then(|| Around { name: name(), covers: Environment::covers })
    }

    /// Where the person is.
    pub fn dir(&self) -> PathBuf {
        self.root().join(&self.inside)
    }

    /// What a question here is about.
    pub fn subject(&self, source: &Source, action: Action, args: &[OsString]) -> Result<Subject, String> {
        let text = |it: OsString| it.into_string().map_err(|it| format!("{} is not text", it.display()));
        let words = args.iter().cloned().map(text).collect::<Result<Vec<_>, _>>()?;
        let command = Command {
            dir: text(self.inside.clone().into())?,
            args: [action.name().to_owned()].into_iter().chain(words).collect(),
        };
        Ok(Subject { snapshot: source.name(), environment: source.tools(), command })
    }

    /// What is known about a source that is here. What was left behind for a newer one counts again, because that
    /// one is not here any more.
    pub fn known(&self, source: &Source) -> Result<Vec<Verdict>, String> {
        let bring_back = |it: Verdict| match it.word() {
            Word::Superseded => self.book.ask(it.subject(), self.root()).map(|again| again.unwrap_or(it)),
            _ => Ok(it),
        };
        let known = self.book.about(&source.name(), &source.tools()).map_err(|error| error.to_string())?;
        known.into_iter().map(bring_back).collect::<Result<_, _>>().map_err(|error| error.to_string())
    }
}

fn find(dir: &Path) -> Result<Worktree, String> {
    Worktree::find(dir).map_err(|error| format!("this has no name without Git: {error}"))
}

/// The question that a command was, for the copy of the source that is in `root`.
pub fn question(command: &Command, root: &Path) -> Result<Question, String> {
    let (action, args) = command.args.split_first().ok_or("an empty command")?;
    let action = Action::ALL.into_iter().find(|it| it.name() == action);
    let action = action.ok_or_else(|| format!("`{command}` is not a question"))?;
    Ok(Question {
        root: root.into(),
        dir: root.join(&command.dir),
        action,
        args: args.iter().map(Into::into).collect(),
        target_dir: None,
        again: false,
        doubtful: Vec::new(),
        color: false,
        rustc_wrapper: None,
        temporary: (action == Action::Test).then(|| temporary::directory(root)).flatten(),
        variables: Vec::new(),
        around: None,
    })
}

/// The answer of nobody, for this reason.
pub fn nobody(why: String) -> Answer {
    Answer {
        engine: None,
        outcome: Outcome::Unanswered(why),
        tests: Vec::new(),
        errors: Vec::new(),
        cpu_seconds: 0.0,
        exit_code: None,
        warnings: 0,
    }
}

/// What time it is.
pub fn now() -> Time {
    SystemTime::now().into()
}

/// The name of two things together.
fn both(one: &Digest, other: &Digest) -> Digest {
    digest(blake3::hash(format!("{one} {other}").as_bytes()).into())
}

fn digest(id: Id) -> Digest {
    id.to_string().parse().expect("a name has 64 hexadecimal digits")
}
