//! The tools and settings around the source.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::thread;

use crate::above::{Along, nearest};
use crate::asked::{Before, Said, said};
use crate::configurations::{Configuration, configurations, worktree};
use crate::error::there;
use crate::needs::{Needs, Role, Says};
use crate::shell::Shell;
use crate::tools::{Fact, Named, is_from_apple, may_be_from_apple, numbers, sdk, system, usual, version};
use crate::variables::{is_of_a_package, matters};
use crate::{Error, Id, Key};

/// The first Cargo that does something about `build.warnings`.
const KNOWS_WARNINGS: (u32, u32) = (1, 97);

/// What a result depends on besides the source: toolchain, linker, SDK, system, Cargo's configuration outside the
/// worktree, what Clippy and the tests find above it, and variables such as the oldest macOS supported.
#[derive(Debug, Clone)]
pub struct Environment {
    id: Id,
    notes: Vec<(String, String)>,
    cargo: Option<(u32, u32)>,
}

impl Environment {
    /// Looks at what a build started in this directory would use. If nothing says that rustc and Cargo are others now,
    /// it believes what they said before, which is remembered next to the key. It fails with [`Error::Outside`] if a
    /// configuration that is not in the worktree puts a crate from the disk in the place of another one.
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
        around.configurations.iter().filter(|it| !it.is_source).try_for_each(names_no_crate)?;
        let (said, seen) = thread::scope(|scope| {
            let seen = scope.spawn(|| around.programs());
            (around.said(key, believes), seen.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
        });
        let (said, seen) = (said?, seen?);
        let numbers = numbers(&said.cargo);
        let files = Fact { name: "files of the toolchain".into(), words: None, value: said.files };
        let mut facts = vec![version("rustc", said.rustc), version("cargo", said.cargo), files];
        facts.extend(seen.into_iter().chain(around.system));
        let outside = around.configurations.into_iter().filter(|it| !it.is_source);
        facts.extend(outside.map(|it| Fact { name: "configuration of Cargo".into(), words: None, value: it.text }));
        facts.extend(around.above.into_iter().chain(around.variables));

        let mut whole = blake3::Hasher::new_derive_key("chispa-snapshot: what is around a build, version 1");
        for part in facts.iter().flat_map(|it| [it.name.as_bytes(), &it.value]) {
            whole.update(&(part.len() as u64).to_le_bytes()).update(part);
        }
        let short = |it: &Fact| Id::from(key.hash(&it.value)).short();
        let notes = facts.iter().map(|it| (it.name.clone(), it.words.clone().unwrap_or_else(|| short(it)))).collect();
        Ok(Self { id: whole.finalize().into(), notes, cargo: numbers })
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

    /// Whether its Cargo does something about `build.warnings`.
    pub fn knows_warnings(&self) -> bool {
        self.cargo.is_none_or(|it| it >= KNOWS_WARNINGS)
    }
}

/// What `rustc -vV` says to whoever builds in this directory. It believes what it said before, as
/// [`Environment::observe`] does.
pub fn rustc(dir: &Path, key: &Key) -> Result<String, Error> {
    let said = Around::look(Shell { variables: &mine(), dir }, key)?.said(key, true)?;
    Ok(String::from_utf8_lossy(&said.rustc).into())
}

/// The options that somebody gives to rustc for every build in this directory, with spaces between them: one text for
/// each variable and for each place in the configuration of Cargo. Some may be for another kind of machine, and Cargo
/// may go by only one of them.
pub fn told_to_rustc(dir: &Path) -> Result<Vec<String>, Error> {
    let variables = mine();
    let of_rustc = variables.iter().filter(|(name, _)| name.as_bytes().ends_with(b"RUSTFLAGS"));
    // In `CARGO_ENCODED_RUSTFLAGS` this character is between them.
    let mut told: Vec<_> = of_rustc.map(|(_, value)| value.to_string_lossy().replace('\x1f', " ")).collect();
    for it in configurations(Shell { variables: &variables, dir })? {
        told.extend(it.told_to_rustc());
    }
    Ok(told)
}

/// The program that somebody has put between Cargo and rustc for every build in this directory, with `RUSTC_WRAPPER`,
/// `CARGO_BUILD_RUSTC_WRAPPER` or `build.rustc-wrapper`, whether it is there or not. A name alone has to be looked for
/// in `PATH`. One that is only for the crates of the workspace is something else.
pub fn wrapper(dir: &Path) -> Result<Option<PathBuf>, Error> {
    wrapper_in(Shell { variables: &mine(), dir })
}

/// Finds it as Cargo does. If the first one that says something is empty, there is none.
pub(crate) fn wrapper_in(shell: Shell) -> Result<Option<PathBuf>, Error> {
    let variable = |name: &str| shell.variables.iter().find(|it| it.0 == name).map(|it| it.1.clone());
    let (dir, program) = match variable("RUSTC_WRAPPER").or_else(|| variable("CARGO_BUILD_RUSTC_WRAPPER")) {
        Some(program) => (shell.dir.into(), program),
        None => {
            let said = |it: Configuration| Some((it.build("rustc-wrapper")?.into(), it.base));
            let Some((program, dir)) = configurations(shell)?.into_iter().find_map(said) else { return Ok(None) };
            (dir, program)
        }
    };
    let is_name = !program.as_bytes().contains(&b'/');
    Ok((!program.is_empty()).then(|| if is_name { program.into() } else { dir.join(program) }))
}

/// Fails if a configuration from outside of the source names a crate that is there. Cargo looks at the files of that
/// one each time, and they are in no name. What is in a registry, or in a folder that takes the place of one, is always
/// the same for Cargo too.
fn names_no_crate(it: &Configuration) -> Result<(), Error> {
    let needs = Needs::read(&it.path, Says::Configuration, &it.text);
    for need in needs.paths.into_iter().filter(|it| it.role == Role::Crate) {
        if there(&need.place, fs::metadata(&need.place))?.is_some() {
            return Err(Error::Outside { from: needs.from, to: need.written });
        }
    }
    Ok(())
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
    /// What else is found by going up from the worktree.
    above: Vec<Fact>,
    /// The variables that count.
    variables: Vec<Fact>,
    system: Option<Fact>,
}

impl<'a> Around<'a> {
    fn look(shell: Shell<'a>, key: &Key) -> Result<Self, Error> {
        let (configurations, linker) = (configurations(shell)?, shell.find("cc")?);
        let worktree = worktree(shell.dir)?;
        let find = |dir, key: &str, text: &OsStr| Named::find(Shell { dir, ..shell }, &worktree, key, text).transpose();
        // Each shell leaves them in an order of its own, and what they name is in the name of all this in order too.
        let mut variables: Vec<_> = shell.variables.iter().collect();
        variables.sort_unstable();
        let of_variables = variables.into_iter().filter_map(|(key, text)| find(shell.dir, key.to_str()?, text));
        let texts = configurations.iter().flat_map(|it| it.texts().into_iter().map(|text| (&*it.base, text)));
        let of_files = texts.filter_map(|(dir, (key, text))| find(dir, &key, text.as_ref()));
        let named = of_variables.chain(of_files).collect::<Result<Vec<_>, _>>()?;
        let counts = |name: &str, value: &OsStr| {
            matters(name) && !is_of_a_package(name) && !is_from_apple(linker.as_deref(), &named, name.as_ref(), value)
        };
        let variables = hashed(shell, key, counts);
        let above = found_above(&worktree, key)?;
        Ok(Self { shell, configurations, named, above, variables, system: system()? })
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
    fn programs(&self) -> Result<Vec<Fact>, Error> {
        let mut all = usual(self.shell)?;
        all.extend(sdk(self.shell)?);
        for named in &self.named {
            all.extend(named.fact()?);
        }
        Ok(all)
    }
}

/// What Clippy and the tests find above a worktree. If it has one of its own they look no further, and that one counts
/// already. There can be a password in it, so only its hash goes any further.
fn found_above(worktree: &Path, key: &Key) -> Result<Vec<Fact>, Error> {
    let found = nearest(&worktree.ancestors().collect::<Vec<_>>())?;
    let fact = |(_, (name, text)): (&Path, Along)| Fact {
        name: format!("{name} above the worktree"),
        words: None,
        value: key.hash(&text).as_bytes().to_vec(),
    };
    Ok(found.into_iter().filter(|it| it.0 != worktree).map(fact).collect())
}

/// Some variables. Only the hash of a value goes any further.
fn hashed(shell: Shell, key: &Key, counts: impl Fn(&str, &OsStr) -> bool) -> Vec<Fact> {
    let mut all: Vec<_> = shell.variables.iter().map(|(name, value)| (name.to_string_lossy(), value)).collect();
    all.retain(|(name, value)| counts(name, value));
    all.sort_unstable();
    let hash = |value: &OsString| key.hash(value.as_encoded_bytes()).as_bytes().to_vec();
    all.into_iter().map(|(name, value)| Fact { name: name.into(), words: None, value: hash(value) }).collect()
}
