//! When several processes or threads link at once, and when one is killed. A program may be slower because of us, but
//! it is there and it is right.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use chispa_link::{How, Shelf, Stable};

use crate::project::Project;
use crate::repeat::{compile, environment};

const PROGRAMS: [&str; 4] = ["one", "two", "three", "four"];

/// Several programs with the same stable part and a library that changes, which are built.
fn built() -> (Project, Vec<PathBuf>) {
    let main = |name: &str| format!("fn main() {{ println!(\"{name} {{:?}}\", middle::numbers()); }}\n");
    let programs = PROGRAMS.map(|name| (format!("app/src/bin/{name}.rs"), main(name)));
    let mut files = vec![
        ("app/Cargo.toml", "[dependencies]\nmiddle.path = '../middle'\n"),
        ("middle/Cargo.toml", "[dependencies]\nlow.path = '../low'\n"),
        ("middle/src/lib.rs", "pub fn numbers() -> Vec<u32> { low::sorted(vec![2, 1]) }\n"),
        ("low/Cargo.toml", ""),
        ("low/src/lib.rs", "pub fn sorted(mut items: Vec<u32>) -> Vec<u32> { items.sort(); items }\n"),
    ];
    files.extend(programs.iter().map(|(file, text)| (file.as_str(), text.as_str())));
    let project = Project::new("app,one,two,three,four,middle", &files);
    let linked = project.build("build --quiet");
    linked.assert_shared(&PROGRAMS);
    let paths = PROGRAMS.map(|it| linked.path(it)).to_vec();
    (project, paths)
}

#[track_caller]
fn check(programs: &[PathBuf]) {
    check_with(programs, "[1, 2]");
}

/// Whether each program says these numbers, which come from the library that changes.
#[track_caller]
fn check_with(programs: &[PathBuf], numbers: &str) {
    for (path, name) in programs.iter().zip(PROGRAMS) {
        let output = Command::new(path).output().unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap(), format!("{name} {numbers}\n"), "{:?}", output.stderr);
    }
}

/// What there is in the shared folder, without what is the same in each part.
fn shared(project: &Project) -> Vec<String> {
    let entries = project.parts().into_iter().flat_map(|it| fs::read_dir(it).unwrap());
    let names = entries.map(|it| it.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.filter(|it| !["about", "libraries"].contains(&it.as_str())).collect();
    names.sort();
    names
}

#[test]
fn many_links_at_once_make_the_shared_part_once() {
    let (project, programs) = built();
    let before = shared(&project);
    assert!(before[0].starts_with("libstable-") && before[1..] == ["places-0", "system"], "{before:?}");
    fs::remove_dir_all(project.shared()).unwrap();
    thread::scope(|scope| {
        for program in &programs {
            scope.spawn(|| {
                let said = project.run(project.repeat(program));
                assert!(said.status.success(), "{said:?}");
            });
        }
    });
    assert_eq!(shared(&project), before);
    project.linked().assert_shared(&PROGRAMS);
    check(&programs);
}

/// What is read for one is good for the others, until the library that it was read from is another one.
#[test]
fn one_process_links_many_programs_at_once() {
    let (project, programs) = built();
    let (shared, environment, shelf) = (project.shared(), environment(), Shelf::default());
    let link = |program: &Path| {
        let identity = |library: &Path| project.identity(library);
        let (shared, environment, shelf) = (&shared, &environment, &shelf);
        let stable = Stable { shared, identity: &identity, environment, shelf, run: &|mut it| it.output() };
        chispa_link::repeat(program, stable)
    };
    for (before, after) in [("2, 1", "3, 1"), ("3, 1", "4, 1")] {
        project.edit("middle/src/lib.rs", before, after);
        compile(&project, "middle");
        thread::scope(|scope| {
            for how in programs.iter().map(|it| scope.spawn(move || link(it))).collect::<Vec<_>>() {
                assert!(matches!(how.join().unwrap(), Ok(How::Shared(..))));
            }
        });
        check_with(&programs, &format!("[1, {}]", &after[..1]));
    }
}

#[test]
fn whoever_is_killed_leaves_nothing_wrong() {
    let (project, programs) = built();
    let before = shared(&project);
    let forget = || drop(fs::remove_dir_all(project.shared()));
    // What Cargo does. Whoever is killed can leave a program that is not the one of the record.
    let repeat = || {
        fs::remove_file(&programs[0]).unwrap();
        let start = Instant::now();
        let said = project.run(project.repeat(&programs[0]));
        assert!(said.status.success(), "{said:?}");
        start.elapsed()
    };
    forget();
    let whole = repeat();
    const MOMENTS: u32 = 12;
    for moment in 0..MOMENTS {
        if moment % 2 == 0 {
            forget();
        }
        let mut link = project.repeat(&programs[0]);
        let mut link = link.process_group(0).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        thread::sleep(whole * moment / MOMENTS);
        // Its linker too, some of the times.
        let who = if moment % 3 == 0 { format!("-{}", link.id()) } else { link.id().to_string() };
        let _ = Command::new("/bin/kill").args(["-9", &who]).stderr(Stdio::null()).status().unwrap();
        link.wait().unwrap();
        check(&programs);
        repeat();
    }
    project.linked().assert_shared(&PROGRAMS);
    // Whoever is killed at the very end leaves its desk there, and nobody has anything else to make in that folder. Or
    // it could not say any more why something does not grow. Whoever needs that finds it out again.
    let finished = |files: Vec<String>| {
        files.into_iter().filter(|it| !it.starts_with("making-") && !it.starts_with("refused-")).collect::<Vec<_>>()
    };
    assert_eq!(finished(shared(&project)), finished(before));
    check(&programs);
}

#[test]
fn a_folder_that_is_cleaned_all_the_time_breaks_nothing() {
    let (project, programs) = built();
    let links = || {
        for program in programs.iter().cycle().take(16) {
            let said = project.run(project.repeat(program));
            assert!(said.status.success(), "{said:?}");
            check(&programs);
        }
    };
    thread::scope(|scope| {
        let links = scope.spawn(links);
        while !links.is_finished() {
            chispa_link::clean(&project.shared(), Duration::ZERO).unwrap();
            thread::sleep(Duration::from_millis(20));
        }
    });
}
