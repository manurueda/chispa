//! When several processes link at once, and when one is killed. A program may be slower because of us, but it is there
//! and it is right.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use std::fs;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::project::Project;

const PROGRAMS: [&str; 4] = ["one", "two", "three", "four"];

/// Several programs with the same stable part, which are built.
fn built() -> (Project, Vec<PathBuf>) {
    let main = |name: &str| format!("fn main() {{ println!(\"{name} {{:?}}\", low::sorted(vec![2, 1])); }}\n");
    let programs = PROGRAMS.map(|name| (format!("app/src/bin/{name}.rs"), main(name)));
    let mut files = vec![
        ("app/Cargo.toml", "[dependencies]\nlow.path = '../low'\n"),
        ("low/Cargo.toml", ""),
        ("low/src/lib.rs", "pub fn sorted(mut items: Vec<u32>) -> Vec<u32> { items.sort(); items }\n"),
    ];
    files.extend(programs.iter().map(|(file, text)| (file.as_str(), text.as_str())));
    let project = Project::new("app,one,two,three,four", &files);
    let linked = project.build("build --quiet");
    linked.assert_shared(&PROGRAMS);
    let paths = PROGRAMS.map(|it| linked.path(it)).to_vec();
    (project, paths)
}

#[track_caller]
fn check(programs: &[PathBuf]) {
    for (path, name) in programs.iter().zip(PROGRAMS) {
        let output = Command::new(path).output().unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap(), format!("{name} [1, 2]\n"), "{:?}", output.stderr);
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
    assert!(matches!(&before[..], [a, b] if a.starts_with("libstable-") && b == "places-0"), "{before:?}");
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
    // Whoever is killed at the very end leaves its desk there, and nobody has anything else to make in that folder.
    let finished: Vec<_> = shared(&project).into_iter().filter(|it| !it.starts_with("making-")).collect();
    assert_eq!(finished, before);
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
