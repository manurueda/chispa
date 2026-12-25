//! One worktree, and everything that Chispa keeps about it.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use std::{io, mem, thread};

use chispa_engine::{Action, Answer, Around, NEWEST_CARGO, Outcome, Question, options};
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
use crate::elsewhere::Asked;
use crate::home::Home;
use crate::mistakes::{self, Mistake, Mistakes};
use crate::surroundings::{Named, Surroundings, throughout};
use crate::{notes, review, temporary};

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
    /// The names of that here.
    surroundings: Named,
    /// What the shared cache has been wrong about until now.
    mistakes: BTreeSet<Mistake>,
}

/// What is not as it was around a source, once our tests have run.
#[derive(Default)]
pub struct After {
    /// The files of the source.
    pub moved: Vec<PathBuf>,
    /// What somebody may have saved meanwhile, of what Git ignores.
    pub saved: Vec<PathBuf>,
    /// The name of what is [left](Source::left) by now.
    pub left: Option<Digest>,
}

impl Source {
    /// The name of the files.
    pub fn name(&self) -> Digest {
        digest(self.snapshot.id())
    }

    /// The name of the tools, and of what there is around the files. With another `.env` this is another question, and
    /// so it is once we know that a tool of ours was wrong.
    pub fn tools(&self) -> Digest {
        let others = [self.surroundings.name, mistakes::name(&self.mistakes)];
        others.iter().flatten().fold(digest(self.environment.id()), |all, it| both(&all, it))
    }

    /// The name of what our tests have left around the files since then, if there is anything. It is the same question,
    /// and with this it may have another answer.
    pub fn left(&self) -> Option<Digest> {
        self.surroundings.left
    }

    /// A question about this source, with all that its [name](Self::tools) is made of.
    fn asked(&self) -> Asked {
        let (ignored, wrong) = (self.surroundings.name, mistakes::name(&self.mistakes));
        let others = [("what Git ignores", ignored), ("what the shared cache was wrong about", wrong)];
        let others = others.into_iter().filter_map(|(name, it)| Some((name.to_owned(), it?.to_string())));
        let notes = self.environment.notes().into_iter().chain(others).collect();
        Asked { snapshot: self.name(), tools: self.tools(), notes, plain: None }
    }

    /// Whether a commit has [files that are not here](Snapshot::lacks_files). What is known about this source says
    /// nothing about those.
    pub fn lacks_files(&self) -> bool {
        self.snapshot.lacks_files()
    }

    /// Whether these names say everything. If there is more around the files than somebody can look at, it may not be
    /// as it was the last time that they were the same.
    pub fn is_whole(&self) -> bool {
        !self.left_out.has_more()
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
            let last = self.surroundings.after_last_question().map_err(|error| error.to_string())?;
            let now = mem::replace(&mut source.surroundings, last);
            if !self.known(&source)?.iter().any(is_waiting) {
                source.surroundings = now;
            }
        }
        Ok(source)
    }

    /// Our tests have just answered a question about this source. What they leave behind makes no other question of the
    /// next one, if Git ignores it.
    pub fn leave(&self, source: &Source) -> Result<After, String> {
        let (moved, now) = source.snapshot.look_again().map_err(|error| error.to_string())?;
        let left = self.surroundings.leave(source.surroundings, &source.left_out, &now);
        let (left, first) = left.map_err(|error| error.to_string())?;
        Ok(After { moved, saved: first.into_iter().map(PathBuf::from).collect(), left })
    }

    /// The files of the source that our tests have written in two runs, one after the other, and left as they were.
    /// Those that generate code do it, to compare it with what was there.
    pub fn habits(&self) -> BTreeSet<PathBuf> {
        notes::read(&self.diary.habits()).unwrap_or_default()
    }

    /// Remembers some more. If that cannot be written, the next answer takes two runs too.
    pub fn remember_habits(&self, files: Vec<PathBuf>) {
        let mut all = self.habits();
        let known = all.len();
        all.extend(files);
        if all.len() > known {
            _ = notes::write(&self.diary.habits(), &all);
        }
    }

    /// Whether a source is not as it was, or what Git ignores around it.
    pub fn has_moved(&self, source: &Source) -> Result<bool, String> {
        let (moved, now) = source.snapshot.look_again().map_err(|error| error.to_string())?;
        Ok(!moved.is_empty() || self.name_of(&now)?.name != source.surroundings.name)
    }

    /// Copies the files of a source with what there is around them by now, because somebody may have asked long ago.
    /// Returns what the copy has, as a source with names of its own. If something changes in the middle nobody knows
    /// what the copy has, and these are names that nobody will ask about.
    pub fn copy<T>(&self, source: &Source, copy: impl FnOnce(&Snapshot) -> T) -> Result<(T, Source), String> {
        let look = || self.look_with(|_| source.snapshot.with_what_is_around());
        let mut copied = look()?;
        let done = copy(&copied.snapshot);
        let now = look()?;
        if copied.tools() != now.tools() {
            copied.surroundings.name = Some(both(&copied.tools(), &now.tools()));
        }
        copied.surroundings.left = throughout(copied.left(), now.left());
        Ok((done, copied))
    }

    fn name_of(&self, left_out: &LeftOut) -> Result<Named, String> {
        self.surroundings.name(left_out).map_err(|error| error.to_string())
    }

    /// Looks at what a commit would contain.
    pub fn look_at_commit(&self) -> Result<Source, String> {
        self.look_with(Worktree::staged)
    }

    /// Looks at what the last commit has.
    pub fn look_at_last_commit(&self) -> Result<Source, String> {
        self.look_with(Worktree::committed)
    }

    fn look_with(
        &self,
        files: impl FnOnce(&Worktree) -> Result<Snapshot, chispa_snapshot::Error>,
    ) -> Result<Source, String> {
        thread::scope(|scope| {
            let environment = scope.spawn(|| self.environment());
            let snapshot = files(&self.worktree).map_err(|error| error.to_string())?;
            let left_out = snapshot.look_at_left_out().map_err(|error| error.to_string())?;
            let environment = environment.join().map_err(|_| "looking at the tools failed")??;
            let (surroundings, mistakes) = (self.name_of(&left_out)?, self.look_at_mistakes()?);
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

    /// A name for the variables that Cargo gives to whatever it starts for a question, if its configurations have any.
    pub fn given_variables(&self, question: &Question) -> Result<Option<Id>, String> {
        chispa_snapshot::given_variables(&question.dir, &question.args, &self.key).map_err(|error| error.to_string())
    }

    /// Whether the tools are still those of a source, according to themselves and not to what we remember of them.
    pub fn has_tools_of(&self, source: &Source) -> Result<bool, String> {
        let tools = Environment::observe_again(&self.dir(), &self.key).map_err(|error| error.to_string())?;
        Ok(tools.id() == source.environment.id())
    }

    /// The same, going by what we remember of them. That takes a moment, so it is for whoever has just used them.
    pub fn still_has_tools_of(&self, source: &Source) -> Result<bool, String> {
        Ok(self.environment()?.id() == source.environment.id())
    }

    /// The tools of a source, with a name for an engine that nobody else knows. Nothing if their Cargo is newer than
    /// those that we have read, because nobody can say when that one builds again. So it is always asked.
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
        Ok(Subject { snapshot: source.name(), environment: source.tools(), left: source.left(), command })
    }

    /// What is known about a source that is here. What was left behind for a newer one counts again, because that one
    /// is not here any more. If our tests have [left](Source::left) something since somebody was told an answer here,
    /// they go by it until they ask again.
    pub fn known(&self, source: &Source) -> Result<Vec<Verdict>, String> {
        let bring_back = |it: Verdict| match it.word() {
            Word::Superseded => self.book.ask(it.subject(), self.root()).map(|again| again.unwrap_or(it)),
            _ => Ok(it),
        };
        let known = self.book.known(&source.name(), &source.tools(), source.left(), self.root());
        let known = known.map_err(|error| error.to_string())?;
        known.into_iter().map(bring_back).collect::<Result<_, _>>().map_err(|error| error.to_string())
    }

    /// Why nothing is known about a source that is here.
    pub fn why_unknown(&self, source: &Source) -> String {
        let last = Asked::read(&self.diary.around());
        let why = last.and_then(|it| it.why_not(&source.asked()));
        why.unwrap_or_else(|| "nobody has asked about this source yet".into())
    }

    /// Somebody gets an answer about this source. If they ask for it again in another place, they can hear what is not
    /// the same there.
    pub fn has_answered(&self, source: &Source) -> io::Result<()> {
        source.asked().write(&self.diary.around())
    }

    /// Plain Cargo is going to run in our place, for this reason, and whoever waits later can hear it. If we cannot
    /// look at the source now either, or write, they hear only that nobody has asked.
    pub fn is_plain(&self, why: &str) {
        if let Ok(source) = self.look() {
            _ = Asked { plain: Some(why.into()), ..source.asked() }.write(&self.diary.around());
        }
    }
}

/// The desk of a new project in a repository of its own, for the tests of this crate. When the other two go, so does
/// all that is on the disk.
#[cfg(test)]
pub fn of_a_new_project() -> (Desk, chispa_engine::kit::Project, tempfile::TempDir) {
    let (project, home) = (chispa_engine::kit::Project::new().unwrap(), tempfile::tempdir().unwrap());
    let there = Home::new(home.path().join("state"), home.path().join("cache"));
    (of_a_new_repository(project.root(), &there), project, home)
}

/// The same for a repository with nothing in it.
#[cfg(test)]
pub fn of_a_new_repository(root: &Path, home: &Home) -> Desk {
    std::fs::create_dir_all(root).unwrap();
    let git = chispa_process::command("git").args(["init", "-q"]).current_dir(root).status();
    assert!(git.unwrap().success());
    Desk::open(root, home.clone()).unwrap()
}

fn find(dir: &Path) -> Result<Worktree, String> {
    Worktree::find(dir).map_err(|error| format!("this has no name without Git: {error}"))
}

/// The question that a command was, for the copy of the source that is in `root`. If there is no project of Cargo in it
/// for that command, there is no question about this source either.
pub fn question(command: &Command, root: &Path) -> Result<Question, String> {
    let (action, args) = command.args.split_first().ok_or("an empty command")?;
    let action = Action::ALL.into_iter().find(|it| it.name() == action);
    let action = action.ok_or_else(|| format!("`{command}` is not a question"))?;
    let dir = root.join(&command.dir);
    if !has_project(&dir, root, args) {
        return Err(no_project(&command.dir));
    }
    let temporary = (action == Action::Test).then(|| temporary::directory(root)).flatten();
    Ok(Question { dir, temporary, ..Question::new(root, action, args) })
}

/// Whether Cargo finds a project for these arguments between this directory and `root`. It does not stop there. A copy
/// is somewhere in the home of a person, and whoever typed `cargo init` there once has a project that nobody remembers.
/// Its tests pass whatever this source says.
fn has_project(dir: &Path, root: &Path, args: &[String]) -> bool {
    let says_which = options::has(args, "--manifest-path");
    says_which || dir.ancestors().take_while(|it| it.starts_with(root)).any(|it| it.join("Cargo.toml").exists())
}

/// Why there is no question, and what to do. `dir` is empty at the top, and that is where the guard asks.
fn no_project(dir: &str) -> String {
    let place = if dir.is_empty() { "at the top of".into() } else { format!("in {dir}, or above it in") };
    format!(
        "there is no Cargo.toml {place} the repository, and Cargo looks for one outside of it. Ask `chispa test` in the \
         directory of your project"
    )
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
        note: None,
    }
}

/// What time it is.
pub fn now() -> Time {
    SystemTime::now().into()
}

/// The name of two things together.
fn both(one: &Digest, other: &Digest) -> Digest {
    blake3::hash(format!("{one} {other}").as_bytes()).into()
}

fn digest(id: Id) -> Digest {
    blake3::Hash::from(id).into()
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;

    use chispa_snapshot::Shadow;
    use chispa_verdict::compare::TestName;

    use super::*;

    #[test]
    fn every_program_with_a_test_in_doubt_runs_in_any_case() {
        let (desk, _project, _home) = of_a_new_project();
        let test = |program: &str| TestName { program: Some(program.into()), name: Some("one".into()) };
        assert!(desk.doubtful().unwrap().is_empty());
        desk.flaky.remember(&[test("a.rs"), test("b.rs")], now()).unwrap();
        desk.stale.remember(&[test("c.rs")], now()).unwrap();
        assert_eq!(desk.doubtful().unwrap(), ["a.rs", "b.rs", "c.rs"]);
    }

    /// An answer about such a copy would be about something that nobody has asked, and it can be the wrong one.
    #[test]
    fn a_copy_of_what_changes_meanwhile_has_a_name_of_its_own() {
        let (desk, project, _home) = of_a_new_project();
        project.write(".gitignore", "/target\n/secret\n/made\n");
        project.write("secret", "1");
        let copy = |source: &Source, meanwhile: &dyn Fn()| names(&desk.copy(source, |_| meanwhile()).unwrap().1);
        let source = desk.look().unwrap();
        assert_eq!(copy(&source, &|| ()), (source.tools(), None));
        let (mixed, _) = copy(&source, &|| project.write("secret", "2"));
        assert!(mixed != source.tools() && mixed != desk.look().unwrap().tools());

        // What our tests have left has its own name.
        let source = desk.look().unwrap();
        project.write("made", "");
        let left = desk.leave(&source).unwrap().left;
        assert!(left.is_some());
        assert_eq!(copy(&source, &|| ()), (source.tools(), left));
        let (tools, mixed) = copy(&source, &|| fs::remove_file(project.root().join("made")).unwrap());
        assert_eq!(tools, source.tools());
        assert!(mixed != left && mixed != desk.look().unwrap().left());
    }

    fn names(of: &Source) -> (Digest, Option<Digest>) {
        (of.tools(), of.left())
    }

    /// Somebody may have asked long ago. What the copy has and what its names say come from the same look, whatever has
    /// come or gone since then around the same files, and also above them.
    #[test]
    fn a_copy_has_what_its_names_say() {
        let (place, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = place.path().canonicalize().unwrap().join("work");
        let desk = of_a_new_repository(&root, &Home::new(home.path().join("state"), home.path().join("cache")));
        let write = |path: &str, text: &str| fs::write(root.join(path), text).unwrap();
        write(".gitignore", "/secret\n");
        write("key", "");
        let git = chispa_process::command("git").args(["add", "-A"]).current_dir(&root).status();
        assert!(git.unwrap().success());
        let permit = |path: &str, mode| {
            fs::set_permissions(root.join(path), Permissions::from_mode(mode)).unwrap();
        };
        // Nobody has added this one, so it says nothing about a commit.
        write("notes", "");
        permit("notes", 0o600);
        let changes: [(&str, &dyn Fn()); 8] = [
            ("what Git ignores comes", &|| write("secret", "1")),
            ("and goes", &|| fs::remove_file(root.join("secret")).unwrap()),
            ("a folder with nothing in it comes", &|| fs::create_dir(root.join("empty")).unwrap()),
            ("and goes", &|| fs::remove_dir(root.join("empty")).unwrap()),
            ("nobody else can read a file", &|| permit("key", 0o600)),
            ("and they can again", &|| permit("key", 0o644)),
            ("something comes above the worktree", &|| write("../.env", "ONE=1")),
            ("and goes", &|| fs::remove_file(root.join("../.env")).unwrap()),
        ];
        let mut copy = Shadow::open(&desk.home.copies(), &desk.worktree).unwrap();
        let there = copy.root().to_owned();
        let has = |root: &Path| {
            let [secret, empty, above] = ["secret", "empty", "../.env"].map(|it| root.join(it).exists());
            (secret, empty, above, fs::metadata(root.join("key")).unwrap().permissions().mode() & 0o777)
        };
        for look in [Desk::look, Desk::look_at_commit] {
            for (what, change) in &changes {
                let source = look(&desk).unwrap();
                change();
                let (updated, copied) = desk.copy(&source, |it| copy.update(it)).unwrap();
                updated.unwrap();
                assert_eq!(names(&copied), names(&look(&desk).unwrap()), "{what}");
                assert_ne!(names(&copied), names(&source), "{what}");
                assert_eq!(has(&there), has(&root), "{what}");
            }
        }
    }

    #[test]
    fn once_the_shared_cache_was_wrong_nobody_goes_on_with_it() {
        let (desk, _project, home) = of_a_new_project();
        let source = desk.look().unwrap();
        assert!(desk.trusts_cache_as(&source).unwrap());
        let wrong = home.path().join("cache/wrong/mid/0.1.0-0123456789abcdef");
        fs::create_dir_all(&wrong).unwrap();
        fs::write(wrong.join("report.txt"), "").unwrap();
        assert!(!desk.trusts_cache_as(&source).unwrap());
        assert!(desk.trusts_cache_as(&desk.look().unwrap()).unwrap(), "this one knows it");
    }
}
