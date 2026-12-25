//! On a Mac the files say it themselves.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::unknown;

/// Goes through them. Those of the system are left out, because they are not files.
pub fn find(compiler: &Path, own: &Path) -> io::Result<BTreeSet<PathBuf>> {
    let (mut loaded, mut left) = (BTreeSet::new(), vec![compiler.to_owned()]);
    while let Some(file) = left.pop() {
        let about = |error: io::Error| io::Error::other(format!("{}: {error}", file.display()));
        // Some names start from where the file is, and not from where a link to it is.
        let real = fs::canonicalize(&file).map_err(about)?;
        for name in names(&real).map_err(about)? {
            let library = place(&name, &real, own).ok_or_else(|| unknown(&name))?;
            if loaded.insert(library.clone()) {
                left.push(library);
            }
        }
    }
    loaded.retain(|it| it.parent() != Some(own));
    Ok(loaded)
}

/// The names of the libraries that a program or a library loads, as it says them, without those of the system.
fn names(file: &Path) -> io::Result<Vec<String>> {
    /// How a file starts that is for one kind of processor. Some are for several at once, and those we do not read.
    const MAGIC: [u8; 4] = 0xfeed_facf_u32.to_le_bytes();
    let unknown = || io::Error::from(io::ErrorKind::InvalidData);
    let (mut file, mut header, mut commands) = (File::open(file)?, [0; 32], Vec::new());
    file.read_exact(&mut header)?;
    // How long the commands are for whoever loads it. They come next.
    let length = number(&header, 20).filter(|_| header.starts_with(&MAGIC)).ok_or_else(unknown)?;
    file.take(length.into()).read_to_end(&mut commands)?;
    in_commands(&commands).ok_or_else(unknown)
}

/// The names that such commands say. Nothing if they are damaged.
fn in_commands(mut commands: &[u8]) -> Option<Vec<String>> {
    /// The commands that load a library, for each way of doing it.
    const LOADS: [u32; 5] = [0xc, 0x20, 0x8000_0018, 0x8000_001f, 0x8000_0023];
    let mut names = Vec::new();
    while !commands.is_empty() {
        // Each one says what it is, and how long.
        let (command, others) = commands.split_at_checked(number(commands, 4)? as usize)?;
        if LOADS.contains(&number(command, 0)?) {
            let name = command.get(number(command, 8)? as usize..)?.split(|it| *it == 0).next()?;
            names.push(str::from_utf8(name).ok()?.to_owned());
        }
        commands = others;
    }
    names.retain(|it| !it.starts_with("/usr/lib/") && !it.starts_with("/System/"));
    Some(names)
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

/// Where a library is that a file loads by this name. Nothing if we cannot tell.
fn place(name: &str, file: &Path, own: &Path) -> Option<PathBuf> {
    if let Some(name) = name.strip_prefix("@loader_path/") {
        return Some(file.parent()?.join(name));
    }
    // Compilers say that this is where their own are. If one is not there, somebody finds out next.
    let own = name.strip_prefix("@rpath/").map(|it| own.join(it));
    own.or_else(|| name.starts_with('/').then(|| name.into()))
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    /// A folder with programs and libraries that load each other.
    struct Desk(TempDir);

    impl Desk {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.path().canonicalize().unwrap().join(name)
        }

        /// Links a program, or a library if it calls itself something, with others that are here.
        #[cfg(target_os = "macos")]
        fn link(&self, file: &str, name: Option<&str>, others: &[&str]) {
            fs::create_dir_all(self.path(file).parent().unwrap()).unwrap();
            fs::write(self.path("source.c"), if name.is_some() { "" } else { "int main(void) { return 0; }\n" })
                .unwrap();
            let mut cc = std::process::Command::new("cc");
            cc.args(name.into_iter().flat_map(|it| ["-dynamiclib", "-install_name", it]));
            cc.arg(self.path("source.c")).args(others.iter().map(|it| self.path(it)));
            assert!(cc.arg("-o").arg(self.path(file)).status().unwrap().success(), "{file}");
        }

        /// The same where there is no linker of Apple: the start of such a file, and nothing behind it.
        #[cfg(not(target_os = "macos"))]
        fn link(&self, file: &str, name: Option<&str>, others: &[&str]) {
            // A library says first what it calls itself, and whoever is linked with it repeats that.
            let mut commands: Vec<_> = name.into_iter().flat_map(|it| command(0xd, it)).collect();
            for other in others {
                let other = fs::read(self.path(other)).unwrap();
                let name = other[32 + 24..].split(|it| *it == 0).next().unwrap();
                commands.extend(command(0xc, str::from_utf8(name).unwrap()));
            }
            commands.extend(command(0xc, "/usr/lib/libSystem.B.dylib"));
            let header = words(&[0xfeed_facf, 0x100_000c, 0, 6, 0, commands.len() as u32, 0, 0]);
            fs::create_dir_all(self.path(file).parent().unwrap()).unwrap();
            fs::write(self.path(file), [header, commands].concat()).unwrap();
        }

        fn library(&self, file: &str, name: &str, others: &[&str]) {
            self.link(file, Some(name), others);
        }

        /// The libraries of a compiler that loads some, by their paths from here.
        fn loaded(&self, others: &[&str]) -> Result<Vec<String>, String> {
            self.link("rust/bin/rustc", None, others);
            let loaded =
                find(&self.path("rust/bin/rustc"), &self.path("rust/lib")).map_err(|error| error.to_string())?;
            let from_here = |it: PathBuf| it.strip_prefix(self.path("")).unwrap().display().to_string();
            Ok(loaded.into_iter().map(from_here).collect())
        }
    }

    fn words(all: &[u32]) -> Vec<u8> {
        all.iter().flat_map(|it| it.to_le_bytes()).collect()
    }

    /// A command with a name: what it is, how long it is and where the name is. Then come its date and two versions.
    fn command(kind: u32, name: &str) -> Vec<u8> {
        let length = (24 + name.len() + 1).next_multiple_of(8);
        let mut command = words(&[kind, length as u32, 24, 0, 0, 0]);
        command.extend(name.as_bytes());
        command.resize(length, 0);
        command
    }

    #[test]
    fn every_way_of_loading_a_library_counts_and_other_names_do_not() {
        let names = |kind| in_commands(&command(kind, "/opt/z3/libz3.dylib")).unwrap().len();
        // As usual, when somebody needs it, if it is there, for others too, and one that needs this one.
        assert_eq!([0xc, 0x20, 0x8000_0018, 0x8000_001f, 0x8000_0023].map(names), [1; 5]);
        // What it calls itself, and where to look for others.
        assert_eq!([0xd, 0x8000_001c].map(names), [0; 2]);
    }

    #[test]
    fn all_that_a_compiler_loads_is_found_and_what_is_its_own_is_left_out() {
        let desk = Desk::new();
        assert_eq!(desk.loaded(&[]), Ok(Vec::new()), "the system is not here");
        let whole = |name: &str| desk.path(name).display().to_string();
        desk.library("z3/libz3.dylib", &whole("z3/libz3.dylib"), &[]);
        desk.library("llvm/libunwind.dylib", "@loader_path/libunwind.dylib", &[]);
        // They need each other, and so does somebody else.
        desk.library("llvm/libLLVM.dylib", &whole("llvm/libLLVM.dylib"), &["z3/libz3.dylib", "llvm/libunwind.dylib"]);
        desk.library("z3/libz3.dylib", &whole("z3/libz3.dylib"), &["llvm/libLLVM.dylib"]);
        desk.library("rust/lib/libdriver.dylib", "@rpath/libdriver.dylib", &["llvm/libLLVM.dylib"]);
        let all = ["llvm/libLLVM.dylib", "llvm/libunwind.dylib", "z3/libz3.dylib"].map(str::to_owned);
        assert_eq!(desk.loaded(&["rust/lib/libdriver.dylib"]), Ok(all.into()));
    }

    #[test]
    fn it_is_an_error_if_nobody_knows_where_one_is() {
        let desk = Desk::new();
        for name in ["@executable_path/libz3.dylib", "libz3.dylib"] {
            desk.library("z3/libz3.dylib", name, &[]);
            let why = desk.loaded(&["z3/libz3.dylib"]).unwrap_err();
            assert_eq!(why, format!("we cannot tell what it loads: {name}"));
        }
        desk.library("z3/libz3.dylib", "@rpath/libz3.dylib", &[]);
        let why = desk.loaded(&["z3/libz3.dylib"]).unwrap_err();
        assert!(why.contains("rust/lib/libz3.dylib: No such file"), "{why}");
        desk.library("z3/libz3.dylib", &desk.path("z3/libz3.dylib").display().to_string(), &[]);
        assert!(desk.loaded(&["z3/libz3.dylib"]).is_ok());
        // This is how a file starts that is for several kinds of processors at once. We only read those for one.
        let several = [&[0xca, 0xfe, 0xba, 0xbe][..], &[0; 60]].concat();
        fs::write(desk.path("z3/libz3.dylib"), several).unwrap();
        let why = find(&desk.path("rust/bin/rustc"), &desk.path("rust/lib")).unwrap_err().to_string();
        assert!(why.contains("z3/libz3.dylib: "), "{why}");
    }

    #[test]
    fn a_damaged_program_breaks_nothing() {
        let desk = Desk::new();
        desk.library("z3/libz3.dylib", "/opt/z3/libz3.dylib", &[]);
        desk.link("rust/bin/rustc", None, &["z3/libz3.dylib"]);
        let program = fs::read(desk.path("rust/bin/rustc")).unwrap();
        let commands = program[32..][..number(&program, 20).unwrap() as usize].to_vec();
        assert_eq!(in_commands(&commands), Some(vec!["/opt/z3/libz3.dylib".to_owned()]));
        chispa_vandal::read_damaged(&[commands], |commands| {
            let _ = in_commands(commands);
        });
    }
}
