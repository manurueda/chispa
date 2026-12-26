//! A program runs the same whether we look or not.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

mod watched;

use std::collections::BTreeSet;
use std::ffi::{CString, c_char, c_int, c_void};
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Barrier;
use std::{env, mem, ptr, thread};

use chispa_witness::{Blind, Seen};
use watched::{Step, Trial, compile, inside, set, step};

/// What a program says, which has to be the same with us and without us.
fn says_the_same(steps: &[Step]) -> String {
    let mut trial = Trial::new(steps);
    let said = trial.run_well().said();
    trial.read().expect("there is nothing here that we cannot see");
    // It finds everything as it was the first time.
    let mut again = Trial::new(steps);
    assert!(again.run_without_us().success(), "{}", again.said());
    assert_eq!(said, again.said());
    said
}

fn c(path: &Path) -> CString {
    CString::new(path.as_os_str().as_bytes()).unwrap()
}

/// Says which variables there are. Their values are private, so it only says a number for all of them.
fn say_variables() {
    let variables: Vec<_> = env::vars_os().filter(|(name, _)| name != "CHISPA_FOLDER").collect();
    let mut values = DefaultHasher::new();
    variables.hash(&mut values);
    println!("{:?} {:x}", variables.iter().map(|(name, _)| name).collect::<Vec<_>>(), values.finish());
}

#[test]
fn it_has_the_same_variables() {
    let said = says_the_same(&[
        |here| {
            say_variables();
            // It is not there, so this program goes on.
            // SAFETY: it is a text of C, and a list that ends with a null address.
            assert_eq!(unsafe { libc::execv(c(&here.join("no")).as_ptr(), [ptr::null()].as_ptr()) }, -1);
            say_variables();
            assert!(step(1).status().unwrap().success());
        },
        |_| say_variables(),
    ]);
    assert_eq!(said.matches("CHISPA_STEP").count(), 3, "{said}");
    assert!(!said.contains("DYLD_INSERT") && !said.contains("WITNESS"), "{said}");
}

#[test]
fn it_has_the_same_open_files() {
    says_the_same(&[
        |here| {
            println!("{}", File::open(here.join("file")).unwrap().as_raw_fd());
            println!("{:?}", fs::read_dir("/dev/fd").unwrap().map(|it| it.unwrap().file_name()).collect::<Vec<_>>());
            assert!(step(1).status().unwrap().success());
        },
        |here| println!("{}", File::open(here.join("file")).unwrap().as_raw_fd()),
    ]);
}

#[test]
fn it_can_close_all_its_files() {
    let seen = inside(&[|here| {
        // SAFETY: nobody here uses any of them.
        (3..1000).for_each(|it| unsafe { _ = libc::close(it) });
        fs::read(here.join("file")).unwrap();
    }]);
    assert_eq!(seen, Seen { files: set(["file"]), ..Seen::default() });
}

/// What a function of C leaves behind.
fn errno() -> &'static mut c_int {
    // SAFETY: it is always the same place for a thread, and each test uses it from one.
    unsafe { &mut *libc::__error() }
}

#[test]
fn an_error_is_the_same_and_nothing_else_leaves_one() {
    const BEFORE: c_int = 77;
    let said = says_the_same(&[|here| {
        let (file, no) = (c(&here.join("file")), c(&here.join("no")));
        // SAFETY: they are texts of C, with room for the answers where there is one.
        unsafe {
            for path in [&file, &no] {
                let mut status = mem::zeroed();
                let say = |what: &str, result: c_int| {
                    println!("{what} {result} {}", *errno());
                    *errno() = BEFORE;
                };
                *errno() = BEFORE;
                say("open", libc::open(path.as_ptr(), libc::O_RDONLY).min(0));
                say("stat", libc::stat(path.as_ptr(), &mut status));
                say("access", libc::access(path.as_ptr(), libc::F_OK));
                say("mkdir", libc::mkdir(path.as_ptr(), 0o700));
                say("getenv", libc::getenv(c"MY_NAME".as_ptr()).is_null().into());
                say("unlink", libc::unlink(path.as_ptr()));
            }
        }
    }]);
    let expected = "open 0 77\nstat 0 77\naccess 0 77\nmkdir -1 17\ngetenv 1 77\nunlink 0 77\n";
    assert!(said.contains(expected), "{said}");
}

/// Before and after some functions, we ask the system for things that may not be there.
#[test]
fn what_we_ask_the_system_leaves_no_error_either() {
    const BEFORE: c_int = 77;
    let said = says_the_same(&[
        |here| {
            let (file, new, no) = (c(&here.join("file")), c(&here.join("new")), c(&here.join("no")));
            let program = env::current_exe().unwrap();
            let name = c(Path::new(program.file_name().unwrap()));
            let texts: Vec<_> = env::args().map(|it| CString::new(it).unwrap()).collect();
            let words: Vec<_> = texts.iter().map(|it| it.as_ptr().cast_mut()).chain([ptr::null_mut()]).collect();
            // SAFETY: nobody else is looking at the variables. The lists end with a null address, and the rest are
            // texts of C and room for the answers.
            unsafe {
                env::set_var("CHISPA_STEP", "1");
                env::set_var("PATH", env::join_paths([here, program.parent().unwrap()]).unwrap());
                let (mut list, mut child, mut status) = (mem::zeroed(), 0, 0);
                assert_eq!(libc::posix_spawn_file_actions_init(&mut list), 0);
                let say = |what: &str, result: c_int| {
                    println!("{what} {result} {}", *errno());
                    *errno() = BEFORE;
                };
                *errno() = BEFORE;
                say("rename", libc::rename(file.as_ptr(), new.as_ptr()));
                say("addopen", libc::posix_spawn_file_actions_addopen(&mut list, 5, no.as_ptr(), libc::O_RDONLY, 0));
                say("execvp", libc::execvp(no.as_ptr(), words.as_ptr().cast()));
                let (nothing, all) = (ptr::null(), *libc::_NSGetEnviron());
                let words = words.as_ptr();
                say("posix_spawn", libc::posix_spawn(&mut child, no.as_ptr(), nothing, ptr::null(), words, all));
                say("posix_spawnp", libc::posix_spawnp(&mut child, name.as_ptr(), nothing, ptr::null(), words, all));
                assert_eq!((libc::waitpid(child, &mut status, 0), status), (child, 0));
            }
        },
        |_| {},
    ]);
    let expected = "rename 0 77\naddopen 0 77\nexecvp -1 2\nposix_spawn 2 77\nposix_spawnp 0 77\n";
    assert!(said.contains(expected), "{said}");
}

#[test]
fn what_it_does_again_is_not_written_again() {
    let mut trial = Trial::new(&[|here| {
        env::set_current_dir(here).unwrap();
        for _ in 0..5000 {
            fs::read("file").unwrap();
            fs::metadata("other").unwrap();
            assert!(env::var_os("NOBODY_HAS_THIS").is_none() && !Path::new("no").exists());
        }
    }]);
    trial.run_well();
    let mut head = [0; 16];
    File::open(trial.log()).unwrap().read_exact(&mut head).unwrap();
    let size = u64::from_ne_bytes(head[8..].try_into().unwrap());
    assert!(size < 10_000, "{size}");
}

#[test]
fn many_threads_at_once() {
    const FILES: usize = 100;
    let seen = inside(&[|here| {
        thread::scope(|scope| {
            for thread in 0..8 {
                scope.spawn(move || {
                    for turn in 0..FILES * 10 {
                        // They all go through the same files, and each one starts in another place.
                        let file = here.join(((turn + thread * 13) % FILES).to_string());
                        assert!(!file.exists());
                    }
                });
            }
        });
    }]);
    assert_eq!(seen.absent, (0..FILES).map(|it| PathBuf::from(it.to_string())).collect::<BTreeSet<_>>());
}

#[test]
fn a_copy_of_a_program_with_many_threads() {
    let seen = inside(&[|here| {
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| (0..1000).for_each(|it| assert!(!here.join(format!("{it}")).exists())));
            }
            for _ in 0..20 {
                // SAFETY: the copy only calls functions that are allowed there.
                match unsafe { libc::fork() } {
                    0 => {
                        // SAFETY: they are texts of C, and this copy ends here.
                        unsafe {
                            libc::close(libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY));
                            libc::_exit(libc::access(c"/dev/no".as_ptr(), libc::F_OK) + 1)
                        }
                    }
                    child => {
                        let mut status = -1;
                        // SAFETY: there is room for the answer.
                        assert_eq!(unsafe { libc::waitpid(child, &mut status, 0) }, child);
                        assert_eq!(status, 0);
                    }
                }
            }
        });
    }]);
    assert_eq!(seen.absent.len(), 1000);
}

#[test]
fn a_function_that_it_looks_for_by_its_name() {
    type Open = unsafe extern "C" fn(*const c_char, c_int, ...) -> c_int;
    let seen = inside(&[|here| {
        // SAFETY: that is what `open` is, and it gets a text of C.
        unsafe {
            let open: Open = mem::transmute(libc::dlsym(libc::RTLD_DEFAULT, c"open".as_ptr()));
            assert!(open(c(&here.join("file")).as_ptr(), libc::O_RDONLY) > 0);
        }
        // SAFETY: the name is a text of C.
        assert!(unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"chispa_nothing".as_ptr()) }.is_null());
    }]);
    assert_eq!(seen, Seen { files: set(["file"]), ..Seen::default() });
}

/// Nobody calls any of these here, because they take several numbers at once.
#[test]
fn several_threads_that_look_for_functions_at_once_get_what_each_one_wants() {
    const KINDS: [&str; 2] = ["d2", "f4"];
    const FUNCTIONS: &str = "acos acosh asin asinh atan atan2 atanh cbrt cos cosh cospi erf erfc exp exp10 exp2 \
        expm1 fmod hypot lgamma log log10 log1p log2 nextafter pow remainder round sin sincos sinh sinpi tan tanh \
        tanpi tgamma";
    Trial::new(&[|_| {
        let names = |kind| FUNCTIONS.split(' ').map(move |it| CString::new(format!("_simd_{it}_{kind}")).unwrap());
        let names: Vec<_> = KINDS.into_iter().flat_map(names).collect();
        let (each, rest) = names.as_chunks::<9>();
        assert!(rest.is_empty(), "the others would wait for these");
        let together = Barrier::new(each.len());
        let look = |name: &CString| {
            together.wait();
            // SAFETY: the name is a text of C.
            unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) as usize }
        };
        let found: BTreeSet<_> = thread::scope(|scope| {
            let threads: Vec<_> = each.iter().map(|its| scope.spawn(move || its.each_ref().map(look))).collect();
            threads.into_iter().flat_map(|it| it.join().unwrap()).collect()
        });
        assert!(!found.contains(&0), "one of them is not there");
        assert_eq!(found.len(), names.len(), "two of them are the same");
    }])
    .run_well();
}

#[test]
fn the_next_function_with_a_name_is_more_than_we_can_follow() {
    let blind = watched::blind(&[|_| {
        // SAFETY: the name is a text of C.
        assert!(!unsafe { libc::dlsym(libc::RTLD_NEXT, c"open".as_ptr()) }.is_null());
    }]);
    assert!(blind.why.starts_with("calls `dlsym for the next library`"), "{blind:?}");
}

/// SQLite has one like this.
static TABLE: [(&str, unsafe extern "C" fn(*const c_char, c_int) -> c_int); 1] = [("access", libc::access)];

#[test]
fn a_function_that_it_calls_through_a_table_of_its_own() {
    let seen = inside(&[|here| {
        // SAFETY: it is a text of C.
        assert_eq!(unsafe { TABLE[0].1(c(&here.join("file")).as_ptr(), libc::F_OK) }, 0);
    }]);
    assert_eq!(seen, Seen { present: set(["file"]), ..Seen::default() });
}

const LIBRARY: &str = r#"
#include <fcntl.h>
#include <unistd.h>
__attribute__((constructor)) static void start(void) { access("at-the-start", F_OK); }
int look(const char *path) { return open(path, O_RDONLY); }
"#;

#[test]
fn a_library_that_it_loads_is_a_file_and_is_seen_too() {
    let mut trial = Trial::new(&[|here| {
        env::set_current_dir(here).unwrap();
        // SAFETY: the library has that function, and gets a text of C.
        unsafe {
            let library = libc::dlopen(c"./library.dylib".as_ptr(), libc::RTLD_NOW);
            let look: extern "C" fn(*const c_char) -> c_int = mem::transmute(libc::dlsym(library, c"look".as_ptr()));
            assert!(look(c"file".as_ptr()) > 0);
            assert!(libc::dlopen(c"./no.dylib".as_ptr(), libc::RTLD_NOW).is_null());
        }
    }]);
    let folder = trial.folder();
    compile(LIBRARY, &folder.join("library.dylib"), &["-dynamiclib"]);
    let seen = trial.run_well().read().unwrap();
    for file in ["library.dylib", "file"] {
        assert!(seen.files.contains(&folder.join(file)), "{file}: {seen:?}");
    }
    for file in ["at-the-start", "no.dylib"] {
        assert!(seen.absent.contains(&folder.join(file)), "{file}: {seen:?}");
    }
}

/// What a program looks at that has a library in the folder `real`, to which `current` is a link.
/// The library has the name that somebody gives it, and the program looks for it where those words say.
fn seen_with_a_library(name: &str, words: &[&str]) -> Seen {
    let mut trial = Trial::new(&[|here| assert!(Command::new(here.join("program")).status().unwrap().success())]);
    let folder = trial.folder();
    fs::create_dir(folder.join("real")).unwrap();
    symlink("real", folder.join("current")).unwrap();
    let library = folder.join("real/library.dylib");
    let name = name.replace("HERE", folder.to_str().unwrap());
    compile(LIBRARY, &library, &["-dynamiclib", "-install_name", &name]);
    let main = "int look(const char *); int main(void) { return look(\"/dev/null\") < 0; }";
    compile(main, &folder.join("program"), &[&[library.to_str().unwrap()], words].concat());
    let seen = trial.run_well().read().unwrap();
    trial.relative(seen)
}

#[test]
fn a_library_that_starts_with_the_program_is_a_file_and_so_is_the_link_to_it() {
    let seen = seen_with_a_library("HERE/current/library.dylib", &[]);
    assert_eq!(seen.files, set(["real/library.dylib", "current/library.dylib"]));
}

/// Some tests start hundreds of programs, and each of them would pay for it.
#[test]
fn nobody_looks_for_what_a_program_takes_from_another_library() {
    const MANY: usize = 300;
    let mut trial = Trial::idle();
    let (library, program) = (trial.folder().join("library.dylib"), trial.folder().join("program"));
    let each = |text: fn(usize) -> String| (0..MANY).map(text).collect::<String>();
    compile(&each(|it| format!("int f{it}(void) {{ return 0; }}\n")), &library, &["-dynamiclib"]);
    let declared = each(|it| format!("int f{it}(void);\n"));
    let main = format!("{declared}int main(void) {{ return 0{}; }}", each(|it| format!(" + f{it}()")));
    compile(&main, &program, &[library.to_str().unwrap()]);
    trial.program = Command::new(program);
    // The system says what it is asked for.
    trial.program.env("DYLD_PRINT_APIS", "1");
    let said = trial.run_well().said();
    assert!((1..MANY).contains(&said.matches("dlsym(").count()), "{said}");
}

#[test]
fn a_library_that_can_be_in_several_folders() {
    let folders = ["before", "current", "after"].map(|it| format!("-Wl,-rpath,@loader_path/{it}"));
    let seen = seen_with_a_library("@rpath/library.dylib", &folders.each_ref().map(String::as_str));
    assert_eq!(seen.files, set(["real/library.dylib", "current/library.dylib"]));
    assert!(seen.absent.contains(Path::new("before/library.dylib")), "{seen:?}");
    assert!(!seen.absent.contains(Path::new("after/library.dylib")), "{seen:?}");
}

/// What a program looks at that loads a library, and that one loads another one that is next to it and has this name.
/// `current` is a link to where both are.
fn seen_with_two_libraries(name: &str) -> Seen {
    let mut trial = Trial::new(&[|here| {
        // SAFETY: the library has that function, which takes nothing.
        unsafe {
            let library = libc::dlopen(c(&here.join("many/first.dylib")).as_ptr(), libc::RTLD_NOW);
            let load: extern "C" fn() -> *const c_void = mem::transmute(libc::dlsym(library, c"load".as_ptr()));
            assert!(!load().is_null());
        }
    }]);
    let folder = trial.folder().join("many");
    symlink("many", trial.folder().join("current")).unwrap();
    let first = format!("#include <dlfcn.h>\nvoid *load(void) {{ return dlopen(\"{name}\", RTLD_NOW); }}");
    let folders = ["-dynamiclib", "-Wl,-rpath,@loader_path/no", "-Wl,-rpath,@loader_path/../current"];
    compile(&first, &folder.join("first.dylib"), &folders);
    compile("int two = 2;", &folder.join("second.dylib"), &["-dynamiclib"]);
    let seen = trial.run_well().read().unwrap();
    trial.relative(seen)
}

#[test]
fn a_library_that_loads_another_one_from_its_own_folder() {
    let files = set(["many/first.dylib", "many/second.dylib"]);
    assert_eq!(seen_with_two_libraries("@loader_path/second.dylib").files, files);
    let seen = seen_with_two_libraries("@rpath/second.dylib");
    let files = set(["many/first.dylib", "many/second.dylib", "current/second.dylib"]);
    assert_eq!((seen.files, seen.absent), (files, set(["many/no/second.dylib"])));
}

#[test]
fn a_library_that_needs_another_one_from_where_the_program_says_or_is() {
    for name in ["@rpath/second.dylib", "@executable_path/current/second.dylib"] {
        let mut trial = Trial::new(&[|here| assert!(Command::new(here.join("program")).status().unwrap().success())]);
        let folder = trial.folder();
        symlink("many", folder.join("current")).unwrap();
        let [first, second] = ["first.dylib", "second.dylib"].map(|it| folder.join("many").join(it));
        let [one, two] = [&first, &second].map(|it| it.to_str().unwrap());
        compile("int two(void) { return 0; }", &second, &["-dynamiclib", "-install_name", name]);
        let words = ["-dynamiclib", "-install_name", "@loader_path/many/first.dylib", two];
        compile("int two(void); int one(void) { return two(); }", &first, &words);
        let words = [one, "-Wl,-rpath,@loader_path/no", "-Wl,-rpath,@loader_path/current"];
        compile("int one(void); int main(void) { return one(); }", &folder.join("program"), &words);
        let seen = trial.run_well().read().unwrap();
        let seen = trial.relative(seen);
        assert_eq!(seen.files, set(["many/first.dylib", "many/second.dylib", "current/second.dylib"]), "{name}");
        assert_eq!(seen.absent.contains(Path::new("no/second.dylib")), name.starts_with("@rpath"), "{seen:?}");
    }
}

#[test]
fn a_library_of_which_it_only_knows_the_name() {
    let mut trial = Trial::new(&[|here| {
        env::set_current_dir(here).unwrap();
        // SAFETY: they are texts of C, and the library does nothing that matters when it starts.
        unsafe {
            assert!(!libc::dlopen(c"library.dylib".as_ptr(), libc::RTLD_NOW).is_null());
            assert!(libc::dlopen(c"no.dylib".as_ptr(), libc::RTLD_NOW).is_null());
            // The system has this one, unless there is another before it.
            assert!(!libc::dlopen(c"libz.dylib".as_ptr(), libc::RTLD_NOW).is_null());
        }
    }]);
    compile(LIBRARY, &trial.folder().join("library.dylib"), &["-dynamiclib"]);
    let seen = trial.run_well().read().unwrap();
    for file in ["no.dylib", "libz.dylib"].map(|it| Path::new("/usr/local/lib").join(it)) {
        assert!(seen.absent.contains(&file), "{file:?}: {seen:?}");
    }
    let seen = trial.relative(seen);
    assert_eq!(seen.files, set(["library.dylib"]));
    assert_eq!(seen.absent, set(["at-the-start", "no.dylib", "libz.dylib"]));
}

#[test]
fn a_library_in_the_folder_of_the_program() {
    let seen = seen_with_a_library("@executable_path/current/library.dylib", &[]);
    assert_eq!(seen.files, set(["real/library.dylib", "current/library.dylib"]));
}

/// Runs a program in C and says what it looked at, if we could see it.
fn in_c(source: &str, words: &[&str]) -> Result<Seen, Blind> {
    let mut trial = Trial::new(&[|here| {
        let status = Command::new(here.join("program")).current_dir(here).status().unwrap();
        assert!(status.success(), "{status}");
    }]);
    compile(source, &trial.folder().join("program"), words);
    trial.run_well().read()
}

fn seen_in_c(source: &str, words: &[&str]) -> Seen {
    in_c(source, words).unwrap()
}

/// Whether a program in C, and nobody else, could look at all the variables.
fn copies_all_the_variables(source: &str, words: &[&str]) -> bool {
    let seen = seen_in_c(source, words);
    assert!(seen.all_variables.is_subset(&seen.programs), "{seen:?}");
    !seen.all_variables.is_empty()
}

#[test]
fn what_the_system_leaves_after_the_arguments_is_all_there() {
    let source = r#"
        #include <string.h>
        int main(int n, char **words, char **variables, char **others) {
            char **after = words + n + 1;
            if (after != variables) return 1;
            for (; *after; after++) if (strstr(*after, "WITNESS") || strstr(*after, "INSERT")) return 2;
            const char *here = "executable_path=";
            if (strncmp(after[1], here, strlen(here)) || strncmp(others[0], here, strlen(here))) return 3;
            return others <= after || others - after > 3 || !others[1];
        }"#;
    assert!(copies_all_the_variables(source, &["-O1"]));
}

#[test]
fn a_program_in_c_can_go_through_all_the_variables_without_asking() {
    let its_arguments = "char *getenv(const char *); int main(int n, char **words, char **variables)";
    let somebody = "__attribute__((noinline)) static int first(int n, char **words, char **all) { return !all[0]; }";
    for source in [
        format!("{its_arguments} {{ return !variables[0]; }}"),
        // The function that looks at the stack leaves everything as it was.
        format!("{its_arguments} {{ volatile char big[100000]; big[9] = 0; return !variables[big[9]]; }}"),
        format!("{its_arguments} {{ if (n > 5) return 1; return getenv(\"NO\") || !variables[0]; }}"),
        format!("{somebody} {its_arguments} {{ return first(n, words, variables); }}"),
        "extern char **environ; int main(void) { return !environ[0]; }".into(),
    ] {
        for level in ["-O0", "-O2"] {
            assert!(copies_all_the_variables(&source, &[level, "-Wno-all"]), "{level}: {source}");
        }
    }
}

#[test]
fn a_program_in_c_that_does_not_look_at_the_variables() {
    let somebody = "__attribute__((noinline)) static int first(char **words) { return !words[0]; }";
    for source in [
        "int main(void) { return 0; }".into(),
        "#include <stdlib.h>\nint main(int n, char **words) { return n > 5 ? 9 : getenv(\"NO\") != 0; }".into(),
        "#include <stdio.h>\nint main(void) { volatile char big[100000]; big[9] = 0; return puts(\"a\") < 0; }".into(),
        format!(
            "#include <stdio.h>\n{somebody} int main(int n, char **words) {{ return first(words) || puts(\"a\") < 0; }}"
        ),
    ] {
        for level in ["-O0", "-O2"] {
            assert!(!copies_all_the_variables(&source, &[level]), "{level}: {source}");
        }
    }
}

#[test]
fn a_program_written_in_go_copies_all_the_variables() {
    let table = "__attribute__((used, section(\"__TEXT,__gopclntab\"))) static const char table[] = \"names\";";
    assert!(copies_all_the_variables(&format!("{table} int main(void) {{ return 0; }}"), &[]));
}

/// A function that asks the kernel which process this is, with that instruction.
fn asks_the_kernel(instruction: &str) -> String {
    format!(
        r#"
        int ask(void) {{
            int process = 2;
            #ifdef __aarch64__
            register long what __asm__("x16") = 20, answer __asm__("x0");
            __asm__ volatile("{instruction}" : "=r"(answer) : "r"(what) : "x1", "cc");
            process = answer;
            #endif
            return process <= 1;
        }}
        "#
    )
}

#[test]
fn nobody_sees_what_a_program_asks_the_kernel_by_itself() {
    let for_two_processors = ["-arch", "arm64", "-arch", "x86_64"];
    // The system does not look at the number.
    for (instruction, words) in [("svc #0x80", &[][..]), ("svc #0x1234", &[]), ("svc #0x80", &for_two_processors)] {
        let source = asks_the_kernel(instruction) + "int main(void) { return ask(); }";
        let blind = in_c(&source, words).unwrap_err();
        assert!(blind.why.ends_with("/folder/program, which calls the kernel by itself"), "{instruction}: {blind:?}");
    }
    // We read the code in pieces, and this is not in the first one.
    let far_away = r#"__asm__(".text\n.fill 100000, 4, 0xd503201f");"#;
    let source = format!("{far_away}{} int main(void) {{ return ask(); }}", asks_the_kernel("svc #0x80"));
    assert!(in_c(&source, &[]).unwrap_err().why.ends_with("calls the kernel by itself"));
    let number =
        "const unsigned number = 0xd4001001; int main(void) { return *(volatile const unsigned *)&number == 0; }";
    assert!(in_c(number, &[]).is_ok(), "it is a number, and nobody runs it");
}

#[test]
fn nobody_sees_what_a_library_asks_the_kernel_by_itself() {
    let mut trial = Trial::new(&[|here| {
        // SAFETY: the name is a text of C, and nothing in the library runs.
        assert!(!unsafe { libc::dlopen(c(&here.join("library.dylib")).as_ptr(), libc::RTLD_NOW) }.is_null());
    }]);
    compile(&asks_the_kernel("svc #0x80"), &trial.folder().join("library.dylib"), &["-dynamiclib"]);
    let blind = trial.run_well().read().unwrap_err();
    assert!(blind.why.ends_with("/folder/library.dylib, which calls the kernel by itself"), "{blind:?}");
}

#[test]
fn what_cargo_asks_the_system_before_it_builds_anything() {
    let source = r#"
        #include <CoreFoundation/CoreFoundation.h>
        #include <curl/curl.h>
        #include <sys/stat.h>
        static int is_not_for_copies(const char *path) {
            CFURLRef url = CFURLCreateFromFileSystemRepresentation(0, (const UInt8 *)path, strlen(path), 1);
            return CFURLSetResourcePropertyForKey(url, kCFURLIsExcludedFromBackupKey, kCFBooleanTrue, 0);
        }
        int main(void) {
            if (curl_global_init(CURL_GLOBAL_ALL) || !curl_version_info(CURLVERSION_NOW)) return 1;
            return mkdir("mine", 0755) || !is_not_for_copies("mine") || !is_not_for_copies("many");
        }"#;
    let seen = seen_in_c(source, &["-framework", "CoreFoundation", "-lcurl"]);
    assert!(seen.files.contains(Path::new("/private/etc/ssl/openssl.cnf")), "{seen:?}");
    assert!(seen.variables.contains("CURL_SSL_BACKEND") && seen.place, "{seen:?}");
    let written: Vec<_> = seen.written.iter().map(|it| it.file_name().unwrap()).collect();
    assert_eq!(written, ["many", "mine"]);
}

#[test]
fn a_function_that_we_do_not_know_gets_all_that_it_needs() {
    // It takes numbers of several kinds, and writes what it says where whoever calls wants.
    let source = r#"
        #include <CoreFoundation/CoreFoundation.h>
        int main(void) {
            CFGregorianUnits first = CFAbsoluteTimeGetDifferenceAsGregorianUnits(90061.5, 0, 0, kCFGregorianAllUnits);
            return first.days != 1 || first.hours != 1 || first.minutes != 1 || first.seconds != 1.5;
        }"#;
    let mut trial = Trial::idle();
    let program = trial.folder().join("program");
    compile(source, &program, &["-framework", "CoreFoundation", "-Wno-deprecated-declarations"]);
    trial.program = Command::new(program);
    let blind = trial.run_well().read().unwrap_err();
    assert!(blind.why.starts_with("calls `CFAbsoluteTimeGetDifferenceAsGregorianUnits`"), "{blind:?}");
}

#[test]
fn a_function_that_is_only_in_a_table_of_its_own() {
    // The linker makes no way in for it, because nobody calls it by its name.
    let source = r#"
        #include <unistd.h>
        int (*volatile table[])(const char *, int) = {access};
        int main(void) { return table[0]("file", F_OK); }"#;
    let seen = seen_in_c(source, &[]);
    assert!(seen.present.iter().any(|it| it.ends_with("folder/file")), "{seen:?}");
}

#[test]
fn an_old_copy_of_itself_is_seen_too() {
    let source = r#"
        #include <sys/wait.h>
        #include <unistd.h>
        int main(void) {
            int child = vfork(), status = 0;
            if (child == 0) { access("file", F_OK); _exit(3); }
            waitpid(child, &status, 0);
            return WEXITSTATUS(status) != 3;
        }"#;
    let seen = seen_in_c(source, &["-Wno-deprecated-declarations"]);
    assert!(seen.present.iter().any(|it| it.ends_with("folder/file")), "{seen:?}");
}

#[test]
fn a_program_that_does_not_do_well_ends_in_the_same_way() {
    let mut trial = Trial::new(&[|here| {
        let is_there = here.join("file").exists();
        assert!(!is_there, "on purpose");
    }]);
    assert_eq!(trial.run().code(), Some(101));
    assert!(trial.said().contains("on purpose"));
    assert!(trial.read().unwrap().dated.contains(&trial.folder().join("file")));
}

#[test]
fn the_third_argument_of_open_goes_through() {
    let said = says_the_same(&[|here| {
        let file = here.join("new");
        // SAFETY: it is a text of C.
        assert!(unsafe { libc::open(c(&file).as_ptr(), libc::O_CREAT | libc::O_WRONLY, 0o640) } > 0);
        println!("{:o}", fs::metadata(file).unwrap().mode());
    }]);
    assert!(said.contains("100640"), "{said}");
}
