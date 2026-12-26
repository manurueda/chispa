//! What our own linker needs to link what changes of a program: that it knows everything that is in it.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::project::Project;

/// A program that is linked in two parts, with a crate that people edit and another that they do not.
fn built() -> Project {
    let project = Project::new(
        "app,middle",
        &[
            ("app/Cargo.toml", "[dependencies]\nlow.path = '../low'\nmiddle.path = '../middle'\n"),
            ("app/src/main.rs", MAIN),
            ("middle/Cargo.toml", "[dependencies]\nlow.path = '../low'\n"),
            ("middle/src/lib.rs", "pub fn name() -> String { format!(\"middle {}\", low::name()) }\n"),
            ("low/Cargo.toml", ""),
            ("low/src/lib.rs", "pub fn name() -> &'static str { \"low\" }\n"),
        ],
    );
    project.build("build --quiet").assert_shared(&["app"]);
    project
}

const MAIN: &str = "fn main() { println!(\"{}\", middle::name()); }\n";

/// Links the program again, as after an edit.
#[track_caller]
fn again(project: &Project) {
    let said = project.run(project.repeat(&project.linked().path("app")));
    assert!(said.status.success(), "{}", said.errors);
    project.linked().assert_shared(&["app"]);
}

/// The files that a program needs to be linked again: its object files, and what we have written down.
fn needed(program: &Path) -> Vec<(PathBuf, &'static str)> {
    let folder = |path: PathBuf| fs::read_dir(path).unwrap().map(|it| it.unwrap().path()).filter(|it| it.is_file());
    let name = program.file_name().unwrap().to_str().unwrap();
    let is_its = |it: &PathBuf| {
        let file = it.file_name().unwrap().to_string_lossy();
        file.starts_with(&format!("{name}.")) && file.ends_with(".o")
    };
    let objects = folder(program.parent().unwrap().into()).filter(is_its).map(|it| (it, "objects"));
    let written = folder(program.with_file_name(format!("{name}.link"))).map(|it| (it, "written"));
    objects.chain(written).collect()
}

#[test]
fn what_nobody_had_asked_of_the_system_is_learned_from_the_whole_program() {
    let project = built();
    let said = |part: PathBuf| fs::read_to_string(part.join("system")).unwrap();
    let is_known = || project.parts().into_iter().any(|it| said(it).contains(r#""_rand""#));
    assert!(!is_known());
    project.write(
        "app/src/main.rs",
        "unsafe extern \"C\" { safe fn rand() -> i32; }\n\
         fn main() { println!(\"{} {}\", middle::name(), rand() >= 0); }\n",
    );
    project.build("build --quiet").assert_shared(&["app"]);
    assert!(is_known());
    assert_eq!(project.compare(|linker| project.program(linker, "app")).output, "middle low true\n");
}

#[test]
fn whoever_looks_for_a_fault_has_apples_linker_do_it_all() {
    let project = built();
    let mut command = project.repeat(&project.linked().path("app"));
    command.env("CHISPA_LINKER", "apple");
    let said = project.run(command);
    assert!(said.status.success(), "{}", said.errors);
    assert_eq!(project.linked().reason("app"), Some("CHISPA_LINKER is apple"));
    again(&project);
}

/// macOS remembers the signature of a file that it has seen, and stops a program that has another one. So the new
/// program is always another file with the name of the one before.
#[test]
#[ignore = "it starts a thousand programs"]
fn a_new_program_is_never_taken_for_the_one_before() {
    let project = built();
    let program = project.linked().path("app");
    // Each side is what its link needs, as other names of the same files. A copy would not be as it was.
    let keep = |side: &str| {
        let files = needed(&program).into_iter().map(|(at, folder)| {
            let name = at.file_name().unwrap().to_owned();
            let kept = project.path(side).join(folder).join(name);
            fs::create_dir_all(kept.parent().unwrap()).unwrap();
            fs::hard_link(&at, &kept).unwrap();
            (kept, at)
        });
        files.collect::<Vec<_>>()
    };
    let one = keep("one");
    project.edit("app/src/main.rs", "\"{}\"", "\"another {}\"");
    project.build("build --quiet");
    let other = keep("other");
    for (files, says) in [(one, "middle low\n"), (other, "another middle low\n")].iter().cycle().take(1000) {
        needed(&program).into_iter().for_each(|(at, _)| fs::remove_file(at).unwrap());
        // Cargo deletes it too before it calls the compiler.
        fs::remove_file(&program).unwrap();
        files.iter().for_each(|(kept, at)| fs::hard_link(kept, at).unwrap());
        again(&project);
        let said = project.run(Command::new(&program));
        assert!(said.status.success(), "{}", said.errors);
        assert_eq!(said.output, *says);
    }
}
