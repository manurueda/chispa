//! What a test program depends on, besides the files that its tests may read.

use std::ffi::{OsStr, OsString};
use std::iter;
use std::os::unix::ffi::OsStrExt;

use blake3::Hasher;

use super::asked;
use super::files::{Still, stamp};
use super::folders::{self, Folders};
use super::launch::{Launch, Variables};
use crate::{Around, Question};

/// Gives a key to each test program of a question.
pub(super) struct Keys {
    around: Option<Around>,
    /// The variables that a program would have if nobody had changed any.
    pub ours: Variables,
    /// [What the tests are told](asked::words) this time, and [how](asked::manner).
    pub words: Vec<OsString>,
    pub manner: String,
    pub folders: Folders,
}

impl Keys {
    pub fn new(question: &Question) -> Self {
        let words = asked::words(&question.args).into_iter().map(OsStr::to_owned).collect();
        let (ours, manner) = (asked::variables_of_tests(question), asked::manner(&question.args));
        Self { around: question.around, ours, words, manner, folders: Folders::default() }
    }

    /// The key of a program: itself, its arguments and its variables. Nothing if we cannot see all of that.
    pub fn own(&self, launch: &Launch) -> Option<Hasher> {
        let mut key = self.variables(launch);
        // Cargo also names those that it does not build, because they need a feature that nobody has asked for.
        Still::built(launch.programs().map(|it| it.1.into())).add_to(&mut key);
        add(&mut key, launch.dir.as_os_str().as_bytes());
        for arg in &launch.args {
            // More arguments in a file that will not be there the next time.
            if arg.as_bytes().starts_with(b"@") {
                return None;
            }
            add(&mut key, arg.as_bytes());
        }
        // rustdoc comes from the `PATH`, and its version is in the variables that rustup sets.
        for path in iter::once(&*launch.program).chain(launch.libraries()).filter(|it| it.is_absolute()) {
            stamp(path)?.iter().for_each(|it| add(&mut key, &it.to_le_bytes()));
        }
        // The code of these is inside too, and nobody makes a library again when only the code of another one has
        // changed. An older Cargo has them all in one folder and does make it again.
        for folder in folders::needed(launch).filter(|it| it.ends_with("out")) {
            add(&mut key, self.folders.code(folder)?.as_bytes());
        }
        Some(key)
    }

    /// Starts a key with the variables of a program. What matters of those of the person is in the name of what is
    /// around, and the rest is another one in each terminal, so only what Cargo has changed has to be here. If nobody
    /// has said what is around, they all count.
    fn variables(&self, launch: &Launch) -> Hasher {
        let nothing = Variables::new();
        let (mut key, ours) = match &self.around {
            Some(around) => (Hasher::new_keyed(&around.name), &self.ours),
            None => (Hasher::new(), &nothing),
        };
        for (name, change) in launch.changes(ours).filter(|it| !is_noise(it.0)) {
            let (kind, value) = change.parts();
            [name.as_bytes(), kind.as_bytes(), value.as_bytes()].iter().for_each(|it| add(&mut key, it));
        }
        key
    }
}

fn add(key: &mut Hasher, bytes: &[u8]) {
    key.update(&(bytes.len() as u64).to_le_bytes()).update(bytes);
}

/// A variable that changes without meaning anything to a test, or that rustup or we have added. Ours only say where we
/// keep things.
fn is_noise(name: &OsStr) -> bool {
    const NAMES: &[&str] = &[
        "_",
        "CARGO_MAKEFLAGS",
        "CARGO_TERM_COLOR",
        "COLUMNS",
        "LINES",
        "MAKEFLAGS",
        "MFLAGS",
        "OLDPWD",
        "PWD",
        "RUSTUP_TOOLCHAIN_SOURCE",
        "RUST_RECURSION_COUNT",
        "SHLVL",
        "TERM_SESSION_ID",
    ];
    NAMES.iter().any(|it| name == *it) || name.as_bytes().starts_with(b"CHISPA_")
}

#[cfg(test)]
pub(super) mod testing {
    use super::*;

    /// Those of somebody who has not said what is around.
    pub fn keys() -> Keys {
        let ours = std::env::vars_os().collect();
        Keys { around: None, ours, words: Vec::new(), manner: asked::manner(&[]), folders: Folders::default() }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::path::Path;

    use super::*;

    const USUAL: &[(&str, &str)] = &[("PATH", "/bin"), ("TERM", "a"), ("CC", "cc")];

    fn variables(all: &[(&str, &str)]) -> Variables {
        all.iter().map(|(name, value)| (name.into(), value.into())).collect()
    }

    /// The key of a program that gets these variables, for somebody who has `ours`.
    fn key(name: Option<[u8; 32]>, ours: &[(&str, &str)], theirs: &[(&str, &str)]) -> String {
        let around = name.map(|name| Around { name, covers: |_| true });
        let keys = Keys { around, ours: variables(ours), ..testing::keys() };
        let (program, dir, variables) = ("/bin/sh".into(), "/work".into(), variables(theirs));
        keys.own(&Launch { program, args: vec!["one".into()], dir, variables }).unwrap().finalize().to_string()
    }

    #[test]
    fn a_program_has_the_same_key_in_every_terminal() {
        let mine = |theirs: &[(&str, &str)]| key(Some([7; 32]), USUAL, theirs);
        let known = mine(USUAL);
        let another = [("PATH", "/usr/bin:/bin"), ("TERM", "b"), ("CC", "cc"), ("CLAUDE_CODE", "1")];
        assert_eq!(key(Some([7; 32]), &another, &another), known);
        assert_ne!(key(Some([8; 32]), USUAL, USUAL), known, "the tools are others");

        // What rustup and Cargo do for each program.
        let more = |path: &'static str| [("PATH", path), ("TERM", "a"), ("CC", "cc"), ("CARGO_PKG_NAME", "leaf")];
        let changed = mine(&more("/cargo:/bin"));
        let theirs = [&another[1..], &[("PATH", "/cargo:/usr/bin:/bin"), ("CARGO_PKG_NAME", "leaf")]].concat();
        assert_eq!(key(Some([7; 32]), &another, &theirs), changed);
        assert!(changed != known && changed != mine(&more("/other:/bin")) && changed != mine(&more("/bin")));
        assert_ne!(mine(&USUAL[..2]), known, "somebody has taken one away");
        let noise = [("RUST_RECURSION_COUNT", "1"), ("CARGO_TERM_COLOR", "never"), ("RUSTUP_TOOLCHAIN_SOURCE", "env")];
        assert_eq!(mine(&[USUAL, &noise].concat()), known);
    }

    #[test]
    fn if_nobody_has_said_what_is_around_every_variable_counts() {
        let known = key(None, USUAL, USUAL);
        assert_eq!(key(None, &[], USUAL), known);
        assert_eq!(key(None, &[], &[USUAL, &[("SHLVL", "3"), ("CHISPA_HOME", "/x")]].concat()), known);
        assert_ne!(key(None, &[], &[USUAL, &[("TERM_PROGRAM", "x")]].concat()), known);
    }

    /// If something of this is not in the key, a program that is another one has passed already.
    #[test]
    fn whatever_a_program_is_started_with_is_in_its_key() {
        type Change = fn(&Path, &mut Launch);
        let new = || {
            let dir = tempfile::tempdir().unwrap();
            let [program, tool, library, below] =
                ["program", "tool", "libleaf.rlib", "out/libdeep.rlib"].map(|it| dir.path().join(it));
            fs::create_dir(dir.path().join("out")).unwrap();
            [&program, &tool, &library, &below].iter().for_each(|it| fs::write(it, "old").unwrap());
            let args = [
                "--extern".into(),
                format!("leaf={}", library.display()),
                "-L".into(),
                format!("dependency={}", dir.path().join("out").display()),
                "--quiet".into(),
            ];
            let variables = [("CARGO_BIN_EXE_tool".into(), tool.into())].into();
            let launch = Launch { program, args: args.map(OsString::from).into(), dir: dir.path().into(), variables };
            (dir, launch)
        };
        let key = |launch: &Launch| {
            let keys = Keys { ours: Variables::new(), ..testing::keys() };
            keys.own(launch).map(|it| it.finalize())
        };
        let changes: [(&str, Change); 8] = [
            ("the program", |dir, _| fs::write(dir.join("program"), "newer").unwrap()),
            ("a program that it can run", |dir, _| fs::write(dir.join("tool"), "newer").unwrap()),
            ("a program that is not there any more", |dir, _| fs::remove_file(dir.join("tool")).unwrap()),
            ("a library", |dir, _| fs::write(dir.join("libleaf.rlib"), "newer").unwrap()),
            ("a library that nobody names", |dir, _| fs::write(dir.join("out/libdeep.rlib"), "newer").unwrap()),
            ("where it starts", |_, launch| launch.dir = "/".into()),
            ("the first argument", |_, launch| launch.args.insert(0, "adds".into())),
            ("the last argument", |_, launch| launch.args[4] = "--exact".into()),
        ];
        for (what, change) in changes {
            let (dir, mut launch) = new();
            let before = key(&launch);
            assert!(before.is_some() && key(&launch) == before);
            change(dir.path(), &mut launch);
            assert!(key(&launch).is_some_and(|it| Some(it) != before), "{what}");
        }
        let (dir, mut launch) = new();
        launch.args.push(format!("@{}", dir.path().join("more").display()).into());
        assert_eq!(key(&launch), None, "nobody knows what is in that file");
        let (dir, launch) = new();
        fs::remove_file(dir.path().join("libleaf.rlib")).unwrap();
        assert_eq!(key(&launch), None);
    }
}
