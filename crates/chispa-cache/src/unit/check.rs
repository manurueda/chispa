//! Compiles something that is in the cache once more, to see whether the cache is right.
//!
//! Nobody waits for whoever confirms an answer, so there one in a hundred results is compiled again before it is used
//! ([`CHECKS_VARIABLE`]). The compiler writes where Cargo wants its outputs, so that they have in them what they would
//! have without us, and Cargo does not hear of it. rustc remembers nothing then, and our library is not in it either:
//! this is what anybody would get from a new clone.
//!
//! If something else comes out, we compile it a second time. If that is something else again, the crate is like that.
//! If both are the same, the cache is wrong: somebody has compiled this with something that counts and that we do not
//! see. Then nothing of that package is [shared any more](mod@crate::wrong), and both results stay for whoever wants to
//! know why.
//!
//! What a crate of the workspace shows to others can only be compared if rustc remembered nothing of it when it made
//! what is in the cache.

use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::{fs, io, process};

use chispa_permits::Priority;
use chispa_store::{Digest, Store};

use super::Unit;
use crate::arguments::with_sessions_in;
use crate::compiler::{self, has_crashed};
use crate::dep_info::DepInfo;
use crate::inputs::{Environment, Inputs};
use crate::message::Message;
use crate::queue::{Build, Turn};
use crate::record::Record;
use crate::versions::{Version, Words};
use crate::{mach, room, wrong};

/// The variable that says how many of each hundred results are checked when nobody waits. And how many of each hundred
/// confirmations begin from nothing, because Cargo can take something old for new, and nobody sees that here.
const CHECKS_VARIABLE: &str = "CHISPA_CHECKS";

/// That many if nobody says it.
const CHECKS: u64 = 1;

/// What came of compiling something again.
pub(crate) struct Checked {
    pub how: How,
    /// The processor time that it took, in milliseconds.
    pub cost: u64,
}

pub(crate) enum How {
    /// The same came out.
    Same,
    /// Something else comes out every time, so nobody can tell. In what they are not the same.
    Restless(String),
    /// The cache is wrong. In what.
    Wrong(String),
}

/// A result that somebody would use now.
struct Candidate<'a> {
    inputs: Inputs,
    /// Its name.
    result: Digest,
    store: &'a Store,
    record: Record,
}

/// Where we put things while we compare. It is gone when this is, and an hour later if we are killed.
struct Aside(PathBuf);

impl Aside {
    /// What was in the cache.
    fn kept(&self) -> PathBuf {
        self.0.join("kept")
    }

    /// What the compiler made the first time.
    fn made(&self) -> PathBuf {
        self.0.join("made")
    }

    /// What it remembers in the meantime.
    fn sessions(&self) -> PathBuf {
        self.0.join("sessions")
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Whether this is one of those few of each hundred that are done again only to compare. The others are believed.
pub fn is_one_to_check(environment: &Environment) -> bool {
    let chosen = environment.get(CHECKS_VARIABLE).and_then(|it| it.parse().ok());
    // The standard library starts each of these with something random.
    RandomState::new().hash_one(()) % 100 < chosen.unwrap_or(CHECKS)
}

impl Unit<'_> {
    /// Checks what somebody would use now, if it is the turn of this one. Nothing if it is not, if there is nothing to
    /// use, or if nobody could compare.
    pub fn check(&self, args: &[String], build: &Build) -> Option<Checked> {
        // Looking for one is as much work as using it, and hardly anybody is chosen.
        let is_chosen = build.priority == Priority::Background && is_one_to_check(self.here.environment);
        let candidate = is_chosen.then(|| self.candidate()).flatten()?;
        // If there is no room for this, for example, the cache is as good as it was.
        self.check_one(&candidate, args, build).ok().flatten()
    }

    fn candidate(&self) -> Option<Candidate<'_>> {
        self.cache.store.records::<Inputs>(&self.key).into_iter().find_map(|inputs| {
            let result = self.result(inputs.state(&self.here));
            let (store, record) = self.results(result).find(|(_, it)| self.obstacle(it).is_none())?;
            Some(Candidate { inputs, result, store, record })
        })
    }

    fn check_one(&self, it: &Candidate, args: &[String], build: &Build) -> io::Result<Option<Checked>> {
        let aside = Aside(self.cache.root.join(format!("{}check-{}", room::CLEARED, process::id())));
        let Some(kept) = self.kept(it, aside.kept())? else { return Ok(None) };
        let args = self.args_for_this(args, &aside, &kept)?;
        let (turn, mut cost) = (build.turn(&self.compiler.program, &args), 0);
        let mut make = || {
            let _ = fs::remove_dir_all(aside.sessions());
            self.make_again(&args, build, turn.as_ref(), &mut cost)
        };

        let Some(mut made) = make()? else { return Ok(None) };
        let differences = kept.differences(&made, it.record.from_nothing, self.here.roots)?;
        if differences.is_empty() {
            return Ok(Some(Checked { how: How::Same, cost }));
        }
        put_aside(&mut made, aside.made())?;
        let Some(again) = make()? else { return Ok(None) };
        let how = if !made.differences(&again, true, self.here.roots)?.is_empty() {
            How::Restless(differences.join(", "))
        } else if !self.is_given_the_same() || self.result(it.inputs.state(&self.here)) != it.result {
            // Somebody has edited it in the meantime, or installed something.
            return Ok(None);
        } else {
            fs::write(aside.0.join(wrong::REPORT), self.report(it, &differences))?;
            let _ = fs::remove_dir_all(aside.sessions());
            wrong::keep(&aside.0, &self.wrong)?;
            How::Wrong(differences.join(", "))
        };
        Ok(Some(Checked { how, cost }))
    }

    /// What is in the cache, once it is in a folder. Nothing if part of it is not there any more.
    fn kept(&self, it: &Candidate, folder: PathBuf) -> io::Result<Option<Version>> {
        let (said, roots) = (&it.record.said, self.here.roots);
        let words = Words::new(&said.messages, &said.stdout, &said.list.1.with_paths(|it| roots.local(it)), roots);
        wrong::make(&folder)?;
        for (name, blob) in it.record.outputs.iter().filter(|(name, _)| words.outputs.contains(name)) {
            if !it.store.restore(blob, &folder.join(name))? {
                return Ok(None);
            }
        }
        Ok(Some(Version { folder, said: Some(words) }))
    }

    /// What Cargo asked for, if rustc remembers things somewhere else.
    fn args_for_this(&self, args: &[String], aside: &Aside, kept: &Version) -> io::Result<Vec<String>> {
        let mut args = with_sessions_in(args, &aside.sessions()).map_err(io::Error::other)?;
        // The linker writes where a library is before its code. With a longer name the code could start somewhere else.
        for name in kept.said.iter().flat_map(|it| &it.outputs).filter(|_| self.compile.makes.is_linked()) {
            let name = mach::own_name(&kept.folder.join(name))?;
            let words = name.iter().flat_map(|it| ["-install_name", it]).flat_map(|it| ["-Xlinker", it]);
            args.extend(words.flat_map(|it| ["-C".into(), format!("link-arg={it}")]));
        }
        Ok(args)
    }

    /// What the compiler makes now. Nothing if that says nothing about the code, because somebody killed it or there is
    /// no room.
    fn make_again(
        &self,
        args: &[String],
        build: &Build,
        turn: Option<&Turn>,
        cost: &mut u64,
    ) -> io::Result<Option<Version>> {
        let mut command = self.command(args).map_err(io::Error::other)?;
        if let Some(turn) = turn {
            turn.limit(&mut command);
        }
        let mut messages = Vec::new();
        let hear = |line: &str| messages.push(Message::read(line, self.out_dir()));
        let compiled = compiler::run(command, || build.is_wanted(), io::sink(), hear)?;
        build.end_if_unwanted();
        *cost += compiled.cost;
        let folder = self.compile.out_dir.clone();
        if !compiled.status.success() {
            let is_refused = !has_crashed(compiled.status) && messages.iter().any(Message::is_error_in_code);
            return Ok(is_refused.then_some(Version { folder, said: None }));
        }
        let read = fs::read_to_string(self.output(&format!("{}.d", self.compile.stem())))?;
        let read = DepInfo::read(&read, self.here.environment).map_err(io::Error::other)?;
        let stdout = String::from_utf8_lossy(&compiled.stdout);
        Ok(Some(Version { folder, said: Some(Words::new(&messages, &stdout, &read, self.here.roots)) }))
    }

    /// What a person needs to find out what we do not see. It has no values of variables, because they can be secrets.
    fn report(&self, it: &Candidate, differences: &[String]) -> String {
        let about = |name: &str| self.here.environment.get(name).map(String::as_str).unwrap_or("unknown");
        let list = |lines: &mut dyn Iterator<Item = String>| lines.map(|it| format!("  {it}\n")).collect::<String>();
        let libraries = self.compile.externs.iter().filter_map(|it| it.file.as_ref());
        format!(
            "The shared cache was wrong about the package {} {}, so every worktree compiles it by itself now.\n\n\
            The crate is {}. Rust 1.{} makes something else of it than what was in the cache:\n{}\n\
            What was there is in `kept`, and what the compiler makes now, twice the same, is in `made`.\n\n\
            Something counts for this crate that the cache does not see. It knows of all this:\n{}{}{}\n\
            If you want to tell us: https://github.com/manurueda/chispa/issues. Look at it before you send it. There are\n\
            names of your files and variables here, though not their values, and in the folders there is your code.\n\n\
            Chispa has Cargo build this package again before it answers anything. Where Cargo runs without `chispa`,\n\
            `cargo clean -p {0}` does the same. To share the package again, delete this folder.\n",
            about("CARGO_PKG_NAME"),
            about("CARGO_PKG_VERSION"),
            self.compile.stem(),
            self.toolchain.version,
            list(&mut differences.iter().cloned()),
            list(&mut it.inputs.names()),
            list(&mut libraries.map(|it| self.here.roots.name(&it.to_string_lossy()))),
            list(&mut self.compile.settings.iter().cloned()),
        )
    }
}

/// Moves the outputs of a version to another folder, which may be on another disk.
fn put_aside(version: &mut Version, folder: PathBuf) -> io::Result<()> {
    wrong::make(&folder)?;
    for name in version.said.iter().flat_map(|it| &it.outputs) {
        let (from, to) = (version.folder.join(name), folder.join(name));
        fs::rename(&from, &to).or_else(|_| fs::copy(&from, &to).map(drop))?;
    }
    version.folder = folder;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_wants_all_or_none_of_them_gets_that() {
        let chosen = |many: &str| {
            let environment: Environment = [(CHECKS_VARIABLE.to_owned(), many.to_owned())].into();
            (0..1000).filter(|_| is_one_to_check(&environment)).count()
        };
        assert_eq!([chosen("0"), chosen("100")], [0, 1000]);
        assert!(chosen("nobody can tell") < 100, "one in a hundred, if chance is not very unkind");
    }
}
