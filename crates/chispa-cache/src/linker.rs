//! What links programs on this machine. rustc does not say what the linker reads by itself.
//!
//! On a Mac that is Apple's `cc`, which runs the tools of the selected Xcode against its SDK. Their files only change
//! when somebody installs another version, so their stamps are enough. On Linux it is [another one](gnu). We do not
//! know how to describe the rest, and what they make is not shared.
//!
//! It also looks for libraries in a few folders that nobody gives it. There an installer can put another version at any
//! time, so what is in them counts too.

mod gnu;
pub(crate) mod wanted;

use std::collections::BTreeSet;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use chispa_store::Digest;

use crate::arguments::{Compile, Reason};
use crate::inputs::Environment;
use crate::installed::Eyes;
use crate::key::Key;
use crate::stamp::Stamp;
use crate::toolchain::Toolchain;
use crate::{libraries, mach, search};

/// The only `cc` that we know. It finds Xcode and runs its compiler.
const CC: &str = "/usr/bin/cc";

/// It says where the SDK is, and rustc asks it.
const XCRUN: &str = "/usr/bin/xcrun";

/// Where Xcode is, unless a variable says something else.
const SELECTED: &str = "/var/db/xcode_select_link";

/// The variable with folders where it looks for libraries, and the one where it [may look](on_a_mac) without it.
const LIBRARIES: &str = "LIBRARY_PATH";
const USUAL: &str = "/usr/local/lib";
const SDK: &str = "SDKROOT";

/// How the variables start that mean something to `cc` or to the linker. There are more in every version, and nobody
/// says which ones.
const FAMILIES: [&str; 4] = ["CCC_", "CLANG_", "LD_", "RC_"];

/// Variables that put something else in the place of what we know: the linker itself, or a file with more options.
const CHOOSE: [&str; 3] = ["CLANG_CONFIG_PATH", "COMPILER_PATH", "TOOLCHAINS"];

/// Where somebody can write more options for all that `cc` does. Others can be [next to it](is_settings).
const SETTINGS: &str = "/etc/clang.cfg";

/// Where the tools are in Xcode, and in the command line tools. It is the same order as in [`SDKS`].
const TOOLS: [&str; 2] = ["Toolchains/XcodeDefault.xctoolchain/usr/bin", "usr/bin"];

/// What `cc -c`, `ar` and `xcrun` run. The last two are not there in every version.
const RUN: [&str; 4] = ["clang", "ar", "ranlib", "libtool"];
const OF_XCRUN: [&str; 2] = ["usr/bin/xcrun", "usr/lib/libxcrun.dylib"];

/// Where the SDK is in Xcode, and in the command line tools.
const SDKS: [&str; 2] = ["Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk", "SDKs/MacOSX.sdk"];

/// Whether a program is part of the only linker that we know. What it goes by is in the [`identity`].
pub(crate) fn is_one(program: &Path) -> bool {
    [CC, XCRUN].iter().any(|it| program == Path::new(it))
}

/// Makes sure that we know what links for a target, or for the machine itself. For many of them rustc takes another
/// linker from `PATH` without anybody naming it, such as MinGW for Windows. Some also leave a second file, and it does
/// not say so.
///
/// On a Mac, Apple's is for all that is of Apple, and the one for the web comes with the compiler and brings nothing
/// else in. On Linux the same GCC looks in other folders for a 32-bit machine, and others need another GCC.
pub(crate) fn links_for(host: &str, target: Option<&str>) -> Result<(), Reason> {
    const ON_LINUX: [&str; 2] = ["aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"];
    const FOR_THE_WEB: &str = "wasm32-unknown-unknown";
    let target = target.unwrap_or(host);
    let is_of_apple = |it: &str| it.contains("-apple-");
    let is_known = match is_of_apple(host) {
        true => is_of_apple(target) || target == FOR_THE_WEB,
        false => target == host && ON_LINUX.contains(&target),
    };
    if is_known { Ok(()) } else { Err(format!("we cannot describe what links for {target}")) }
}

/// Makes sure that we know what takes the symbols away from what is linked, if somebody wants that.
///
/// On a Mac the rustc of before 1.83 has the first `strip` in `PATH` do it. If that is the one of GNU, from Homebrew,
/// [what it leaves does not start](https://github.com/rust-lang/rust/issues/110536), and rustc says that all is well.
/// The later ones take Apple's, or the one that comes with them.
pub(crate) fn strips(compile: &Compile, toolchain: &Toolchain, environment: &Environment) -> Result<(), Reason> {
    let is_asked = compile.settings.iter().any(|it| it.starts_with("-Cstrip=") && it != "-Cstrip=none");
    if !is_asked || toolchain.version >= 83 || !toolchain.host.contains("-apple-") {
        return Ok(());
    }
    let xcode = xcode(environment);
    let is_of_apple =
        |it: &Path| it.starts_with("/usr/bin") || xcode.as_ref().is_some_and(|xcode| it.starts_with(xcode));
    match search::find(Path::new("strip"), environment).filter(|it| !is_of_apple(it)) {
        Some(other) => Err(format!("we cannot describe {}", other.display())),
        None => Ok(()),
    }
}

/// What rustc would link with.
#[derive(Debug, PartialEq)]
pub(crate) struct Linker {
    /// The digest of the linker, with the libraries that it finds by itself.
    pub identity: Digest,
    /// Where on Linux it finds those, and what is there counts. Their names have no links in them.
    pub folders: Vec<PathBuf>,
}

/// The linker that rustc would run.
///
/// `eyes` see what is in the usual folder, and may have it from somebody who has just looked. In the other ones there
/// can be something that a build script has just made.
pub(crate) fn identity(environment: &Environment, eyes: &Eyes) -> Result<Linker, Reason> {
    // The tests of this file are about a Mac, wherever they run.
    if cfg!(all(target_os = "linux", not(test))) {
        return gnu::identity(environment, eyes);
    }
    on_a_mac(environment, |it| if it == Path::new(USUAL) { eyes.at(it) } else { libraries::installed(it) })
}

/// The one of Apple, given how to see what is in a folder.
///
/// It does not always look in the usual one. `cc` only adds that folder if nobody says where the SDK is, and since 1.91
/// rustc does. With `LIBRARY_PATH` it looks there in any case, and Apple's programs give that to all that they start.
/// So if there is something that `-l` could find, a library or an object, the two variables count as they are. If there
/// is not, whoever looks finds the same as whoever does not.
fn on_a_mac(environment: &Environment, see: impl Fn(&Path) -> io::Result<Digest>) -> Result<Linker, Reason> {
    let mut key = Key::new("linker and libraries");
    key.add("linker", &tools(environment)?.to_string());
    for folder in folders(environment) {
        let digest = see(folder).map_err(|error| format!("{} cannot be read: {error}", folder.display()))?;
        key.add("libraries", &digest.to_string());
        if folder == Path::new(USUAL) && digest != libraries::nothing() {
            for name in [LIBRARIES, SDK] {
                key.add(name, &format!("{:?}", environment.get(name)));
            }
        }
    }
    Ok(Linker { identity: key.digest(), folders: Vec::new() })
}

/// The digest of the compiler and the linker of Apple, which is all that matters to whoever links nothing.
pub(crate) fn tools(environment: &Environment) -> Result<Digest, Reason> {
    let variable = |name: &str| environment.get(name).map(String::as_str);
    match search::find(Path::new("cc"), environment) {
        // Elsewhere that is another one. A test can say where there is something that looks like Xcode.
        Some(cc) if cc == Path::new(CC) && cfg!(any(test, target_os = "macos")) => {}
        Some(cc) => return Err(format!("we cannot describe the linker {}", cc.display())),
        None => return Err("there is no cc".into()),
    }
    if let Some(name) = CHOOSE.iter().find(|it| variable(it).is_some()) {
        return Err(format!("{name} chooses the linker"));
    }
    let xcode = xcode(environment).ok_or("Xcode is not selected")?;
    let mut key = Key::new("linker");
    for (name, value) in environment.iter().filter(|(name, value)| counts(name) && !says_nothing(name, value, &xcode)) {
        key.add(name, value);
    }
    let sdk = |folder: &str| variable(SDK).map_or_else(|| xcode.join(folder), PathBuf::from).join("SDKSettings.json");
    // Xcode has one layout and the command line tools have another.
    for (tools, sdk) in TOOLS.into_iter().zip(SDKS.map(sdk)) {
        let files = [CC.into(), xcode.join(tools).join("clang"), xcode.join(tools).join("ld"), sdk];
        let stamps: Result<Vec<_>, _> = files.iter().map(|it| Stamp::of(it)).collect();
        if let Ok(stamps) = stamps {
            if let Some(file) = settings(&xcode.join(tools)) {
                return Err(format!("{} has more options for the linker", file.display()));
            }
            for (file, stamp) in files.iter().zip(stamps) {
                key.add(&file.to_string_lossy(), &format!("{stamp:?}"));
            }
            return Ok(key.digest());
        }
    }
    Err(format!("there is no linker in {}", xcode.display()))
}

/// Whether a variable changes what the linker reads or does.
fn counts(name: &str) -> bool {
    [LIBRARIES, SDK].contains(&name) || FAMILIES.iter().any(|it| name.starts_with(it))
}

/// The folders where the linker may look for libraries although rustc does not say so.
pub(crate) fn folders(environment: &Environment) -> impl Iterator<Item = &Path> {
    searched(environment.get(LIBRARIES).map(String::as_str).unwrap_or_default())
}

/// The same, given the ones in the variable. An empty name between two colons is the folder where it runs.
fn searched(given: &str) -> impl Iterator<Item = &Path> {
    let given = given.split(':').filter(move |_| !given.is_empty()).filter(|it| *it != USUAL);
    given.map(|it| if it.is_empty() { "." } else { it }).chain([USUAL]).map(Path::new)
}

/// The file with more options that `cc` would read, if there is one. They can lead it to any other file.
fn settings(tools: &Path) -> Option<PathBuf> {
    let own = libraries::names_in(tools).ok().flatten().unwrap_or_default();
    let own = own.iter().filter(|it| is_settings(it)).map(|it| tools.join(it));
    own.chain([SETTINGS.into()]).find(|it| it.exists())
}

/// Whether something next to `clang` is such a file: `clang.cfg`, or one with the name of a kind of Mac. Xcode brings
/// others for Linux.
fn is_settings(name: &str) -> bool {
    name.ends_with(".cfg") && (name.starts_with("clang") || name.contains("-apple-"))
}

/// Whether a variable chooses no other tools and no other SDK. Apple's programs for developers give these to all that
/// they start, as `git` to a hook.
fn says_nothing(name: &str, value: &str, xcode: &Path) -> bool {
    match name {
        // It only counts [if there is something](on_a_mac) in that folder.
        LIBRARIES => value == USUAL,
        SDK => SDKS.iter().any(|it| xcode.join(it) == Path::new(value)),
        _ => false,
    }
}

/// The programs that do what a build script asks of Apple's `cc`, `ar` and `xcrun`, with the libraries that come with
/// them. Those in `/usr/bin` only look for these. It is an error if we do not find one, or something that it loads.
pub(crate) fn programs(environment: &Environment) -> Result<Vec<PathBuf>, Reason> {
    let xcode = xcode(environment).ok_or("Xcode is not selected")?;
    let has_clang = |it: &PathBuf| it.join(RUN[0]).exists();
    let folder = TOOLS.map(|it| xcode.join(it)).into_iter().find(has_clang).ok_or("there is no compiler")?;
    let others = OF_XCRUN.map(|it| xcode.join(it)).into_iter().filter(|it| it.exists());
    let mut next: Vec<_> = RUN.map(|it| folder.join(it)).into_iter().chain(others).collect();
    let mut all = BTreeSet::new();
    while let Some(program) = next.pop() {
        let cannot = |error: io::Error| format!("{} cannot be read: {error}", program.display());
        // Some are the same one with another name.
        let program = program.canonicalize().map_err(cannot)?;
        if all.contains(&program) {
            continue;
        }
        let loads = File::open(&program).and_then(|it| mach::loads(&it)).map_err(cannot)?;
        for library in loads.ok_or_else(|| format!("{} is no program", program.display()))? {
            // Those of the system are in no file.
            if !["/usr/lib/", "/System/"].iter().any(|it| library.starts_with(it)) {
                next.push(next_to(&program, &library)?);
            }
        }
        all.insert(program);
    }
    Ok(all.into_iter().collect())
}

/// Where a program has a library of its own.
fn next_to(program: &Path, library: &str) -> Result<PathBuf, Reason> {
    let name = Path::new(library).file_name().unwrap_or_default();
    let places = ["../lib", "."].map(|it| program.with_file_name(it).join(name));
    let found = places.into_iter().find(|it| it.is_file());
    found.ok_or_else(|| format!("{} loads {library}, and we do not know where it is", program.display()))
}

/// The directory of the tools and the SDK.
pub(crate) fn xcode(environment: &Environment) -> Option<PathBuf> {
    environment.get("DEVELOPER_DIR").map(PathBuf::from).or_else(|| std::fs::read_link(SELECTED).ok())
}

/// For the tests of whoever needs a linker that we can describe.
#[cfg(test)]
pub(crate) mod testing {
    use std::fs;
    use std::path::Path;

    use crate::mach::small::{SMALL, Small};

    /// Leaves in a folder something that looks like Apple's command line tools.
    pub fn tools(folder: &Path) {
        write(&folder.join("SDKs/MacOSX.sdk/SDKSettings.json"), b"1");
        for name in ["ar", "clang", "ld", "libtool", "ranlib"] {
            program(&folder.join("usr/bin").join(name), "1");
        }
    }

    /// Leaves a program for macOS with a text inside.
    pub fn program(path: &Path, text: &str) {
        write(path, &Small { code: text.as_bytes(), ..SMALL }.write());
    }

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::thread::sleep;
    use std::time::Duration;

    use chispa_store::Store;
    use tempfile::TempDir;

    use super::*;
    use crate::stamp::Moment;

    const TOOLS: &str = "Toolchains/XcodeDefault.xctoolchain/usr/bin";
    const SDK: &str = SDKS[0];

    /// Something that looks like Xcode.
    fn xcode() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in [&format!("{TOOLS}/clang"), &format!("{TOOLS}/ld"), &format!("{SDK}/SDKSettings.json")] {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "1").unwrap();
        }
        sleep(Duration::from_millis(20));
        dir
    }

    fn environment(xcode: &Path, more: &[(&str, &str)]) -> Environment {
        let xcode = xcode.display().to_string();
        let usual = [("PATH", "/nowhere:/usr/bin:/bin"), ("DEVELOPER_DIR", &xcode)];
        usual.iter().chain(more).map(|(name, value)| (name.to_string(), value.to_string())).collect()
    }

    /// A folder with a program that is not Apple's.
    fn with_a_program(name: &str) -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(name), "").unwrap();
        fs::set_permissions(dir.path().join(name), fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    fn with(xcode: &Path, more: &[(&str, &str)]) -> Result<Digest, Reason> {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store")).unwrap();
        identity(&environment(xcode, more), &Eyes::of_ones_own(&store)).map(|it| it.identity)
    }

    #[test]
    fn another_version_is_another_linker() {
        for file in [format!("{TOOLS}/clang"), format!("{TOOLS}/ld"), format!("{SDK}/SDKSettings.json")] {
            let xcode = xcode();
            let before = with(xcode.path(), &[]).unwrap();
            assert_eq!(with(xcode.path(), &[]).unwrap(), before);
            fs::write(xcode.path().join(&file), "2").unwrap();
            assert_ne!(with(xcode.path(), &[]).unwrap(), before, "{file}");
        }
    }

    #[test]
    fn variables_that_the_linker_reads_are_part_of_it() {
        let xcode = xcode();
        let sdk = xcode.path().join("another.sdk");
        fs::create_dir(&sdk).unwrap();
        fs::write(sdk.join("SDKSettings.json"), "1").unwrap();
        let usual = with(xcode.path(), &[]).unwrap();
        for (name, value) in [
            ("SDKROOT", sdk.to_str().unwrap()),
            ("LIBRARY_PATH", "/opt/lib"),
            ("LD_WARN_COMMONS", "1"),
            ("RC_UUID_SALT", "salt"),
            ("CCC_OVERRIDE_OPTIONS", "+-w"),
            ("CLANG_NO_DEFAULT_CONFIG", "1"),
        ] {
            assert_ne!(with(xcode.path(), &[(name, value)]).unwrap(), usual, "{name}");
        }
        assert_eq!(with(xcode.path(), &[("EDITOR", "vi")]).unwrap(), usual);
    }

    /// Whoever updates a library there does not touch anything that rustc is told.
    #[test]
    fn the_libraries_where_it_looks_by_itself_are_part_of_it() {
        let (xcode, installed) = (xcode(), tempfile::tempdir().unwrap());
        let write = |name: &str, text: &str| fs::write(installed.path().join(name), text).unwrap();
        let folders = format!("/nowhere:{}:/usr/local/lib", installed.path().display());
        let now = || with(xcode.path(), &[("LIBRARY_PATH", &folders)]).unwrap();
        let empty = now();
        write("README", "it is not a library");
        assert_eq!(now(), empty);
        write("libz.a", "!<arch>\n1");
        let first = now();
        assert!(first != empty && now() == first);
        sleep(Duration::from_millis(20));
        write("libz.a", "!<arch>\n2");
        assert_ne!(now(), first);
    }

    /// For the others rustc takes MinGW, `emcc` or a GCC from `PATH`, or its own linker with files that we do not look
    /// at: the C library for `wasm32-wasip1`, and the map of its memory for a small processor.
    #[test]
    fn on_a_mac_we_only_know_what_links_for_apple_and_for_the_web() {
        let macs = ["aarch64-apple-darwin", "x86_64-apple-darwin"];
        for target in [macs[0], macs[1], "aarch64-apple-ios", "aarch64-apple-ios-sim", "wasm32-unknown-unknown"] {
            assert!(
                macs.iter().all(|mac| links_for(mac, None).is_ok() && links_for(mac, Some(target)).is_ok()),
                "{target}"
            );
        }
        for target in [
            "aarch64-unknown-linux-musl",
            "avr-none",
            "thumbv7em-none-eabi",
            "wasm32-unknown-emscripten",
            "wasm32-wasip1",
            "x86_64-pc-windows-gnu",
            "x86_64-unknown-linux-gnu",
            "x86_64-unknown-linux-musl",
        ] {
            let why = macs.map(|mac| links_for(mac, Some(target)).unwrap_err());
            assert!(why.iter().all(|it| it == &format!("we cannot describe what links for {target}")), "{why:?}");
        }
    }

    #[test]
    fn on_linux_we_only_know_what_links_for_the_machine_itself() {
        let (intel, arm) = ("x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu");
        assert!(links_for(intel, None).is_ok() && links_for(arm, Some(arm)).is_ok());
        for (host, target) in [
            (intel, Some(arm)),
            (intel, Some("aarch64-apple-darwin")),
            (intel, Some("i686-unknown-linux-gnu")),
            (intel, Some("wasm32-unknown-unknown")),
            ("x86_64-unknown-linux-musl", None),
        ] {
            assert!(links_for(host, target).unwrap_err().contains("what links for"), "{host} {target:?}");
        }
    }

    #[test]
    fn before_1_83_the_symbols_are_taken_away_by_whatever_is_called_strip() {
        let (xcode, mine) = (xcode(), with_a_program("strip"));
        let theirs = xcode.path().join("strip");
        fs::copy(mine.path().join("strip"), &theirs).unwrap();
        let strips = |host: &str, version: u32, option: &str, first: &Path| {
            let toolchain = Toolchain { identity: Digest::of(b""), host: host.into(), version, is_stable: true };
            let compile = Compile { settings: vec![option.into()], ..Compile::default() };
            let path = format!("{}:/usr/bin", first.display());
            strips(&compile, &toolchain, &environment(xcode.path(), &[("PATH", &path)]))
        };
        let mac = "aarch64-apple-darwin";
        for option in ["-Cstrip=symbols", "-Cstrip=debuginfo"] {
            let why = strips(mac, 82, option, mine.path()).unwrap_err();
            assert_eq!(why, format!("we cannot describe {}", mine.path().join("strip").display()));
            for apples in [Path::new("/nowhere"), xcode.path()] {
                assert_eq!(strips(mac, 82, option, apples), Ok(()), "{option} {}", apples.display());
            }
        }
        for (host, version, option) in [
            (mac, 82, "-Cstrip=none"),
            (mac, 82, "-Copt-level=3"),
            (mac, 83, "-Cstrip=symbols"),
            ("x86_64-unknown-linux-gnu", 82, "-Cstrip=symbols"),
        ] {
            assert_eq!(strips(host, version, option, mine.path()), Ok(()), "{host} 1.{version} {option}");
        }
    }

    #[test]
    fn who_links_nothing_does_not_depend_on_what_is_installed() {
        let (xcode, installed) = (xcode(), tempfile::tempdir().unwrap());
        let environment = environment(xcode.path(), &[("LIBRARY_PATH", installed.path().to_str().unwrap())]);
        let before = tools(&environment).unwrap();
        fs::write(installed.path().join("libz.a"), "!<arch>\n1").unwrap();
        assert_eq!(tools(&environment).unwrap(), before);
    }

    /// In the others there can be something that a script of this build has just made.
    #[test]
    fn only_what_is_in_the_usual_folder_can_come_from_somebody_else() {
        let (xcode, given) = (xcode(), tempfile::tempdir().unwrap());
        let install = |number: u32, text: &str| fs::write(given.path().join(format!("lib{number}.a")), text).unwrap();
        // So many that whoever looked would write it down.
        (0..200).for_each(|it| install(it, "!<arch>\n1"));
        let store = Store::open(&xcode.path().join("store")).unwrap();
        let (environment, build) =
            (environment(xcode.path(), &[(LIBRARIES, given.path().to_str().unwrap())]), Moment::now());
        let now = || {
            sleep(Duration::from_millis(20));
            identity(&environment, &Eyes::since(Some(build), &store)).unwrap()
        };
        let first = now();
        assert_eq!(now(), first);
        install(7, "!<arch>\n2");
        assert_ne!(now(), first);
    }

    #[test]
    fn where_it_looks_by_itself() {
        let searched = |given: &str| searched(given).map(|it| it.display().to_string()).collect::<Vec<_>>();
        assert_eq!(searched(""), ["/usr/local/lib"]);
        assert_eq!(searched("/usr/local/lib"), ["/usr/local/lib"]);
        assert_eq!(searched("/opt/lib"), ["/opt/lib", "/usr/local/lib"]);
        assert_eq!(searched("/opt/lib::lib"), ["/opt/lib", ".", "lib", "/usr/local/lib"]);
    }

    /// Apple's `git` gives these variables to a hook. With the first one the linker looks in the usual folder, and
    /// without it that depends on the second one and on the version of rustc.
    #[test]
    fn who_looks_in_the_usual_folder_only_counts_if_there_is_a_library_or_an_object() {
        let (xcode, usual) = (xcode(), tempfile::tempdir().unwrap());
        let sdk = xcode.path().join(SDK).display().to_string();
        let see = |it: &Path| libraries::installed(if it == Path::new(USUAL) { usual.path() } else { it });
        let all = || {
            let (library, sdk) = (("LIBRARY_PATH", "/usr/local/lib"), ("SDKROOT", sdk.as_str()));
            let given: [&[(&str, &str)]; 4] = [&[], &[sdk], &[library], &[library, sdk]];
            given.map(|it| on_a_mac(&environment(xcode.path(), it), see).unwrap().identity.to_string())
        };
        let alone = all();
        assert_eq!(BTreeSet::from(alone.clone()).len(), 1);
        fs::create_dir(usual.path().join("node_modules")).unwrap();
        fs::write(usual.path().join("README"), "it is not a library").unwrap();
        assert_eq!(all(), alone, "none of that is anything for `-l`");
        for name in ["libz.dylib", "libz.a", "z.o"] {
            fs::write(usual.path().join(name), "!<arch>\n1").unwrap();
            let now = all();
            assert!(BTreeSet::from(now.clone()).len() == 4 && !now.contains(&alone[0]), "{name}: {now:?}");
            fs::remove_file(usual.path().join(name)).unwrap();
        }
    }

    #[test]
    fn the_command_line_tools_have_another_layout() {
        let dir = tempfile::tempdir().unwrap();
        testing::tools(dir.path());
        assert!(with(dir.path(), &[]).is_ok());
    }

    #[test]
    fn with_a_file_of_settings_nobody_knows_what_it_does() {
        for name in ["clang.cfg", "clang++.cfg", "arm64-apple-darwin25.0.0-clang.cfg", "x86_64-apple-macosx11.0.cfg"] {
            let xcode = xcode();
            let file = xcode.path().join(TOOLS).join(name);
            fs::write(&file, "-L/opt/lib").unwrap();
            assert_eq!(with(xcode.path(), &[]), Err(format!("{} has more options for the linker", file.display())));
        }
        let xcode = xcode();
        fs::write(xcode.path().join(TOOLS).join("aarch64-swift-linux-musl-clang.cfg"), "-static").unwrap();
        assert!(with(xcode.path(), &[]).is_ok(), "Xcode brings that one");
    }

    #[test]
    fn what_we_cannot_describe_has_no_identity() {
        let (xcode, mine) = (xcode(), with_a_program("cc"));
        let path = format!("{}:/usr/bin", mine.path().display());
        assert!(with(xcode.path(), &[("PATH", &path)]).unwrap_err().contains(mine.path().to_str().unwrap()));
        assert!(with(xcode.path(), &[("PATH", "/nowhere")]).is_err());
        assert!(with(mine.path(), &[]).is_err());
        for name in ["TOOLCHAINS", "COMPILER_PATH", "CLANG_CONFIG_PATH"] {
            assert_eq!(with(xcode.path(), &[(name, "swift")]), Err(format!("{name} chooses the linker")));
        }
    }

    #[test]
    fn the_programs_behind_cc_are_known_with_their_libraries() {
        let dir = tempfile::tempdir().unwrap();
        testing::tools(dir.path());
        let bin = dir.path().canonicalize().unwrap().join("usr/bin");
        let programs = || programs(&environment(dir.path(), &[]));
        let all = ["ar", "clang", "libtool", "ranlib"].map(|it| bin.join(it));
        assert_eq!(programs().unwrap(), all);
        // One of them can be another one.
        fs::remove_file(bin.join("ranlib")).unwrap();
        std::os::unix::fs::symlink("libtool", bin.join("ranlib")).unwrap();
        assert_eq!(programs().unwrap(), all[..3]);
        testing::program(&bin.join("xcrun"), "1");
        assert_eq!(programs().unwrap().len(), 4);

        let loads = |name: &str| fs::write(bin.join("clang"), mach::small::loading(&[&[name]])).unwrap();
        loads("/usr/lib/libSystem.B.dylib");
        assert_eq!(programs().unwrap().len(), 4);
        loads("@rpath/libmore.dylib");
        assert!(programs().unwrap_err().contains("we do not know where it is"));
        testing::program(&bin.with_file_name("lib").join("libmore.dylib"), "1");
        assert!(programs().unwrap().ends_with(&[bin.with_file_name("lib").join("libmore.dylib")]));
        fs::write(bin.join("clang"), "#!/bin/sh\n").unwrap();
        assert!(programs().unwrap_err().contains("is no program"));
        fs::remove_file(bin.join("ar")).unwrap();
        assert!(programs().unwrap_err().contains("cannot be read"));
    }
}
