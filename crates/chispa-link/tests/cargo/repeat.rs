//! Programs that are linked again without rustc, because only the libraries below them changed.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::os::unix::fs::symlink;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use chispa_link::{Environment, How, Shelf, Stable};
use object::read::macho::MachOFile64;
use object::{LittleEndian, Object, ObjectSection};

use crate::boundaries::BUILD;
use crate::project::{Linker, Project};

const MAIN: &str = "fn main() { println!(\"{} {}\", middle::name(), low::name()); }\n\n\
    #[test]\nfn it_has_a_name() { println!(\"{}\", middle::name()); }\n";

/// What ends a process that writes more than it may in a file.
const SIGXFSZ: i32 = 25;

/// A program that is built, and what it says.
fn built() -> (Project, &'static str) {
    built_with(MAIN)
}

fn files(main: &str) -> [(&str, &str); 6] {
    [
        ("app/Cargo.toml", "[dependencies]\nlow.path = '../low'\nmiddle.path = '../middle'\n"),
        ("app/src/main.rs", main),
        ("middle/Cargo.toml", "[dependencies]\nlow.path = '../low'\n"),
        ("middle/src/lib.rs", "pub fn name() -> String { format!(\"middle {}\", low::name()) }\n"),
        ("low/Cargo.toml", ""),
        ("low/src/lib.rs", "pub fn name() -> &'static str { \"low\" }\n"),
    ]
}

fn built_with(main: &str) -> (Project, &'static str) {
    let project = Project::new("app,middle", &files(main));
    project.build("build --quiet").assert_shared(&["app"]);
    let before = "middle low low\n";
    assert_eq!(says(&project), before);
    (project, before)
}

/// What the program says now, where the linker left it.
#[track_caller]
fn says(project: &Project) -> String {
    let said = project.run(Command::new(project.linked().path("app")));
    assert!(said.status.success(), "{said:?}");
    said.output
}

/// Whether the program loads the shared part from the folder of all, and not the copy that it has.
#[track_caller]
fn is_shared(project: &Project) -> bool {
    let mut program = Command::new(project.linked().path("app"));
    program.env("DYLD_PRINT_LIBRARIES", "1");
    let errors = project.run(program).errors;
    let path = errors.lines().find_map(|it| it.split_once("> ").filter(|(_, path)| path.contains("libstable-")));
    Path::new(path.unwrap().1).starts_with(project.shared())
}

/// Has Cargo compile one library, and nothing above it.
#[track_caller]
pub fn compile(project: &Project, library: &str) {
    let said = project.run(project.cargo(Linker::Ours, &format!("build --quiet -p {library}")));
    assert!(said.status.success(), "{said:?}");
}

/// The variables that rustc would have.
pub fn environment() -> Environment {
    std::env::vars().collect()
}

/// Links the program again, and says why not if it cannot.
fn repeat(project: &Project) -> Result<(), String> {
    let said = project.run(project.repeat(&project.linked().path("app")));
    if said.status.success() { Ok(()) } else { Err(said.errors) }
}

#[test]
fn what_changes_in_a_library_only_needs_a_link() {
    let (project, _) = built();
    project.edit("middle/src/lib.rs", "\"middle {}\"", "\"another {}\"");
    compile(&project, "middle");
    assert_eq!(repeat(&project), Ok(()));
    assert_eq!(says(&project), "another low low\n");
    project.linked().assert_shared(&["app"]);

    // One that people do not edit can change too. Then the shared part is another one.
    let before = project.linked();
    project.edit("low/src/lib.rs", "\"low\"", "\"below\"");
    compile(&project, "low");
    assert_eq!(repeat(&project), Ok(()));
    assert_eq!(says(&project), "another below below\n");
    assert_ne!(project.linked().how("app"), before.how("app"));

    // And this is what plain Cargo makes of the same.
    project.build("build --quiet");
    assert_eq!(project.compare(|linker| project.program(linker, "app")).output, "another below below\n");
}

#[test]
fn a_program_that_is_not_as_it_was_is_not_touched() {
    for (folder, end, expected) in [
        ("build/app/", ".rcgu.o", "is not as it was"),
        ("build/app/", "app.link/0.o", "is not as it was"),
        ("build/app/", "app.link/record", "we cannot read"),
        ("build/middle/", ".rlib", "libmiddle"),
    ] {
        let (project, before) = built();
        let mut files = project.files(Linker::Ours).into_iter().filter_map(|it| it.into_os_string().into_string().ok());
        let file = files.find(|it| it.contains(folder) && it.ends_with(end)).unwrap();
        fs::remove_file(&file).unwrap();
        let reason = repeat(&project).unwrap_err();
        assert!(reason.contains(expected), "{file}: {reason}");
        assert_eq!(says(&project), before);
        fs::write(&file, "something else").unwrap();
        assert!(repeat(&project).is_err(), "{file}");
        assert_eq!(says(&project), before);
    }
}

#[test]
fn a_program_that_somebody_else_links_is_theirs() {
    let (project, _) = built();
    let program = project.linked().path("app");
    // Cargo puts the same object files in the same place, and does not know that we are there.
    let other = fs::read(project.target(Linker::Theirs).join("debug/app")).unwrap();
    fs::remove_file(&program).unwrap();
    fs::write(&program, &other).unwrap();
    assert!(repeat(&project).unwrap_err().contains("not the program that we linked"));
    assert_eq!(fs::read(&program).unwrap(), other);
}

/// Whoever links runs Apple's linker, so they can also stop it. Ours stops if somebody kills the whole process.
#[test]
fn a_link_that_somebody_stops_leaves_the_program_that_was_there() {
    let (project, before) = built();
    let program = project.linked().path("app");
    project.edit("middle/src/lib.rs", "\"middle {}\"", "\"another {}\"");
    compile(&project, "middle");
    let identity = |library: &Path| project.identity(library);
    let (shared, environment, shelf) = (&project.shared(), &environment(), &Shelf::default());
    let stable = Stable { shared, identity: &identity, environment, shelf, run: &|mut it| it.output() };
    let theirs: Environment =
        environment.clone().into_iter().chain([("CHISPA_LINKER".into(), "apple".into())]).collect();
    let stopped = Stable { environment: &theirs, run: &|_| Err(ErrorKind::Interrupted.into()), ..stable };
    assert!(chispa_link::repeat(&program, stopped).unwrap_err().contains("interrupted"));
    assert_eq!(says(&project), before);

    // Whoever writes more than this in a file is killed there, so there is half a program.
    let mut link = Command::new("/bin/sh");
    link.args(["-c", "ulimit -f 8 && exec \"$0\"", env!("CARGO_BIN_EXE_chispa-link")]);
    link.envs(project.options()).env("CHISPA_LINK_REPEAT", &program);
    assert_eq!(project.run(link).status.signal(), Some(SIGXFSZ));
    assert_eq!(says(&project), before);
    assert!(matches!(chispa_link::repeat(&program, stable), Ok(How::Shared(..))));
    assert_eq!(says(&project), "another low low\n");
}

#[test]
fn nobody_who_links_waits_for_the_shared_part() {
    let (project, before) = built();
    let program = project.linked().path("app");
    chispa_link::clean(&project.shared(), Duration::ZERO).unwrap();
    let identity = |library: &Path| project.identity(library);
    let (shared, environment, shelf) = (&project.shared(), &environment(), &Shelf::default());
    let stable = Stable { shared, identity: &identity, environment, shelf, run: &|mut it| it.output() };
    // Somebody is making something for as long as this is locked.
    let lock = File::create(project.shared().join("lock")).unwrap();
    lock.lock().unwrap();
    assert_eq!(chispa_link::repeat(&program, stable), Ok(How::NotReady));
    assert_eq!(says(&project), before);
    assert!(project.parts().is_empty(), "nobody has made anything");

    lock.unlock().unwrap();
    let whole = fs::read(&program).unwrap();
    // Cargo can write a library again after somebody has looked at it.
    let is_low = |it: &PathBuf| it.to_str().is_some_and(|it| it.contains("/liblow-") && it.ends_with(".rlib"));
    let low = project.files(Linker::Ours).into_iter().find(is_low).unwrap();
    let late = |library: &Path| {
        let identity = identity(library);
        File::options().append(true).open(&low).and_then(|it| it.set_modified(SystemTime::now())).unwrap();
        identity
    };
    let reason = chispa_link::prepare(&program, Stable { identity: &late, ..stable }).unwrap_err();
    assert!(reason.contains("is not as it was when we started"), "{reason}");
    assert_eq!(chispa_link::prepare(&program, stable), Ok(()));
    // Many programs ask for the same one, and only the first has something to do.
    lock.lock().unwrap();
    assert_eq!(chispa_link::prepare(&program, stable), Ok(()));
    assert!(fs::read(&program).unwrap() == whole, "the program is as it was");
    let How::Shared(library) = chispa_link::repeat(&program, stable).unwrap() else { panic!("it is there") };
    assert!(library.starts_with(project.shared()));
    assert_eq!(says(&project), before);
    lock.unlock().unwrap();
    // The list of what is in the shared part can be there without its library, or without what the system has.
    for missing in [library.with_file_name("system"), library] {
        fs::remove_file(missing).unwrap();
        assert_eq!(chispa_link::repeat(&program, stable), Ok(How::NotReady));
        assert_eq!(says(&project), before);
        assert_eq!(chispa_link::prepare(&program, stable), Ok(()));
        assert!(matches!(chispa_link::repeat(&program, stable), Ok(How::Shared(_))));
    }
}

/// The crates of a program, those of the standard library too.
const EVERYTHING: &str = "app,middle,low,std,core,alloc,compiler_builtins";

/// Whoever asks for that can give the program to others, who know nothing of us.
#[test]
fn a_program_of_which_nothing_is_stable_is_the_one_of_rustc() {
    let project = Project::new(EVERYTHING, &files(MAIN));
    let ours = project.path("tools");
    fs::create_dir(&ours).unwrap();
    symlink(env!("CARGO_BIN_EXE_chispa-link"), ours.join("cc")).unwrap();
    let target = project.target(Linker::Theirs);
    let build = |is_ours: bool| {
        // Everything has other names if Cargo knows that the linker is another one.
        let mut cargo = project.cargo(Linker::Theirs, "build --quiet");
        // The program says where its object files are, and incremental builds give them new names each time.
        cargo.env("CARGO_INCREMENTAL", "0");
        if is_ours {
            let (_, path) = cargo.get_envs().find(|(name, _)| *name == "PATH").unwrap();
            let path = [ours.as_os_str(), path.unwrap()].join(OsStr::new(":"));
            cargo.envs(project.options()).env("PATH", path);
        }
        let said = project.run(cargo);
        assert!(said.status.success(), "{said:?}");
        let program = fs::read(target.join("debug/app")).unwrap();
        fs::remove_dir_all(&target).unwrap();
        program
    };
    let (theirs, ours) = (build(false), build(true));
    assert!(project.linked().reason("app").is_some());
    assert!(theirs == ours, "{} and {} bytes", theirs.len(), ours.len());
}

#[test]
fn a_program_of_which_nothing_is_stable_can_share_it_later() {
    let mut project = Project::new(EVERYTHING, &files(MAIN));
    let linked = project.build("build --quiet");
    assert!(linked.reason("app").unwrap().contains("the standard library is not one of the stable"));
    assert!(!project.shared().exists());
    project.changing = "app,middle".into();
    assert_eq!(repeat(&project), Ok(()));
    project.linked().assert_shared(&["app"]);
    assert_eq!(says(&project), "middle low low\n");
}

/// A program that fails, below functions of the three crates and of the standard library, with a profile in which Cargo
/// has rustc take the debug information out of what it links.
fn without_debug_info(changing: &str) -> Project {
    let main = "fn main() { middle::call(&mut || panic!(\"on purpose\")) }\n";
    let mut files = files(main).to_vec();
    files.push(("Cargo.toml", "[profile.dev]\ndebug = 0\n"));
    files.push(("middle/src/lib.rs", "pub fn call(f: &mut dyn FnMut()) { low::call(f) }\n"));
    files.push(("low/src/lib.rs", "pub fn call(f: &mut dyn FnMut()) { [1].iter().for_each(|_| f()) }\n"));
    let project = Project::new(changing, &files);
    project.build("build --quiet");
    project
}

/// All the names of a program or a library, with their places, and what is only for debuggers.
#[track_caller]
fn names(file: &Path) -> String {
    let output = Command::new("nm").args(["-a", "-p"]).arg(file).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Whether something says in which object files its debug information is.
#[track_caller]
fn has_debug_info(file: &Path) -> bool {
    names(file).contains(" OSO ")
}

/// The code and the data of a program, and where they are.
fn content(program: &Path) -> Vec<(String, u64, Vec<u8>)> {
    let bytes = fs::read(program).unwrap();
    let file = MachOFile64::<LittleEndian>::parse(&*bytes).unwrap();
    let sections = file.sections();
    sections.map(|it| (it.name().unwrap().to_owned(), it.address(), it.data().unwrap().to_vec())).collect()
}

#[test]
fn what_rustc_takes_out_after_linking_is_not_put_in() {
    let project = without_debug_info(EVERYTHING);
    let program = project.linked().path("app");
    let of_rustc = (names(&program), content(&program));
    assert!(!has_debug_info(&program));
    assert_eq!(repeat(&project), Ok(()));
    assert!(has_debug_info(&program), "nobody has told us");
    chispa_link::leave_out_debug_info(&program, &environment()).unwrap();
    for _ in 0..2 {
        assert_eq!(repeat(&project), Ok(()));
        let ours = (names(&program), content(&program));
        assert_eq!(ours.0, of_rustc.0);
        assert!(ours.1 == of_rustc.1, "the code and the data are the same, and in the same places");
    }
}

#[test]
fn a_program_shares_nothing_that_has_debug_information_if_it_has_none() {
    let project = without_debug_info("app,middle");
    let program = project.linked().path("app");
    let traced = |mut app: Command| {
        app.env("RUST_BACKTRACE", "full");
        app
    };
    let shared = || project.linked().library("app");
    let before = shared();
    assert!(!has_debug_info(&program) && has_debug_info(&before), "rustc does not know that there is another file");
    // This is how one would notice.
    assert!(project.run(traced(Command::new(&program))).errors.contains("/library/std/src/rt.rs:"));

    chispa_link::leave_out_debug_info(&program, &environment()).unwrap();
    assert_eq!(repeat(&project), Ok(()));
    let after = shared();
    assert!(!has_debug_info(&program) && !has_debug_info(&after));
    assert!(before.exists() && before.parent() != after.parent(), "the other one is for those that have some");
    let app = |linker| if linker == Linker::Ours { Command::new(&program) } else { project.program(linker, "app") };
    let said = project.compare(|linker| traced(app(linker)));
    assert!(said.errors.contains("::lang_start::<") && !said.errors.contains("/library/std/"), "{}", said.errors);
}

#[test]
fn a_program_that_cargo_has_deleted_can_be_linked_again() {
    let (project, _) = built();
    project.edit("middle/src/lib.rs", "\"middle {}\"", "\"another {}\"");
    compile(&project, "middle");
    fs::remove_file(project.linked().path("app")).unwrap();
    assert_eq!(repeat(&project), Ok(()));
    assert_eq!(says(&project), "another low low\n");
}

#[test]
fn a_program_can_be_linked_again_many_times() {
    // rustc hides what a program chooses, and the shared part has to find it all the same.
    let allocator = "#[global_allocator]\nstatic SYSTEM: std::alloc::System = std::alloc::System;\n";
    let (project, _) = built_with(&format!("{MAIN}{allocator}"));
    for name in ["one", "two", "three"] {
        project.write(
            "middle/src/lib.rs",
            &format!("pub fn name() -> String {{ format!(\"{name} {{}}\", low::name()) }}\n"),
        );
        compile(&project, "middle");
        assert_eq!(repeat(&project), Ok(()));
        assert_eq!(says(&project), format!("{name} low low\n"));
        project.linked().assert_shared(&["app"]);
    }
}

/// Rustc makes the object files in one place. In the other it has only compiled the libraries.
#[test]
fn a_program_can_be_linked_where_rustc_has_never_made_it() {
    let (there, _) = built();
    let here = Project::new("app,middle", &files(MAIN));
    here.edit("middle/src/lib.rs", "\"middle {}\"", "\"another {}\"");
    compile(&here, "middle");
    let program = there.linked().path("app");
    let recipe = chispa_link::recipe(&program, &environment()).unwrap();
    let [from, to] = [&there, &here].map(|it| it.path("").to_str().unwrap().to_owned());
    let moved = recipe.moved(&|it| it.replace(&from, &to));
    let reason = chispa_link::adopt(&moved).unwrap_err();
    assert!(reason.contains(&to) && reason.contains(".o"), "its files are not there: {reason}");

    let (objects, places): (Vec<_>, Vec<_>) = recipe.objects().zip(moved.objects()).unzip();
    assert!(objects.iter().any(|it| it.ends_with("0.o")) && objects.iter().all(|it| it.starts_with(&from)));
    assert_eq!(recipe.others().count(), 0);
    // One that stays behind would be in the program, and nobody would notice.
    let ours: Vec<_> = moved.libraries().filter(|it| it.starts_with(&to)).map(|it| it.exists()).collect();
    assert_eq!(ours, [true, true], "those of the two crates");
    assert!(moved.libraries().any(|it| it.to_str().unwrap().contains("/libstd-")));
    assert!(!moved.libraries().any(|it| it.starts_with(&from)));
    let program = Path::new(&program.to_str().unwrap().replace(&from, &to)).to_owned();
    let link = || {
        chispa_link::adopt(&moved).unwrap();
        let said = here.run(here.repeat(&program));
        assert!(said.status.success(), "{said:?}");
        here.run(Command::new(&program)).output
    };
    for (object, place) in objects.iter().zip(&places) {
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        fs::copy(object, place).unwrap();
    }
    assert_eq!(link(), "another low low\n");
    here.linked().assert_shared(&["app"]);

    // Whatever is there now, this one goes in its place.
    fs::copy(there.linked().path("app"), &program).unwrap();
    let reason = chispa_link::recipe(&program, &environment()).unwrap_err();
    assert!(reason.contains("not the program that we linked"));
    assert_eq!(link(), "another low low\n");
}

/// Whoever links it somewhere else has to have them, and to know that they are the same.
#[test]
fn the_files_that_are_not_of_rust_are_named() {
    let main = "unsafe extern \"C\" { fn seven() -> i32; }\nfn main() { println!(\"{}\", unsafe { seven() }); }\n";
    let native = "int seven(void) { return 7; }\n";
    let files = [("app/Cargo.toml", ""), ("app/build.rs", BUILD), ("app/native.c", native), ("app/src/main.rs", main)];
    let project = Project::new("app", &files);
    let linked = project.build("build --quiet");
    assert_eq!(says(&project), "7\n");
    let recipe = chispa_link::recipe(&linked.path("app"), &environment()).unwrap();
    let others: Vec<_> = recipe.others().map(|it| it.file_name().unwrap()).collect();
    assert_eq!(others, ["libapp_native.a"]);
    let mut libraries = recipe.libraries().map(|it| it.file_name().unwrap().to_string_lossy());
    assert!(libraries.any(|it| it.starts_with("libstd-") && it.ends_with(".rlib")));
    assert!(recipe.objects().all(|it| it.extension().unwrap() == "o"));
}

#[test]
fn a_program_that_was_not_linked_cannot_be_linked_again() {
    let (project, _) = built();
    project.write("app/src/main.rs", "unsafe extern \"C\" { fn nobody(); }\nfn main() { unsafe { nobody() } }\n");
    let said = project.run(project.cargo(Linker::Ours, "build --quiet"));
    assert!(!said.status.success() && said.errors.contains("nobody"), "{said:?}");
    // The record of before is not about this program.
    assert!(repeat(&project).unwrap_err().contains("we cannot read"));
}

#[test]
fn a_program_that_is_forgotten_goes_on_working_and_cannot_be_linked_again() {
    let (project, before) = built();
    chispa_link::clean(&project.shared(), Duration::ZERO).unwrap();
    chispa_link::forget(&project.linked().path("app")).unwrap();
    assert_eq!(says(&project), before);
    assert!(repeat(&project).unwrap_err().contains("we cannot read"));
    assert_eq!(says(&project), before);
}

#[test]
fn only_the_copy_that_a_program_uses_stays_next_to_it() {
    let (mut project, before) = built();
    let copies = |project: &Project| {
        let names = project.files(Linker::Ours).into_iter().filter(|it| it.to_str().unwrap().contains("app.link/lib"));
        names.map(|it| it.file_name().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let first = copies(&project);
    project.changing = "app".into();
    assert_eq!(repeat(&project), Ok(()));
    assert_eq!(says(&project), before);
    let second = copies(&project);
    assert!(first.len() == 1 && second.len() == 1 && first != second, "{first:?} {second:?}");
}

#[test]
fn the_shared_folder_can_be_said_from_where_we_are() {
    let (project, before) = built();
    chispa_link::clean(&project.shared(), Duration::ZERO).unwrap();
    let mut again = project.repeat(&project.linked().path("app"));
    again.env("CHISPA_LINK_SHARED", "shared").current_dir(project.path(""));
    assert!(project.run(again).status.success());
    // And the program is run from somewhere else.
    assert_eq!(says(&project), before);
    assert!(is_shared(&project));
}

#[test]
fn a_program_that_does_not_fit_its_libraries_is_not_touched() {
    let (project, before) = built();
    project.edit("middle/src/lib.rs", "pub fn name()", "pub fn title()");
    compile(&project, "middle");
    let reason = repeat(&project).unwrap_err();
    assert!(reason.contains("middle") && reason.contains("name"), "it says what is missing: {reason}");
    assert_eq!(says(&project), before);
}

#[test]
fn a_program_works_without_the_shared_folder() {
    let (project, before) = built();
    assert!(is_shared(&project));
    chispa_link::clean(&project.shared(), Duration::ZERO).unwrap();
    assert!(project.parts().is_empty());
    assert_eq!(says(&project), before);
    assert!(!is_shared(&project));
    assert_eq!(repeat(&project), Ok(()));
    project.linked().assert_shared(&["app"]);
    assert_eq!(says(&project), before);
    assert!(is_shared(&project));
}
