//! What we see of the programs that a program starts.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

mod watched;

use std::cell::RefCell;
use std::ffi::OsString;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use std::{env, fs, io, mem, process, thread};

use chispa_witness::{Blind, Closed, Known, Seen, Witness, read};
use watched::{Step, Trial, blind, inside, seen, set, step};

fn read_file(here: &Path) {
    assert_eq!(fs::read(here.join("file")).unwrap(), b"file");
}

/// Says that this program is here, and stays until somebody ends it.
fn wait_for_the_end(here: &Path) {
    fs::write(here.join("half"), process::id().to_string()).unwrap();
    fs::rename(here.join("half"), here.join("child")).unwrap();
    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

/// Waits until a program is in `wait_for_the_end`, and gives its number.
fn wait_for_child(here: &Path) -> i32 {
    loop {
        match fs::read_to_string(here.join("child")) {
            Ok(child) => return child.parse().unwrap(),
            Err(_) => thread::sleep(Duration::from_millis(1)),
        }
    }
}

fn start(program: &mut Command) {
    assert!(program.status().unwrap().success(), "{program:?}");
}

/// Makes `Command` start the program in the old way, with `fork` and `exec`.
fn old(mut program: Command) -> Command {
    // SAFETY: it does nothing.
    unsafe { program.pre_exec(|| Ok(())) };
    program
}

fn why(result: Result<Seen, Blind>) -> String {
    result.expect_err("it runs something that nobody can see").why
}

#[test]
fn a_program_that_it_starts_is_seen_too() {
    let steps: &[Step] = &[|_| start(&mut step(1)), read_file];
    assert_eq!(inside(steps), Seen { files: set(["file"]), ..Seen::default() });
    assert_eq!(seen(steps).programs, [env::current_exe().unwrap().canonicalize().unwrap()].into());
}

#[test]
fn a_program_that_it_starts_in_the_old_way_is_seen_too() {
    let steps: &[Step] = &[|_| start(&mut old(step(1))), read_file];
    assert_eq!(inside(steps), Seen { files: set(["file"]), ..Seen::default() });
    assert_eq!(seen(steps).programs, [env::current_exe().unwrap().canonicalize().unwrap()].into());
}

#[test]
fn a_program_that_takes_its_place_is_seen_too() {
    let seen = inside(&[
        |here| {
            fs::read(here.join("other")).unwrap();
            panic!("{}", step(1).exec());
        },
        read_file,
    ]);
    assert_eq!(seen, Seen { files: set(["file", "other"]), ..Seen::default() });
}

#[test]
fn a_copy_of_itself_is_seen_too() {
    let seen = inside(&[|here| {
        // SAFETY: the copy only reads a file and goes.
        match unsafe { libc::fork() } {
            0 => {
                read_file(here);
                // SAFETY: nobody waits for anything of this process.
                unsafe { libc::_exit(0) }
            }
            // SAFETY: there is room for the result.
            child => assert_eq!(unsafe { libc::waitpid(child, &mut 0, 0) }, child),
        }
    }]);
    assert_eq!(seen, Seen { files: set(["file"]), ..Seen::default() });
}

#[test]
fn a_copy_of_itself_that_it_cannot_make() {
    let seen = inside(&[|here| {
        // SAFETY: there is room for the limits. If there were a copy, it would end before anything else.
        unsafe {
            let mut processes = mem::zeroed();
            assert_eq!(libc::getrlimit(libc::RLIMIT_NPROC, &mut processes), 0);
            processes.rlim_cur = 1;
            assert_eq!(libc::setrlimit(libc::RLIMIT_NPROC, &processes), 0);
            let copy = libc::fork();
            if copy == 0 {
                libc::_exit(1);
            }
            assert_eq!((copy, io::Error::last_os_error().raw_os_error()), (-1, Some(libc::EAGAIN)));
        }
        read_file(here);
    }]);
    assert_eq!(seen, Seen { files: set(["file"]), ..Seen::default() });
}

#[test]
fn programs_far_away_are_seen_too() {
    let seen = inside(&[|_| start(&mut step(1)), |_| start(&mut old(step(2))), |_| start(&mut step(3)), read_file]);
    assert_eq!(seen, Seen { files: set(["file"]), ..Seen::default() });
}

#[test]
fn what_one_makes_is_not_something_that_the_other_looks_at() {
    let seen = inside(&[
        |here| {
            fs::write(here.join("mine"), "mine").unwrap();
            start(&mut step(1));
            fs::read(here.join("yours")).unwrap();
        },
        |here| {
            fs::read(here.join("mine")).unwrap();
            fs::write(here.join("yours"), "yours").unwrap();
        },
    ]);
    assert_eq!(seen, Seen { written: set(["mine", "yours"]), present: set([""]), ..Seen::default() });
}

#[test]
fn a_program_that_is_not_there() {
    let seen = inside(&[|here| {
        assert!(Command::new(here.join("no")).status().is_err());
        assert!(old(Command::new(here.join("neither"))).status().is_err());
    }]);
    assert_eq!(seen, Seen { absent: set(["no", "neither"]), ..Seen::default() });
}

#[test]
fn a_program_that_starts_in_a_folder_that_is_not_there() {
    let seen = inside(&[|here| assert!(step(1).current_dir(here.join("no")).status().is_err()), read_file]);
    assert_eq!(seen, Seen { absent: set(["no"]), ..Seen::default() });
}

#[test]
fn a_file_that_is_not_a_program() {
    let seen = inside(&[|here| assert!(Command::new(here.join("file")).status().is_err())]);
    assert_eq!(seen, Seen { dated: set(["file"]), ..Seen::default() });
}

#[test]
fn a_program_that_it_looks_for_in_several_folders() {
    let mut trial = Trial::new(&[|here| {
        start(Command::new("mine").arg("--list"));
        start(old(Command::new("mine")).arg("--list"));
        fs::remove_file(here.join("many/mine")).unwrap();
        assert!(Command::new("mine").status().is_err());
    }]);
    let folder = trial.folder();
    symlink(env::current_exe().unwrap(), folder.join("many/mine")).unwrap();
    trial.program.env("PATH", env::join_paths([folder.join("empty"), folder.join("many")]).unwrap());
    let seen = trial.run_well().read().unwrap();
    assert!(seen.absent.contains(&folder.join("empty/mine")), "{seen:?}");
    assert!(seen.programs.contains(&folder.join("many/mine")), "{seen:?}");
    assert!(seen.variables.contains("PATH"), "{seen:?}");
}

fn cannot_be_seen(blind: &Blind) {
    assert_eq!(blind.why, "runs /usr/bin/true, which nobody can look into");
    assert!(!blind.is_restless);
}

#[test]
fn a_program_of_the_system_cannot_be_seen() {
    cannot_be_seen(&blind(&[|_| start(&mut Command::new("/usr/bin/true"))]));
}

#[test]
fn a_program_of_the_system_that_it_starts_in_the_old_way_cannot_be_seen() {
    cannot_be_seen(&blind(&[|_| start(&mut old(Command::new("/usr/bin/true")))]));
}

#[test]
fn a_program_of_the_system_that_it_looks_for_cannot_be_seen() {
    cannot_be_seen(&blind(&[|_| start(&mut Command::new("true"))]));
}

#[test]
fn a_program_of_the_system_that_takes_its_place_cannot_be_seen() {
    cannot_be_seen(&blind(&[|_| panic!("{}", Command::new("/usr/bin/true").exec())]));
}

/// How some programs started one of the system, with paths that start in their folder.
fn how_they_started(program: &'static str, steps: &[Step]) -> Vec<(Vec<OsString>, PathBuf)> {
    let mut trial = Trial::new(steps);
    trial.run_well();
    let heard = RefCell::new(Vec::new());
    let knows = |it: &Closed| {
        assert_eq!(it.program, Path::new(program));
        heard.borrow_mut().push((it.args.to_vec(), it.folder.strip_prefix(trial.folder()).unwrap().into()));
        Some(Known::default())
    };
    let seen = read(&trial.log(), &[], &knows).unwrap();
    assert_eq!(seen.known, set([program]));
    heard.into_inner()
}

fn cat() -> Command {
    let mut cat = Command::new("cat");
    cat.stdout(Stdio::null()).stderr(Stdio::null()).arg("/dev/null");
    cat
}

#[test]
fn somebody_who_may_know_a_program_hears_how_it_started() {
    let heard = |folder: &str, more: &[&str]| {
        let args = ["/dev/null"].iter().chain(more).map(OsString::from).collect();
        (args, PathBuf::from(folder))
    };
    let cats = how_they_started(
        "/bin/cat",
        &[|here| {
            assert!(!cat().args(["", "a b", "-u"]).current_dir(here.join("many")).status().unwrap().success());
            env::set_current_dir(here).unwrap();
            start(&mut cat());
            start(cat().current_dir("many"));
            start(&mut cat());
            start(&mut old(cat()));
            let mut elsewhere = old(cat());
            start(elsewhere.current_dir("empty"));
        }],
    );
    let words: &[&str] = &["", "a b", "-u"];
    let all = [("many", words), ("", &[]), ("many", &[]), ("", &[]), ("", &[]), ("empty", &[])];
    assert_eq!(cats, all.map(|(folder, more)| heard(folder, more)));
}

/// Runs a program in C that starts `cat` after telling the system what to do before that. Gives what we know, and the
/// folder where it started. `HERE` is the folder of the programs.
fn start_cat_after(actions: &str) -> (Result<Seen, Blind>, Option<PathBuf>) {
    let source = r#"
        #include <fcntl.h>
        #include <spawn.h>
        #include <sys/wait.h>
        #include <unistd.h>
        extern char **environ;
        int main(void) {
            posix_spawn_file_actions_t more[40], actions, moved;
            char *cat[] = {"/bin/cat", "/dev/null", 0};
            pid_t child;
            int status = 1;
            posix_spawn_file_actions_init(&actions);
            ACTIONS
            if (posix_spawn(&child, cat[0], &actions, 0, cat, environ)) return 2;
            waitpid(child, &status, 0);
            return posix_spawn_file_actions_destroy(&actions) || status != 0;
        }"#;
    let mut trial = Trial::new(&[|here| start(Command::new(here.join("starts")).current_dir(here))]);
    let folder = trial.folder();
    let source = source.replace("ACTIONS", actions).replace("HERE", folder.to_str().unwrap());
    compile(&source, &folder.join("starts"), &["-Wno-deprecated-declarations"]);
    trial.run_well();
    let started_in = RefCell::new(None);
    let knows = |it: &Closed| {
        started_in.replace(Some(it.folder.strip_prefix(&folder).unwrap().to_owned()));
        Some(Known::default())
    };
    let result = read(&trial.log(), &[], &knows).map(|it| trial.relative(it));
    (result, started_in.into_inner())
}

/// Nothing if we do not know.
fn where_cat_starts(actions: &str) -> Option<PathBuf> {
    let (result, started_in) = start_cat_after(actions);
    assert_eq!(result.is_ok(), started_in.is_some(), "{result:?}");
    started_in
}

#[test]
fn a_program_that_starts_where_a_list_of_things_to_do_says() {
    let goes = "posix_spawn_file_actions_addchdir_np(&actions, \"many\");";
    let add_many = |what| format!("for (int i = 0; i < 40; i++) posix_spawn_file_actions_{what};");
    let grows = add_many("adddup2(&actions, 1, 100 + i)");
    // Both are variables with the address of the list.
    let moves = "moved = actions; actions = 0; posix_spawn_file_actions_adddup2(&moved, 1, 50); actions = moved;";
    let another = "posix_spawn_file_actions_destroy(&actions); posix_spawn_file_actions_init(&actions);";
    for (actions, expected) in [
        (String::new(), ""),
        (goes.into(), "many"),
        (format!("{goes} {grows}"), "many"),
        (format!("{goes} {}", add_many("addopen(&actions, 100 + i, \"/dev/null\", O_RDONLY, 0)")), "many"),
        (format!("{goes} {}", add_many("addinherit_np(&actions, 1)")), "many"),
        (format!("{goes} {grows} {}", add_many("addclose(&actions, 100 + i)")), "many"),
        (format!("{grows} {goes} {moves}"), "many"),
        (format!("{goes} {another}"), ""),
    ] {
        assert_eq!(where_cat_starts(&actions), Some(expected.into()), "{actions}");
    }
    assert_eq!(start_cat_after(goes).0.unwrap().present, set(["", "many"]));
}

#[test]
fn a_program_that_starts_we_do_not_know_where() {
    for actions in [
        "posix_spawn_file_actions_addchdir_np(&actions, \"many\"); \
         posix_spawn_file_actions_addchdir_np(&actions, \"../empty\");",
        "posix_spawn_file_actions_addfchdir_np(&actions, open(\"many\", O_RDONLY));",
        // More lists than we remember, and all of them at once.
        "for (int i = 0; i < 40; i++) { \
             posix_spawn_file_actions_init(&more[i]); \
             posix_spawn_file_actions_addchdir_np(&more[i], \"many\"); \
         } \
         actions = more[39];",
    ] {
        assert_eq!(where_cat_starts(actions), None, "{actions}");
    }
}

#[test]
fn a_program_whose_path_starts_in_another_folder_cannot_be_seen() {
    let result = start_cat_after(
        "symlink(\"/bin/cat\", \"many/mine\"); \
         posix_spawn_file_actions_addchdir_np(&actions, \"many\"); \
         cat[0] = \"./mine\";",
    );
    assert_eq!(why(result.0), "starts a program that is in another folder");
}

#[test]
fn a_file_that_is_open_when_a_program_starts() {
    let opens = |rest| format!("posix_spawn_file_actions_addopen(&actions, 9, {rest});");
    let seen = start_cat_after(&opens("\"HERE/file\", O_RDONLY, 0")).0.unwrap();
    assert_eq!(seen.files, set(["file"]));
    // Where this one starts depends on what else is in the list.
    for rest in ["\"file\", O_RDONLY, 0", "\"HERE/file\", O_WRONLY, 0", "\"HERE/new\", O_RDONLY | O_CREAT, 0600"] {
        assert_eq!(why(start_cat_after(&opens(rest)).0), "opens a file for a program that it starts", "{rest}");
    }
}

/// What some programs looked at, for somebody who knows what `cat` does. Paths start in their folder.
fn seen_by_who_knows_cat(steps: &[Step]) -> Seen {
    let mut trial = Trial::new(steps);
    trial.run_well();
    let knows = |it: &Closed| {
        let known = Known { files: it.args.iter().map(PathBuf::from).collect(), variables: vec!["MY_NAME".into()] };
        (it.program == Path::new("/bin/cat")).then_some(known)
    };
    let seen = read(&trial.log(), &[], &knows).unwrap();
    let variables = seen.variables.iter().filter(|it| it.starts_with("MY_")).cloned().collect();
    Seen { variables, ..trial.relative(seen) }
}

#[test]
fn a_program_of_the_system_that_somebody_knows() {
    let seen = seen_by_who_knows_cat(&[|here| {
        fs::write(here.join("mine"), "mine").unwrap();
        start(cat().arg(here.join("file")).arg("../mine").current_dir(here.join("many")));
        start(cat().args(["one", "../link"]).current_dir(here.join("many")));
        assert!(!cat().args(["no", "empty"]).current_dir(here).status().unwrap().success());
    }]);
    let expected = Seen {
        files: set(["file", "many/one", "link"]),
        folders: set(["empty"]),
        absent: set(["no"]),
        present: set(["", "many"]),
        written: set(["mine"]),
        variables: set(["MY_NAME"]),
        ..Seen::default()
    };
    assert_eq!(seen, expected);
}

#[test]
fn a_program_that_somebody_knows_gets_a_variable_from_the_others() {
    let seen = seen_by_who_knows_cat(&[|_| {
        start(cat().env("MY_NAME", "1"));
        start(old(cat()).env("MY_NAME", "1"));
    }]);
    assert_eq!(seen.variables, set([]));
}

#[test]
fn a_file_that_changes_after_a_known_program_has_read_it_is_both() {
    let seen = seen_by_who_knows_cat(&[|here| {
        start(cat().args([here.join("file"), here.join("other")]));
        fs::write(here.join("file"), "new").unwrap();
        fs::remove_file(here.join("other")).unwrap();
    }]);
    let both = set(["file", "other"]);
    assert_eq!((seen.files, seen.written, seen.absent), (both.clone(), both, set([])));
}

#[test]
fn a_known_program_with_another_name_is_not_known() {
    let mut trial = Trial::new(&[|_| start(cat().arg0("dog"))]);
    let result = read(trial.run_well().log().as_path(), &[], &|_| Some(Known::default()));
    assert_eq!(why(result), "runs /bin/cat, which nobody can look into");
}

#[test]
fn what_a_shell_has_to_do_can_be_known_too() {
    let shells = how_they_started(
        "/bin/sh",
        &[|here| {
            env::set_current_dir(here.join("many")).unwrap();
            // SAFETY: they are texts of C, and we close what we have opened.
            unsafe {
                assert_eq!(libc::system(c"true".as_ptr()), 0);
                assert_eq!(libc::pclose(libc::popen(c"exit 0".as_ptr(), c"r".as_ptr())), 0);
            }
        }],
    );
    let expected = ["true", "exit 0"].map(|it| (["-c", it].map(OsString::from).to_vec(), PathBuf::from("many")));
    assert_eq!(shells, expected);
}

#[test]
fn the_shell_that_the_system_starts_by_itself() {
    let run = blind(&[|_| {
        // SAFETY: it is a text of C.
        assert_eq!(unsafe { libc::system(c"true".as_ptr()) }, 0);
    }]);
    assert_eq!(run.why, "runs /bin/sh, which nobody can look into");
}

#[test]
fn the_shell_at_the_other_side_of_a_pipe() {
    let run = blind(&[|_| {
        // SAFETY: they are texts of C, and we close what we have opened.
        unsafe { libc::pclose(libc::popen(c"true".as_ptr(), c"r".as_ptr())) };
    }]);
    assert_eq!(run.why, "runs /bin/sh, which nobody can look into");
}

/// Writes a script that starts with the path of who has to run it.
fn write_script(path: &Path, interpreter: &Path) {
    fs::write(path, format!("#! {}\n", interpreter.display())).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_script_is_a_program_and_so_is_who_runs_it() {
    let mut trial = Trial::new(&[|here| start(&mut Command::new(here.join("script")))]);
    let (script, program) = (trial.folder().join("script"), env::current_exe().unwrap().canonicalize().unwrap());
    write_script(&script, &program);
    assert_eq!(trial.run_well().read().unwrap().programs, [script, program].into());
}

#[test]
fn a_script_can_say_who_runs_it_by_the_name_of_a_link() {
    let mut trial = Trial::new(&[|here| start(&mut Command::new(here.join("script")))]);
    let link = trial.folder().join("who-runs-it");
    symlink(env::current_exe().unwrap(), &link).unwrap();
    write_script(&trial.folder().join("script"), &link);
    let seen = trial.run_well().read().unwrap();
    assert!(seen.files.contains(&link), "{seen:?}");
}

#[test]
fn a_script_for_a_program_of_the_system_cannot_be_seen() {
    let mut trial = Trial::new(&[|here| start(&mut Command::new(here.join("script")))]);
    let script = trial.folder().join("script");
    write_script(&script, Path::new("/bin/sh"));
    let expected = format!("runs {}, which nobody can look into", script.display());
    assert_eq!(why(trial.run_well().read()), expected);
}

/// Compiles a program in C.
fn compile(text: &str, program: &Path, words: &[&str]) {
    let source = program.with_extension("c");
    fs::write(&source, text).unwrap();
    start(Command::new("/usr/bin/cc").args(words).arg("-o").arg(program).arg(source));
}

const DOES_NOTHING: &str = "int main(void) { return 0; }";

#[test]
fn a_program_for_another_processor_runs_and_cannot_be_seen() {
    let mut trial = Trial::new(&[|here| start(&mut Command::new(here.join("old")))]);
    let program = trial.folder().join("old");
    compile(DOES_NOTHING, &program, &["-arch", "x86_64"]);
    let runs_here = Command::new(&program).status().is_ok_and(|it| it.success());
    if runs_here {
        assert_eq!(why(trial.run_well().read()), format!("runs {}, which nobody can look into", program.display()));
    }
}

#[test]
fn a_program_for_two_processors_is_seen() {
    let mut trial = Trial::new(&[|here| start(&mut Command::new(here.join("both")))]);
    let program = trial.folder().join("both");
    compile(DOES_NOTHING, &program, &["-arch", "x86_64", "-arch", "arm64"]);
    assert!(trial.run_well().read().unwrap().programs.contains(&program));
}

/// Runs a program that starts itself again, and that wants a version of it for one processor before any other.
fn with_a_preference(processor: &str, chooses: &str) -> Result<Seen, Blind> {
    let mut trial = Trial::new(&[|here| start(&mut Command::new(here.join("chooses")))]);
    let source = r#"
        #include <mach/machine.h>
        #include <spawn.h>
        #include <sys/wait.h>
        extern char **environ;
        int main(int n, char **words) {
            if (n > 1) return 0;
            char *more[] = {words[0], "again", 0};
            cpu_type_t wanted[] = {FIRST, CPU_TYPE_ANY};
            cpu_subtype_t kinds[] = {CPU_SUBTYPE_ANY, CPU_SUBTYPE_ANY};
            posix_spawnattr_t how;
            pid_t child;
            int status = 1;
            posix_spawnattr_init(&how);
            if (CHOOSES) return 2;
            if (posix_spawn(&child, words[0], 0, &how, more, environ)) return 3;
            waitpid(child, &status, 0);
            return status != 0;
        }"#;
    let source = source.replace("FIRST", processor).replace("CHOOSES", chooses);
    compile(&source, &trial.folder().join("chooses"), &[]);
    trial.run_well().read()
}

const CHOOSES: &str = "posix_spawnattr_setbinpref_np(&how, 2, wanted, 0)";

#[test]
fn a_program_that_starts_another_for_this_processor() {
    with_a_preference("CPU_TYPE_ARM64", CHOOSES).unwrap();
}

#[test]
fn a_program_that_would_rather_have_another_processor() {
    let chooses_a_kind = "posix_spawnattr_setarchpref_np(&how, 2, wanted, kinds, 0)";
    for (processor, chooses) in [("CPU_TYPE_X86_64", CHOOSES), ("CPU_TYPE_ARM64", chooses_a_kind)] {
        assert!(why(with_a_preference(processor, chooses)).ends_with("chooses, which nobody can look into"));
    }
}

#[test]
fn a_program_that_is_protected_runs_and_cannot_be_seen() {
    let mut trial = Trial::new(&[|here| start(&mut Command::new(here.join("closed")))]);
    let program = trial.folder().join("closed");
    compile(DOES_NOTHING, &program, &[]);
    let sign = ["--sign", "-", "--force", "--options", "runtime"];
    assert!(Command::new("/usr/bin/codesign").args(sign).arg(&program).output().unwrap().status.success());
    assert_eq!(why(trial.run_well().read()), format!("runs {}, which nobody can look into", program.display()));
}

#[test]
fn a_program_that_runs_as_the_user_of_its_file_cannot_be_seen() {
    let mut trial = Trial::new(&[|here| start(&mut Command::new(here.join("mine")))]);
    let program = trial.folder().join("mine");
    compile(DOES_NOTHING, &program, &[]);
    fs::set_permissions(&program, fs::Permissions::from_mode(0o4755)).unwrap();
    assert_eq!(why(trial.run_well().read()), format!("runs {}, which nobody can look into", program.display()));
}

#[test]
fn a_program_without_our_library_runs_and_cannot_be_seen() {
    let mut trial = Trial::new(&[
        |here| {
            fs::remove_dir_all(here.join("library")).unwrap();
            start(&mut step(1));
        },
        read_file,
    ]);
    trial.use_library_in(&trial.folder().join("library"));
    assert!(why(trial.run_well().read()).ends_with(", which nobody can look into"));
}

#[test]
fn a_program_that_gets_another_library_runs_and_cannot_be_seen() {
    let blind = blind(&[
        |_| start(step(1).env("DYLD_INSERT_LIBRARIES", "/usr/lib/libSystem.B.dylib")),
        |_| assert_eq!(env::var("DYLD_INSERT_LIBRARIES").unwrap(), "/usr/lib/libSystem.B.dylib"),
    ]);
    assert!(blind.why.ends_with(", which nobody can look into"), "{blind:?}");
}

#[test]
fn a_program_that_starts_in_another_folder() {
    let seen = inside(&[
        |here| start(step(1).current_dir(here.join("many"))),
        |_| {
            fs::read("one").unwrap();
            fs::read("../file").unwrap();
        },
    ]);
    assert_eq!(seen.files, set(["file", "many/one"]));
}

#[test]
fn a_program_that_is_killed_leaves_all_that_it_did() {
    let seen = inside(&[
        |_| assert_eq!(step(1).status().unwrap().signal(), Some(libc::SIGKILL)),
        |here| {
            read_file(here);
            // SAFETY: it only ends this process.
            unsafe { libc::kill(libc::getpid(), libc::SIGKILL) };
            loop {
                thread::park();
            }
        },
    ]);
    assert_eq!(seen, Seen { files: set(["file"]), ..Seen::default() });
}

#[test]
fn a_program_that_crashes_leaves_all_that_it_did() {
    let seen = inside(&[
        |_| assert_eq!(step(1).stderr(Stdio::null()).status().unwrap().signal(), Some(libc::SIGABRT)),
        |here| {
            read_file(here);
            process::abort();
        },
    ]);
    assert_eq!(seen, Seen { files: set(["file"]), ..Seen::default() });
}

#[test]
#[expect(clippy::zombie_processes, reason = "nobody waits for it on purpose")]
fn a_program_that_goes_on_after_the_first_one() {
    let mut trial = Trial::new(&[
        |here| {
            step(1).spawn().unwrap();
            wait_for_child(here);
        },
        wait_for_the_end,
    ]);
    let result = trial.run_well().read();
    // SAFETY: it has not ended yet, so it is still that process.
    unsafe { libc::kill(wait_for_child(&trial.folder()), libc::SIGKILL) };
    assert_eq!(why(result), "leaves something running");
}

#[test]
fn a_signal_for_one_of_its_own_programs() {
    let seen = inside(&[
        |here| {
            let mut child = step(1).spawn().unwrap();
            let pid = wait_for_child(here);
            // SAFETY: it only asks for a number.
            assert!(unsafe { libc::getpgid(pid) } > 0);
            child.kill().unwrap();
            child.wait().unwrap();
        },
        wait_for_the_end,
    ]);
    assert_eq!(seen.written, set(["child"]));
}

#[test]
fn a_signal_for_somebody_else_is_restless() {
    let mut other = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let mut trial = Trial::new(&[|_| {
        let other = env::var("OTHER").unwrap().parse().unwrap();
        // SAFETY: it only asks whether it is there.
        assert_eq!(unsafe { libc::kill(other, 0) }, 0);
    }]);
    trial.program.env("OTHER", other.id().to_string());
    let result = trial.run_well().read();
    other.kill().unwrap();
    other.wait().unwrap();
    let blind = result.unwrap_err();
    assert_eq!(blind.why, "asks about a process that it did not start, or sends it a signal");
    assert!(blind.is_restless);
}

#[test]
fn a_signal_for_the_group_is_restless() {
    let run = blind(&[|_| {
        // SAFETY: it only asks whether somebody is there.
        assert_eq!(unsafe { libc::kill(0, 0) }, 0);
    }]);
    assert_eq!((run.why.as_str(), run.is_restless), ("sends a signal to all those of its group", true));
}

#[test]
fn many_threads_that_start_programs_at_once() {
    let seen = inside(&[
        |here| {
            thread::scope(|scope| {
                for turn in 0..16 {
                    scope.spawn(move || {
                        let mut program = if turn % 2 == 0 { step(1) } else { old(step(1)) };
                        let name = turn.to_string();
                        // This one goes on in the meantime.
                        fs::write(here.join(&name), &name).unwrap();
                        start(program.env("TURN", &name));
                        fs::remove_file(here.join(&name)).unwrap();
                    });
                }
            });
        },
        |here| _ = fs::read(here.join(env::var("TURN").unwrap())).unwrap(),
    ]);
    assert_eq!(seen, Seen { present: set([""]), ..Seen::default() });
}

#[test]
fn a_thread_with_very_little_stack_can_start_a_program() {
    let mut trial = Trial::new(&[
        |_| {
            let size = env::var("STACK").unwrap().parse().unwrap();
            let start = || assert!(step(1).status().unwrap().success());
            thread::Builder::new().stack_size(size).spawn(start).unwrap().join().unwrap();
        },
        |_| {},
    ]);
    trial.program.env("STACK", "16384");
    assert_eq!(why(trial.run_well().read()), "starts a program from a thread that has very little stack");
    trial.program.env("STACK", "65536");
    trial.run_well().read().unwrap();
}

/// The system stops a program for another processor if somebody wants our library in it.
#[test]
fn a_first_program_that_does_not_let_us_in_gets_nothing_from_us() {
    let mut trial = Trial::idle();
    let mine = trial.folder().join("mine");
    fs::copy(trial.program.get_program(), &mine).unwrap();
    let mut gets = |program: &Path| {
        trial.program = Command::new(program);
        trial.enter();
        trial.program.get_envs().count()
    };
    assert_eq!(gets(&mine), 2);
    // Whoever starts this one becomes the user whose file it is.
    fs::set_permissions(&mine, fs::Permissions::from_mode(0o4755)).unwrap();
    assert_eq!([gets(&mine), gets(Path::new("/usr/bin/true"))], [0, 0]);
}

#[test]
fn a_first_program_of_the_system_cannot_be_seen() {
    let mut trial = Trial::idle();
    trial.program = Command::new("/usr/bin/true");
    assert_eq!(why(trial.run_well().read()), "does not let anybody look into it");
}

#[test]
fn a_first_program_that_gets_another_library_cannot_be_seen() {
    let mut trial = Trial::idle();
    let name = "DYLD_INSERT_LIBRARIES";
    trial.program.env(name, "/usr/lib/libSystem.B.dylib");
    assert_eq!(why(trial.run_well().read()), "does not let anybody look into it");
    trial.program.env_remove(name);
    trial.run_well().read().unwrap();
}

#[test]
fn what_is_in_their_own_folders_is_of_no_interest() {
    let mut trial = Trial::new(&[|here| {
        read_file(here);
        fs::read(here.join("many/one")).unwrap();
        fs::read_dir(here.join("many")).unwrap();
        fs::write(here.join("many/new"), "new").unwrap();
        assert!(!here.join("many/no").exists());
    }]);
    let own = [trial.folder().join("many")];
    let seen = read(trial.run_well().log().as_path(), &own, &|_| None).unwrap();
    assert_eq!(trial.relative(seen), Seen { files: set(["file"]), ..Seen::default() });
}

#[test]
fn a_program_that_does_more_than_fits_in_the_log() {
    // The names of variables can be as long as we want.
    let long = |_: &Path| (0..80).for_each(|it| assert!(env::var_os("A".repeat((1 << 20) + it)).is_none()));
    assert_eq!(blind(&[long]), Blind { why: "looks at more things than we can write down".into(), is_restless: false });
}

/// The only file in a folder.
fn only_file(folder: &Path) -> PathBuf {
    let files: Vec<_> = fs::read_dir(folder).unwrap().map(|it| it.unwrap().path()).collect();
    let [file] = &files[..] else { panic!("{files:?}") };
    file.clone()
}

#[test]
fn a_damaged_library_is_written_again() {
    let folder = tempfile::tempdir().unwrap();
    Witness::new(folder.path()).unwrap();
    let library = only_file(folder.path());
    let whole = fs::read(&library).unwrap();
    fs::write(&library, &whole[..1000]).unwrap();
    thread::scope(|scope| (0..8).for_each(|_| _ = scope.spawn(|| Witness::new(folder.path()).unwrap())));
    assert_eq!(fs::read(only_file(folder.path())).unwrap(), whole);
}

#[test]
fn a_folder_with_a_colon_is_of_no_use() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().join("a:b");
    fs::create_dir(&folder).unwrap();
    assert!(Witness::new(&folder).is_none());
}
