//! What is under test, as a small file says it.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs;
use std::path::{self, Path};

use serde::{Deserialize, Serialize};

/// How to use a cache, an engine or anything else that builds. In a command and in the environment,
/// `{store}` is the directory where it should keep what it wants to keep.
///
/// Only the name is needed: the rest is what Cargo does. The commands should print what Cargo
/// prints with `--message-format=json`, because that is where we read the programs and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct System {
    /// What to call it.
    pub name: String,
    /// Builds everything in the current directory.
    #[serde(default = "cargo_build")]
    pub build: Vec<String>,
    /// Runs the tests. Nothing, if there are none to run.
    #[serde(default = "cargo_test")]
    pub test: Vec<String>,
    /// Forgets what was built here, and not what is in the store. Nothing: `target` is removed.
    #[serde(default)]
    pub clean: Vec<String>,
    /// How to start Cargo for what people do besides building. Nothing, if it can only build.
    #[serde(default = "cargo")]
    pub cargo: Vec<String>,
    /// Says its version.
    #[serde(default = "cargo_version")]
    pub version: Vec<String>,
    /// Its environment, on top of a small one that has nothing of yours.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Mistakes that we know already, so that they do not hide the next one. A difference does not count if its name
    /// has any of these in it, or every word of one that has spaces.
    #[serde(default)]
    pub known: Vec<String>,
}

/// The variable that says whether Cargo builds incrementally.
const INCREMENTAL: &str = "CARGO_INCREMENTAL";

fn words(line: &str) -> Vec<String> {
    line.split(' ').map(Into::into).collect()
}

fn cargo_build() -> Vec<String> {
    // Without it, a failure decides which of the other warnings we get to see.
    words("cargo build --workspace --keep-going --message-format=json")
}

fn cargo_test() -> Vec<String> {
    words("cargo test --workspace --no-fail-fast --message-format=json")
}

fn cargo_version() -> Vec<String> {
    words("cargo --version")
}

fn cargo() -> Vec<String> {
    words("cargo")
}

impl System {
    /// Cargo and rustc as they come, which build incrementally. It should never be wrong.
    pub fn stock() -> Self {
        Self::cargo("stock", BTreeMap::new())
    }

    /// The same for whoever is compared with somebody else, who is right when it starts from nothing. An incremental build
    /// cuts the code in other pieces and gives other names to the files, so both of them build like that or none does.
    pub fn stock_for(system: &Self) -> Self {
        let same = system.env.get_key_value(INCREMENTAL).map(|(name, value)| (name.clone(), value.clone()));
        Self::cargo("stock", same.into_iter().collect())
    }

    /// Whether its builds are incremental. Those of Cargo are, if nobody says anything.
    pub fn is_incremental(&self) -> bool {
        self.env.get(INCREMENTAL).is_none_or(|value| value != "0")
    }

    /// Any `RUSTC_WRAPPER`. Incremental builds are off, because most caches leave those alone.
    pub fn wrapper(program: &Path) -> Self {
        let path = program.to_string_lossy().into_owned();
        let name = program.file_name().unwrap_or_default().to_string_lossy();
        let env = [("RUSTC_WRAPPER", path.as_str()), (INCREMENTAL, "0")];
        let env = env.map(|(name, value)| (name.into(), value.into()));
        // Two builds of a program that somebody is writing have the same number.
        let version = ["shasum", "-a", "256", &path].map(Into::into).to_vec();
        Self { version, ..Self::cargo(&name, env.into()) }
    }

    fn cargo(name: &str, env: BTreeMap<String, String>) -> Self {
        Self {
            name: name.into(),
            build: cargo_build(),
            test: cargo_test(),
            clean: vec![],
            cargo: cargo(),
            version: cargo_version(),
            env,
            known: vec![],
        }
    }

    /// Understands `stock`, `wrapper=<program>` and the path of a file.
    pub fn named(name: &str) -> Result<Self, String> {
        let wrong = |what: &str, error: &dyn Display| format!("{what}: {error}");
        if name == "stock" {
            return Ok(Self::stock());
        }
        if let Some(program) = name.strip_prefix("wrapper=") {
            fs::metadata(program).map_err(|error| wrong(program, &error))?;
            return path::absolute(program).map(|path| Self::wrapper(&path)).map_err(|error| wrong(program, &error));
        }
        let text = fs::read_to_string(name).map_err(|error| wrong(name, &error))?;
        serde_json::from_str(&text).map_err(|error| wrong(name, &error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_says_only_what_is_not_cargo() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(&file, r#"{"name": "mine", "env": {"RUSTC_WRAPPER": "/bin/mine", "MINE": "{store}"}}"#).unwrap();
        let system = System::named(file.path().to_str().unwrap()).unwrap();
        assert_eq!(system.name, "mine");
        assert_eq!((&system.build, &system.cargo), (&System::stock().build, &System::stock().cargo));
        assert_eq!(system.env["MINE"], "{store}");
    }

    #[test]
    fn a_mistake_in_a_file_is_not_ignored() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(&file, r#"{"name": "mine", "enviroment": {}}"#).unwrap();
        let error = System::named(file.path().to_str().unwrap()).unwrap_err();
        assert!(error.contains("enviroment"), "{error}");
        assert!(System::named("/there/is/no/such/file").unwrap_err().contains("/there/is/no/such/file"));
    }

    #[test]
    fn a_wrapper_is_named_after_its_program_and_must_exist() {
        let program = std::env::current_exe().unwrap();
        let system = System::named(&format!("wrapper={}", program.display())).unwrap();
        assert_eq!(system.name, program.file_name().unwrap().to_str().unwrap());
        assert_eq!(system.env["RUSTC_WRAPPER"], program.to_str().unwrap());
        assert_eq!(system.env["CARGO_INCREMENTAL"], "0");
        // Whoever says what is right has to do it in the same way.
        assert!(!system.is_incremental() && !System::stock_for(&system).is_incremental());
        assert!(System::stock().is_incremental());
        assert_eq!(System::stock_for(&System::stock()), System::stock());
        assert_eq!(System::named("stock").unwrap(), System::stock());
        assert!(System::named("wrapper=/no/such/program").is_err());
    }
}
