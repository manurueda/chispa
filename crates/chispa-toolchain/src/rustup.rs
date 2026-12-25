//! Sees through rustup: which program of a toolchain it would start, without starting it.
//!
//! rustup is in the `PATH` under the names of rustc, Cargo and the others. Under each one it looks for the toolchain
//! that somebody has chosen, and starts the program that has that name there. Cargo knows it and does without, because
//! it takes time for every crate: if `rustc` and `rustup` look alike, it names the rustc of the toolchain to whoever
//! works for it.
//!
//! With the rustup of Homebrew they do not look alike. Each name is a script for bash there, which starts rustup with a
//! variable. So all that others get from Cargo is the word `rustc`, and whoever wants to know which compiler that is
//! finds a script of two lines.
//!
//! # What we count on
//!
//! - Below its own Cargo, rustup has said in `RUSTUP_TOOLCHAIN` which toolchain it is, by its whole name or by its
//!   path. Nothing else that rustup looks at counts more than that. Without it, rustup goes by the directory where it
//!   starts, which is another one for each package, and only rustup can say.
//! - All its names are one file, and one of them is `rustup`. The names that mise and Hermit put in the `PATH` are one
//!   file too, but that one has a name of its own, and it chooses the toolchain by files that rustup never reads.
//! - A script is one of Homebrew's if every letter of it is as [Homebrew writes it][homebrew]. Somebody can have one of
//!   their own, which adds an option, and what they get has to be what that script makes.
//!
//! Whatever we do not understand is nothing for us. Then whoever asks starts it, as they would without us. If something
//! goes wrong while we look, as when too many files are open, that is an error: it may be rustup all the same.
//!
//! # What is not the same
//!
//! The compiler and what it is told are the same. But a macro that looks for it can tell that rustup was not there, as
//! in every other place where Cargo does without it:
//!
//! - `RUST_RECURSION_COUNT` is one less, and `RUSTUP_TOOLCHAIN_SOURCE` still says who chose the toolchain for Cargo,
//!   and not `env`.
//! - Without bash, `PWD` is where somebody typed, and not where the compiler works.
//! - On a Mac, `DYLD_FALLBACK_LIBRARY_PATH` is the one that Cargo sets. The system takes it away from bash, and then
//!   rustup sets one of its own.
//! - Somebody can start the Cargo of a toolchain by its path, and name the toolchain themselves. Then rustup was never
//!   there: `CARGO_HOME`, `RUSTUP_HOME` and the `PATH` are as they left them, and the script's variable is missing.
//! - rustup complains if it cannot read its settings, or if it has started itself 20 times. Here only the one that has
//!   started Cargo does.
//!
//! [homebrew]:
//! https://github.com/Homebrew/brew/blob/95c8bd7561aa889b08b6d452efd730954ec22bc8/Library/Homebrew/extend/pathname.rb#L324-L327

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The programs of a toolchain about which somebody asks here. rustup has more names than these.
const TOOLS: [&str; 4] = ["cargo", "clippy-driver", "rustc", "rustdoc"];

/// With any of these, bash may do something else than what a script says: it reads another file first, it has other
/// options, or somebody has given it an `exec` of their own. In the bash of Apple that one has another name.
const OF_BASH: [&str; 5] = ["BASH_ENV", "BASHOPTS", "BASH_FUNC_exec%%", "SHELLOPTS", "__BASH_FUNC<exec>()"];

/// Every script of Homebrew is shorter, in bytes.
const TOO_LONG: usize = 4096;

/// rustup, under the name of a program of a toolchain.
#[derive(Debug)]
pub struct Rustup {
    /// rustup itself, by that name.
    pub program: PathBuf,
    /// Where it looks for the toolchain that somebody has chosen for everybody on the machine, if a script says it. If
    /// not, the variable `RUSTUP_OVERRIDE_UNIX_FALLBACK_SETTINGS` does, or it is the usual place.
    pub settings: Option<PathBuf>,
}

/// The program of the toolchain that runs in the end if somebody who has these variables starts `program`. Nothing if
/// that is not rustup, or if we cannot tell which toolchain it would choose.
pub fn behind(program: &Path, variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    Rustup::of(program, &variable).ok()??.starts(&variable)
}

impl Rustup {
    /// What somebody gets who has these variables and starts `program`, if it is rustup. It is an error if nobody can
    /// tell now.
    pub fn of(program: &Path, variable: impl Fn(&str) -> Option<OsString>) -> io::Result<Option<Self>> {
        // It gives rustup another name than the one by which somebody starts it.
        if variable("RUSTUP_FORCE_ARG0").is_some() {
            return Ok(None);
        }
        if is_rustup(program)? {
            return Ok(Some(Self { program: program.into(), settings: None }));
        }
        let mut text = Vec::new();
        File::open(program)?.take(TOO_LONG as u64).read_to_end(&mut text)?;
        let Some(script) = by_homebrew(&text) else { return Ok(None) };
        let does_what_it_says = OF_BASH.iter().all(|it| variable(it).is_none());
        Ok((is_rustup(&script.program)? && does_what_it_says).then_some(script))
    }

    /// The program of the toolchain that it starts, if a variable names the toolchain.
    fn starts(&self, variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
        let usual = || Some(Path::new(&variable("HOME")?).join(".rustup"));
        let home = variable("RUSTUP_HOME").map(PathBuf::from).or_else(usual)?;
        let toolchain = variable("RUSTUP_TOOLCHAIN")?.into_string().ok().filter(|it| is_whole(it))?;
        // If it is a path, that is where the toolchain is.
        let program = home.join("toolchains").join(toolchain).join("bin").join(self.program.file_name()?);
        // If it is not there, rustup knows what to do.
        (program.is_absolute() && program.is_file()).then_some(program)
    }
}

/// Whether a program is rustup, by a name of which somebody asks here.
fn is_rustup(program: &Path) -> io::Result<bool> {
    let name = program.file_name().and_then(OsStr::to_str).filter(|it| TOOLS.contains(it));
    let Some(name) = name else { return Ok(false) };
    let real = fs::canonicalize(program)?;
    // Its names are links to one of the first two, or in an older one the same file without any link.
    if !["rustup", "rustup-init", name].iter().any(|it| real.ends_with(it)) {
        return Ok(false);
    }
    let place = |it: &Path| fs::metadata(it).map(|it| (it.dev(), it.ino()));
    match place(&real.with_file_name("rustup")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        rustup => Ok(rustup? == place(&real)?),
    }
}

/// What a script of Homebrew starts. Nothing if this is the start of any other file.
fn by_homebrew(text: &[u8]) -> Option<Rustup> {
    let text = str::from_utf8(text).ok()?;
    let mut parts = text.split('"');
    let (settings, program) = (parts.nth(1)?, parts.nth(1)?);
    let again =
        format!("#!/bin/bash\nRUSTUP_OVERRIDE_UNIX_FALLBACK_SETTINGS=\"{settings}\" exec \"{program}\"  \"$@\"\n");
    // Homebrew writes paths as they are, and to bash these would say something else.
    let is_special = |it: char| it.is_control() || ['$', '`', '\\'].contains(&it);
    let is_path = |it: &str| it.starts_with('/') && !it.contains(is_special);
    let is_one = text == again && text.len() < TOO_LONG && is_path(settings) && is_path(program);
    is_one.then(|| Rustup { program: program.into(), settings: Some(settings.into()) })
}

/// Whether rustup looks for a toolchain by exactly this name. If somebody writes `stable`, it adds the kind of machine,
/// and `default` is the one that they have chosen. Below its own Cargo no name is like that.
fn is_whole(name: &str) -> bool {
    if Path::new(name).is_absolute() {
        return true;
    }
    let is_plain = |it: char| it.is_ascii_alphanumeric() || ['-', '.', '_'].contains(&it);
    if !name.starts_with(|it: char| it.is_ascii_alphanumeric()) || !name.chars().all(is_plain) {
        return false;
    }
    let parts: Vec<_> = name.split('-').collect();
    let is_number = name.starts_with(|it: char| it.is_ascii_digit());
    if !is_number && !["beta", "nightly", "stable"].contains(&parts[0]) {
        // Somebody has given it this name, unless it is a word of rustup.
        return !["default", "none"].contains(&name);
    }
    // The processor, who makes the machine, and its system.
    parts.iter().position(|it| ["aarch64", "x86_64"].contains(it)).is_some_and(|it| parts.len() >= it + 3)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::env;
    use std::fs::Permissions;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::Command;

    use tempfile::TempDir;

    use super::*;

    const TOOLCHAIN: &str = "1.100.1-aarch64-apple-darwin";

    /// A machine with rustup, a toolchain with a compiler, and somebody who is below rustup's Cargo.
    struct Machine {
        dir: TempDir,
        variables: BTreeMap<&'static str, OsString>,
    }

    impl Machine {
        fn new() -> Self {
            let mut machine = Self { dir: tempfile::tempdir().unwrap(), variables: BTreeMap::new() };
            machine.write("cargo/bin/rustup", "rustup");
            for name in ["rustc", "clippy-driver", "rustfmt"] {
                machine.link("rustup", &format!("cargo/bin/{name}"));
            }
            machine.write(&format!("rustup/toolchains/{TOOLCHAIN}/bin/rustc"), "the compiler");
            machine.set("RUSTUP_HOME", machine.path("rustup"));
            machine.set("RUSTUP_TOOLCHAIN", TOOLCHAIN);
            machine
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        fn write(&self, name: &str, text: &str) {
            let file = self.path(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, text).unwrap();
            fs::set_permissions(file, Permissions::from_mode(0o755)).unwrap();
        }

        fn link(&self, to: impl AsRef<Path>, name: &str) {
            fs::create_dir_all(self.path(name).parent().unwrap()).unwrap();
            symlink(to, self.path(name)).unwrap();
        }

        fn set(&mut self, name: &'static str, value: impl Into<OsString>) {
            self.variables.insert(name, value.into());
        }

        /// What Homebrew writes for a program that is here.
        fn script(&self, program: &str) -> String {
            let [settings, program] = ["etc/settings.toml", program].map(|it| self.path(it).display().to_string());
            format!("#!/bin/bash\nRUSTUP_OVERRIDE_UNIX_FALLBACK_SETTINGS=\"{settings}\" exec \"{program}\"  \"$@\"\n")
        }

        fn behind(&self, program: &str) -> Option<PathBuf> {
            behind(&self.path(program), |it| self.variables.get(it).cloned())
        }

        /// The one of the toolchain.
        fn compiler(&self) -> Option<PathBuf> {
            Some(self.path(&format!("rustup/toolchains/{TOOLCHAIN}/bin/rustc")))
        }
    }

    #[test]
    fn rustup_is_seen_through_however_it_got_its_names() {
        let machine = Machine::new();
        assert_eq!(machine.behind("cargo/bin/rustc"), machine.compiler());
        machine.link(machine.path("cargo/bin/rustc"), "own/rustc");
        assert_eq!(machine.behind("own/rustc"), machine.compiler(), "a link to one of them");
        fs::create_dir(machine.path("hard")).unwrap();
        for name in ["rustup", "rustc"] {
            fs::hard_link(machine.path("cargo/bin/rustup"), machine.path("hard").join(name)).unwrap();
        }
        assert_eq!(machine.behind("hard/rustc"), machine.compiler(), "an older rustup");
        machine.write("old/rustup-init", "rustup");
        ["rustup", "rustc"].iter().for_each(|it| machine.link("rustup-init", &format!("old/{it}")));
        assert_eq!(machine.behind("old/rustc"), machine.compiler(), "an older package of Homebrew");

        assert_eq!(machine.behind("cargo/bin/clippy-driver"), None, "it is not installed, and rustup says so");
        assert_eq!(machine.behind("cargo/bin/rustfmt"), None, "nobody asks for this one");
        assert_eq!(machine.behind("cargo/bin/nothing"), None);
    }

    #[test]
    fn a_script_of_homebrew_is_seen_through_too() {
        let machine = Machine::new();
        machine.write("homebrew/bin/rustc", &machine.script("cargo/bin/rustc"));
        assert_eq!(machine.behind("homebrew/bin/rustc"), machine.compiler());
        machine.link(machine.path("homebrew/bin/rustc"), "bin/rustc");
        assert_eq!(machine.behind("bin/rustc"), machine.compiler());
        machine.write("homebrew/bin/other", &machine.script("cargo/bin/rustc"));
        assert_eq!(machine.behind("homebrew/bin/other"), machine.compiler(), "rustup gets the name of its own link");

        let rustup = Rustup::of(&machine.path("homebrew/bin/rustc"), |_| None).unwrap().unwrap();
        assert_eq!(rustup.program, machine.path("cargo/bin/rustc"));
        assert_eq!(rustup.settings, Some(machine.path("etc/settings.toml")));
        assert_eq!(Rustup::of(&rustup.program, |_| None).unwrap().unwrap().settings, None);
    }

    /// Whoever took it for something else would believe that rustup has nothing to say about it.
    #[test]
    fn what_goes_wrong_while_we_look_does_not_say_that_it_is_not_rustup() {
        let machine = Machine::new();
        let is_rustup = |name: &str| Rustup::of(&machine.path(name), |_| None).map(|it| it.is_some()).ok();
        assert_eq!(is_rustup("cargo/bin/rustc"), Some(true));
        assert_eq!(is_rustup(&format!("rustup/toolchains/{TOOLCHAIN}/bin/rustc")), Some(false), "it is alone");
        machine.write("own/cargo", "a program");
        machine.write("own/rustup", "another one");
        assert_eq!(is_rustup("own/cargo"), Some(false));

        machine.link("rustc", "own/rustc");
        assert_eq!(is_rustup("own/rustc"), None, "it leads to itself");
        machine.write("homebrew/bin/rustc", &machine.script("own/rustc"));
        assert_eq!(is_rustup("homebrew/bin/rustc"), None, "what it starts does");
        machine.link("rustup", "loop/rustup");
        machine.write("loop/cargo", "a program");
        assert_eq!(is_rustup("loop/cargo"), None, "the one next to it does");
        assert_eq!(machine.behind("own/rustc"), None);
    }

    #[test]
    fn nobody_guesses_what_any_other_script_does() {
        let machine = Machine::new();
        let usual = machine.script("cargo/bin/rustc");
        for (from, to) in [
            ("\"$@\"", "-Cdebuginfo=0 \"$@\""),
            ("\"$@\"", "$@"),
            ("\"$@\"\n", "\"$@\" --cfg mine\n"),
            ("\"$@\"\n", "\"$@\""),
            ("\"$@\"\n", "\"$@\"\necho more\n"),
            ("bash\n", "bash -x\n"),
            ("bash\n", "sh\n"),
            ("bash\n", "bash\nexport RUSTC_BOOTSTRAP=1\n"),
            ("bash\nRUSTUP", "bash\nRUSTC_BOOTSTRAP=\"1\" RUSTUP"),
            ("OVERRIDE_UNIX_FALLBACK_SETTINGS", "TOOLCHAIN"),
            (" exec ", " "),
            (" exec ", " exec -a rustdoc "),
            ("/etc/", "/$HOME/"),
            ("/etc/", "/`date`/"),
            ("/etc/", "/\\etc/"),
            ("/etc/", "/\"etc/"),
            ("/etc/", "/\0etc/"),
        ] {
            assert!(usual.contains(from), "{from}");
            machine.write("own/rustc", &usual.replacen(from, to, 1));
            assert_eq!(machine.behind("own/rustc"), None, "{to}");
        }
        // One that is as those of Homebrew, but leads to the compiler, to another script or nowhere.
        for program in [&format!("rustup/toolchains/{TOOLCHAIN}/bin/rustc"), "own/rustc", "nothing/rustc"] {
            machine.write("homebrew/bin/rustc", &machine.script(program));
            assert_eq!(machine.behind("homebrew/bin/rustc"), None, "{program}");
        }
        fs::write(machine.path("own/rustc"), [0xff; 100]).unwrap();
        assert_eq!(machine.behind("own/rustc"), None);
    }

    #[test]
    fn a_script_that_goes_on_after_what_we_read_is_another_one() {
        let machine = Machine::new();
        let usual = machine.script("cargo/bin/rustc");
        let of_length = |length: usize| usual.replacen("/etc/", &format!("/{}/", "e".repeat(length)), 1);
        let longest = of_length(3 + TOO_LONG - usual.len());
        assert_eq!(longest.len(), TOO_LONG);
        machine.write("own/rustc", &format!("{longest}echo more\n"));
        assert_eq!(machine.behind("own/rustc"), None);
        machine.write("own/rustc", &of_length(100));
        assert_eq!(machine.behind("own/rustc"), machine.compiler());
    }

    #[test]
    fn bash_may_do_something_else_than_what_is_written() {
        for name in OF_BASH {
            let mut machine = Machine::new();
            machine.write("homebrew/bin/rustc", &machine.script("cargo/bin/rustc"));
            machine.set(name, "something");
            assert_eq!(machine.behind("homebrew/bin/rustc"), None, "{name}");
            assert_eq!(machine.behind("cargo/bin/rustc"), machine.compiler(), "there is no bash in between");
        }
    }

    #[test]
    fn one_file_with_many_names_is_not_always_rustup() {
        let machine = Machine::new();
        // mise has its names apart, and Hermit next to itself.
        for (program, names) in [("bin/mise", "shims"), ("project/bin/hermit", "project/bin")] {
            machine.write(program, "another program");
            for name in ["rustup", "rustc", "cargo"] {
                machine.link(machine.path(program), &format!("{names}/{name}"));
            }
            assert_eq!(machine.behind(&format!("{names}/rustc")), None, "{program}");
        }
    }

    #[test]
    fn only_a_whole_name_says_which_toolchain_it_is() {
        for whole in [
            "stable-aarch64-apple-darwin",
            "nightly-2026-12-01-x86_64-unknown-linux-gnu",
            "1.100-x86_64-apple-darwin",
            "1.100.1-x86_64-unknown-linux-musl",
            "1.100.0-beta.2-aarch64-apple-darwin",
            "system",
            "my-own_build.2",
            "/opt/rust",
        ] {
            assert!(is_whole(whole), "{whole}");
        }
        for short in [
            "",
            "stable",
            "1.100",
            "1.100.1",
            "nightly-2026-12-01",
            "1.100.0-beta.2",
            "stable-aarch64",
            "stable-x86_64-gnu",
            "stable-unknown-linux-gnu",
            "default",
            "none",
            "+stable-aarch64-apple-darwin",
            "-system",
            "..",
            "rust/build",
            "./rust",
            "my build",
        ] {
            assert!(!is_whole(short), "{short}");
        }
    }

    #[test]
    fn the_toolchain_is_the_one_that_the_variables_name() {
        let mut machine = Machine::new();
        let behind = |machine: &Machine| machine.behind("cargo/bin/rustc");
        machine.set("HOME", machine.path("home"));
        machine.link(machine.path("rustup"), "home/.rustup");
        machine.variables.remove("RUSTUP_HOME");
        let usual = machine.path(&format!("home/.rustup/toolchains/{TOOLCHAIN}/bin/rustc"));
        assert_eq!(behind(&machine), Some(usual));
        machine.variables.remove("HOME");
        assert_eq!(behind(&machine), None);
        // From here it leads to the same place. Whoever starts in the folder of another package gets somewhere else.
        let up: PathBuf = env::current_dir().unwrap().ancestors().skip(1).map(|_| "..").collect();
        let from_here = up.join(machine.path("rustup").strip_prefix("/").unwrap());
        assert!(from_here.is_dir());
        machine.set("RUSTUP_HOME", from_here);
        assert_eq!(behind(&machine), None);

        machine.set("RUSTUP_HOME", machine.path("rustup"));
        assert_eq!(behind(&machine), machine.compiler());
        machine.set("RUSTUP_FORCE_ARG0", "rustdoc");
        assert_eq!(behind(&machine), None);
        machine.variables.remove("RUSTUP_FORCE_ARG0");
        machine.set("RUSTUP_TOOLCHAIN", "missing");
        assert_eq!(behind(&machine), None, "rustup may install it");
        machine.write("rustup/toolchains/stable/bin/rustc", "a link that somebody has made by hand");
        machine.set("RUSTUP_TOOLCHAIN", "stable");
        assert_eq!(behind(&machine), None, "rustup looks for a longer name");
        machine.write("built/bin/rustc", "built here");
        machine.set("RUSTUP_TOOLCHAIN", machine.path("built"));
        assert_eq!(behind(&machine), Some(machine.path("built/bin/rustc")));
        machine.variables.remove("RUSTUP_TOOLCHAIN");
        assert_eq!(behind(&machine), None, "only rustup knows");
    }

    /// Whichever rustup this machine has, and a script in front of it. Whoever has none has nothing to try.
    #[test]
    fn the_real_one_starts_what_we_say() {
        let path = env::var_os("PATH").unwrap_or_default();
        let rustc = env::split_paths(&path).map(|it| it.join("rustc")).find(|it| it.is_file());
        let rustup = rustc.as_deref().and_then(|it| Rustup::of(it, |it| env::var_os(it)).unwrap());
        let (Some(rustc), Some(rustup), Some(_)) = (rustc, rustup, env::var_os("RUSTUP_TOOLCHAIN")) else { return };
        let machine = Machine::new();
        machine.write("homebrew/bin/rustc", &machine.script(rustup.program.to_str().unwrap()));
        for program in [rustc, rustup.program, machine.path("homebrew/bin/rustc")] {
            let said = Command::new(&program).args(["--print", "sysroot"]).output().unwrap();
            let sysroot = PathBuf::from(String::from_utf8(said.stdout).unwrap().trim_end());
            let ours = behind(&program, |it| env::var_os(it)).unwrap_or_else(|| panic!("{}", program.display()));
            let real = |it: &Path| fs::canonicalize(it).unwrap();
            assert_eq!(real(&ours), real(&sysroot.join("bin/rustc")), "{}", program.display());
        }
    }
}
