//! How Cargo had something made, so that it can be made again without Cargo.
//!
//! Nobody has to work out how Cargo starts rustc. The last time that it did, whoever was in the place of rustc [said
//! how](super::by_cargo::helper). That is good for as long as all that Cargo goes by is the same, whatever there is in
//! the sources now, because Cargo does not read them.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::folders::needed;
use super::launch::{Launch, Variables};
use super::notes;

/// Our file in the home of what is made. The number is that of its format.
const FILE: &str = "recipe-2.chispa";

/// How something is made.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Recipe {
    /// A name for all that Cargo went by.
    world: String,
    /// What it started, without what is in the variables of the person.
    launch: String,
    /// The folders of all the libraries that it is made with. Nothing if we cannot be sure that these are all.
    pub folders: Option<Vec<PathBuf>>,
}

impl Recipe {
    /// Leaves what Cargo has started where the result goes. `ours` are the variables that Cargo had.
    pub fn write(launch: &Launch, world: &str, ours: &Variables) {
        let home = launch.after("--out-dir").next().map(Path::new).filter(|it| it.ends_with("out"));
        // Without it, only Cargo can do it the next time.
        if let (Some(home), Some(written)) = (home.and_then(Path::parent), launch.written(ours)) {
            let it = Self { world: world.into(), launch: written, folders: folders(launch) };
            _ = notes::write(&home.join(FILE), &it);
        }
    }

    /// Leaves in a home that somebody is about to make it again only to hear how. If nobody hears it then, nobody has
    /// to try it any more.
    pub fn expect(home: &Path) -> io::Result<()> {
        notes::write(&home.join(FILE), &Self { world: String::new(), launch: String::new(), folders: None })
    }

    /// The one that is in a home.
    pub fn read(home: &Path) -> Option<Self> {
        notes::read(&home.join(FILE))
    }

    /// What to start now, if Cargo would go by the same as then.
    pub fn launch(&self, world: &str, ours: &Variables) -> Option<Launch> {
        if self.world == world { Launch::from_written(&self.launch, ours.clone()) } else { None }
    }
}

/// Where the libraries are that something is made with, if its arguments name all of it.
fn folders(launch: &Launch) -> Option<Vec<PathBuf>> {
    // It can also have programs inside, if somebody has a Cargo that knows how, and only its variables name those.
    if launch.variables.keys().any(|it| names_a_program(it)) {
        return None;
    }
    let named = launch.libraries().filter_map(Path::parent);
    let all: BTreeSet<_> = named.chain(needed(launch)).map(Path::to_owned).collect();
    Some(all.into_iter().collect())
}

/// Such as `CARGO_BIN_FILE_LEAF`. There is one more, `CARGO_BIN_EXE_leaf`, but Cargo builds that one next to the tests
/// that run it, and not before.
fn names_a_program(variable: &OsStr) -> bool {
    let kind = variable.to_str().and_then(|it| it.strip_prefix("CARGO_"));
    let kind = kind.and_then(|it| ["BIN_", "CDYLIB_", "STATICLIB_"].iter().find_map(|kind| it.strip_prefix(kind)));
    kind.is_some_and(|it| it.starts_with("FILE_") || it.starts_with("DIR_"))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use chispa_vandal::read_damaged;

    use super::*;

    /// One that Cargo starts to make something in this home.
    fn launch(home: &Path) -> Launch {
        let out = home.join("out");
        let args =
            ["rustc", "--crate-name", "leaf", "--out-dir", out.to_str().unwrap(), "-L", "dependency=/b/deep/1/out"];
        let more =
            ["--extern", "twig=/b/twig/2/out/libtwig-2.rmeta", "--extern", "proc_macro", "-L", "native=/usr/lib"];
        Launch {
            program: "/bin/chispa".into(),
            args: args.into_iter().chain(more).map(Into::into).collect(),
            dir: "/work".into(),
            variables: variables(&[("TOKEN", "secret"), ("CARGO_PKG_NAME", "leaf"), ("CARGO_BIN_EXE_tool", "/b/tool")]),
        }
    }

    fn variables(all: &[(&str, &str)]) -> Variables {
        all.iter().map(|(name, value)| (name.into(), value.into())).collect()
    }

    #[test]
    fn it_is_good_while_cargo_would_do_the_same() {
        let home = tempfile::tempdir().unwrap();
        let ours = variables(&[("TOKEN", "secret")]);
        assert_eq!(Recipe::read(home.path()), None);
        Recipe::write(&launch(home.path()), "today", &ours);
        let text = fs::read_to_string(home.path().join(FILE)).unwrap();
        assert!(text.contains("CARGO_PKG_NAME") && !text.contains("secret"), "{text}");
        let recipe = Recipe::read(home.path()).unwrap();
        assert_eq!(recipe.launch("today", &ours), Some(launch(home.path())));
        assert_eq!(recipe.launch("tomorrow", &ours), None);
        let now = recipe.launch("today", &variables(&[("TOKEN", "another")])).unwrap();
        assert_eq!(now.variable("TOKEN"), Some("another".as_ref()));
    }

    /// rustup puts its programs in front of the others.
    #[test]
    fn it_is_good_for_whoever_has_another_path() {
        let home = tempfile::tempdir().unwrap();
        let mut launch = launch(home.path());
        launch.variables.insert("PATH".into(), "/cargo/bin:/mine:/bin".into());
        Recipe::write(&launch, "today", &variables(&[("PATH", "/mine:/bin")]));
        let recipe = Recipe::read(home.path()).unwrap();
        assert_eq!(recipe.folders.as_ref().map(Vec::len), Some(2));
        let now = recipe.launch("today", &variables(&[("PATH", "/theirs:/bin")])).unwrap();
        assert_eq!(now.variable("PATH"), Some("/cargo/bin:/theirs:/bin".as_ref()));
    }

    #[test]
    fn one_that_nobody_has_heard_yet_is_good_for_nothing() {
        let home = tempfile::tempdir().unwrap();
        Recipe::expect(home.path()).unwrap();
        let recipe = Recipe::read(home.path()).unwrap();
        assert_eq!((recipe.launch("", &Variables::new()), recipe.folders), (None, None));
    }

    #[test]
    fn it_is_next_to_what_it_makes_or_nowhere() {
        let home = tempfile::tempdir().unwrap();
        let older =
            Launch { args: ["--out-dir".into(), home.path().join("deps").into()].into(), ..launch(home.path()) };
        Recipe::write(&older, "today", &Variables::new());
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    }

    #[test]
    fn it_says_what_else_is_inside_unless_only_a_variable_names_it() {
        let mut launch = launch(Path::new("/b/leaf/3"));
        assert_eq!(folders(&launch).unwrap(), ["/b/deep/1/out", "/b/twig/2/out"].map(PathBuf::from));
        for name in ["CARGO_BIN_FILE_TOOL_tool", "CARGO_CDYLIB_DIR_TOOL", "CARGO_STATICLIB_FILE_TOOL"] {
            launch.variables.insert(name.into(), "/b/tool/4/out".into());
            assert_eq!(folders(&launch), None, "{name}");
            launch.variables.remove(OsStr::new(name));
        }
    }

    #[test]
    fn a_damaged_one_is_not_there_or_is_for_another_world() {
        let launch = launch(Path::new("/b/leaf/3"));
        let written = launch.written(&Variables::new()).unwrap();
        let recipe = Recipe { world: "today".into(), launch: written, folders: folders(&launch) };
        read_damaged(&[serde_json::to_vec(&recipe).unwrap()], |text| {
            let Ok(recipe) = serde_json::from_slice::<Recipe>(text) else { return };
            _ = recipe.launch("today", &Variables::new());
        });
    }
}
