//! The linker of the system, and everything that changes what it does besides its command line.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};

use serde::{Deserialize, Serialize};

use crate::stamp::Stamp;
use crate::{Reason, Stable};

/// The only one that we know: it finds Xcode and runs its compiler, which runs its linker.
pub(crate) const CC: &str = "/usr/bin/cc";

/// Where Xcode is, unless a variable says something else.
const SELECTED: &str = "/var/db/xcode_select_link";

/// Variables of the person that rustc passes on, and Apple's tools read.
const PASSED: [&str; 2] = ["DEVELOPER_DIR", "MACOSX_DEPLOYMENT_TARGET"];

/// Those that rustc sets for them.
const SET: [&str; 3] = ["LC_ALL", SDK, "ZERO_AR_DATE"];
const SDK: &str = "SDKROOT";

/// How the variables start that are for whoever works on those tools. Any of them can change a link.
const REFUSED: [&str; 7] = ["CCC_", "CLANG_", "COMPILER_PATH", "LD_", "LIBRARY_PATH", "RC_", "TOOLCHAINS"];

/// Apple's programs for developers give this to all that they start, as `git` to a hook. It does not say how to link,
/// but the linker [looks in one folder more](crate::natives::Folders). [`CC`] is one of those programs too, but it only
/// does so if nobody says where the SDK is.
pub(crate) const ADDED: (&str, &str) = ("LIBRARY_PATH", "/usr/local/lib");

/// The variables of a process that are text.
pub type Environment = BTreeMap<String, String>;

/// Two equal ones do the same with the same command line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Linker {
    /// The variables that it reads, those that are not there included.
    variables: BTreeMap<String, Option<String>>,
    /// Its programs and the description of the SDK. Their files only change when somebody installs another version.
    files: Vec<(PathBuf, Stamp)>,
}

impl Linker {
    pub fn new(program: &Path, environment: &Environment) -> Result<Self, Reason> {
        if !cfg!(target_os = "macos") || program != Path::new(CC) {
            return Err(format!("we only know {CC} of macOS, and not {}", program.display()));
        }
        // Linux has one that starts like the others, and people take their variables with them.
        let is_refused = |it: &str| it != "LD_LIBRARY_PATH" && REFUSED.iter().any(|start| it.starts_with(start));
        let says_something = |(name, value): &(&String, &String)| (name.as_str(), value.as_str()) != ADDED;
        if let Some((name, _)) = environment.iter().filter(says_something).find(|it| is_refused(it.0)) {
            return Err(format!("we do not know what {name} does to the linker"));
        }
        let variables = PASSED.into_iter().chain(SET).map(|it| (it.to_owned(), environment.get(it).cloned()));
        let variables: BTreeMap<_, _> = variables.collect();
        let folder = |name: &str| environment.get(name).map(PathBuf::from);
        let xcode = folder("DEVELOPER_DIR").or_else(|| fs::read_link(SELECTED).ok()).ok_or("Xcode is not selected")?;
        // The compiler takes no notice of a path that depends on where it is, and looks for another one.
        let sdk = folder(SDK).filter(|it| it.is_absolute()).ok_or("rustc does not say where the SDK is")?;
        let sdk = sdk.join("SDKSettings.json");
        // Xcode has one layout and the command line tools have another.
        for tools in ["Toolchains/XcodeDefault.xctoolchain/usr/bin", "usr/bin"].map(|it| xcode.join(it)) {
            let files = [CC.into(), tools.join("clang"), tools.join("ld"), sdk.clone()];
            let files: io::Result<_> = files.into_iter().map(|it| Ok((Stamp::of(&it)?, it))).collect();
            if let Ok(files) = files {
                let files: Vec<(Stamp, PathBuf)> = files;
                return Ok(Self { variables, files: files.into_iter().map(|(stamp, it)| (it, stamp)).collect() });
            }
        }
        Err(format!("there is no linker in {}, or no SDK in {}", xcode.display(), sdk.display()))
    }

    /// Says why rustc would not run this same linker now, given what is in the environment of rustc.
    pub fn check(&self, environment: &Environment) -> Result<(), Reason> {
        if environment.get(SDK).is_some_and(|now| self.variable(SDK) != Some(now)) {
            return Err("somebody has chosen another SDK".into());
        }
        let mut environment = environment.clone();
        for name in SET {
            match self.variable(name) {
                Some(value) => environment.insert(name.into(), value.into()),
                None => environment.remove(name),
            };
        }
        if Self::new(Path::new(CC), &environment)? != *self {
            return Err("the linker or the SDK is not the one that it was".into());
        }
        Ok(())
    }

    /// A text that is the same as long as nobody installs another one.
    pub fn identity(&self) -> String {
        format!("{:?}", self.files)
    }

    /// The folder of the SDK, with the libraries of the system.
    pub fn sdk(&self) -> &Path {
        self.variable(SDK).map_or(Path::new("/nowhere"), Path::new)
    }

    /// The value of a variable, if it had one. Somebody has read this from a file, so it can lack anything.
    fn variable(&self, name: &str) -> Option<&str> {
        self.variables.get(name)?.as_deref()
    }

    /// Links, and keeps what the linker says. `desk` is a folder for its report.
    pub fn link(&self, stable: Stable, args: &[String], desk: &Path) -> io::Result<Linked> {
        let report = desk.join("report");
        let mut compiler = self.compiler(stable.environment);
        compiler.args(args).args(report_in(&report));
        Linked::new((stable.run)(compiler)?, &report)
    }

    /// The compiler, with the variables of rustc and those that it had, and none of ours.
    fn compiler(&self, environment: &Environment) -> Command {
        let mut environment = environment.clone();
        for (name, value) in &self.variables {
            match value {
                Some(value) => environment.insert(name.clone(), value.clone()),
                None => environment.remove(name),
            };
        }
        let mut command = Command::new(CC);
        command.env_clear().envs(environment);
        command
    }
}

/// What came out of a link that ran to its end.
#[derive(Debug)]
pub(crate) struct Linked {
    pub output: Output,
    /// Every file that the linker read, if it worked.
    pub read: Vec<PathBuf>,
}

impl Linked {
    /// What came out of a linker that leaves a report in this file.
    fn new(output: Output, report: &Path) -> io::Result<Self> {
        let read = if output.status.success() { files_read(&fs::read(report)?) } else { Vec::new() };
        Ok(Self { output, read })
    }

    /// What comes out of our own linker, which says nothing.
    pub fn by_ours(read: Vec<PathBuf>) -> Self {
        let output = Output { status: ExitStatus::default(), stdout: Vec::new(), stderr: Vec::new() };
        Self { output, read }
    }

    /// Every file has to be one that the command line gives by its path, or a library that the system loads. The SDK
    /// only describes those. With any other, we do not know what came out.
    pub fn check(&self, args: &[String], linker: &Linker) -> Result<(), Reason> {
        let is_loaded = |it: &Path| it.starts_with(linker.sdk()) && it.extension().is_some_and(|it| it == "tbd");
        let given: HashSet<_> = args.iter().map(Path::new).collect();
        let is_known = |it: &&PathBuf| is_loaded(it) || given.contains(it.as_path());
        match self.read.iter().find(|it| !is_known(it)) {
            Some(file) => Err(format!("the linker found {} by itself", file.display())),
            None => Ok(()),
        }
    }

    /// What the linker says when it does not work, in one line.
    pub fn complaint(&self) -> String {
        let text = String::from_utf8_lossy(&self.output.stderr);
        let lines = text.lines().filter(|it| !it.contains("warning:")).map(str::trim);
        lines.collect::<Vec<_>>().join(" ").chars().take(500).collect()
    }
}

/// Words for the linker itself, as its compiler wants them. Unlike the way of rustc, any letter can be in them.
pub(crate) fn for_ld(words: &[&str]) -> Vec<String> {
    words.iter().flat_map(|it| ["-Xlinker".to_owned(), it.to_string()]).collect()
}

/// The words that ask the linker for a report of what it reads.
fn report_in(file: &Path) -> Vec<String> {
    for_ld(&["-dependency_info", &file.to_string_lossy()])
}

/// The files that the linker says that it read. Each entry of its report is a letter, a path and a zero.
fn files_read(report: &[u8]) -> Vec<PathBuf> {
    const READ: u8 = 0x10;
    let entries = report.split(|it| *it == 0).filter_map(|it| it.split_first());
    entries.filter(|(kind, _)| **kind == READ).map(|(_, path)| OsStr::from_bytes(path).into()).collect()
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::thread::sleep;
    use std::time::Duration;

    use tempfile::TempDir;

    use super::*;
    use crate::testing::{self, object, run, stable};

    const TOOLS: &str = "Toolchains/XcodeDefault.xctoolchain/usr/bin";

    /// Something that looks like Xcode.
    fn xcode() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in [&format!("{TOOLS}/clang"), &format!("{TOOLS}/ld"), "sdk/SDKSettings.json"] {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "1").unwrap();
        }
        sleep(Duration::from_millis(20));
        dir
    }

    /// The variables of the linker when rustc runs it, with some more.
    fn variables(xcode: &TempDir, more: &[(&str, &str)]) -> Environment {
        let (xcode, sdk) = (xcode.path().display().to_string(), xcode.path().join("sdk").display().to_string());
        let usual = [("DEVELOPER_DIR", xcode.as_str()), (SDK, &sdk), ("LC_ALL", "C"), ("ZERO_AR_DATE", "1")];
        usual.iter().chain(more).map(|(name, value)| (name.to_string(), value.to_string())).collect()
    }

    fn linker(xcode: &TempDir, more: &[(&str, &str)]) -> Result<Linker, Reason> {
        Linker::new(Path::new(CC), &variables(xcode, more))
    }

    #[test]
    fn it_is_the_same_until_one_of_its_files_changes() {
        for file in [&format!("{TOOLS}/clang"), &format!("{TOOLS}/ld"), "sdk/SDKSettings.json"] {
            let xcode = xcode();
            let before = linker(&xcode, &[]).unwrap();
            assert_eq!(linker(&xcode, &[("EDITOR", "vi")]).unwrap(), before);
            assert_eq!(before.check(&variables(&xcode, &[])), Ok(()));
            fs::write(xcode.path().join(file), "2").unwrap();
            assert_ne!(linker(&xcode, &[]).unwrap(), before, "{file}");
            assert!(before.check(&variables(&xcode, &[])).is_err());
        }
    }

    #[test]
    fn what_rustc_sets_is_remembered() {
        let xcode = xcode();
        let linker = linker(&xcode, &[]).unwrap();
        let mut environment = variables(&xcode, &[("LC_ALL", "es_ES.UTF-8")]);
        environment.remove(SDK);
        assert_eq!(linker.check(&environment), Ok(()));
        environment.insert(SDK.into(), "/another.sdk".into());
        assert!(linker.check(&environment).unwrap_err().contains("SDK"));
    }

    #[test]
    fn what_a_person_sets_has_to_be_as_it_was() {
        let (one, other) = (xcode(), xcode());
        let linker = linker(&one, &[]).unwrap();
        let mut environment = variables(&one, &[]);
        environment.remove(SDK);
        environment.insert("DEVELOPER_DIR".into(), other.path().display().to_string());
        assert!(linker.check(&environment).is_err());
        environment.remove("DEVELOPER_DIR");
        assert!(linker.check(&environment).is_err());
        assert!(linker.check(&variables(&one, &[("MACOSX_DEPLOYMENT_TARGET", "12.0")])).is_err());
    }

    #[test]
    fn what_it_finds_by_itself_has_to_be_a_library_that_programs_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).display().to_string();
        object(dir.path(), "main", "int main(void) { return 0; }");
        run(dir.path(), CC, &["-dynamiclib", "main.o", "-o", "libfar.dylib"]);
        let linker = testing::linker();
        for (more, found) in [("-lz", None), ("-lfar", Some("libfar.dylib")), ("-lc++experimental", Some(".a "))] {
            let words = [&path("main.o"), more, "-lSystem", "-nodefaultlibs", "-L", &path(""), "-o", &path("main")];
            let args = words.map(str::to_owned);
            let linked = linker.link(stable(), &args, dir.path()).unwrap();
            assert!(linked.output.status.success(), "{more}: {}", linked.complaint());
            let checked = linked.check(&args, &linker);
            assert_eq!(checked.is_ok(), found.is_none(), "{more}: {checked:?}");
            assert!(found.is_none_or(|it| checked.unwrap_err().contains(it)));
        }
    }

    #[test]
    fn what_we_do_not_know_is_refused() {
        let xcode = xcode();
        for name in ["LD_WARN_COMMONS", "TOOLCHAINS", "CCC_OVERRIDE_OPTIONS", "LIBRARY_PATH"] {
            assert!(linker(&xcode, &[(name, "1")]).unwrap_err().contains(name));
        }
        assert!(linker(&xcode, &[("LD_LIBRARY_PATH", "/opt/lib")]).is_ok());
        assert_eq!(linker(&xcode, &[("LIBRARY_PATH", "/usr/local/lib")]), linker(&xcode, &[]), "it is the same one");
        let environment = variables(&xcode, &[]);
        assert!(Linker::new(Path::new("/opt/bin/cc"), &environment).unwrap_err().contains("/opt/bin/cc"));
        assert!(Linker::new(Path::new(CC), &Environment::new()).unwrap_err().contains("SDK"));
        assert!(linker(&xcode, &[(SDK, "MacOSX.sdk")]).unwrap_err().contains("does not say where the SDK is"));
    }

    #[test]
    fn it_says_what_it_read() {
        let dir = tempfile::tempdir().unwrap();
        let object = object(dir.path(), "main", "int main(void) { return 0; }");
        let linker = testing::linker();
        let [from, to] = [&object, &dir.path().join("main")].map(|it| it.display().to_string());
        let mut args = [&from, "-lSystem", "-nodefaultlibs", "-o", &to].map(str::to_owned);
        let linked = linker.link(stable(), &args, dir.path()).unwrap();
        assert!(linked.output.status.success() && dir.path().join("main").exists());
        assert!(linked.read.contains(&object));
        assert!(linked.read.contains(&linker.sdk().join("usr/lib/libSystem.tbd")), "{:?}", linked.read);

        assert_eq!(linked.check(&args, &linker), Ok(()));

        args[0] = "/nowhere/main.o".into();
        let linked = linker.link(stable(), &args, dir.path()).unwrap();
        assert!(!linked.output.status.success() && linked.read.is_empty());
        assert!(String::from_utf8_lossy(&linked.output.stderr).contains("/nowhere/main.o"));
    }
}
