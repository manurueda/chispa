//! Small programs and libraries of C, for the tests of the modules.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::{env, fs};

use object::macho::{self, FileType};

use crate::linker::{CC, Environment, Linker};
use crate::{Shelf, Stable};

/// Runs a tool of the system in a directory, where it has to work.
pub(crate) fn run(directory: &Path, tool: &str, args: &[&str]) {
    let status = Command::new(tool).current_dir(directory).args(args).status().unwrap();
    assert!(status.success(), "{tool} {args:?}");
}

/// The object file that clang makes of some C.
pub(crate) fn object(directory: &Path, name: &str, code: &str) -> PathBuf {
    let source = format!("{name}.c");
    fs::write(directory.join(&source), code).unwrap();
    run(directory, CC, &["-c", "-g", "-arch", "arm64", "-mmacosx-version-min=11.0.0", &source]);
    directory.join(format!("{name}.o"))
}

/// A library with an object file for each piece of code.
pub(crate) fn library(directory: &Path, name: &str, members: &[&str]) -> PathBuf {
    let file = |at: usize| format!("{name}-{at}");
    members.iter().enumerate().for_each(|(at, code)| drop(object(directory, &file(at), code)));
    let objects: Vec<_> = (0..members.len()).map(|at| file(at) + ".o").collect();
    let archive = format!("lib{name}.rlib");
    let args: Vec<_> = ["rcs", &archive].into_iter().chain(objects.iter().map(String::as_str)).collect();
    run(directory, "/usr/bin/ar", &args);
    directory.join(archive)
}

/// Gives a reader programs with some damage where they say what they have: at the beginning and in the last pages.
/// Most of the rest is empty.
pub(crate) fn damage_ends(programs: &[Vec<u8>], read: impl Fn(&[u8]) + Send + Sync + 'static) {
    const START: usize = 2048;
    let last = |it: &Vec<u8>| it.len() - it.len() % (16 << 10);
    let ends = |it: &Vec<u8>| [it[..START].to_vec(), it[last(it)..].to_vec()];
    let all = programs.to_vec();
    chispa_vandal::read_damaged(&programs.iter().flat_map(ends).collect::<Vec<_>>(), move |part| {
        for it in &all {
            read(&[part, &it[START..]].concat());
            read(&[&it[..last(it)], part].concat());
        }
    });
}

/// A Mach-O file with nothing but functions to call when it starts, in some sections of this size.
pub(crate) fn starts(kind: FileType, size: u64, count: u32) -> Vec<u8> {
    let name = |it: &str| format!("{it:\0<16}").into_bytes();
    let numbers = |all: &[u32]| all.iter().flat_map(|it| it.to_le_bytes()).collect::<Vec<_>>();
    let length = 72 + 80 * count;
    let header = numbers(&[macho::MH_MAGIC_64, macho::CPU_TYPE_ARM64.0, 0, kind.0, 1, length, 0, 0]);
    let command = [numbers(&[macho::LC_SEGMENT_64.0, length]), name("__DATA"), vec![0; 40], numbers(&[count, 0])];
    let place = [vec![0; 8], size.to_le_bytes().to_vec(), vec![0; 16]].concat();
    let flags = numbers(&[macho::S_MOD_INIT_FUNC_POINTERS.0.into(), 0, 0, 0]);
    let section = [name("__mod_init_func"), name("__DATA"), place, flags].concat();
    [header, command.concat(), section.repeat(count as usize)].concat()
}

/// What somebody knows who has the variables of these tests, and nothing else to do while they link.
pub(crate) fn stable() -> Stable<'static> {
    static ENVIRONMENT: LazyLock<Environment> = LazyLock::new(|| env::vars().collect());
    static SHELF: LazyLock<Shelf> = LazyLock::new(Shelf::default);
    let (shared, identity) = (Path::new("/nowhere"), &|_: &Path| None);
    Stable { shared, identity, environment: &ENVIRONMENT, shelf: &SHELF, run: &|mut it| it.output() }
}

/// The linker of this machine, as rustc runs it.
pub(crate) fn linker() -> Linker {
    linker_with(&[])
}

/// The same, for somebody who has these variables.
pub(crate) fn linker_with(variables: &[(&str, &str)]) -> Linker {
    let output = Command::new("/usr/bin/xcrun").args(["--sdk", "macosx", "--show-sdk-path"]).output().unwrap();
    let sdk = String::from_utf8(output.stdout).unwrap();
    let mut environment: Environment = variables.iter().map(|(name, it)| (name.to_string(), it.to_string())).collect();
    environment.insert("SDKROOT".into(), sdk.trim().into());
    Linker::new(Path::new(CC), &environment).unwrap()
}
