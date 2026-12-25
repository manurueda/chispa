//! Which question somebody asks, to know it again when somebody asks the same.

use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::SystemTime;
use std::{fs, io};

use blake3::Hasher;

use super::files::Still;
use super::launch::Variables;
use super::many;
use super::notes;
use super::reason::Reason;
use crate::Question;
use crate::options::{self, Word};

/// Where the plans are, in the directory where Cargo builds. The number is that of their format.
const PLANS: &str = "plans-8";

/// Next to them, when somebody [forgot](forget_plans) them the last time.
const FORGOTTEN: &str = "forgotten";

/// The file where what Cargo did for a question is remembered. It is another one with other tools, and nobody can find
/// out from its name what is in any variable. Whoever is mending something asks for one test and then for another, and
/// what there is to build is the same, so the [`words`] for the tests are not in it.
///
/// It is also another one once somebody has [forgotten](forget_plans) them. So whoever wants to remember something
/// needs the one from before Cargo began.
pub(super) fn file(question: &Question) -> Result<PathBuf, Reason> {
    let directory = question.target_dir.as_ref().ok_or(Reason::Unprepared)?;
    understand(&question.args)?;
    let ours = variables(question);
    let mut key = around(question, &ours)?;
    let places = [&question.root, &question.dir, directory].map(|it| it.as_os_str());
    places.into_iter().chain(for_cargo(&question.args)).for_each(|it| add(&mut key, it));
    talk(&ours).for_each(|it| add(&mut key, it));
    let plans = directory.join(PLANS);
    // From now on, whoever forgets them finds where to say it.
    _ = fs::create_dir(&plans);
    add(&mut key, OsStr::from_bytes(&fs::read(plans.join(FORGOTTEN)).unwrap_or_default()));
    Ok(plans.join(notes::hash(&key)))
}

/// Nobody finds the plans any more that are in one of these directories, nor what somebody learns there who has
/// already begun. Without a plan it is Cargo who builds, and only Cargo sees that something has to be made again.
pub(super) fn forget_plans(directories: &[PathBuf]) -> io::Result<()> {
    let mut all = directories.iter().filter(|it| it.ends_with(PLANS));
    all.try_for_each(|it| fs::write(it.join(FORGOTTEN), format!("{:?}", SystemTime::now())))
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
    chispa_process::variables().into_iter().chain(ours).collect()
}

/// The same for the tests, which do not see what is only for the compiler.
pub(super) fn variables_of_tests(question: &Question) -> Variables {
    variables(&Question { variables: Vec::new(), ..question.clone() })
}

/// How the tests are told something, and not what: whether there is the name of one, whether anything comes after `--`,
/// and whether they are to be quiet. What Cargo starts depends on that, and where it puts [those words](words).
pub(super) fn manner(args: &[OsString]) -> String {
    let ours = options::of_cargo(args);
    let is_quiet = ours.iter().any(|it| it.has("--quiet"));
    let all = [("name", ours.iter().any(Word::is_name)), ("more", !halves(args).1.is_empty()), ("quiet", is_quiet)];
    all.into_iter().filter(|it| it.1).map(|it| format!("-{}", it.0)).collect()
}

/// What Cargo gives to the tests, in its order: the name of a test, and all that comes after `--`.
pub(super) fn words(args: &[OsString]) -> Vec<&OsStr> {
    let names = options::of_cargo(args).into_iter().filter(Word::is_name).map(|it| it.text);
    names.chain(halves(args).1.iter().map(OsString::as_os_str)).collect()
}

/// What is left for Cargo without those words. If there is the name of a test it leaves out the examples, whatever the
/// name is. And if there are any words, what we keep says where they go.
fn for_cargo(args: &[OsString]) -> Vec<&OsStr> {
    let (ours, theirs) = halves(args);
    let names: Vec<_> = options::of_cargo(args).into_iter().filter(Word::is_name).map(|it| it.at).collect();
    let ours =
        ours.iter().enumerate().map(|(at, it)| if names.contains(&at) { OsStr::new("") } else { it.as_os_str() });
    ours.chain((!theirs.is_empty()).then_some(OsStr::new("--"))).collect()
}

/// What comes before `--`, and what comes after it.
fn halves(args: &[OsString]) -> (&[OsString], &[OsString]) {
    let mut halves = args.splitn(2, |it| it == "--");
    (halves.next().unwrap_or_default(), halves.next().unwrap_or_default())
}

/// How many things to compile at the same time, as far as the question says it.
pub(super) fn jobs(question: &Question) -> usize {
    let number = |it: &OsStr| it.to_str()?.parse().ok();
    let asked = options::of_cargo(&question.args).into_iter().rfind(|it| it.has("--jobs"));
    let chosen = || variables(question).get(OsStr::new("CARGO_BUILD_JOBS")).and_then(|it| number(it));
    let jobs = asked.map_or_else(chosen, |it| it.value.and_then(number));
    jobs.filter(|it| *it > 0).unwrap_or_else(many::processors)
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

/// It is an error if there is an option that we do not know, or that is not [for us](options::Known::is_for_quick), or
/// more than one in a word. Cargo refuses what is not text, wherever it is.
fn understand(args: &[OsString]) -> Result<(), Reason> {
    let is_one_for_us = |it: &Word| it.is_known && matches!(it.options[..], [one] if one.is_for_quick);
    let other = options::of_cargo(args).into_iter().find(|it| !it.is_name() && !is_one_for_us(it)).map(|it| it.text);
    let other = other.or_else(|| args.iter().find(|it| it.to_str().is_none()).map(OsString::as_os_str));
    other.map_or(Ok(()), |it| Err(Reason::Argument(it.to_string_lossy().into())))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::{Action, Around};

    fn question(args: &str) -> Question {
        Question {
            dir: "/work/leaf".into(),
            target_dir: Some("/work/target".into()),
            temporary: Some("/tmp/one".into()),
            variables: vec![("ONE".into(), "1".into())],
            around: Some(around(7)),
            ..Question::new("/work", Action::Test, args.split_whitespace())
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
        assert!(known.starts_with("/work/target/plans-8"));
        let mut same = question("-p leaf");
        same.variables.push(("CHISPA_CACHE_DIR".into(), "/x".into()));
        assert_eq!(file(&same).unwrap(), known, "this one means nothing");
        same.temporary = Some("/tmp/another".into());
        assert_eq!(file(&same).unwrap(), known, "some terminals have another one");
        for other in [
            question("-p leaf --lib"),
            question("--exclude leaf"),
            question("-p"),
            question("-p leaf ONE 1"),
            Question { dir: Path::new("/work").into(), ..question("-p leaf") },
            Question { root: Path::new("/work/leaf").into(), ..question("-p leaf") },
            Question { variables: vec![("ONE".into(), "2".into())], ..question("-p leaf") },
            Question { variables: vec![("ONE".into(), "1".into()), ("TWO".into(), "2".into())], ..question("-p leaf") },
            Question { around: Some(around(8)), ..question("-p leaf") },
        ] {
            assert_ne!(file(&other).unwrap(), known, "{other:?}");
        }
        assert_eq!(file(&Question { around: None, ..question("") }), Err(Reason::Unprepared));
        assert_eq!(file(&Question { target_dir: None, ..question("") }), Err(Reason::Unprepared));
    }

    #[test]
    fn what_was_learned_before_somebody_forgot_the_plans_is_not_found() {
        let place = tempfile::tempdir().unwrap();
        let question = Question { target_dir: Some(place.path().into()), ..question("-p leaf") };
        let (first, plans) = (file(&question).unwrap(), place.path().join(PLANS));
        assert_eq!(file(&question).unwrap(), first);
        let mut known = vec![first];
        for _ in 0..2 {
            forget_plans(&[place.path().join("debug"), plans.clone()]).unwrap();
            let next = file(&question).unwrap();
            assert!(!known.contains(&next));
            known.push(next);
        }
        assert!(!place.path().join("debug").exists());
    }

    #[test]
    fn whoever_asks_for_another_test_asks_for_the_same_build() {
        let name = |args: &str| file(&question(args)).unwrap();
        assert_eq!(name("-p leaf adds"), name("-p leaf subtracts"));
        assert_eq!(name("-p leaf -- adds --exact"), name("-p leaf -- --skip one --skip two"));
        assert_eq!(name("-p leaf adds -- --exact"), name("-p leaf subtracts -- adds"));
        assert_eq!(name("-p leaf --"), name("-p leaf"), "that is nothing");
        // Cargo chooses by whether there is one, and says that two are too many. What it gives to rustdoc comes in the
        // middle of the rest, so without any words nobody knows where they go.
        let others = ["-p leaf", "-p leaf adds", "-p leaf adds adds", "-p leaf -- adds", "-p leaf adds -- adds"];
        let others = others.into_iter().chain(["-p adds", "-p leaf --lib adds", "-p leaf -q adds", "adds"]);
        let mut names: Vec<_> = others.map(name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 9);
    }

    #[test]
    fn the_tests_are_told_what_cargo_would_tell_them() {
        for (args, expected) in [
            ("-p leaf --lib", ""),
            ("-p leaf adds -j 4 -- --exact", "adds --exact"),
            ("-p leaf -- --skip adds -- -p leaf", "--skip adds -- -p leaf"),
        ] {
            let args = question(args).args;
            assert_eq!(words(&args), expected.split_whitespace().collect::<Vec<_>>());
        }
    }

    #[test]
    fn what_is_not_text_is_for_cargo_to_refuse() {
        let odd = OsStr::from_bytes(b"a\xff");
        for args in [vec![odd], vec![OsStr::new("--"), odd], vec![OsStr::new("-p"), odd]] {
            let question = Question { args: args.into_iter().map(Into::into).collect(), ..question("") };
            assert_eq!(file(&question), Err(Reason::Argument("a\u{fffd}".into())), "{:?}", question.args);
        }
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
        let processors = many::processors();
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
    fn what_there_is_to_build_and_which_tests_run_is_not_the_manner() {
        for (args, expected) in [
            ("-p leaf --lib", ""),
            ("--features one -j4 --workspace --no-fail-fast", ""),
            ("--test outside --", ""),
            ("adds -p leaf", "-name"),
            ("-- --ignored", "-more"),
            ("-- -p leaf -q", "-more"),
            ("-q", "-quiet"),
            ("--quiet subtracts -- --exact", "-name-more-quiet"),
        ] {
            assert_eq!(manner(&question(args).args), expected, "{args}");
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
            ("--new", "--new"),
            ("-qr", "-qr"),
            ("-vpleaf", "-vpleaf"),
        ] {
            assert_eq!(file(&question(args)), Err(Reason::Argument(unknown.into())), "{args}");
        }
    }
}
