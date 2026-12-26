//! What links programs on Linux: the GCC of the distribution, with the `ld` of GNU or with the `rust-lld` of the
//! toolchain.
//!
//! rustc starts `cc` by its name. That is GCC, which starts `collect2`, and that one a linker. On some machines rustc
//! has it take its own `rust-lld`, which is part of the toolchain and counts there. If GCC does not want that, rustc
//! links again with the `ld` of the system, so that one always counts.
//!
//! Where GCC and `ld` look is not the same in any two distributions, so we ask them. Then all that is there counts by
//! its stamp: the programs that GCC starts, the files that every program begins and ends with, and each library.
//!
//! What we have read, to know what else changes something:
//!
//! - GCC 13.3: the variables and the `specs` files, with more options, in [`gcc.cc`][gcc], and where `ld` is looked for
//!   in [`collect2.cc`][collect2].
//! - GNU ld 2.42: [`ldmain.c`][ldmain], [`ldelf.c`][ldelf] (`LD_RUN_PATH` ends in the program) and
//!   [`plugin.c`][plugin].
//! - LLD 18: the variables that start with `LLD_`, in its [`Driver.cpp`][lld].
//!
//! A name of all of this says nothing of two things. The words of the messages can be in another language. And a
//! library can say by itself where the ones that it wants are. Whoever keeps a program [looks at that](super::wanted)
//! afterwards.
//!
//! Any other linker has no identity, and what it makes is not shared: Clang as `cc`, `mold`, `wild`, a script or
//! `ccache` in the place of GCC, and whatever is not where distributions have it, as in NixOS.
//!
//! [gcc]: https://github.com/gcc-mirror/gcc/blob/releases/gcc-13.3.0/gcc/gcc.cc#L4659
//! [collect2]: https://github.com/gcc-mirror/gcc/blob/releases/gcc-13.3.0/gcc/collect2.cc#L1046
//! [ldmain]: https://github.com/bminor/binutils-gdb/blob/binutils-2_42/ld/ldmain.c#L693
//! [ldelf]: https://github.com/bminor/binutils-gdb/blob/binutils-2_42/ld/ldelf.c#L1132
//! [plugin]: https://github.com/bminor/binutils-gdb/blob/binutils-2_42/bfd/plugin.c#L454
//! [lld]: https://github.com/llvm/llvm-project/blob/llvmorg-18.1.3/lld/ELF/Driver.cpp#L474

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use super::Linker;
use crate::arguments::Reason;
use crate::inputs::Environment;
use crate::installed::Eyes;
use crate::key::Key;
use crate::stamp::Stamp;
use crate::{libraries, search};

/// Where every distribution has them. What they load when they start is in the folders of libraries of the system.
const PROGRAMS: &str = "/usr/bin";

/// Variables that put another program or other options in the place of what we know.
const CHOOSE: [&str; 9] = [
    "COLLECT_GCC",
    "COLLECT_GCC_OPTIONS",
    "COLLECT_LTO_WRAPPER",
    "COMPILER_PATH",
    "GCC_COMPARE_DEBUG",
    "GCC_EXEC_PREFIX",
    "LD_AUDIT",
    "LD_PRELOAD",
    "LPATH",
];

/// How the names start of the others that mean something to GCC or to a linker. Those of packages are only in the GCC
/// of Ubuntu.
const FAMILIES: [&str; 9] = [
    "COLLECT_",
    "DEB_BUILD_OPTIONS",
    "ELF_PACKAGE_METADATA",
    "GCC_",
    "GNUTARGET",
    "LDEMULATION",
    "LD_",
    "LLD_",
    "NO_PACKAGE_METADATA",
];

/// Folders with libraries, for the linker and for the loader of the system. `ld` reads the second one too. What is in
/// them counts, and not what they are called.
const LIBRARIES: &str = "LIBRARY_PATH";
const LOADED: &str = "LD_LIBRARY_PATH";

/// Folders that end in the program, for the loader. `ld` looks there too for the libraries that others want.
const RUN: &str = "LD_RUN_PATH";

/// The variables that say where to look for a program or a library.
const WHERE: [&str; 4] = ["PATH", LIBRARIES, LOADED, RUN];

/// Where `ld` finds the libraries that other libraries want.
const LOADER: [&str; 3] = ["/etc/ld.so.cache", "/etc/ld.so.conf", "/etc/ld.so.conf.d"];

/// What is written there is loaded into every program, as with `LD_PRELOAD`.
const PRELOADED: &str = "/etc/ld.so.preload";

/// Programs that `collect2` would take before any `ld`. Nobody has them but whoever builds GCC.
const BEFORE_LD: [&str; 2] = ["collect-ld", "real-ld"];

/// All that takes part in linking.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Tools {
    /// GCC, `ld`, and what says where the libraries of others are.
    files: Vec<PathBuf>,
    /// Folders with programs and plugins that they start or load.
    programs: Vec<PathBuf>,
    /// Folders where they look for libraries, in order.
    libraries: Vec<PathBuf>,
    /// The variables that this GCC puts in what it tells the linker. Distributions add some.
    variables: Vec<String>,
}

/// The digest of the linker that rustc would run, with the libraries that it finds by itself. `eyes` see what is in a
/// folder of the system and hear what the programs answer, and may have it from somebody of the same build.
pub(super) fn identity(environment: &Environment, eyes: &Eyes) -> Result<Linker, Reason> {
    if let Some(name) = CHOOSE.iter().find(|it| environment.contains_key(**it)) {
        return Err(format!("{name} chooses the linker"));
    }
    let given = |name: &str| environment.get(name).map(String::as_str).unwrap_or_default();
    let is_of_system = |folder: &Path| {
        let is_given = |name| folders(given(name)).any(|it| folder.starts_with(it));
        folder.starts_with("/usr") && ![LIBRARIES, LOADED, RUN].into_iter().any(is_given)
    };
    let see = |folder: &Path| if is_of_system(folder) { eyes.at(folder) } else { libraries::installed(folder) };
    let mut key = Key::new("GNU linker and libraries");
    for (name, value) in environment.iter().filter(|(name, _)| counts(name)) {
        key.add(name, value);
    }
    if given(LOADED).contains([';', '$']) {
        return Err(format!("{LOADED} has folders that only the loader understands"));
    }
    if given(RUN).contains('$') {
        return Err(format!("{RUN} has folders that depend on who looks"));
    }
    let tools = match question(environment) {
        Some(question) => eyes.told(question, || Tools::find(environment))?,
        None => Tools::find(environment)?,
    };
    for name in &tools.variables {
        key.add(name, given(name));
    }
    key.add("tools", &tools.digest(see)?.to_string());
    Ok(Linker { identity: key.digest(), folders: tools.folders() })
}

/// Whether a variable changes what the linker does, besides where it looks.
fn counts(name: &str) -> bool {
    name != LOADED && FAMILIES.iter().any(|it| name.starts_with(it))
}

/// What decides where [`Tools`] are, but for what is installed. Nothing if it also depends on the folder where they
/// start.
fn question(environment: &Environment) -> Option<Key> {
    let mut question = Key::new("where GCC and ld look");
    for (name, value) in environment.iter().filter(|(name, _)| counts(name) || WHERE.contains(&name.as_str())) {
        if WHERE.contains(&name.as_str()) && folders(value).any(Path::is_relative) {
            return None;
        }
        question.add(name, value);
    }
    Some(question)
}

/// The folders in a variable. An empty name is the folder where the program runs.
fn folders(list: &str) -> impl Iterator<Item = &Path> {
    let all = list.split(':').filter(move |_| !list.is_empty());
    all.map(|it| if it.is_empty() { "." } else { it }).map(Path::new)
}

impl Tools {
    fn find(environment: &Environment) -> Result<Self, Reason> {
        if fs::metadata(PRELOADED).is_ok_and(|it| it.len() > 0) {
            return Err(format!("{PRELOADED} puts more code in the linker"));
        }
        let cc = search::find(Path::new("cc"), environment).ok_or("there is no cc")?;
        of_the_distribution(&cc, |name| name.contains("gcc"))?;
        let said = ask(&cc, &["-v", "-print-search-dirs"], environment)?;
        let (mut programs, mut libraries) = said_by_gcc(&said).ok_or_else(|| unknown(&cc))?;
        if let Some(other) =
            BEFORE_LD.iter().flat_map(|it| programs.iter().map(move |at| at.join(it))).find(|it| it.exists())
        {
            return Err(unknown(&other));
        }

        // If GCC has none of its own, it takes the first one in the path.
        let ld = Path::new("ld");
        let own = programs.iter().map(|it| it.join(ld)).find(|it| it.exists());
        let ld = own.or_else(|| search::find(ld, environment)).ok_or("there is no ld")?;
        of_the_distribution(&ld, |name| name == "ld" || name.ends_with("-ld") || name.ends_with("ld.bfd"))?;
        if !["", "/"].contains(&ask(&ld, &["--print-sysroot"], environment)?.trim()) {
            return Err(unknown(&ld));
        }
        libraries.extend(said_by_ld(&ask(&ld, &["--verbose"], environment)?).ok_or_else(|| unknown(&ld))?);
        for name in [LOADED, RUN] {
            let given = environment.get(name).map(String::as_str).unwrap_or_default();
            libraries.extend(folders(given).map(PathBuf::from));
        }
        // `ld` loads all that is in there. Next to which of the libraries that is, each distribution decides.
        programs.extend(libraries.iter().map(|it| it.join("bfd-plugins")));
        libraries.extend(for_the_loader(Path::new("/etc"))?);

        // The loader takes a library from there before the same one of the folder, if this processor can run it.
        for folder in libraries.iter().map(|it| it.join("glibc-hwcaps")) {
            let kinds = libraries::names_in(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
            programs.extend(kinds.unwrap_or_default().iter().map(|it| folder.join(it)));
        }

        // `libgcc_s.so` is a text that names `libgcc_s.so.1`. If that is not next to it, both linkers look for it where
        // they run before they look in any other folder.
        libraries.push(".".into());
        let variables = said_in_specs(&ask(&cc, &["-dumpspecs"], environment)?);
        let mut files = vec![cc, ld];
        // With `-flto` in C, GCC compiles when it links, and has this one make the objects.
        if let Some(assembler) = search::find(Path::new("as"), environment) {
            of_the_distribution(&assembler, |name| name == "as" || name.ends_with("-as"))?;
            files.push(assembler);
        }
        // Some compilers take this one, if they do not come with one of their own.
        files.extend(search::find(Path::new("ld.lld"), environment));
        files.extend(LOADER.map(PathBuf::from));
        Ok(Self { files, programs, libraries, variables })
    }

    /// The digest of all of them, given how to look at a folder with libraries.
    fn digest(&self, look: impl Fn(&Path) -> io::Result<Digest>) -> Result<Digest, Reason> {
        let mut key = Key::new("GNU tools");
        for file in &self.files {
            key.add(&file.to_string_lossy(), &stamp(file));
        }
        for folder in &self.programs {
            let unreadable = |error| format!("{} cannot be read: {error}", folder.display());
            key.add("programs", &folder.to_string_lossy());
            for name in libraries::names_in(folder).map_err(unreadable)?.unwrap_or_default() {
                key.add(&name, &stamp(&folder.join(&name)));
            }
        }
        for folder in self.folders() {
            let digest = look(&folder).map_err(|error| format!("{} cannot be read: {error}", folder.display()))?;
            key.add("libraries", &digest.to_string());
        }
        Ok(key.digest())
    }

    /// The folders with libraries that are there. The same one comes several times, under several names, and the first
    /// one decides.
    fn folders(&self) -> Vec<PathBuf> {
        let mut folders = Vec::new();
        for folder in self.libraries.iter().filter_map(|it| fs::canonicalize(it).ok()) {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }
}

/// The folders where the loader of the system looks, and `ld` for the libraries that other libraries want. Those can
/// say that they use something of the program, and then it is in what comes out. `etc` is where the system has its
/// settings.
fn for_the_loader(etc: &Path) -> Result<Vec<PathBuf>, Reason> {
    let more = etc.join("ld.so.conf.d");
    let unreadable = |error| format!("{} cannot be read: {error}", more.display());
    let names = libraries::names_in(&more).map_err(unreadable)?.unwrap_or_default();
    let mut folders = Vec::new();
    let ours = names.iter().filter(|it| it.ends_with(".conf"));
    for file in ours.map(|it| more.join(it)).chain([etc.join("ld.so.conf")]) {
        let text = fs::read(&file).map(|it| String::from_utf8_lossy(&it).into_owned()).unwrap_or_default();
        for line in text.lines().filter_map(|it| it.split('#').next()).map(str::trim).filter(|it| !it.is_empty()) {
            let usual = [more.join("*.conf").display().to_string(), "ld.so.conf.d/*.conf".into()];
            match line.strip_prefix("include").map(str::trim) {
                Some(files) if usual.iter().any(|it| it == files) => {}
                None if line.starts_with('/') && !line.contains([' ', '\t', ',', ':', '=']) => {
                    folders.push(line.into())
                }
                _ => return Err(format!("we do not know what {} says", file.display())),
            }
        }
    }
    Ok(folders)
}

/// How a file is that nobody reads. It can be missing.
fn stamp(file: &Path) -> String {
    format!("{:?}", Stamp::of(file).ok())
}

fn unknown(program: &Path) -> Reason {
    format!("we cannot describe the linker {}", program.display())
}

/// Makes sure that a program is where distributions have theirs, under a name that says what it is, and no script. The
/// name is that of the file that all the links lead to.
fn of_the_distribution(program: &Path, is_its_name: impl Fn(&str) -> bool) -> Result<(), Reason> {
    let is_one = || -> io::Result<bool> {
        let real = fs::canonicalize(program)?;
        let mut start = [0; 4];
        File::open(&real)?.read_exact(&mut start)?;
        let has_its_name = real.file_name().and_then(|it| it.to_str()).is_some_and(is_its_name);
        Ok(start == *b"\x7fELF" && has_its_name && real.parent() == Some(Path::new(PROGRAMS)))
    };
    if is_one().unwrap_or(false) { Ok(()) } else { Err(unknown(program)) }
}

/// What a program says of itself, in English, in the environment that it will have.
fn ask(program: &Path, words: &[&str], environment: &Environment) -> Result<String, Reason> {
    let mut command = Command::new(program);
    command.args(words).env_clear().envs(environment).env("LC_ALL", "C").env_remove("LANGUAGE");
    let output = command.output().map_err(|error| format!("{} did not start: {error}", program.display()))?;
    if !output.status.success() {
        return Err(unknown(program));
    }
    let text = [output.stderr, output.stdout].concat();
    String::from_utf8(text).map_err(|_| unknown(program))
}

/// Where GCC looks for programs and for libraries. Nothing if it is no GCC, or has more options from a file.
fn said_by_gcc(said: &str) -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
    let list = |name: &str| {
        let list = said.lines().find_map(|it| it.strip_prefix(name)?.strip_prefix(": ="))?;
        Some(folders(list).map(PathBuf::from).collect::<Vec<_>>())
    };
    let is_plain = said.lines().any(|it| it == "Using built-in specs.") && !said.contains("Reading specs from");
    if is_plain { Some((list("programs")?, list("libraries")?)) } else { None }
}

/// The variables that the rules of GCC ask for: `%:getenv(NAME /more)`.
fn said_in_specs(said: &str) -> Vec<String> {
    let asked = said.split("getenv(").skip(1);
    asked.filter_map(|it| it.split([' ', ')']).find(|it| !it.is_empty())).map(str::to_owned).collect()
}

/// Where `ld` looks for libraries when nobody says it. Nothing if it is not the one of GNU, or takes its rules from a
/// file.
fn said_by_ld(said: &str) -> Option<Vec<PathBuf>> {
    let is_plain = said.starts_with("GNU ld ") && said.contains("using internal linker script:");
    let folders = said.split("SEARCH_DIR(\"").skip(1).filter_map(|it| it.split('"').next());
    // This sign is where the root of another system would be.
    let folders: Vec<_> = folders.map(|it| PathBuf::from(it.trim_start_matches('='))).collect();
    if is_plain && !folders.is_empty() { Some(folders) } else { None }
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;
    use std::time::Duration;

    use tempfile::TempDir;

    use super::*;

    /// A machine with a GCC, an `ld` and some libraries.
    fn machine() -> (TempDir, Tools) {
        let dir = tempfile::tempdir().unwrap();
        for file in ["bin/cc", "bin/ld", "gcc/collect2", "lib/libc.a", "lib/crt1.o", "more/libz.so"] {
            write(&dir, file, "!<arch>\n1");
        }
        let path = |name: &str| dir.path().join(name);
        let tools = Tools {
            files: vec![path("bin/cc"), path("bin/ld")],
            programs: vec![path("gcc"), path("plugins"), path("nowhere")],
            libraries: vec![path("lib"), path("more"), path("lib/../lib"), path("nowhere")],
            variables: Vec::new(),
        };
        sleep(Duration::from_millis(20));
        (dir, tools)
    }

    fn write(dir: &TempDir, file: &str, text: &str) {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn whatever_somebody_updates_makes_another_linker() {
        for file in [
            "bin/cc",
            "bin/ld",
            "gcc/collect2",
            "gcc/lto1",
            "plugins/liblto.so",
            "lib/libc.a",
            "lib/crt1.o",
            "lib/libnew.so.2",
            "lib/specs",
            "more/libz.so",
        ] {
            let (dir, tools) = machine();
            let before = tools.digest(libraries::installed).unwrap();
            assert_eq!(tools.digest(libraries::installed).unwrap(), before);
            write(&dir, file, "!<arch>\n2");
            assert_ne!(tools.digest(libraries::installed).unwrap(), before, "{file}");
        }
    }

    #[test]
    fn the_first_folder_with_a_library_decides() {
        let (_dir, mut tools) = machine();
        let before = tools.digest(libraries::installed).unwrap();
        tools.libraries.truncate(2);
        assert_eq!(tools.digest(libraries::installed).unwrap(), before, "the others are the same, or are not there");
        tools.libraries.reverse();
        assert_ne!(tools.digest(libraries::installed).unwrap(), before);
    }

    #[test]
    fn gcc_says_where_it_looks() {
        let said = "Using built-in specs.\nCOLLECT_GCC=cc\ninstall: /usr/lib/gcc/x/13/\n\
                    programs: =/usr/libexec/gcc/x/13/:/usr/lib/gcc/x/\nlibraries: =/usr/lib/gcc/x/13/::/lib/\n";
        let paths = |all: &[&str]| all.iter().map(PathBuf::from).collect::<Vec<_>>();
        let expected =
            (paths(&["/usr/libexec/gcc/x/13/", "/usr/lib/gcc/x/"]), paths(&["/usr/lib/gcc/x/13/", ".", "/lib/"]));
        assert_eq!(said_by_gcc(said), Some(expected));
        assert_eq!(said_by_gcc(&said.replace("Using built-in specs.", "Reading specs from /opt/specs")), None);
        assert_eq!(said_by_gcc(&format!("Reading specs from /opt/specs\n{said}")), None, "it reads two of them");
        assert_eq!(said_by_gcc("Ubuntu clang version 18.1.3\nprograms: =/usr/bin\nlibraries: =/lib\n"), None);
    }

    #[test]
    fn gcc_says_which_variables_it_reads() {
        let specs = "*link:\n%{!r:--build-id} %:getenv(PACKAGE_NOTE /x) %{pie:%:getenv( OTHER )}\n";
        assert_eq!(said_in_specs(specs), ["PACKAGE_NOTE", "OTHER"]);
        assert!(said_in_specs("*link:\n%{shared:-shared}\n").is_empty());
    }

    #[test]
    fn the_loader_has_folders_in_its_settings() {
        let dir = tempfile::tempdir().unwrap();
        let said = |text: &str| {
            write(&dir, "ld.so.conf", text);
            for_the_loader(dir.path())
        };
        assert_eq!(for_the_loader(dir.path()), Ok(Vec::new()));
        write(&dir, "ld.so.conf.d/more.conf", "# more\n/opt/more # and why\n\n");
        write(&dir, "ld.so.conf.d/other.conf", "/opt/other\n");
        let all = ["/opt/more", "/opt/other", "/opt/one"].map(PathBuf::from).to_vec();
        assert_eq!(said("include ld.so.conf.d/*.conf\n/opt/one\n"), Ok(all));
        for text in ["include /opt/*.conf\n", "hwcap 1 nosegneg\n", "/opt/one:/opt/two\n"] {
            assert!(said(text).unwrap_err().contains("we do not know"), "{text}");
        }
    }

    #[test]
    fn ld_says_where_it_looks() {
        let said = "GNU ld (GNU Binutils) 2.42\n  Supported emulations:\n   elf_x86_64\nusing internal linker script:\n\
                    ======\nENTRY(_start)\nSEARCH_DIR(\"=/usr/local/lib\"); SEARCH_DIR(\"/lib64\");\nSECTIONS\n";
        assert_eq!(said_by_ld(said), Some(vec!["/usr/local/lib".into(), "/lib64".into()]));
        assert_eq!(said_by_ld(&said.replace("using internal linker script:", "opened script file x")), None);
        assert_eq!(said_by_ld("mold 2.40 (compatible with GNU ld)\n"), None);
        assert_eq!(said_by_ld("GNU gold (GNU Binutils 2.42) 1.16\n"), None);
    }

    /// Whoever comes later in a build gets the answers of the first one that asks the same.
    #[test]
    fn whoever_looks_in_other_places_asks_something_else() {
        let asked = |variables: &[(&str, &str)]| {
            let all = variables.iter().map(|(name, value)| (name.to_string(), value.to_string()));
            question(&all.collect()).unwrap().digest()
        };
        let usual = asked(&[(LIBRARIES, "/one"), ("PATH", "/usr/bin")]);
        assert_eq!(asked(&[("EDITOR", "vi"), (LIBRARIES, "/one"), ("PATH", "/usr/bin")]), usual);
        assert_ne!(asked(&[(LIBRARIES, "/two"), ("PATH", "/usr/bin")]), usual);
        assert_ne!(asked(&[(LIBRARIES, "/one"), ("PATH", "/bin")]), usual);
        assert_ne!(asked(&[("GCC_COLORS", ""), (LIBRARIES, "/one"), ("PATH", "/usr/bin")]), usual);
    }

    /// These ask the machine where the tests run, which has to have what distributions have.
    #[cfg(target_os = "linux")]
    mod here {
        use std::os::unix::fs::{PermissionsExt, symlink};

        use chispa_store::Store;

        use super::*;
        use crate::stamp::Moment;

        fn with(more: &[(&str, &str)]) -> Result<Digest, Reason> {
            let usual = [("PATH", "/nowhere:/usr/bin:/bin")];
            let environment = usual.iter().chain(more).map(|(name, value)| (name.to_string(), value.to_string()));
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(&dir.path().join("store")).unwrap();
            identity(&environment.collect(), &Eyes::of_ones_own(&store)).map(|it| it.identity)
        }

        #[test]
        fn the_linker_of_this_machine_can_be_described() {
            let first = with(&[]).unwrap();
            assert_eq!(with(&[("EDITOR", "vi"), ("LANG", "es_ES.UTF-8")]), Ok(first));
        }

        /// If one of these were not there, an update of it would change nothing.
        #[test]
        fn all_that_takes_part_in_linking_is_among_the_tools() {
            let dir = tempfile::tempdir().unwrap();
            write(&dir, "glibc-hwcaps/x86-64-v3/libz.so.1", "");
            let variables = [("PATH", "/usr/bin:/bin"), (RUN, dir.path().to_str().unwrap())];
            let environment = variables.map(|(name, value)| (name.to_owned(), value.to_owned())).into();
            let tools = Tools::find(&environment).unwrap();
            for name in ["cc", "ld", "as"].iter().chain(&LOADER) {
                assert!(tools.files.iter().any(|it| it.ends_with(name)), "{name} is not in {:?}", tools.files);
            }
            for name in ["bfd-plugins", "glibc-hwcaps/x86-64-v3"] {
                assert!(tools.programs.contains(&dir.path().join(name)), "{name} is not in {:?}", tools.programs);
            }
            let said = said_by_ld(&ask(Path::new("ld"), &["--verbose"], &environment).unwrap()).unwrap();
            for folder in said.into_iter().chain(for_the_loader(Path::new("/etc")).unwrap()) {
                assert!(tools.libraries.contains(&folder), "{} is not there", folder.display());
            }
        }

        #[test]
        fn what_is_in_a_folder_for_the_loader_is_part_of_it() {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().display().to_string();
            for name in [LOADED, RUN] {
                let before = with(&[(name, &folder)]).unwrap();
                fs::write(dir.path().join(format!("{name}.so")), "\0").unwrap();
                assert!(with(&[(name, &folder)]).is_ok_and(|it| it != before), "{name}");
                assert!(with(&[(name, "$ORIGIN")]).is_err(), "{name}");
            }
        }

        #[test]
        fn variables_that_change_what_it_does_are_part_of_it() {
            // This one says nothing to them, and comes before the others.
            let cargo = ("CARGO", "/usr/bin/cargo");
            let first = with(&[cargo]).unwrap();
            for name in [
                "COLLECT_NO_DEMANGLE",
                "ELF_PACKAGE_METADATA",
                "GNUTARGET",
                "LD_BIND_NOW",
                "LD_RUN_PATH",
                "LLD_VERSION",
                "NO_PACKAGE_METADATA",
            ] {
                assert!(with(&[cargo, (name, "elf64-little")]).is_ok_and(|it| it != first), "{name}");
            }
            for name in CHOOSE {
                assert_eq!(with(&[(name, "/opt")]), Err(format!("{name} chooses the linker")));
            }
        }

        #[test]
        fn a_library_in_a_folder_that_somebody_names_counts() {
            for name in [LIBRARIES, LOADED] {
                let dir = tempfile::tempdir().unwrap();
                let now = || with(&[(name, dir.path().to_str().unwrap())]).unwrap();
                write(&dir, "libz.a", "!<arch>\n1");
                let first = now();
                assert_eq!(now(), first);
                sleep(Duration::from_millis(20));
                write(&dir, "libz.a", "!<arch>\n2");
                assert_ne!(now(), first, "{name}");
            }
        }

        /// The answers of the first one are for all that look in the same places.
        #[test]
        fn a_build_asks_once_for_all_that_it_links() {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(&dir.path().join("store")).unwrap();
            let build = Moment::now();
            let with = |more: &[(&str, &str)], build: Option<Moment>| {
                sleep(Duration::from_millis(20));
                let usual = [("PATH", "/nowhere:/usr/bin:/bin")];
                let environment = usual.iter().chain(more).map(|(name, value)| (name.to_string(), value.to_string()));
                let environment: Environment = environment.collect();
                let key = question(&environment).map(Key::digest);
                let known = || key.map_or(0, |it| store.records::<serde_json::Value>(&it).len());
                let before = known();
                (identity(&environment, &Eyes::since(build, &store)).unwrap().identity, known() > before)
            };
            let (first, is_new) = with(&[], Some(build));
            assert!(is_new);
            let own_eyes = with(&[], None);
            assert_eq!(own_eyes, (first, false));
            let another_crate = [("CARGO_PKG_NAME", "leaf"), ("OUT_DIR", "/w/out")];
            assert_eq!(with(&another_crate, Some(build)), (first, false));
            for name in [LIBRARIES, RUN] {
                assert!(with(&[(name, "/usr/lib")], Some(build)).1, "with {name} they look in other folders");
                assert!(!with(&[(name, "lib:/usr/lib")], Some(build)).1, "that is not the same folder for every crate");
            }
        }

        #[test]
        fn what_only_the_loader_understands_has_no_identity() {
            for folders in ["/opt/a;/opt/b", "$ORIGIN/lib"] {
                assert!(with(&[(LOADED, folders)]).unwrap_err().contains("only the loader"), "{folders}");
            }
        }

        #[test]
        fn more_options_from_a_file_are_not_understood() {
            let dir = tempfile::tempdir().unwrap();
            let own = Command::new("/usr/bin/cc").arg("-dumpspecs").output().unwrap().stdout;
            fs::write(dir.path().join("specs"), own).unwrap();
            assert!(with(&[(LIBRARIES, dir.path().to_str().unwrap())]).unwrap_err().contains("cannot describe"));
        }

        #[test]
        fn another_program_in_the_place_of_gcc_or_ld_has_no_identity() {
            for name in ["cc", "ld"] {
                let dir = tempfile::tempdir().unwrap();
                let (path, at) = (format!("{}:/usr/bin", dir.path().display()), dir.path().join(name));
                fs::write(&at, format!("#!/bin/sh\nexec /usr/bin/{name} \"$@\"\n")).unwrap();
                fs::set_permissions(&at, fs::Permissions::from_mode(0o755)).unwrap();
                assert_eq!(with(&[("PATH", &path)]), Err(unknown(&at)), "a script");
                fs::remove_file(&at).unwrap();
                symlink("/usr/bin/env", &at).unwrap();
                assert_eq!(with(&[("PATH", &path)]), Err(unknown(&at)), "another name");
            }
            assert_eq!(with(&[("PATH", "/nowhere")]), Err("there is no cc".into()));
        }
    }
}
