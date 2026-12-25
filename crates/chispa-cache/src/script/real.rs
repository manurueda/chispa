//! Runs the script itself, with our library in it, and Cargo hears what it says as it says it.

use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use chispa_store::Digest;

use super::log::{Acts, Blind};
use super::places::Places;
use crate::arguments::Reason;
use crate::beside;
use crate::compiler::{has_broken, pass_on};
use crate::inputs::Environment;
use crate::linker;
use crate::queue::Build;
use crate::stamp::Moment;
use crate::watcher::Watcher;

/// Files next to the directory of the script, only while it runs: what the library writes down, and what C compilers
/// do.
const LOG: &str = "chispa-script.watched";
const REPORT: &str = "chispa-script.included";

/// The variables from which the library takes what C compilers have to hear, and those of them that make an object.
/// They have the same names there.
const REPORT_VARIABLE: &str = "CHISPA_WATCHER_REPORT";
const WORDS_VARIABLE: &str = "CHISPA_WATCHER_WORDS";

/// What a script did, once it is over.
pub(super) struct Ran {
    pub status: ExitStatus,
    /// Processor time, in milliseconds, with that of the programs that it started.
    pub cost: u64,
    /// How long it took, with all that the system does before a program starts.
    pub took: Duration,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub started: Moment,
    /// What we saw, or why we do not know what it did.
    pub acts: Result<Acts, Reason>,
    /// The headers that its C compilers read.
    pub included: String,
    /// Apple's tools before it started, if there are any.
    pub tools: Option<Digest>,
    /// The library that was in it.
    pub library: PathBuf,
}

/// Runs a script for a build, under the name that Cargo gave it. It is an error if it did not run, and then it has not
/// said anything.
pub(super) fn run(
    program: &Path,
    name: &OsStr,
    places: &Places,
    host: &str,
    cache: &Path,
    environment: &Environment,
    build: &Build,
) -> Result<Ran, Reason> {
    let [log, report] = [LOG, REPORT].map(|it| places.own.with_file_name(it));
    let watcher = Watcher::new(cache, log, host, environment).ok_or("we cannot see here what it does")?;
    let did_not_start = |error: io::Error| format!("the script did not start: {error}");
    beside::create(&report).map_err(did_not_start)?;
    let mut command = Command::new(program);
    command.arg0(name).env(REPORT_VARIABLE, format!("CC_PRINT_HEADERS_FILE={}", report.display()));
    if let Some(words) = places.roots.profile().and_then(for_objects) {
        command.env(WORDS_VARIABLE, words);
    }
    watcher.enter(&mut command).map_err(did_not_start)?;
    // Whatever can go wrong with us does so before the script starts. After that it would have to run twice.
    let (stderr, its_stderr) = io::pipe().map_err(did_not_start)?;
    let stderr = thread::Builder::new().spawn(move || pass_on(Some(stderr), io::stderr())).map_err(did_not_start)?;
    let tools = linker::tools(environment).ok();
    let started = Moment::on_disk_of(report.parent().unwrap_or(&report));

    let clock = Instant::now();
    let mut child = build.start(command.stdout(Stdio::piped()).stderr(its_stderr)).map_err(did_not_start)?;
    // This has an end of that pipe too, and nobody finishes reading until all of them are closed.
    drop(command);
    let stdout = pass_on(child.stdout.take(), io::stdout());
    let ended = build.wait(child).map_err(did_not_start)?;
    let took = clock.elapsed();

    let acts = Acts::read(&watcher.take_log());
    let included = fs::read_to_string(&report).unwrap_or_default();
    let _ = fs::remove_file(&report);
    // Maybe because of us, and Cargo has not been told anything yet.
    if has_broken(ended.status) && stdout.is_empty() {
        return Err("the script does not work with our library in it".into());
    }
    let acts = acts.map_err(|why| match why {
        Blind::Lost(why) => why,
        Blind::Outside => "our library could not write down what it did".into(),
    });
    let (status, cost) = (ended.status, (ended.cpu_seconds() * 1000.0) as u64);
    let stderr = stderr.join().unwrap_or_default();
    Ok(Ran { status, cost, took, stdout, stderr, started, acts, included, tools, library: watcher.library })
}

/// Has a C compiler tell the debugger where a header is from the directory of the profile, and not from the start of
/// the disk. Some scripts make headers or copy them, and then an object says in which worktree it was made. Nothing
/// else in it changes, and if the script asks for the same with other names, those count. The compiler ends each word
/// at a space, and the directory at the first sign.
fn for_objects(profile: &Path) -> Option<String> {
    let profile = profile.to_str().filter(|it| !it.contains([' ', '=']))?;
    Some(format!("CCC_OVERRIDE_OPTIONS=# ^-fdebug-prefix-map={profile}=."))
}

#[cfg(test)]
mod words {
    use super::*;

    #[test]
    fn a_c_compiler_hears_of_a_directory_that_it_understands() {
        let words = for_objects(Path::new("/home/w/target/debug")).unwrap();
        assert_eq!(words, "CCC_OVERRIDE_OPTIONS=# ^-fdebug-prefix-map=/home/w/target/debug=.");
        for odd in ["/home/my work/target/debug", "/home/a=b/target/debug"] {
            assert_eq!(for_objects(Path::new(odd)), None, "{odd}");
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::collections::BTreeSet;

    use super::super::bench::Bench;
    use super::super::log::Start;
    use super::*;

    /// What we know of a program in C that does this as a script, with `IN` for the paths of what there is in `work`.
    /// Nothing if nobody can look into programs here.
    fn acts_of(bench: &Bench, code: &str) -> Option<Result<Acts, Reason>> {
        const HEADERS: [&str; 12] = [
            "copyfile",
            "crt_externs",
            "dlfcn",
            "fcntl",
            "signal",
            "stdio",
            "stdlib",
            "sys/resource",
            "sys/stat",
            "sys/wait",
            "unistd",
            "xlocale",
        ];
        let headers = HEADERS.map(|it| format!("#include <{it}.h>\n")).concat();
        let text = format!("{headers}#define IN(name) \"{}/\" name\nint main(void) {{ {code} }}\n", bench.text("work"));
        bench.write("main.c", &text);
        let program = bench.path("program");
        assert!(Command::new("cc").arg(bench.path("main.c")).arg("-o").arg(&program).status().unwrap().success());

        let environment = bench.environment("one", &[]);
        let (places, cache) = (bench.places("one", &environment), bench.path(""));
        let build = Build::new(&cache, &environment);
        match run(&program, OsStr::new("script"), &places, "aarch64-apple-darwin", &cache, &environment, &build) {
            Ok(ran) => Some(ran.acts),
            Err(why) => {
                assert!(why.contains("we cannot see here"), "{why}");
                None
            }
        }
    }

    #[test]
    fn everything_that_a_script_does_is_written_down() {
        let bench = Bench::new();
        let files = ["changed", "described", "emptied", "gone", "gone-too", "linked", "opened", "read", "read-too"];
        for file in files.iter().chain(&["renamed", "old/a"]) {
            bench.write(&format!("work/{file}"), "");
        }
        fs::create_dir(bench.path("work/gone-folder")).unwrap();
        std::os::unix::fs::symlink("read", bench.path("work/leads")).unwrap();
        let code = r#"
            int folder = open(IN(""), O_RDONLY);
            mkdir(IN("new"), 0700);
            mkdir(IN("old"), 0700);
            chmod(IN("changed"), 0600);
            linkat(AT_FDCWD, IN("linked"), folder, "link", 0);
            rename(IN("renamed"), IN("name"));
            rmdir(IN("gone-folder"));
            unlink(IN("gone"));
            unlinkat(folder, "gone-too", 0);
            symlink("a", IN("symbolic"));
            open(IN("locked"), O_RDONLY | O_CREAT, 0600);
            open(IN("emptied"), O_RDONLY | O_TRUNC);
            // Who may read a file can be changed by somebody who has only opened it to read.
            fchmod(open(IN("opened"), O_RDONLY), 0700);
            fcopyfile(folder, open(IN("described"), O_RDONLY), 0, COPYFILE_SECURITY);
            // C has two of these, and which one it is depends on what a source says before.
            extern FILE *other_fopen(const char *, const char *) __asm("_fopen$DARWIN_EXTSN");
            fclose(fopen(IN("made"), "w"));
            fclose(other_fopen(IN("made-too"), "w"));
            fclose(fopen(IN("read"), "r"));
            fclose(other_fopen(IN("read-too"), "r"));
            char to[9];
            readlinkat(folder, "leads", to, sizeof to);
            newlocale(LC_ALL_MASK, "", 0);
            setenv("GIVEN", "1", 1);
            setenv("SDKROOT", "/", 1);
            unsetenv("DEVELOPER_DIR");
            if (fork() == 0) {
                chdir(IN("old"));
                execvp("/usr/bin/true", (char *[]){"true", "a word", 0});
            }
            wait(0);
        "#;
        let Some(mut acts) = acts_of(&bench, code).map(Result::unwrap) else { return };
        let path = |name: &str| bench.text(&format!("work/{name}"));
        let written =
            ["changed", "described", "emptied", "gone", "gone-folder", "gone-too", "link", "linked", "locked"];
        let written = written.iter().chain(&["made", "made-too", "name", "new", "opened", "renamed", "symbolic"]);
        assert_eq!(acts.written, written.map(|it| path(it)).collect::<BTreeSet<_>>());
        assert_eq!(acts.links, [(path("symbolic"), "a".into())]);
        for read in ["read", "read-too"] {
            assert!(acts.seen.files.contains(&path(read)), "{:?}", acts.seen);
        }
        assert!(acts.seen.present.contains(&path("old")), "{:?}", acts.seen);
        assert!(acts.seen.links.contains(&path("leads")), "{:?}", acts.seen);
        for variable in ["LANG", "LC_ALL", "LC_CTYPE", "PATH_LOCALE"] {
            assert!(acts.seen.variables.contains(variable), "{:?}", acts.seen);
        }
        let start = Start {
            program: "/usr/bin/true".into(),
            found: Some("/usr/bin/true".into()),
            folder: Some(path("old")),
            words: vec!["a word".into()],
            given: vec!["GIVEN=1".into(), "SDKROOT=/".into()],
            without: vec!["DEVELOPER_DIR".into()],
            plain: vec![],
        };
        // C leaves a variable where it was if there was one already, and Apple's `git` has an SDK for its hooks.
        acts.starts.iter_mut().for_each(|it| it.given.sort());
        assert_eq!(acts.starts, [start]);
    }

    #[test]
    fn what_a_script_does_where_nobody_sees_it_is_an_error() {
        for (code, reason) in [
            (r#"dlopen("/usr/lib/libz.dylib", RTLD_LAZY);"#, "it loads a library"),
            (r#"dlsym(RTLD_DEFAULT, "getuid");"#, "it asks for a function by its name"),
            (r#"chdir("/");"#, "it goes to another folder"),
            (r#"if (fork() == 0) { open(IN("a"), O_RDONLY); _exit(0); } wait(0);"#, "it goes on in a copy of itself"),
            (r#"if (fork() == 0) { mkdir(IN("a"), 0700); _exit(0); } wait(0);"#, "it goes on in a copy of itself"),
            (r#"_NSGetEnviron();"#, "it looks at all the variables"),
            (
                r#"execvp("cc", (char *[]){"cc", "-c", IN("dated.c"), "-o", "/dev/null", 0});"#,
                "it compiles C that asks for the time",
            ),
        ] {
            let bench = Bench::new();
            bench.write("work/dated.c", "char *date = __DATE__;\n");
            let Some(acts) = acts_of(&bench, code) else { return };
            assert_eq!(acts, Err(reason.into()));
        }
    }

    #[test]
    fn what_we_write_down_is_whole_and_goes_nowhere_else() {
        const CLOSES: &str = "it closes files that are not its own";
        for (code, reason) in [
            ("for (int it = 3; it < 20; it++) close(it);", CLOSES),
            ("for (int it = 3; it < 20; it++) dup2(1, it);", CLOSES),
            // Some do that before they become another program.
            (
                r#"if (fork() == 0) {
                    for (int it = 3; it < 20; it++) close(it);
                    execvp("true", (char *[]){"true", 0});
                }
                wait(0);"#,
                CLOSES,
            ),
            // As if there was no more room on the disk.
            (
                "signal(SIGXFSZ, SIG_IGN); setrlimit(RLIMIT_FSIZE, &(struct rlimit){9, 9});",
                "our library could not write down what it did",
            ),
        ] {
            let bench = Bench::new();
            fs::create_dir(bench.path("work")).unwrap();
            // Without us this file would have the number of the one that they have closed.
            let code = format!(r#"{code} FILE *own = fopen(IN("own"), "w"); fputs("text", own); fclose(own);"#);
            let Some(acts) = acts_of(&bench, &code) else { return };
            assert_eq!(fs::read_to_string(bench.path("work/own")).unwrap(), "text", "{code}");
            assert_eq!(acts, Err(reason.into()), "{code}");
        }
    }
}
