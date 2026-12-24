//! The programs that a build uses, and the system where they run.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::Error;
use crate::shell::Shell;

/// Programs that Cargo, rustc and the usual build scripts call by their name. Which one that is, `PATH` decides.
const USUAL: [&str; 20] = [
    "ar",
    "c++",
    "cc",
    "clang",
    "clang++",
    "cmake",
    "g++",
    "gcc",
    "ld",
    "ld.lld",
    "ld64.lld",
    "lld",
    "make",
    "mold",
    "nasm",
    "ninja",
    "perl",
    "pkg-config",
    "protoc",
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
    pub fn find(shell: Shell, key: &str, text: impl AsRef<OsStr>) -> Option<Self> {
        let of_rust = ["RUNNER", "RUSTC", "RUSTDOC", "WRAPPER"];
        if !compiles(key) && !has_part(key, &of_rust) {
            return None;
        }
        let whole = text.as_ref();
        let first = whole.as_bytes().split(|it| *it == b' ').next().map(OsStr::from_bytes);
        let path = shell.find(whole).or_else(|| shell.find(first?))?;
        Some(Self { key: key.into(), path })
    }

    pub fn fact(&self) -> Option<Fact> {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Some(Fact { name, words: None, value: about(&self.path)? })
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

/// How the files of a toolchain are. One that somebody builds, or that got another target, says the same version as
/// before.
pub(crate) fn files(sysroot: &Path) -> io::Result<Vec<u8>> {
    let lib = sysroot.join("lib");
    let targets = names(&lib.join("rustlib"))?.into_iter().map(|it| it.join("lib"));
    let dirs = [lib.clone(), lib.join("rustlib")].into_iter().chain(targets);
    let files = dirs.map(|it| names(&it)).collect::<io::Result<Vec<_>>>()?;
    Ok(files.iter().flatten().filter_map(|it| about(it)).flatten().collect())
}

/// What is in a directory, in order. If it is there and nobody can look into it now, as when there are too many files
/// open, that is not the same as nothing.
pub(crate) fn names(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        // Whoever builds does not see anything there either.
        Err(error) if error.kind() == ErrorKind::PermissionDenied || !dir.is_dir() => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut names = entries.map(|it| Ok(it?.path())).collect::<io::Result<Vec<_>>>()?;
    names.sort_unstable();
    Ok(names)
}

/// Asks a program something that changes nothing.
pub(crate) fn ask(shell: Shell, name: &str, program: &OsStr, arguments: &[&str]) -> Result<Vec<u8>, Error> {
    // It has to be the one in the `PATH` of the variables, and not in ours.
    let program = shell.find(program).map_or_else(|| program.to_owned(), Into::into);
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

/// The programs that a build finds by their usual names.
pub(crate) fn usual(shell: Shell) -> Vec<Fact> {
    let fact = |name: &str, path: &Path| Some(Fact { name: name.into(), words: None, value: about(path)? });
    let mut facts: Vec<_> = USUAL.iter().filter_map(|name| fact(name, &shell.find(name)?)).collect();
    if cfg!(target_os = "macos") {
        // What is in `/usr/bin` only starts the real ones, which come with Xcode.
        let developer = developer(shell);
        for name in ["clang", "ld"] {
            let places = ["Toolchains/XcodeDefault.xctoolchain/usr/bin", "usr/bin"];
            let find = |it: &&str| fact(&format!("{name} of Xcode"), &developer.join(it).join(name));
            facts.extend(places.iter().find_map(find));
        }
    }
    facts
}

/// What Apple adds when it starts one of its programs for developers.
const ADDED_BY_APPLE: [(&str, &str); 2] = [("CPATH", "/usr/local/include"), ("LIBRARY_PATH", "/usr/local/lib")];

/// Whether Apple adds this variable, if it has the right value.
pub(crate) fn may_be_from_apple(name: &str) -> bool {
    cfg!(target_os = "macos") && ADDED_BY_APPLE.iter().any(|it| name == it.0)
}

/// Whether a variable is one that Apple adds when it starts one of its programs for developers.
///
/// Behind `/usr/bin/git` a hook has it, and whoever commits does not. It makes no difference if all that compiles or
/// links is Apple's too, because that gets it anyway.
pub(crate) fn is_from_apple(shell: Shell, named: &[Named], name: &OsStr, value: &OsStr) -> bool {
    let is_apples = |it: &Path| it.starts_with("/usr/bin");
    cfg!(target_os = "macos")
        && ADDED_BY_APPLE.iter().any(|it| name == it.0 && value == it.1)
        && shell.find("cc").is_some_and(|it| is_apples(&it))
        && named.iter().filter(|it| it.compiles()).all(|it| is_apples(&it.path))
}

/// The files of the system that programs are linked with.
pub(crate) fn sdk(shell: Shell) -> Option<Fact> {
    let developer = developer(shell);
    let usual = ["Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk", "SDKs/MacOSX.sdk"].map(|it| developer.join(it));
    let real = |it: &PathBuf| fs::canonicalize(it).ok();
    let place = match shell.get("SDKROOT").map(PathBuf::from) {
        // If it leads nowhere, each tool does what it wants.
        Some(chosen) => real(&chosen).unwrap_or(chosen),
        None => usual.iter().find_map(real)?,
    };
    let mut value = place.as_os_str().as_bytes().to_vec();
    for file in ["SDKSettings.json", "System/Library/CoreServices/SystemVersion.plist"] {
        value.extend(fs::read(place.join(file)).unwrap_or_default());
    }
    let words = place.is_dir().then(|| place.file_stem()).flatten().map(|it| it.to_string_lossy().into_owned());
    Some(Fact { name: "SDK".into(), words, value })
}

/// The system where the tests run.
pub(crate) fn system() -> Option<Fact> {
    let files = ["/System/Library/CoreServices/SystemVersion.plist", "/etc/os-release"];
    let value = files.iter().find_map(|it| fs::read(it).ok())?;
    let text = String::from_utf8_lossy(&value);
    let of_mac = |key: &str| {
        let after = text.split_once(&format!("<key>{key}</key>"))?.1;
        Some(after.split_once("<string>")?.1.split_once("</string>")?.0.to_owned())
    };
    let mac = || Some(format!("macOS {} ({})", of_mac("ProductVersion")?, of_mac("ProductBuildVersion")?));
    let linux = || Some(text.split_once("PRETTY_NAME=")?.1.lines().next()?.trim_matches('"').to_owned());
    let words = mac().or_else(linux);
    Some(Fact { name: "system".into(), words, value })
}

/// Where Xcode is, or its command line tools.
fn developer(shell: Shell) -> PathBuf {
    let chosen = shell.get("DEVELOPER_DIR").map(PathBuf::from);
    let chosen = chosen.or_else(|| fs::read_link("/var/db/xcode_select_link").ok());
    let usual = ["/Applications/Xcode.app/Contents/Developer", "/Library/Developer/CommandLineTools"];
    chosen.or_else(|| usual.iter().map(PathBuf::from).find(|it| it.is_dir())).unwrap_or_default()
}

/// What can be told of a file without reading it. A new one has another place, size or time.
pub(crate) fn about(path: &Path) -> Option<Vec<u8>> {
    let real = fs::canonicalize(path).ok()?;
    let about = fs::metadata(&real).ok()?;
    let numbers = format!("\0{} {} {}\0", about.len(), about.mtime(), about.mtime_nsec());
    Some([real.as_os_str().as_bytes(), numbers.as_bytes()].concat())
}
