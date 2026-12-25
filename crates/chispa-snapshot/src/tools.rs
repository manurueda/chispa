//! The programs that a build uses, and the system where they run.

use std::ffi::OsStr;
use std::fs::{self, Metadata};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::Error;
use crate::error::there;
use crate::shell::Shell;
use crate::variables::{is_of_a_package, matters};

/// Programs that Cargo, rustc and the usual build scripts call by their name, and those that tests often start. Which
/// one that is, `PATH` decides. Any other that a test finds there is in no name.
///
/// `git` is not one of them. Before it runs a hook it puts a folder of its own first in `PATH`, and with Apple's the
/// `git` in there is another file than `/usr/bin/git`. So the guard would never find what somebody has confirmed in a
/// terminal.
const USUAL: [&str; 31] = [
    "ar",
    "bash",
    "c++",
    "cc",
    "clang",
    "clang++",
    "cmake",
    "docker",
    "g++",
    "gcc",
    "go",
    "java",
    "ld",
    "ld.lld",
    "ld64.lld",
    "lld",
    "make",
    "mold",
    "nasm",
    "ninja",
    "node",
    "openssl",
    "perl",
    "pkg-config",
    "protoc",
    "psql",
    "python",
    "python3",
    "ruby",
    "sqlite3",
    "wild",
];

/// Something that is known of this machine.
pub(crate) struct Fact {
    pub name: String,
    /// In words, if there are any that say it.
    pub words: Option<String>,
    /// Everything that is known. If anything changes, this does.
    pub value: Vec<u8>,
}

/// A program that a variable or a configuration names.
pub(crate) struct Named {
    pub key: String,
    pub path: PathBuf,
}

impl Named {
    /// Finds the program of a variable such as `CC`, or of a key such as `linker`. There may be arguments behind it.
    /// Any other may have the path of one too, such as that of a server that the tests start. One that is in the
    /// `worktree` is a part of the source, or Cargo builds it, and then it is another one after each question.
    pub fn find(shell: Shell, worktree: &Path, key: &str, text: &OsStr) -> Result<Option<Self>, Error> {
        let of_rust = ["RUNNER", "RUSTC", "RUSTDOC", "WRAPPER"];
        let is_command = compiles(key) || has_part(key, &of_rust);
        let may_be_path = || text.as_bytes().contains(&b'/') && matters(key) && !is_of_a_package(key);
        if !is_command && !may_be_path() {
            return Ok(None);
        }
        let first = text.as_bytes().split(|it| *it == b' ').next().unwrap_or_default();
        let path = match shell.find(text)? {
            None if is_command => shell.find(OsStr::from_bytes(first))?,
            path => path.filter(|it| is_command || !fs::canonicalize(it).is_ok_and(|it| it.starts_with(worktree))),
        };
        Ok(path.map(|path| Self { key: key.into(), path }))
    }

    pub fn fact(&self) -> Result<Option<Fact>, Error> {
        fact(&self.path.file_name().unwrap_or_default().to_string_lossy(), &self.path)
    }

    /// Whether it compiles C or links.
    pub fn compiles(&self) -> bool {
        compiles(&self.key)
    }
}

fn compiles(key: &str) -> bool {
    has_part(key, &["AR", "CC", "CXX", "LD", "LINKER"])
}

fn has_part(key: &str, parts: &[&str]) -> bool {
    key.split(['_', '-']).any(|part| parts.iter().any(|it| it.eq_ignore_ascii_case(part)))
}

/// The version of a tool, given what it says when somebody asks for it.
pub(crate) fn version(name: &str, said: Vec<u8>) -> Fact {
    let text = String::from_utf8_lossy(&said);
    let words = text.lines().next().map(|it| it.trim_start_matches(name).trim().to_owned());
    Fact { name: name.into(), words, value: said }
}

/// The first two numbers of the version in what a tool says when somebody asks for it: `cargo 1.100.1 (…)`.
pub(crate) fn numbers(said: &[u8]) -> Option<(u32, u32)> {
    let version = str::from_utf8(said).ok()?.split_whitespace().nth(1)?;
    let mut numbers = version.split('.').map(|it| it.parse().ok());
    Some((numbers.next()??, numbers.next()??))
}

/// How the files of a toolchain are, and those that its compiler has `from_elsewhere`. One that somebody builds, or
/// that got another target or another LLVM, says the same version as before.
pub(crate) fn files(sysroot: &Path, from_elsewhere: &[PathBuf]) -> Result<Vec<u8>, Error> {
    let lib = sysroot.join("lib");
    let targets = names(&lib.join("rustlib"))?.into_iter().map(|it| it.join("lib"));
    let dirs = [lib.clone(), lib.join("rustlib")].into_iter().chain(targets);
    let mut all = dirs.map(|it| about_all(&it)).collect::<Result<Vec<_>, Error>>()?.concat();
    for file in from_elsewhere {
        all.extend(about(file)?.unwrap_or_default());
    }
    Ok(all)
}

/// What [`about`] says of everything in a directory, in order. Those are many files, and the way to each of them is the
/// same but for its name, unless it is a link.
fn about_all(dir: &Path) -> Result<Vec<u8>, Error> {
    let (names, Some(real)) = (names(dir)?, there(dir, fs::canonicalize(dir))?) else { return Ok(Vec::new()) };
    let mut all = Vec::new();
    for path in &names {
        let about = match (path.file_name(), there(path, fs::symlink_metadata(path))?) {
            (Some(name), Some(it)) if !it.is_symlink() => Some(numbered(&real.join(name), &it)),
            _ => about(path)?,
        };
        all.extend(about.unwrap_or_default());
    }
    Ok(all)
}

/// What is in a directory, in order.
pub(crate) fn names(dir: &Path) -> Result<Vec<PathBuf>, Error> {
    let entries = there(dir, fs::read_dir(dir))?.into_iter().flatten();
    let names = entries.map(|it| Ok(it?.path())).collect::<io::Result<Vec<_>>>();
    let mut names = names.map_err(Error::io(dir))?;
    names.sort_unstable();
    Ok(names)
}

/// Asks a program something that changes nothing.
pub(crate) fn ask(shell: Shell, name: &str, program: &OsStr, arguments: &[&str]) -> Result<Vec<u8>, Error> {
    // It has to be the one in the `PATH` of the variables, and not in ours.
    let program = shell.find(program)?.map_or_else(|| program.to_owned(), Into::into);
    let mut command = Command::new(&program);
    command.args(arguments).current_dir(shell.dir).stdin(Stdio::null());
    command.env_clear().envs(shell.variables.iter().map(|(name, value)| (name, value)));
    // Otherwise rustup may install the toolchain that is missing, and several of these run at the same time.
    command.env("RUSTUP_AUTO_INSTALL", "0");
    // Where it is may be the value of a variable, and those never leave.
    let failed = |error| Error::cannot_name(name.as_bytes(), &format!("it does not start: {error}"));
    let output = command.output().map_err(failed)?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let said = String::from_utf8_lossy(&output.stderr);
    Err(Error::cannot_name(name.as_bytes(), said.lines().next().unwrap_or("it does not say what it is")))
}

/// The programs that a build or a test finds by their usual names.
pub(crate) fn usual(shell: Shell) -> Result<Vec<Fact>, Error> {
    let mut facts = Vec::new();
    for name in USUAL {
        facts.extend(shell.find(name)?.map_or(Ok(None), |it| fact(name, &it))?);
    }
    if cfg!(target_os = "macos") {
        // What is in `/usr/bin` only starts the real ones, which come with Xcode.
        let developer = developer(shell)?;
        for name in ["clang", "ld"] {
            let places = ["Toolchains/XcodeDefault.xctoolchain/usr/bin", "usr/bin"];
            let find = |it: &&str| fact(&format!("{name} of Xcode"), &developer.join(it).join(name)).transpose();
            facts.extend(places.iter().find_map(find).transpose()?);
        }
    }
    Ok(facts)
}

/// What is known of a program, if it is there.
fn fact(name: &str, path: &Path) -> Result<Option<Fact>, Error> {
    Ok(about(path)?.map(|value| Fact { name: name.into(), words: None, value }))
}

/// What Apple adds when it starts one of its programs for developers.
const ADDED_BY_APPLE: [(&str, &str); 2] = [("CPATH", "/usr/local/include"), ("LIBRARY_PATH", "/usr/local/lib")];

/// Whether Apple adds this variable, if it has the right value.
pub(crate) fn may_be_from_apple(name: &str) -> bool {
    cfg!(target_os = "macos") && ADDED_BY_APPLE.iter().any(|it| name == it.0)
}

/// Whether a variable is one that Apple adds when it starts one of its programs for developers.
///
/// Behind `/usr/bin/git` a hook has it, and whoever commits does not. If all that compiles or links is Apple's too, the
/// `cc` that Cargo finds as its linker and what somebody named, it only makes a difference with something in that
/// folder: `cc` looks there by itself, but not if somebody says where the SDK is, and rustc does so since 1.91. We do
/// not look at what is installed, so nobody can tell from the name.
pub(crate) fn is_from_apple(linker: Option<&Path>, named: &[Named], name: &OsStr, value: &OsStr) -> bool {
    let is_apples = |it: &Path| it.starts_with("/usr/bin");
    cfg!(target_os = "macos")
        && ADDED_BY_APPLE.iter().any(|it| name == it.0 && value == it.1)
        && linker.is_some_and(is_apples)
        && named.iter().filter(|it| it.compiles()).all(|it| is_apples(&it.path))
}

/// The files of the system that programs are linked with.
pub(crate) fn sdk(shell: Shell) -> Result<Option<Fact>, Error> {
    let developer = developer(shell)?;
    let usual = ["Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk", "SDKs/MacOSX.sdk"].map(|it| developer.join(it));
    let real = |it: &PathBuf| there(it, fs::canonicalize(it));
    let place = match shell.get("SDKROOT").map(PathBuf::from) {
        // If it leads nowhere, each tool does what it wants.
        Some(chosen) => Some(real(&chosen)?.unwrap_or(chosen)),
        None => usual.iter().find_map(|it| real(it).transpose()).transpose()?,
    };
    let Some(place) = place else { return Ok(None) };
    let mut value = place.as_os_str().as_bytes().to_vec();
    for file in ["SDKSettings.json", "System/Library/CoreServices/SystemVersion.plist"].map(|it| place.join(it)) {
        value.extend(there(&file, fs::read(&file))?.unwrap_or_default());
    }
    let words = place.is_dir().then(|| place.file_stem()).flatten().map(|it| it.to_string_lossy().into_owned());
    Ok(Some(Fact { name: "SDK".into(), words, value }))
}

/// The system where the tests run.
pub(crate) fn system() -> Result<Option<Fact>, Error> {
    let files = ["/System/Library/CoreServices/SystemVersion.plist", "/etc/os-release"].map(Path::new);
    let Some(value) = files.iter().find_map(|it| there(it, fs::read(it)).transpose()).transpose()? else {
        return Ok(None);
    };
    let text = String::from_utf8_lossy(&value);
    let of_mac = |key: &str| {
        let after = text.split_once(&format!("<key>{key}</key>"))?.1;
        Some(after.split_once("<string>")?.1.split_once("</string>")?.0.to_owned())
    };
    let mac = || Some(format!("macOS {} ({})", of_mac("ProductVersion")?, of_mac("ProductBuildVersion")?));
    let linux = || Some(text.split_once("PRETTY_NAME=")?.1.lines().next()?.trim_matches('"').to_owned());
    let words = mac().or_else(linux);
    Ok(Some(Fact { name: "system".into(), words, value }))
}

/// Where Xcode is, or its command line tools.
fn developer(shell: Shell) -> Result<PathBuf, Error> {
    if let Some(chosen) = shell.get("DEVELOPER_DIR") {
        return Ok(chosen.into());
    }
    let link = Path::new("/var/db/xcode_select_link");
    if let Some(chosen) = there(link, fs::read_link(link))? {
        return Ok(chosen);
    }
    for usual in ["/Applications/Xcode.app/Contents/Developer", "/Library/Developer/CommandLineTools"].map(Path::new) {
        if there(usual, fs::metadata(usual))?.is_some_and(|it| it.is_dir()) {
            return Ok(usual.into());
        }
    }
    Ok(PathBuf::new())
}

/// The Git that answers somebody who writes `git` there, by its whole path.
///
/// The one in `/usr/bin` of a Mac only looks for the one that comes with Xcode and starts it, and that takes as long as
/// what we ask. Before that it sets some variables, all of them for compilers.
pub(crate) fn git(shell: Shell) -> Result<Option<PathBuf>, Error> {
    let Some(found) = shell.find("git")?.filter(|it| it.is_absolute()) else { return Ok(None) };
    // With this variable it looks in other places first.
    let is_a_door =
        cfg!(target_os = "macos") && found == Path::new("/usr/bin/git") && shell.get("TOOLCHAINS").is_none();
    let behind = if is_a_door { shell.find(developer(shell)?.join("usr/bin/git"))? } else { None };
    Ok(Some(behind.filter(|it| it.is_absolute()).unwrap_or(found)))
}

/// What can be told of a file without reading it, if it is there. A new one has another place, size or time.
pub(crate) fn about(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    let look = |real: PathBuf| Ok((fs::metadata(&real)?, real));
    let found = there(path, fs::canonicalize(path).and_then(look))?;
    Ok(found.map(|(about, real)| numbered(&real, &about)))
}

/// Where a file is, and the numbers that change with it.
fn numbered(place: &Path, about: &Metadata) -> Vec<u8> {
    let numbers = format!("\0{} {} {}\0", about.len(), about.mtime(), about.mtime_nsec());
    [place.as_os_str().as_bytes(), numbers.as_bytes()].concat()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_git_of_apple_is_only_the_door_to_that_of_xcode() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let behind = dir.path().join("usr/bin/git");
        fs::create_dir_all(behind.parent().unwrap()).unwrap();
        fs::write(&behind, "").unwrap();
        fs::set_permissions(&behind, fs::Permissions::from_mode(0o755)).unwrap();
        let find = |path: &str, more: &[(&str, &Path)]| {
            let all = [("PATH", Path::new(path))].into_iter().chain(more.iter().copied());
            let variables: Vec<_> = all.map(|(name, value)| (name.into(), value.into())).collect();
            git(Shell { variables: &variables, dir: Path::new("/") }).unwrap().unwrap()
        };
        let (door, chosen) = (Path::new("/usr/bin/git"), ("DEVELOPER_DIR", dir.path()));
        assert_eq!(find("/usr/bin", &[chosen]), behind);
        assert_eq!(find("/usr/bin", &[("DEVELOPER_DIR", Path::new("/nowhere"))]), door);
        assert_eq!(find("/usr/bin", &[chosen, ("TOOLCHAINS", Path::new("swift"))]), door);
        let another = dir.path().join("usr/bin");
        assert_eq!(find(&format!("{}:/usr/bin", another.display()), &[]), behind, "it is before that of Apple");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn both_gits_of_apple_read_the_same_configuration() {
        let home = std::env::var_os("HOME").unwrap();
        let variables = [("PATH".into(), "/usr/bin:/bin".into()), ("HOME".into(), home)];
        let says = |git: &Path| {
            let mut command = Command::new(git);
            command.args(["config", "--list", "--show-origin"]).env_clear().envs(variables.clone());
            command.output().unwrap()
        };
        let behind = git(Shell { variables: &variables, dir: Path::new("/") }).unwrap().unwrap();
        assert_ne!(behind, Path::new("/usr/bin/git"));
        assert_eq!(says(&behind), says(Path::new("/usr/bin/git")));
    }

    #[test]
    fn it_says_the_same_of_all_the_files_of_a_directory_and_of_each_one() {
        let top = tempfile::tempdir().unwrap();
        let (dir, way) = (top.path().join("lib"), top.path().join("way"));
        fs::create_dir_all(dir.join("rustlib")).unwrap();
        fs::write(dir.join("libstd.so"), "code").unwrap();
        fs::write(top.path().join("elsewhere"), "other code").unwrap();
        symlink("../elsewhere", dir.join("libleads.so")).unwrap();
        symlink("rustlib", dir.join("another")).unwrap();
        symlink("nowhere", dir.join("libgone.so")).unwrap();
        symlink("lib", &way).unwrap();
        for dir in [&dir, &way] {
            let each = names(dir).unwrap().iter().filter_map(|it| about(it).unwrap()).collect::<Vec<_>>();
            assert_eq!(each.len(), 4, "of what leads nowhere there is nothing to say");
            assert_eq!(about_all(dir).unwrap(), each.concat());
        }
        assert!(about_all(&dir.join("nothing")).unwrap().is_empty());
    }
}
