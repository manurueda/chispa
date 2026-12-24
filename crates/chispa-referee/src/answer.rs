//! What a system answers about one version, in one place.

use std::collections::{BTreeSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::{fs, io};

use crate::errand::Errand;
use crate::facts::{BUILD, BYTES, Facts, PASSES, TESTS, Transcript};
use crate::lab::{self, End, Given, Lab, Until};
use crate::layout::Place;
use crate::system::System;

/// What a system does after an edit.
#[derive(Debug)]
pub struct Work {
    /// The build, or another command.
    pub built: Ran,
    /// The tests, if it builds and there are any.
    pub tested: Option<Ran>,
    /// The same as the first one, once more, if that went well.
    pub again: Option<Ran>,
}

impl Work {
    /// The last lines for people of whatever did not go well, or of the build.
    pub fn said(&self) -> &[String] {
        &self.tested.as_ref().filter(|tested| tested.end != End::Passed).unwrap_or(&self.built).said
    }
}

/// A command that has ended.
#[derive(Debug)]
pub struct Ran {
    /// How it ended.
    pub end: End,
    /// What it said, understood.
    pub transcript: Transcript,
    /// The last lines that were for people.
    pub said: Vec<String>,
}

/// Everything there is to compare.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    /// What anybody can see: diagnostics, tests and what the programs print.
    pub behaviour: Facts,
    /// The bytes of every file that was built.
    pub bytes: Facts,
    /// Why it says nothing about the program, if something else went wrong.
    pub doubt: Option<String>,
}

/// A system at work in a worktree.
#[derive(Debug, Clone, Copy)]
pub struct Site<'a> {
    /// Where all this happens.
    pub lab: &'a Lab,
    /// Who builds.
    pub system: &'a System,
    /// The worktree.
    pub place: &'a Place,
    /// What the version gives besides its files.
    pub given: &'a Given,
}

/// How many lines we keep of what is said.
const LAST: usize = 30;

/// The fact that says what Cargo did when there was nothing to do.
const AGAIN: &str = "the same command once more";

impl Site<'_> {
    /// Builds, or tries to until somebody decides that it is enough.
    pub fn build(&self, until: Until<'_>) -> io::Result<Ran> {
        self.run(&self.system.build, self.given, until)
    }

    /// Builds, or tries to until somebody decides that it is enough, and does the rest of the work.
    pub fn work(&self, until: Until<'_>) -> io::Result<Work> {
        self.finish(self.build(until)?)
    }

    /// Runs the tests after a build, and then builds again. Nobody may look at how it went, but it has to be done
    /// anyway: what the tests leave behind can be what goes wrong after the next step.
    pub fn finish(&self, built: Ran) -> io::Result<Work> {
        let passes = built.end == End::Passed;
        let until = |time| self.lab.is_too_long(time);
        let test = Some(&self.system.test).filter(|test| passes && !test.is_empty());
        let tested = test.map(|test| self.run(test, self.given, &until)).transpose()?;
        let again = passes.then(|| self.build(&until)).transpose()?;
        Ok(Work { built, tested, again })
    }

    /// Runs another command of Cargo, if the system can do that.
    pub fn errand(&self, errand: Errand) -> io::Result<Option<Ran>> {
        if self.system.cargo.is_empty() {
            return Ok(None);
        }
        let (command, given) = errand.command(&self.system.cargo, self.given);
        self.run(&command, &given, &|time| self.lab.is_too_long(time)).map(Some)
    }

    /// The same, and then once more.
    pub fn errand_twice(&self, errand: Errand) -> io::Result<Option<Work>> {
        let Some(built) = self.errand(errand)? else { return Ok(None) };
        let again = if built.end == End::Passed { self.errand(errand)? } else { None };
        Ok(Some(Work { built, tested: None, again }))
    }

    /// Forgets what was built here.
    pub fn clean(&self) -> io::Result<()> {
        match self.system.clean.as_slice() {
            [] => lab::remove(&self.place.target),
            command => self.run(command, self.given, &|time| self.lab.is_too_long(time)).map(drop),
        }
    }

    /// Looks at what was done, and runs the programs if that is safe.
    pub fn look(&self, work: &Work, is_safe_to_run: bool) -> io::Result<Answer> {
        let Work { built, tested, again } = work;
        let mut answer = Answer { behaviour: built.transcript.facts.clone(), ..Answer::default() };
        let end = match built.end {
            End::Passed => PASSES,
            End::Failed => "fails",
            End::Killed => "does not end",
        };
        answer.behaviour.add(BUILD, end);
        answer.doubt.clone_from(&built.transcript.crash);
        for (message, file) in &built.transcript.named {
            let is_there = if self.lab.real(file).exists() { "is there" } else { "is not there" };
            answer.behaviour.add(format!("the file that a message names, {message}"), is_there);
        }
        if built.end != End::Passed {
            let excuse = (built.end == End::Killed || !answer.behaviour.has_error()).then(|| built.said.join("\n"));
            answer.doubt = answer.doubt.or(excuse);
            return Ok(answer);
        }
        self.weigh(&built.transcript, &mut answer);
        if let Some(tested) = tested {
            answer.behaviour.merge(tested.transcript.facts.clone());
            answer.behaviour.add(TESTS, if tested.end == End::Passed { "pass" } else { "fail" });
            answer.doubt = answer.doubt.or_else(|| tested.transcript.crash.clone());
        }
        if let Some(again) = again {
            answer.behaviour.add(AGAIN, difference(built, again));
        }
        for program in built.transcript.programs.iter().filter(|_| is_safe_to_run) {
            self.listen(program, &mut answer.behaviour);
        }
        Ok(answer)
    }

    fn run(&self, command: &[String], given: &Given, until: Until<'_>) -> io::Result<Ran> {
        let (mut transcript, mut said) = (Transcript::default(), VecDeque::new());
        let given = self.place.given.with(given);
        let end = self.lab.run(self.system, command, &self.place.workspace, &given, until, &mut |line| {
            transcript.line(line);
            if !line.starts_with('{') {
                said.push_back(line.into());
                said.drain(..said.len().saturating_sub(LAST));
            }
        })?;
        Ok(Ran { end, transcript, said: said.into() })
    }

    /// What is in the files that were built, and what Cargo writes next to them of where that comes from.
    fn weigh(&self, transcript: &Transcript, answer: &mut Answer) {
        for named in transcript.artifacts.iter().collect::<BTreeSet<_>>() {
            let path = self.lab.real(named);
            let name = self.short(&path);
            let mut hasher = DefaultHasher::new();
            let weight = fs::read(&path).map(|content| {
                content.hash(&mut hasher);
                format!("{} bytes, {:016x}", content.len(), hasher.finish())
            });
            answer.bytes.add(format!("{BYTES}{name}"), weight.unwrap_or_else(|error| error.to_string()));
            if let Ok(list) = fs::read_to_string(path.with_extension("d")) {
                let list = self.lab.neutral(&list).trim_end().replace(" {lab}", "\n{lab}");
                answer.behaviour.add(format!("what {name} was made from"), list);
            }
        }
    }

    /// The path of something that was built, from `target` if it is there, wherever that is.
    fn short(&self, path: &Path) -> String {
        let inside = path.strip_prefix(&self.place.target).map(|it| Path::new("target").join(it));
        let short = inside.unwrap_or_else(|_| path.strip_prefix(&self.place.workspace).unwrap_or(path).to_owned());
        self.lab.neutral(&short.to_string_lossy())
    }

    /// What a program prints. Each `name=value` is a fact of its own.
    fn listen(&self, program: &Path, facts: &mut Facts) {
        let name = program.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let command = [self.lab.real(program).to_string_lossy().into_owned()];
        let mut lines = Vec::new();
        let given = Given::default();
        let mut listen = |line: &str| lines.push(line.to_owned());
        let until = |time| self.lab.is_too_long(time);
        let end = self.lab.run(self.system, &command, &self.place.workspace, &given, &until, &mut listen);
        for line in lines {
            match line.split_once('=') {
                Some((what, value)) => facts.add(format!("{name} prints {what}"), value),
                None => facts.add(format!("{name} prints"), line),
            }
        }
        facts.add(
            name,
            match end {
                Ok(End::Passed) => "ends well".into(),
                Ok(End::Failed) => "ends badly".into(),
                Ok(End::Killed) => "does not end".into(),
                Err(error) => format!("does not start: {error}"),
            },
        );
    }
}

/// What a command did that it had done already, and what it does not say any more or says now.
fn difference(first: &Ran, again: &Ran) -> String {
    let (before, now) = (&first.transcript.facts, &again.transcript.facts);
    let compiled = again.transcript.compiled.iter().map(|it| format!("compiles {it}"));
    let lost = before.said_only_here(now).map(|it| format!("says nothing of {it}"));
    let new = now.said_only_here(before).map(|it| format!("says for the first time {it}"));
    let failed = (again.end != End::Passed).then(|| "does not pass".into());
    let all: Vec<_> = failed.into_iter().chain(compiled).chain(lost).chain(new).collect();
    if all.is_empty() { "has nothing to do and says the same".into() } else { all.join("\n") }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::project::Project;
    use crate::toy::{self, Toy};
    use crate::tree::{self, Times, Tree};

    /// What a toy system says about a number.
    fn answer(build: &str, number: u32) -> (Work, Answer) {
        let root = tempfile::tempdir().unwrap();
        let lab = Lab::new(root.path(), None, Duration::from_secs(20)).unwrap();
        let (place, given) = (lab.layout().place(&lab, "one", &lab.path("one"), Path::new("")), Given::default());
        tree::change(&place.root, &Tree::new(), &Toy.tree(&number).unwrap(), Times::New).unwrap();
        let system = toy::system("toy", build);
        let site = Site { lab: &lab, system: &system, place: &place, given: &given };
        let work = site.work(&|_| false).unwrap();
        let answer = site.look(&work, true).unwrap();
        site.clean().unwrap();
        assert!(!place.target.exists());
        (work, answer)
    }

    fn facts(pairs: &[(&str, &str)]) -> Facts {
        let mut facts = Facts::default();
        pairs.iter().for_each(|(what, value)| facts.add(*what, *value));
        facts
    }

    /// A program, which `say` does not mention.
    const PROGRAM: &str = r##"
        printf '#!/bin/sh\necho number=7\necho hello\n' > target/run; chmod +x target/run
        printf '{"reason":"compiler-artifact","target":{"kind":["bin"]},"profile":{"test":false},'
        printf '"filenames":[],"executable":"%s/target/run"}\n' "$PWD"
    "##;

    #[test]
    fn it_looks_at_the_build_the_tests_and_the_programs() {
        let (work, answer) = answer(&format!("echo hello; compile > target/app; say; {PROGRAM}"), 7);
        assert_eq!((work.built.end, work.said()), (End::Passed, &["hello".into()][..]));
        let expected = [
            ("build", "passes"),
            ("test number", "0007"),
            ("test place", "{lab}/one"),
            ("tests", "pass"),
            ("the same command once more", "has nothing to do and says the same"),
            ("run", "ends well"),
            ("run prints number", "7"),
            ("run prints", "hello"),
        ];
        assert_eq!(answer.behaviour, facts(&expected));
        assert_eq!(answer.doubt, None);
    }

    #[test]
    fn bytes_are_told_apart_even_if_nobody_can_see_it() {
        let (_, plain) = answer("compile > target/app; say", 7);
        let (_, other) = answer("compile > target/app; echo more >> target/app; say", 7);
        assert_eq!(plain.behaviour, other.behaviour);
        let differences = other.bytes.against(&plain.bytes);
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].what, "bytes of target/app");
    }

    #[test]
    fn a_build_that_fails_has_nothing_more_to_look_at() {
        let (work, answer) = answer("compile > target/app; say; echo oh no >&2; exit 1", 7);
        assert!(work.tested.is_none());
        assert_eq!(work.said(), ["oh no"]);
        assert_eq!((answer.behaviour, answer.bytes), (facts(&[("build", "fails")]), Facts::default()));
        assert_eq!(answer.doubt.as_deref(), Some("oh no"));
    }

    #[test]
    fn if_only_the_tests_fail_they_are_who_has_something_to_say() {
        // The toy tests a program by reading it.
        let (work, answer) = answer("compile > target/app; say; echo fine; rm target/app", 7);
        assert_eq!(work.built.end, End::Passed);
        assert_eq!(value(&answer, "tests"), "fail");
        assert!(work.said()[0].contains("target/app"), "{:?}", work.said());
    }

    /// What Cargo says when the compiler has something to say too: `warn` sends people to a file, and `made` is told
    /// whether there was nothing to do.
    const SPEAKER: &str = r##"
        warn() {
            printf '{"reason":"compiler-message","message":{"level":"warning","message":"long",'
            printf '"rendered":"see \047%s/target/type.txt\047","spans":[]}}\n' "$PWD"
        }
        made() {
            printf '{"reason":"compiler-artifact","target":{"name":"app"},"fresh":%s,' "$1"
            printf '"filenames":["%s/target/app"]}\n' "$PWD"
        }
        compile > target/app
        printf '%s: %s %s\n' "$PWD/target/app" "$PWD/number" "$PWD/other\ number" > target/app.d
    "##;

    /// The value of the fact whose name starts like this, in a build that passes.
    fn value(answer: &Answer, what: &str) -> String {
        let all = answer.behaviour.against(&facts(&[("build", "passes")]));
        let found = all.into_iter().find(|it| it.what.starts_with(what)).and_then(|it| it.system);
        found.unwrap_or_else(|| panic!("nothing is called {what}"))
    }

    #[test]
    fn a_second_build_should_have_nothing_to_do_and_say_the_same() {
        let (_, right) = answer(
            &format!("{SPEAKER} warn; made $([ -e target/again ] && echo true || echo false); : > target/again"),
            7,
        );
        assert_eq!(value(&right, "the same command once more"), "has nothing to do and says the same");
        let (_, wrong) = answer(&format!("{SPEAKER} [ -e target/again ] || warn; made false; : > target/again"), 7);
        assert_eq!(value(&wrong, "the same command once more"), "compiles app\nsays nothing of warning: long");
    }

    #[test]
    fn it_looks_at_the_files_that_messages_and_lists_name() {
        let named = "the file that a message names, warning: long";
        let (_, wrong) = answer(&format!("{SPEAKER} warn; made true"), 7);
        assert_eq!(value(&wrong, named), "is not there");
        let list = "{lab}/one/target/app:\n{lab}/one/number\n{lab}/one/other\\ number";
        assert_eq!(value(&wrong, "what target/app was made from"), list);
        let (_, right) = answer(&format!("{SPEAKER} warn; made true; : > target/type.txt"), 7);
        assert_eq!(value(&right, named), "is there");
    }

    #[test]
    fn a_program_that_is_not_there_is_something_to_see() {
        let (_, answer) = answer(&format!("compile > target/app; {PROGRAM} rm target/run"), 7);
        let differences = answer.behaviour.against(&facts(&[("build", "passes")]));
        let run = differences.iter().find(|difference| difference.what == "run").unwrap();
        assert!(run.system.as_ref().unwrap().starts_with("does not start: "), "{run:?}");
    }
}
