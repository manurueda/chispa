//! The tools and settings around the source.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::thread;

use crate::asked::{Before, Said, said};
use crate::configurations::{Configuration, configurations};
use crate::shell::Shell;
use crate::tools::{Fact, Named, is_from_apple, may_be_from_apple, numbers, sdk, system, usual, version};
use crate::variables::{is_of_a_package, matters};
use crate::{Error, Id, Key};

/// What a result depends on besides the source: toolchain, linker, SDK, system, Cargo's configuration outside the
/// worktree, and variables such as the oldest macOS supported.
#[derive(Clone)]
pub struct Environment {
    id: Id,
    notes: Vec<(String, String)>,
    cargo: Option<(u32, u32)>,
    wrapper: Option<PathBuf>,
}

impl fmt::Debug for Environment {
    /// Leaves out the program in front of rustc, because that may be the value of a variable.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Environment").field("id", &self.id).field("notes", &self.notes).finish_non_exhaustive()
    }
}

impl Environment {
    /// Looks at what a build started in this directory would use. If nothing says that rustc and Cargo are others now, it
    /// believes what they said before, which is remembered next to the key.
    pub fn observe(dir: &Path, key: &Key) -> Result<Self, Error> {
        Self::observe_with(&mine(), dir, key, true)
    }

    /// The same, but asks rustc and Cargo again. It takes longer, and it can never be wrong about them.
    pub fn observe_again(dir: &Path, key: &Key) -> Result<Self, Error> {
        Self::observe_with(&mine(), dir, key, false)
    }

    pub(crate) fn observe_with(
        variables: &[(OsString, OsString)],
        dir: &Path,
        key: &Key,
        believes: bool,
    ) -> Result<Self, Error> {
        let around = Around::look(Shell { variables, dir }, key)?;
        let (said, seen) = thread::scope(|scope| {
            let seen = scope.spawn(|| around.programs());
            (around.said(key, believes), seen.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
        });
        let said = said?;
        let numbers = numbers(&said.cargo);
        let files = Fact { name: "files of the toolchain".into(), words: None, value: said.files };
        let mut facts = vec![version("rustc", said.rustc), version("cargo", said.cargo), files];
        let wrapper = around.wrapper();
        facts.extend(seen.into_iter().chain(around.system));
        let outside = around.configurations.into_iter().filter(|it| !it.is_source);
        facts.extend(outside.map(|it| Fact { name: "configuration of Cargo".into(), words: None, value: it.text }));
        facts.extend(around.variables);

        let mut whole = blake3::Hasher::new_derive_key("chispa-snapshot: what is around a build, version 1");
        for part in facts.iter().flat_map(|it| [it.name.as_bytes(), &it.value]) {
            whole.update(&(part.len() as u64).to_le_bytes()).update(part);
        }
        let short = |it: &Fact| Id::from(key.hash(&it.value)).short();
        let notes = facts.iter().map(|it| (it.name.clone(), it.words.clone().unwrap_or_else(|| short(it)))).collect();
        Ok(Self { id: whole.finalize().into(), notes, cargo: numbers, wrapper })
    }

    /// Its name.
    pub fn id(&self) -> Id {
        self.id
    }

    /// Whether that is always another one when this variable has another value. What the others lead to can be in it,
    /// as with `PATH`, but whoever cares about the value itself has to look at it.
    pub fn covers(variable: &str) -> bool {
        matters(variable) && !is_of_a_package(variable) && !may_be_from_apple(variable)
    }

    /// What it is made of, for people: a name, and a version or the start of a hash. The values of variables are
    /// secret, so they are always a hash, and nobody without the [`Key`] can guess them from it.
    pub fn notes(&self) -> Vec<(String, String)> {
        self.notes.clone()
    }

    /// The version of its Cargo: `(1, 100)` is 1.100. Nothing if it says something else.
    pub fn cargo(&self) -> Option<(u32, u32)> {
        self.cargo
    }

    /// The program that somebody has put between Cargo and rustc with `RUSTC_WRAPPER`, `CARGO_BUILD_RUSTC_WRAPPER` or
    /// `build.rustc-wrapper`, whether it is there or not. A name alone has to be looked for in `PATH`. One that is only
    /// for the crates of the workspace is something else. This is the only value of a variable that anybody gets.
    pub fn wrapper(&self) -> Option<&Path> {
        self.wrapper.as_deref()
    }
}

/// What `rustc -vV` says to whoever builds in this directory. It believes what it said before, as
/// [`Environment::observe`] does.
pub fn rustc(dir: &Path, key: &Key) -> Result<String, Error> {
    let said = Around::look(Shell { variables: &mine(), dir }, key)?.said(key, true)?;
    Ok(String::from_utf8_lossy(&said.rustc).into())
}

/// Whether somebody tells rustc this for every build in this directory, in a variable or in the configuration of Cargo.
/// It only looks for the words, so they may be for another kind of machine.
pub fn tells_rustc(dir: &Path, words: &str) -> Result<bool, Error> {
    let variables = mine();
    let shell = Shell { variables: &variables, dir };
    let is_there = |text: &[u8]| String::from_utf8_lossy(text).contains(words);
    let of_rustc = |name: &OsStr| name.as_bytes().ends_with(b"RUSTFLAGS");
    Ok(variables.iter().any(|(name, value)| of_rustc(name) && is_there(value.as_bytes()))
        || configurations(shell)?.iter().any(|it| is_there(&it.text)))
}

/// The variables of this process.
fn mine() -> Vec<(OsString, OsString)> {
    std::env::vars_os().collect()
}

/// What can be known without asking any program.
struct Around<'a> {
    shell: Shell<'a>,
    configurations: Vec<Configuration>,
    /// The programs that variables and configurations name.
    named: Vec<Named>,
    /// The variables that count.
    variables: Vec<Fact>,
    system: Option<Fact>,
}

impl<'a> Around<'a> {
    fn look(shell: Shell<'a>, key: &Key) -> Result<Self, Error> {
        let configurations = configurations(shell)?;
        let of_variables = shell.variables.iter().filter_map(|(key, text)| Named::find(shell, key.to_str()?, text));
        let texts = configurations.iter().flat_map(|it| it.texts().into_iter().map(|text| (&*it.base, text)));
        let of_files = texts.filter_map(|(dir, (key, text))| Named::find(Shell { dir, ..shell }, &key, text));
        let named: Vec<_> = of_variables.chain(of_files).collect();
        let counts = |name: &str, value: &OsStr| {
            matters(name) && !is_of_a_package(name) && !is_from_apple(shell, &named, name.as_ref(), value)
        };
        let variables = hashed(shell, key, counts);
        Ok(Self { shell, configurations, named, variables, system: system() })
    }

    /// What rustc and Cargo say of themselves.
    fn said(&self, key: &Key, believes: bool) -> Result<Said, Error> {
        let of_variables = ["RUSTC", "CARGO_BUILD_RUSTC"].iter().find_map(|it| self.shell.get(it));
        let of_files = || self.named.iter().find(|it| it.key == "rustc").map(|it| it.path.as_os_str());
        let rustc = of_variables.or_else(of_files).unwrap_or(OsStr::new("rustc"));
        // These do not count for a build, but rustup may choose something else because of them.
        let of_rustup = hashed(self.shell, key, |name, _| name.starts_with("RUSTUP_"));
        let around: Vec<_> = self.variables.iter().chain(&of_rustup).chain(&self.system).collect();
        said(self.shell, rustc, &around, Before { memory: &key.beside("tools"), is_enough: believes })
    }

    /// The programs and the files of others that a build finds.
    fn programs(&self) -> Vec<Fact> {
        let usual = usual(self.shell).into_iter().chain(sdk(self.shell));
        usual.chain(self.named.iter().filter_map(Named::fact)).collect()
    }

    /// Finds it as Cargo does. If the first one that says something is empty, there is none.
    fn wrapper(&self) -> Option<PathBuf> {
        let variable =
            |name: &str| Some((self.shell.dir, self.shell.variables.iter().find(|it| it.0 == name)?.1.clone()));
        let of_variables = ["RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER"].into_iter().find_map(variable);
        let of_files =
            || self.configurations.iter().find_map(|it| Some((&*it.base, it.build("rustc-wrapper")?.into())));
        let (dir, program) = of_variables.or_else(of_files)?;
        let is_name = !program.as_bytes().contains(&b'/');
        (!program.is_empty()).then(|| if is_name { program.into() } else { dir.join(program) })
    }
}

/// Some variables. Only the hash of a value goes any further.
fn hashed(shell: Shell, key: &Key, counts: impl Fn(&str, &OsStr) -> bool) -> Vec<Fact> {
    let mut all: Vec<_> = shell.variables.iter().map(|(name, value)| (name.to_string_lossy(), value)).collect();
    all.retain(|(name, value)| counts(name, value));
    all.sort_unstable();
    let hash = |value: &OsString| key.hash(value.as_encoded_bytes()).as_bytes().to_vec();
    all.into_iter().map(|(name, value)| Fact { name: name.into(), words: None, value: hash(value) }).collect()
}
