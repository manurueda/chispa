//! Which question somebody asks, to know it again when somebody asks the same.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::{env, thread};

use blake3::{Hash, Hasher};

use super::files::Still;
use super::launch::Variables;
use super::reason::Reason;
use crate::Question;

/// Arguments of `cargo test` that only choose what to build and what to run. With the same files, the same ones always
/// mean the same.
const KNOWN: [&str; 19] = [
    "--all",
    "--all-features",
    "--all-targets",
    "--benches",
    "--bins",
    "--doc",
    "--examples",
    "--frozen",
    "--lib",
    "--locked",
    "--no-default-features",
    "--no-fail-fast",
    "--offline",
    "--quiet",
    "--release",
    "--tests",
    "--workspace",
    "-q",
    "-r",
];

/// The same, for those that have a value: `--test one`, `--test=one`. The short ones can be `-pleaf` too.
const WITH_VALUE: [&str; 13] = [
    "--bench",
    "--bin",
    "--example",
    "--exclude",
    "--features",
    "--jobs",
    "--package",
    "--profile",
    "--target",
    "--test",
    "-F",
    "-j",
    "-p",
];

/// Where the plans are, in the directory where Cargo builds. The number is that of their format.
const PLANS: &str = "plans-4";

/// The file where what Cargo did for a question is remembered. It is another one with other tools, and nobody can find
/// out from its name what is in any variable.
pub(super) fn file(question: &Question) -> Result<PathBuf, Reason> {
    let directory = question.target_dir.as_ref().ok_or(Reason::Unprepared)?;
    understand(&question.args)?;
    let ours = variables(question);
    let mut key = around(question, &ours)?;
    let places = [&question.root, &question.dir, directory].map(|it| it.as_os_str());
    places.into_iter().chain(question.args.iter().map(OsString::as_os_str)).for_each(|it| add(&mut key, it));
    talk(&ours).for_each(|it| add(&mut key, it));
    Ok(directory.join(PLANS).join(&key.finalize().to_hex()[..16]))
}

/// Whether a file is called like one of those.
pub(super) fn is_name(name: &OsStr) -> bool {
    name.len() == 16 && name.as_bytes().iter().all(u8::is_ascii_hexdigit)
}

/// A name for all that makes Cargo compile something in a way and not in another, if we leave out what it says when it
/// asks for that: the tools, the variables, and the files that say how to build. The lock file is not one of them. It
/// chooses what everything is made with, and Cargo puts what is made with something else in another place.
pub(super) fn world(question: &Question, settings: &Still) -> Result<String, Reason> {
    let mut key = around(question, &variables(question))?;
    question.rustc_wrapper.iter().for_each(|it| add(&mut key, it.as_os_str()));
    let settings = || settings.iter().filter(|it| !it.0.ends_with("Cargo.lock"));
    settings().map(|(path, stamp)| (path.to_owned(), stamp)).collect::<Still>().add_to(&mut key);
    // Cargo takes the configurations of the directory where it runs, and of those above.
    let is_above = |it: &&OsStr| {
        let place = PathBuf::from(it);
        place
            .parent()
            .filter(|it| it.file_name().is_some_and(|it| it.eq_ignore_ascii_case(".cargo")))
            .and_then(|it| question.dir.strip_prefix(it.parent()?).ok())
            .is_some()
    };
    settings().map(|it| it.0.as_os_str()).filter(is_above).for_each(|it| add(&mut key, it));
    Ok(key.finalize().to_string())
}

/// The variables that Cargo and whatever it compiles with start with.
pub(super) fn variables(question: &Question) -> Variables {
    let ours = question.environment().map(|(name, value)| (name.to_owned(), value.to_owned()));
    env::vars_os().chain(ours).collect()
}

/// The same for the tests, which do not see what is only for the compiler.
pub(super) fn variables_of_tests(question: &Question) -> Variables {
    variables(&Question { variables: Vec::new(), ..question.clone() })
}

/// A name for what the tests are told, which chooses those that run: what comes after `--`, and the words before it
/// that Cargo gives them too.
pub(super) fn told(args: &[OsString]) -> Hash {
    let (mut args, mut key) = (args.iter(), Hasher::new());
    while let Some(arg) = args.next().filter(|it| *it != "--") {
        let is = |all: &[&str]| all.iter().any(|it| arg == it);
        if is(&WITH_VALUE) {
            args.next();
        } else if !arg.as_bytes().starts_with(b"-") || is(&["-q", "--quiet"]) {
            add(&mut key, arg);
        }
    }
    args.for_each(|it| add(&mut key, it));
    key.finalize()
}

/// How many things to compile at the same time, as far as the question says it.
pub(super) fn jobs(question: &Question) -> usize {
    let mut args = question.args.iter().filter_map(|it| it.to_str()).take_while(|it| *it != "--");
    let mut jobs = variables(question).get(OsStr::new("CARGO_BUILD_JOBS")).and_then(|it| it.to_str()?.parse().ok());
    while let Some(arg) = args.next() {
        let value = match arg {
            "-j" | "--jobs" => args.next(),
            _ => arg.strip_prefix("--jobs=").or_else(|| arg.strip_prefix("-j")),
        };
        jobs = value.map_or(jobs, |it| it.parse().ok());
    }
    let processors = || thread::available_parallelism().map_or(1, usize::from);
    jobs.filter(|it| *it > 0).unwrap_or_else(processors)
}

/// A hash that depends on the tools and on what somebody has given with the question. What can matter of all the
/// variables, which are `ours`, is in the name of the tools, and the rest is another one in each terminal.
fn around(question: &Question, ours: &Variables) -> Result<Hasher, Reason> {
    let mut key = Hasher::new_keyed(&question.around.ok_or(Reason::Unprepared)?.name);
    // Ours only say where we keep things.
    let given: Vec<_> = question.variables.iter().filter(|it| !it.0.as_bytes().starts_with(b"CHISPA_")).collect();
    key.update(&(given.len() as u64).to_le_bytes());
    given.into_iter().flat_map(|it| [&it.0, &it.1]).for_each(|it| add(&mut key, it));
    let (programs, are_there) = rustup(ours);
    add(&mut key, programs.as_os_str());
    key.update(&[are_there.into()]);
    Ok(key)
}

/// Where rustup has its programs, and whether they are in the `PATH`. It puts them in front of the others if they are
/// not, for all that Cargo runs.
fn rustup(ours: &Variables) -> (PathBuf, bool) {
    let variable = |name: &str| ours.get(OsStr::new(name)).filter(|it| !it.is_empty());
    let home = variable("CARGO_HOME").map(PathBuf::from);
    let usual = || variable("HOME").map(|it| PathBuf::from(it).join(".cargo"));
    let programs = home.or_else(usual).unwrap_or_default().join("bin");
    let are_there = variable("PATH").is_some_and(|it| env::split_paths(it).any(|it| it == programs));
    (programs, are_there)
}

/// The variables that choose what Cargo tells people, which is in a plan too. The colours are for us to choose.
fn talk(ours: &Variables) -> impl Iterator<Item = &OsStr> {
    let all = ours.iter().filter(|it| it.0.as_bytes().starts_with(b"CARGO_TERM_") && *it.0 != "CARGO_TERM_COLOR");
    all.flat_map(|it| [it.0.as_os_str(), it.1.as_os_str()])
}

fn add(key: &mut Hasher, it: &OsStr) {
    key.update(&(it.len() as u64).to_le_bytes()).update(it.as_bytes());
}

/// It is an error if there is something that we do not know.
fn understand(args: &[OsString]) -> Result<(), Reason> {
    let mut args = args.iter().map(|it| it.to_string_lossy()).take_while(|it| it != "--");
    while let Some(arg) = args.next() {
        let is_known = |it: &str| WITH_VALUE.contains(&it);
        let (short, long) = (arg.get(..2).unwrap_or_default(), arg.split_once('=').map(|it| it.0));
        if is_known(&arg) {
            args.next();
        } else if arg.starts_with('-')
            && !KNOWN.contains(&&*arg)
            && !long.is_some_and(|it| it.starts_with("--") && is_known(it))
            && !is_known(short)
        {
            return Err(Reason::Argument(arg.into()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::{Action, Around};

    fn question(args: &str) -> Question {
        Question {
            root: "/work".into(),
            dir: "/work/leaf".into(),
            action: Action::Test,
            args: args.split_whitespace().map(Into::into).collect(),
            target_dir: Some("/work/target".into()),
            again: false,
            doubtful: Vec::new(),
            color: false,
            rustc_wrapper: None,
            temporary: Some("/tmp/one".into()),
            variables: vec![("ONE".into(), "1".into())],
            around: Some(around(7)),
        }
    }

    fn around(name: u8) -> Around {
        Around { name: [name; 32], covers: |_| true }
    }

    fn variables(all: &[(&str, &str)]) -> Variables {
        all.iter().map(|(name, value)| (name.into(), value.into())).collect()
    }

    #[test]
    fn the_same_question_has_the_same_file_and_no_other_one_has() {
        let known = file(&question("-p leaf")).unwrap();
        assert!(known.starts_with("/work/target/plans-4"));
        let mut same = question("-p leaf");
        same.variables.push(("CHISPA_CACHE_DIR".into(), "/x".into()));
        assert_eq!(file(&same).unwrap(), known, "this one means nothing");
        same.temporary = Some("/tmp/another".into());
        assert_eq!(file(&same).unwrap(), known, "some terminals have another one");
        for other in [
            question("-p leaf --lib"),
            question("-p"),
            question("-p leaf ONE 1"),
            Question { dir: Path::new("/work").into(), ..question("-p leaf") },
            Question { root: Path::new("/work/leaf").into(), ..question("-p leaf") },
            Question { variables: vec![("ONE".into(), "2".into())], ..question("-p leaf") },
            Question { around: Some(around(8)), ..question("-p leaf") },
        ] {
            assert_ne!(file(&other).unwrap(), known, "{other:?}");
        }
        assert_eq!(file(&Question { around: None, ..question("") }), Err(Reason::Unprepared));
        assert_eq!(file(&Question { target_dir: None, ..question("") }), Err(Reason::Unprepared));
    }

    #[test]
    fn a_compile_depends_on_what_says_how_to_build() {
        let settings = |all: &[(&str, i64)]| -> Still {
            all.iter().map(|(path, time)| (Path::new("/work").join(path), Some([1, *time, 0, 0]))).collect()
        };
        let usual = [("Cargo.toml", 1), ("leaf/Cargo.toml", 1), ("other/.Cargo/config.toml", 1), ("Cargo.lock", 1)];
        let known = world(&question("-p leaf"), &settings(&usual)).unwrap();
        let newer = |at: usize| {
            let mut all = usual;
            all[at].1 = 2;
            world(&question("-p leaf"), &settings(&all)).unwrap()
        };
        assert_eq!(world(&question("--lib"), &settings(&usual)).unwrap(), known, "many questions can use it");
        assert_eq!(newer(3), known, "what it chooses is built in another place");
        (0..3).for_each(|it| assert_ne!(newer(it), known, "{it}"));
        assert_ne!(world(&question(""), &settings(&usual[..2])).unwrap(), known);
        for (other, is_same) in [
            (Question { dir: "/work/leaf/src".into(), ..question("") }, true),
            (Question { dir: "/work/other/src".into(), ..question("") }, false),
            (Question { rustc_wrapper: Some("/bin/chispa".into()), ..question("") }, false),
            (Question { variables: vec![("ONE".into(), "2".into())], ..question("") }, false),
            (Question { around: Some(around(8)), ..question("") }, false),
        ] {
            assert_eq!(world(&other, &settings(&usual)).unwrap() == known, is_same, "{other:?}");
        }
    }

    #[test]
    fn it_matters_what_rustup_is_going_to_do() {
        let says = |all: &[(&str, &str)]| {
            let (programs, are_there) = rustup(&variables(all));
            (programs.display().to_string(), are_there)
        };
        let usual = [("HOME", "/me"), ("PATH", "/usr/bin:/me/.cargo/bin/:/bin")];
        assert_eq!(says(&usual), ("/me/.cargo/bin".into(), true));
        assert_eq!(says(&[usual[0], ("PATH", "/usr/bin:/me/.cargo")]), ("/me/.cargo/bin".into(), false));
        assert_eq!(says(&[usual[0], usual[1], ("CARGO_HOME", "/other")]), ("/other/bin".into(), false));
        assert_eq!(says(&[usual[0]]), ("/me/.cargo/bin".into(), false));

        let key = |home, path| {
            super::around(&question(""), &variables(&[("CARGO_HOME", home), ("PATH", path)])).unwrap().finalize()
        };
        let known = key("/me/.cargo", "/bin:/me/.cargo/bin");
        assert_eq!(key("/me/.cargo", "/me/.cargo/bin:/of/this/terminal"), known);
        assert_ne!(key("/me/.cargo", "/bin"), known, "tests find other programs first");
        assert_ne!(key("/other", "/bin:/other/bin"), known);
    }

    #[test]
    fn it_matters_how_much_cargo_says() {
        let all = variables(&[("CARGO_TERM_COLOR", "always"), ("CARGO_TERM_QUIET", "true"), ("TERM", "x")]);
        assert_eq!(talk(&all).collect::<Vec<_>>(), ["CARGO_TERM_QUIET", "true"]);
    }

    #[test]
    fn whoever_asks_can_say_how_much_to_do_at_once() {
        let processors = thread::available_parallelism().unwrap().get();
        for (args, expected) in [
            ("-j3", 3),
            ("--lib -j 4 --jobs=5", 5),
            ("--jobs 6 -- -j7", 6),
            ("-j default", processors),
            ("-j0", processors),
        ] {
            assert_eq!(jobs(&question(args)), expected, "{args}");
        }
        let variables = vec![("CARGO_BUILD_JOBS".into(), "2".into())];
        assert_eq!(jobs(&Question { variables: variables.clone(), ..question("--lib") }), 2);
        assert_eq!(jobs(&Question { variables, ..question("-j1") }), 1);
    }

    #[test]
    fn what_there_is_to_build_is_not_for_the_tests() {
        let told = |args: &str| super::told(&question(args).args);
        for same in ["-p leaf --lib", "--features one -j4 --workspace --no-fail-fast", "--test outside --"] {
            assert_eq!(told(same), told(""), "{same}");
        }
        assert_eq!(told("adds -p leaf -- --exact"), told("--lib -- adds --exact"));
        for other in ["adds", "-- --ignored", "-- -p leaf", "-q"] {
            assert_ne!(told(other), told(""), "{other}");
        }
    }

    #[test]
    fn what_we_do_not_know_is_for_cargo() {
        for known in [
            "",
            "--workspace --exclude leaf --no-fail-fast",
            "-p leaf --lib --test=outside -j4 -Fone,two --features three",
            "adds --offline -- --nocapture --whatever -Z",
            "-pleaf -q --release",
        ] {
            assert!(file(&question(known)).is_ok(), "{known}");
        }
        for (args, unknown) in [
            ("--lib --manifest-path x", "--manifest-path"),
            ("--config=net.offline=true", "--config=net.offline=true"),
            ("--test one -v", "-v"),
            ("--no-run", "--no-run"),
            ("-Zunstable", "-Zunstable"),
            ("--libs=x", "--libs=x"),
        ] {
            assert_eq!(file(&question(args)), Err(Reason::Argument(unknown.into())), "{args}");
        }
    }
}
