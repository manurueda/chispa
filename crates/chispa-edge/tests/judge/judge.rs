//! Compares what rustc makes of two versions of a library.

use std::fs;
use std::path::Path;

use tempfile::TempDir;

use crate::assembly::{is_same, without_sources};
use crate::rustc::{ar, comparable, output, placed, rustc};
use crate::sample::{Files, Same, Sample, compare, digests, folder};

/// What rustc thinks of an answer of ours.
pub enum Ruling {
    Right,
    /// rustc does not accept the edit.
    NotRust(String),
    /// The program does not link, because each crate can count on the others for copies of generic functions.
    /// Whoever builds it sees that, and starts again without us.
    Noticed(String),
    Wrong(String),
}

pub struct Judge {
    pub sample: Sample,
    /// The version that everything is compared with is in the directory `before`.
    home: TempDir,
    /// Where everything is in that version.
    places: String,
}

impl Judge {
    pub fn new(sample: Sample) -> Self {
        let mut judge = Self { sample, home: tempfile::tempdir().unwrap(), places: String::new() };
        let home = judge.home.path();
        let dep = folder().join("dep.rs");
        rustc(&[dep.to_str().unwrap(), "--crate-type=lib", "--emit=metadata,link"], home).unwrap();
        fs::write(home.join("main.rs"), "fn main() { user::run() }").unwrap();
        fs::create_dir(home.join("before")).unwrap();
        judge.library(&judge.sample.files, &judge.before()).unwrap();
        judge.user(&judge.before()).unwrap();
        comparable(LIBRARY, &judge.before()).unwrap();
        comparable(ALONE, &judge.before()).unwrap();
        judge.places = places(&judge.before());
        judge
    }

    /// What we say of a version of the library, without rustc.
    pub fn answer(&self, after: &Files) -> Option<Same> {
        Some(compare(digests(&self.sample.files)?, digests(after)?))
    }

    /// Whether that is true.
    pub fn check(&self, after: &Files) -> Ruling {
        let directory = TempDir::new_in(&self.home).unwrap();
        let directory = directory.path();
        if let Err(said) = self.library(after, directory) {
            return Ruling::NotRust(said);
        }
        match self.answer(after) {
            Some(Same::Placed) => self.check_places(directory),
            Some(Same::Code) => self.check_code(directory),
            Some(Same::Interface) => self.check_interface(directory),
            _ => Ruling::Right,
        }
    }

    /// Whether the crate that uses a version of the library is not the same any more. If it is not Rust, rustc says
    /// why.
    pub fn is_noticed(&self, after: &Files) -> Result<bool, String> {
        let directory = TempDir::new_in(&self.home).unwrap();
        self.library(after, directory.path())?;
        Ok(!matches!(self.check_interface(directory.path()), Ruling::Right))
    }

    /// The library is the same, with everything in the same place.
    fn check_places(&self, after: &Path) -> Ruling {
        let places = places(after);
        if places == self.places {
            Ruling::Right
        } else {
            Ruling::Wrong(format!("something is not where it was:\n{places}"))
        }
    }

    /// The library itself is the same.
    fn check_code(&self, after: &Path) -> Ruling {
        comparable(LIBRARY, after).unwrap();
        let is_same = self.has_the_same("lib.s", after);
        if is_same { Ruling::Right } else { Ruling::Wrong("the code of the library is not the same".into()) }
    }

    fn check_interface(&self, after: &Path) -> Ruling {
        if let Err(said) = self.user(after) {
            return Ruling::Wrong(format!("the other crate does not compile:\n{said}"));
        }
        if !self.has_the_same("user.s", after) {
            // It can be that one of them has a copy of a generic function that the library has in the other.
            comparable(ALONE, after).unwrap();
            if !self.has_the_same("alone.s", after) {
                return Ruling::Wrong("the code of the other crate is not the same".into());
            }
        }
        let normal = self.program(after).unwrap();
        let ours = after.join("ours");
        self.mix(after, &ours);
        let ours = match self.program(&ours) {
            Ok(ours) => ours,
            Err(said) if NOT_THERE.iter().any(|it| said.contains(it)) => return Ruling::Noticed(said),
            Err(said) => return Ruling::Wrong(said),
        };
        if normal == ours {
            Ruling::Right
        } else {
            Ruling::Wrong(format!("it prints:\n{}\nand not:\n{}", ours.unwrap_or_default(), normal.unwrap_or_default()))
        }
    }

    fn before(&self) -> std::path::PathBuf {
        self.home.path().join("before")
    }

    /// Compiles a version of the library.
    fn library(&self, files: &Files, directory: &Path) -> Result<String, String> {
        for (name, text) in files {
            fs::create_dir_all(directory.join(name).parent().unwrap()).unwrap();
            fs::write(directory.join(name), text).unwrap();
        }
        rustc(&[&LIBRARY[..3], &["--emit=metadata,link"]].concat(), directory)
    }

    /// Compiles the crate that uses it.
    fn user(&self, directory: &Path) -> Result<String, String> {
        fs::write(directory.join("user.rs"), &self.sample.user).unwrap();
        comparable(&[&ALONE[..4], &["--emit=asm,metadata,link"]].concat(), directory)
    }

    fn has_the_same(&self, assembly: &str, after: &Path) -> bool {
        let read = |directory: &Path| fs::read_to_string(directory.join(assembly)).unwrap();
        is_same(&read(&self.before()), &read(after))
    }

    /// The old crate with the new library, which says that it is the old one.
    fn mix(&self, after: &Path, ours: &Path) {
        fs::create_dir(ours).unwrap();
        fs::copy(self.before().join("libuser.rlib"), ours.join("libuser.rlib")).unwrap();
        fs::copy(after.join("liblib.rlib"), ours.join("liblib.rlib")).unwrap();
        let old = self.before().join("liblib.rlib");
        ar(&["x", old.to_str().unwrap(), "lib.rmeta"], ours);
        ar(&["r", "liblib.rlib", "lib.rmeta"], ours);
    }

    /// Links what there is in a directory and runs it.
    fn program(&self, directory: &Path) -> Result<Option<String>, String> {
        let main = self.home.path().join("main.rs");
        let home = format!("-Ldependency={}", self.home.path().display());
        let flags = [main.to_str().unwrap(), "--extern=user=libuser.rlib", "-Ldependency=.", &home];
        rustc(&flags, directory)?;
        Ok(output(&directory.join("main")))
    }
}

/// What rustc says of the library in a directory, and then its machine code with the place of everything.
fn places(directory: &Path) -> String {
    let said = placed(&[&LIBRARY[..3], &["--emit=asm=places.s"]].concat(), directory).unwrap();
    said + &without_sources(&fs::read_to_string(directory.join("places.s")).unwrap())
}

/// What linkers say when there is no function with a name.
const NOT_THERE: [&str; 2] = ["symbol", "undefined reference"];

/// The machine code of the library, as text.
const LIBRARY: &[&str] = &["lib.rs", "--crate-type=lib", "--extern=dep=../libdep.rmeta", "--emit=asm=lib.s"];

/// The same of the other crate, with its own copies of all the generic functions that it calls.
const ALONE: &[&str] = &[
    "user.rs",
    "--crate-type=lib",
    "--extern=lib=liblib.rmeta",
    "-Ldependency=..",
    "--emit=asm=alone.s",
    "-Zshare-generics=no",
];
