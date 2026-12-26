//! With real programs, made by the linker of this machine.
#![cfg(target_os = "macos")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_vandal::read_damaged;
use tempfile::TempDir;

use super::*;
use crate::program::lacks_debug_info;

/// A directory with `one/app`, a program made of `one/app.main.rcgu.o` and of `one/libdep.a(dep.o)`.
fn linked(options: &[&str]) -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let one = root.join("one");
    fs::create_dir(&one).unwrap();
    // Several pages of code, which have to stay as they are.
    let filler: String = (0..3000).map(|n| format!("int f{n}(int x) {{ return x * {n} + 1; }}\n")).collect();
    fs::write(one.join("dep.c"), filler).unwrap();
    fs::write(one.join("main.c"), "int f7(int);\nint main(void) { return f7(1) - 1; }\n").unwrap();
    let run = |program: &str, args: &[&str]| {
        let status = Command::new(program).args(args).current_dir(&one).status().unwrap();
        assert!(status.success(), "{program} {args:?}");
    };
    run("cc", &["-g", "-c", "dep.c", "-o", "dep.o"]);
    run("cc", &["-g", "-c", "main.c", "-o", "app.main.rcgu.o"]);
    run("ar", &["rc", "libdep.a", "dep.o"]);
    let (object, library) = (one.join("app.main.rcgu.o"), one.join("libdep.a"));
    let paths = [object.to_str().unwrap(), library.to_str().unwrap()];
    run("cc", &[&["-g", "-o", "app"], &paths[..], options].concat());
    (dir, one.join("app"))
}

fn open(path: &Path) -> File {
    File::options().read(true).write(true).open(path).unwrap()
}

fn objects(path: &Path) -> Vec<String> {
    let mut names = Program::read(&open(path)).unwrap().unwrap().objects().unwrap();
    names.sort_unstable();
    names
}

fn is_sound(path: &Path) -> bool {
    let verified = Command::new("/usr/bin/codesign").args(["--verify", "--strict"]).arg(path).output().unwrap();
    verified.status.success() && Command::new(path).status().unwrap().code() == Some(7)
}

#[test]
fn a_program_can_have_its_objects_somewhere_else() {
    for options in [&["-Wl,-adhoc_codesign"][..], &["-Wl,-adhoc_codesign", "-O2"]] {
        let (_dir, app) = linked(options);
        let one = app.parent().unwrap().display().to_string();
        assert_eq!(objects(&app), [format!("{one}/app.main.rcgu.o"), format!("{one}/libdep.a(dep.o)")]);
        assert!(is_sound(&app));

        // A longer name, a shorter one, and then both at once.
        let elsewhere = "/a/much/longer/directory/than/any/that/a/temporary/one/could/have/in/this/test/run";
        for [from, to] in [[one.as_str(), elsewhere], [elsewhere, "/b"], ["/b", "/c"]] {
            // Programs that ran are remembered by the system, so each change is made on a new copy, as we do.
            let copy = app.with_extension("copy");
            fs::copy(&app, &copy).unwrap();
            let file = open(&copy);
            let program = Program::read(&file).unwrap().unwrap();
            assert!(program.rename(|name| Some(format!("{to}{}", name.strip_prefix(from)?)), |_| None).unwrap());
            fs::rename(&copy, &app).unwrap();
            assert_eq!(objects(&app), [format!("{to}/app.main.rcgu.o"), format!("{to}/libdep.a(dep.o)")]);
            assert!(is_sound(&app), "{from} to {to}");
        }
    }
}

/// Whoever is linked with it takes from it the path where it will look for it.
#[test]
fn a_library_can_say_that_it_is_somewhere_else() {
    let (dir, app) = linked(&[]);
    let (root, one) = (dir.path().canonicalize().unwrap(), app.parent().unwrap());
    let cc = |args: &[&str]| assert!(Command::new("cc").args(args).current_dir(one).status().unwrap().success());
    // Makes one, and then says that it is called something else.
    let named = |place: &Path, name: &str| {
        let made = one.join("libmade.dylib");
        let options = ["-g", "-dynamiclib", "-Wl,-adhoc_codesign", "-Wl,-headerpad,0x400"];
        cc(&[&options[..], &["dep.o", "-o", made.to_str().unwrap()]].concat());
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        fs::rename(made, place).unwrap();
        let object = |it: &str| Some(it.replace("dep.o", "a longer name.o"));
        let is_done = Program::read(&open(place)).unwrap().unwrap().rename(object, |_| Some(name.into())).unwrap();
        (is_done, own_name(place).unwrap().unwrap())
    };
    // The first one is shorter than where it was made.
    for folder in ["b", "one/a/folder/with/a/rather/long/name", &"many/".repeat(40)] {
        let place = root.join(folder).join("libf.dylib");
        assert_eq!(named(&place, place.to_str().unwrap()), (true, place.display().to_string()));
        assert!(objects(&place)[0].ends_with("a longer name.o"));
        let verified = Command::new("/usr/bin/codesign").args(["--verify", "--strict"]).arg(&place).status().unwrap();
        assert!(verified.success(), "{folder}");
        cc(&["app.main.rcgu.o", place.to_str().unwrap(), "-o", "user"]);
        let code = || Command::new(one.join("user")).output().unwrap().status.code();
        assert_eq!(code(), Some(7), "{folder}");
        fs::remove_file(&place).unwrap();
        assert_eq!(code(), None, "it looks for it only there: {folder}");
    }

    // The linker leaves less than a page more than it has to.
    let place = one.join("libg.dylib");
    let (is_done, name) = named(&place, &"/a".repeat(PAGE_SIZE as usize));
    assert!(!is_done && name.ends_with("libmade.dylib"), "{name}");
    assert_eq!(objects(&place), [one.join("dep.o").display().to_string()], "it is as it was");
}

#[test]
fn the_compiler_can_only_use_a_library_with_metadata() {
    let (_dir, app) = linked(&[]);
    let one = app.parent().unwrap();
    let made = Command::new("cc").args(["-dynamiclib", "dep.o", "-o", "libf.dylib"]).current_dir(one).status().unwrap();
    assert!(made.success() && !has_metadata(&one.join("libf.dylib")).unwrap());
    let libraries = Command::new("rustc").args(["--print", "target-libdir"]).output().unwrap().stdout;
    let libraries = fs::read_dir(String::from_utf8(libraries).unwrap().trim()).unwrap().map(|it| it.unwrap().path());
    // There are others for the sanitizers, which no crate uses, and they are for several processors at once.
    let is_standard = |it: &PathBuf| it.file_name().is_some_and(|it| it.to_string_lossy().starts_with("libstd-"));
    let standard = libraries.filter(|it| is_standard(it) && it.extension().is_some_and(|it| it == "dylib"));
    let standard: Vec<_> = standard.collect();
    assert!(!standard.is_empty() && standard.iter().all(|it| has_metadata(it).unwrap()), "{standard:?}");
    assert!(has_metadata(&one.join("dep.c")).is_err(), "nobody knows");
}

#[test]
fn only_a_program_that_we_understand_lacks_debug_information() {
    let [(_with, app), (_without, stripped)] = [&[][..], &["-Wl,-S"]].map(linked);
    assert!(!lacks_debug_info(&app) && lacks_debug_info(&stripped));
    for other in ["main.c", "libdep.a", "nothing"] {
        assert!(!lacks_debug_info(&stripped.with_file_name(other)), "{other}");
    }
}

#[test]
fn a_program_with_other_names_is_not_touched() {
    let (_dir, app) = linked(&["-Wl,-adhoc_codesign"]);
    let before = fs::read(&app).unwrap();
    assert!(Program::read(&open(&app)).unwrap().unwrap().rename(|_| None, |_| None).unwrap());
    assert_eq!(fs::read(&app).unwrap(), before);
}

#[test]
fn what_somebody_signed_is_not_ours_to_change() {
    let (_dir, app) = linked(&["-Wl,-adhoc_codesign"]);
    let signed = Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&app).output().unwrap();
    assert!(signed.status.success());
    let before = fs::read(&app).unwrap();
    assert!(!Program::read(&open(&app)).unwrap().unwrap().rename(|it| Some(format!("/x{it}")), |_| None).unwrap());
    assert_eq!(fs::read(&app).unwrap(), before);
}

#[test]
fn a_program_without_signature_can_move_too() {
    let (_dir, app) = linked(&["-Wl,-no_adhoc_codesign"]);
    assert!(Program::read(&open(&app)).unwrap().unwrap().rename(|it| Some(format!("/x{it}")), |_| None).unwrap());
    assert!(objects(&app).iter().all(|it| it.starts_with("/x/")));
}

#[test]
fn the_paths_of_the_linker_are_told_apart_from_those_of_the_program() {
    let (dir, app) = linked(&["-Wl,-adhoc_codesign"]);
    let here = dir.path().canonicalize().unwrap().display().to_string();
    let is_in_parts = |path: &Path| {
        let (file, bytes) = (open(path), fs::read(path).unwrap());
        let parts = parts(&file).unwrap();
        assert!(bytes.windows(here.len()).any(|it| it == here.as_bytes()), "it is somewhere");
        parts
            .iter()
            .any(|it| bytes[it.start as usize..it.end as usize].windows(here.len()).any(|it| it == here.as_bytes()))
    };
    assert!(!is_in_parts(&app), "the names of the objects do not count");

    let one = app.parent().unwrap();
    let cc = |args: &[&str]| assert!(Command::new("cc").args(args).current_dir(one).status().unwrap().success());
    let library = one.join("libmac.dylib").display().to_string();
    cc(&["-g", "-dynamiclib", "dep.o", "-o", &library]);
    assert!(!is_in_parts(Path::new(&library)), "nor where a library was linked");
    assert_eq!(own_name(Path::new(&library)).unwrap(), Some(library.clone()));
    assert_eq!(own_name(&app).unwrap(), None, "nobody loads a program by its name");
    assert_eq!(own_name(&app.with_file_name("dep.c")).unwrap(), None);

    cc(&["app.main.rcgu.o", "-o", "user", &library]);
    assert!(is_in_parts(&one.join("user")), "but a program that loads it from there needs it there");
    fs::write(one.join("own.c"), "const char *here = __FILE__;\nint main(void) { return here[0] == 0; }\n").unwrap();
    cc(&[&one.join("own.c").display().to_string(), "-o", "own"]);
    assert!(is_in_parts(&one.join("own")), "and its own data are its own");
}

fn what_runs(path: &Path) -> Vec<u8> {
    super::small::what_runs(&open(path))
}

#[test]
fn what_runs_is_the_same_if_only_debuggers_see_a_difference() {
    let options = ["-Wl,-adhoc_codesign", "-Wl,-dead_strip"];
    let (_dir, app) = linked(&options);
    let one = app.parent().unwrap();
    let cc = |args: &[&str]| assert!(Command::new("cc").args(args).current_dir(one).status().unwrap().success());
    let link = |object: &str| {
        cc(&[&["-g", "-o", "app", object, "libdep.a"], &options[..]].concat());
        (fs::read(&app).unwrap(), what_runs(&app))
    };
    let (whole, runs) = link("app.main.rcgu.o");
    assert!(whole.len() > runs.len() && runs.len() > whole.len() / 2);
    fs::rename(one.join("app.main.rcgu.o"), one.join("app.main.with.a.longer.name.rcgu.o")).unwrap();
    // Nobody calls this one, so it is not in the program.
    fs::write(one.join("main.c"), "int f7(int);\nint main(void) { return f7(1) - 1; }\nint f(void) { return 5; }\n")
        .unwrap();
    cc(&["-g", "-c", "main.c", "-o", "another.o"]);
    for object in ["app.main.with.a.longer.name.rcgu.o", "another.o"] {
        let (again, runs_again) = link(object);
        assert!(again != whole && runs_again == runs, "{object}");
    }

    for changed in [
        "int f7(int);\nint main(void) { return f7(2) - 1; }\n",
        "int f8(int);\nint main(void) { return f8(1) - 1; }\n",
        "int f7(int);\nint other = 3;\nint main(void) { return f7(1) - 1 + 0 * other++; }\n",
        "#include <stdio.h>\nint f7(int);\nint main(void) { puts(\"one\"); return f7(1) - 1; }\n",
        "#include <stdio.h>\nint f7(int);\nint main(void) { puts(\"two\"); return f7(1) - 1; }\n",
        "#include <stdio.h>\nint f7(int);\nint main(void) { perror(\"two\"); return f7(1) - 1; }\n",
    ] {
        let before = what_runs(&app);
        fs::write(one.join("main.c"), changed).unwrap();
        cc(&["-g", "-c", "main.c", "-o", "app.main.rcgu.o"]);
        assert!(link("app.main.rcgu.o").1 != before, "{changed}");
    }
}

#[test]
fn all_of_what_is_not_a_program_counts() {
    let dir = tempfile::tempdir().unwrap();
    for text in ["", "#!/bin/sh\nexit 0\n"] {
        let path = dir.path().join("script");
        fs::write(&path, text).unwrap();
        assert_eq!(what_runs(&path), text.as_bytes());
    }
}

#[test]
fn anything_else_is_not_a_program() {
    let dir = tempfile::tempdir().unwrap();
    let magic = MAGIC_64.to_le_bytes();
    let endless = [&magic[..], &[0xff; 60]].concat();
    for bytes in [&b""[..], b"#!/bin/sh\n", b"\x7fELF", &magic, &endless, b"!<arch>\n0123456789012345678901234567890"] {
        let path = dir.path().join("file");
        fs::write(&path, bytes).unwrap();
        assert!(Program::read(&open(&path)).unwrap().is_none(), "{bytes:?}");
    }
    let (_dir, app) = linked(&["-Wl,-adhoc_codesign"]);
    let whole = fs::read(&app).unwrap();
    fs::write(&app, &whole[..whole.len() / 2]).unwrap();
    assert!(Program::read(&open(&app)).unwrap().is_none(), "half a program");
}

#[test]
fn what_a_program_takes_from_the_system_has_its_names() {
    let dir = tempfile::tempdir().unwrap();
    let main = "#include <stdlib.h>\n#include <unistd.h>\nint mine(void);\nint unknown(void);\n\
        static int own(void) { return 2; }\nint (*volatile const table[])(const char *) = {system};\n\
        int main(void) { return getpid() + mine() + unknown() + own() + table[0](\"true\"); }\n";
    fs::write(dir.path().join("main.c"), main).unwrap();
    fs::write(dir.path().join("mine.c"), "int mine(void) { return 1; }\n").unwrap();
    // For the older one, the list is written in another way.
    for system in ["11.0", "13.0"] {
        for words in [
            "-dynamiclib mine.c -o libmine.dylib -install_name @rpath/libmine.dylib",
            "main.c libmine.dylib -o app -Wl,-undefined,dynamic_lookup",
        ] {
            let mut cc = Command::new("cc");
            cc.args(words.split(' ')).arg(format!("-mmacosx-version-min={system}")).current_dir(&dir);
            assert!(cc.status().unwrap().success(), "{words}");
        }
        let imports = |name: &str| {
            let file = open(&dir.path().join(name));
            let program = Program::read(&file).unwrap().unwrap();
            // Some take the names of the symbols away, or a part of them, and the system does not need them.
            let strings = program.layout.strings.clone();
            file.write_all_at(&vec![0; strings.len()], strings.start as u64).unwrap();
            program.imports().unwrap()
        };
        // Nobody knows where the last one comes from. The linker can add something of its own.
        let app = imports("app").into_iter().filter(|it| it.starts_with('_')).collect::<Vec<_>>();
        assert_eq!(app, ["_getpid", "_system", "_unknown"], "{system}");
        assert!(imports("libmine.dylib").is_empty(), "{system}");
    }
}

#[test]
fn what_a_program_takes_is_an_error_if_we_cannot_read_it() {
    // Where the command with the list says that it starts, and changes to the list and to the command itself.
    type Changes = &'static [(usize, u32)];
    let kinds: [(&str, u32, usize, Changes); 2] =
        [("11.0", 0x8000_0022, 16, &[(0, 0xd0)]), ("13.0", 0x8000_0034, 8, &[(20, 9), (24, 1)])];
    for (system, kind, start, changes) in kinds {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        fs::write(dir.path().join("app.c"), "int getpid(void);\nint main(void) { return getpid(); }\n").unwrap();
        let mut cc = Command::new("cc");
        cc.args(["app.c", "-o", "app"]).arg(format!("-mmacosx-version-min={system}")).current_dir(&dir);
        assert!(cc.status().unwrap().success());
        let whole = fs::read(&app).unwrap();
        let command = memchr::memmem::find(&whole, &kind.to_le_bytes()).unwrap();
        let list = u32_at(&whole, command + start).unwrap() as usize;
        let is_read_with = |at: usize, number: u32| {
            let mut bytes = whole.clone();
            bytes[at..at + 4].copy_from_slice(&number.to_le_bytes());
            fs::write(&app, bytes).unwrap();
            Program::read(&open(&app)).unwrap().unwrap().imports().is_ok()
        };
        assert!(is_read_with(command, kind));
        assert!(!is_read_with(command, 0x8000_0033), "{system}: there is no list");
        assert!(!is_read_with(command + start, u32::MAX), "{system}: it is after the end");
        for (at, number) in changes {
            assert!(!is_read_with(list + at, *number), "{system}: {at} {number}");
        }
    }
}

/// A small program, and all that we do with one.
#[test]
fn a_damaged_program_breaks_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    fs::write(dir.path().join("main.c"), "int main(void) { return 7; }\n").unwrap();
    // Each of them has the list of what it takes from the system in another way.
    let samples = ["-mmacosx-version-min=11.0", "-mmacosx-version-min=12.0"].map(|version| {
        let args = ["-c", "-g", version, "main.c", "-o", "main.o"];
        for args in [&args[..], &["-g", version, "-Wl,-adhoc_codesign", "main.o", "-o", "app"]] {
            assert!(Command::new("cc").args(args).current_dir(dir.path()).status().unwrap().success());
        }
        let program = open(&app);
        let program = Program::read(&program).unwrap().unwrap();
        assert!(!program.objects().unwrap().is_empty() && program.imports().is_ok());
        fs::read(&app).unwrap()
    });
    let longest = samples.iter().map(Vec::len).max().unwrap();

    // Its beginning says where everything is.
    let all = samples.clone();
    read_damaged(&samples.map(|it| it[..2048].to_vec()), move |start| {
        for whole in &all {
            let bytes = [start, &whole[2048..]].concat();
            use_program(&dir.path().join("damaged"), &bytes);
        }
        let _ = Layout::read(start, longest);
    });
}

fn use_program(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
    let file = open(path);
    for parts in [parts(&file).unwrap(), parts_that_run(&file).unwrap()] {
        assert!(parts.iter().all(|it| it.start <= it.end && it.end <= bytes.len() as u64), "{parts:?}");
    }
    if let Some(program) = Program::read(&file).unwrap() {
        let _ = program.objects();
        let _ = program.imports();
        let _ = program.calls_the_kernel();
        let elsewhere = |name: &str| Some(format!("/somewhere/else{name}"));
        let _ = program.rename(elsewhere, elsewhere);
    }
}

/// A small crate of macros.
const SOURCE: &str = "extern crate proc_macro;\nuse proc_macro::TokenStream;\n\n\
    #[proc_macro]\npub fn same(it: TokenStream) -> TokenStream {\n    it\n}\n";

/// A library that rustc makes in a folder.
fn library(folder: &Path, kind: &str, code: &str, options: &[&str]) -> PathBuf {
    let (source, library) = (folder.join("it.rs"), folder.join(format!("lib{kind}.dylib")));
    fs::write(&source, code).unwrap();
    let mut rustc = Command::new("rustc");
    rustc.args(["--edition=2024", "--crate-type", kind, "-o"]).args([&library, &source]).args(options);
    assert!(rustc.status().unwrap().success(), "{kind} {options:?}");
    library
}

#[test]
fn a_crate_of_macros_is_told_from_a_library_that_a_program_uses() {
    let dir = tempfile::tempdir().unwrap();
    let make = |kind: &str, code: &str, options: &[&str]| library(dir.path(), kind, code, options);
    for options in [&[][..], &["-g"], &["-Cstrip=symbols"]] {
        assert!(has_macros(&make("proc-macro", SOURCE, options)).unwrap(), "{options:?}");
    }
    // It says the name and does not have the table, as rustc itself.
    let speaks = "pub static NAME: &str = \"___rustc_proc_macro_decls_1__\";\n";
    assert!(!has_macros(&make("dylib", speaks, &["-Cprefer-dynamic"])).unwrap());
    assert!(!has_macros(&dir.path().join("it.rs")).unwrap(), "it is not even a library");
}

/// If this fails, a check does not notice that macros do something else, and what a test said is taken for what another
/// one would say.
#[test]
fn macros_with_one_other_byte_run_something_else() {
    let dir = tempfile::tempdir().unwrap();
    let (library, copy) = (library(dir.path(), "proc-macro", SOURCE, &["-g"]), dir.path().join("copy"));
    let (whole, same) = (fs::read(&library).unwrap(), what_runs(&library));
    // The code and the data are between the commands and the last segment, as the linker says it.
    let linkedit = Program::read(&open(&library)).unwrap().unwrap().layout.linkedit;
    let start = HEADER_SIZE + u32_at(&whole, 20).unwrap() as usize;
    let end = u64_at(&whole, linkedit + 40).unwrap() as usize;
    for at in (start..end).step_by((end - start) / 100) {
        let mut other = whole.clone();
        other[at] ^= 1;
        fs::write(&copy, other).unwrap();
        assert!(what_runs(&copy) != same, "the byte {at} of {}", whole.len());
    }
}
