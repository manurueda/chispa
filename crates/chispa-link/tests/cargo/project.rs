//! A workspace of its own for each test, and the two ways of building it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use tempfile::TempDir;

/// Whose linker a build has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Linker {
    Ours,
    Theirs,
}

pub struct Project {
    dir: TempDir,
    /// The crates that people edit, with commas.
    pub changing: String,
    /// More flags for rustc, with spaces.
    pub flags: String,
}

/// What a command did and said, without what changes from one time to the next.
#[derive(Debug, PartialEq, Eq)]
pub struct Said {
    pub status: ExitStatus,
    pub output: String,
    pub errors: String,
}

/// How each program was linked the last time, by the name of its crate.
#[derive(Debug, PartialEq, Eq)]
pub struct Linked(BTreeMap<String, (PathBuf, String)>);

impl Linked {
    /// The reason why a program was linked as rustc asks. Nothing if it was linked in two parts.
    #[track_caller]
    pub fn reason(&self, program: &str) -> Option<&str> {
        self.how(program).strip_prefix("normally ")
    }

    #[track_caller]
    pub fn how(&self, program: &str) -> &str {
        &self.0[program].1
    }

    /// The shared part of a program.
    #[track_caller]
    pub fn library(&self, program: &str) -> PathBuf {
        self.how(program).strip_prefix("shared ").unwrap().into()
    }

    /// Where the linker left a program.
    #[track_caller]
    pub fn path(&self, program: &str) -> PathBuf {
        self.0[program].0.clone()
    }

    /// Checks that these programs, and nobody else, are in two parts. Elsewhere none can be.
    #[track_caller]
    pub fn assert_shared(&self, programs: &[&str]) {
        let shared = self.0.iter().filter(|(_, (_, how))| how.starts_with("shared "));
        let shared: BTreeSet<_> = shared.map(|(name, _)| name.as_str()).collect();
        let can_be = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        let expected: BTreeSet<_> = programs.iter().copied().filter(|_| can_be).collect();
        assert_eq!(shared, expected, "{self:#?}");
    }
}

impl Project {
    /// A workspace with these files. People edit the crates of the list, with commas, and the others are as if somebody
    /// had downloaded them. The manifest of a crate does not have to say what is the same in all. If it does, the crate
    /// is not of the workspace, where there cannot be two with one name.
    pub fn new(changing: &str, files: &[(&str, &str)]) -> Self {
        let project = Self { dir: tempfile::tempdir().unwrap(), changing: changing.into(), flags: String::new() };
        let (mut members, mut others) = (Vec::new(), Vec::new());
        for (file, text) in files {
            match file.strip_suffix("/Cargo.toml") {
                Some(name) if !text.starts_with("[package]") => {
                    members.push(name);
                    let package = format!("[package]\nname = '{name}'\nversion = '0.1.0'\nedition = '2024'\n");
                    project.write(file, &format!("{package}{text}"));
                }
                name => {
                    others.extend(name);
                    project.write(file, text);
                }
            }
        }
        let root = fs::read_to_string(project.path("Cargo.toml")).unwrap_or_default();
        let workspace = format!("[workspace]\nresolver = '3'\nmembers = {members:?}\nexclude = {others:?}\n");
        project.write("Cargo.toml", &(workspace + &root));
        project
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(name)
    }

    pub fn write(&self, file: &str, text: &str) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Replaces a text that is in a file.
    #[track_caller]
    pub fn edit(&self, file: &str, from: &str, to: &str) {
        let text = fs::read_to_string(self.path(file)).unwrap();
        assert!(text.contains(from), "{from:?} is not in {file}");
        self.write(file, &text.replace(from, to));
    }

    /// Where the parts that programs share are.
    pub fn shared(&self) -> PathBuf {
        self.path("shared")
    }

    /// Those parts.
    pub fn parts(&self) -> Vec<PathBuf> {
        let entries = fs::read_dir(self.shared()).into_iter().flatten().map(|it| it.unwrap().path());
        entries.filter(|it| it.is_dir()).collect()
    }

    /// Cargo with nothing of whoever runs the tests.
    pub fn cargo(&self, linker: Linker, args: &str) -> Command {
        let mut command = Command::new(env!("CARGO"));
        for (name, _) in std::env::vars_os() {
            let is_theirs = |it: &str| ["CARGO", "RUST"].iter().any(|start| it.starts_with(start));
            // From 1.99 on, Cargo has rustc remember nothing on a server that says that it is one.
            if name.to_str().is_some_and(|it| is_theirs(it) || ["OUT_DIR", "CI"].contains(&it)) {
                command.env_remove(name);
            }
        }
        // Cargo finds the other tools of the toolchain in the path.
        let tools = Path::new(env!("CARGO")).parent().unwrap().to_owned();
        let path = std::env::var_os("PATH").unwrap();
        let path = std::env::join_paths([tools].into_iter().chain(std::env::split_paths(&path))).unwrap();
        command
            .env("PATH", path)
            .args(args.split_whitespace())
            .current_dir(self.path(""))
            .env("CARGO_NET_OFFLINE", "true")
            .env("CARGO_BUILD_JOBS", "2")
            .env("CARGO_TERM_COLOR", "never")
            .env("CARGO_HOME", self.path("cargo-home"))
            .env("CARGO_TARGET_DIR", self.target(linker));
        let mut flags: Vec<_> = self.flags.split_whitespace().collect();
        if linker == Linker::Ours {
            flags.push(concat!("-Clinker=", env!("CARGO_BIN_EXE_chispa-link")));
            command.envs(self.options());
        }
        command.env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
        command
    }

    /// What our linker has to know.
    pub fn options(&self) -> [(&'static str, PathBuf); 3] {
        [
            ("CHISPA_LINK_SHARED", self.shared()),
            ("CHISPA_LINK_CHANGING", self.changing.clone().into()),
            ("CHISPA_LINK_LOG", self.path("log")),
        ]
    }

    /// What tells the content of a library from any other, as our linker says it. Nothing for those that people edit.
    pub fn identity(&self, library: &Path) -> Option<String> {
        let name = library.file_stem()?.to_str()?.strip_prefix("lib")?.rsplit_once('-')?.0;
        let file = fs::metadata(library).ok().filter(|_| !self.changing.split(',').any(|it| it == name))?;
        Some(format!("{} {} {:?}", library.display(), file.len(), file.modified().ok()?))
    }

    /// The folder of the programs. Its name has the same letters in both, because some messages are cut in lines.
    pub fn target(&self, linker: Linker) -> PathBuf {
        self.path(if linker == Linker::Ours { "with-ours" } else { "with-cc--" })
    }

    /// A program that Cargo has built.
    pub fn program(&self, linker: Linker, name: &str) -> Command {
        let mut command = Command::new(self.target(linker).join("debug").join(name));
        command.current_dir(self.path("")).env_remove("RUST_BACKTRACE");
        command
    }

    /// Runs a command with each linker, and checks that they do and say the same.
    #[track_caller]
    pub fn compare(&self, command: impl Fn(Linker) -> Command) -> Said {
        let [theirs, ours] = [Linker::Theirs, Linker::Ours].map(|linker| self.run(command(linker)));
        assert_eq!(ours.output, theirs.output, "\nours: {}\ntheirs: {}", ours.output, theirs.output);
        assert_eq!(ours.errors, theirs.errors, "\nours: {}\ntheirs: {}", ours.errors, theirs.errors);
        assert_eq!(ours.status, theirs.status);
        ours
    }

    /// The same for a command of Cargo that has to work. It says how the programs were linked.
    #[track_caller]
    pub fn build(&self, args: &str) -> Linked {
        let _ = fs::remove_file(self.path("log"));
        let said = self.compare(|linker| self.cargo(linker, args));
        assert!(said.status.success(), "{}\n{}", said.output, said.errors);
        self.linked()
    }

    /// Our linker, to link a program again.
    pub fn repeat(&self, program: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_chispa-link"));
        command.envs(self.options()).env("CHISPA_LINK_REPEAT", program);
        command
    }

    /// Everything that a build left.
    pub fn files(&self, linker: Linker) -> Vec<PathBuf> {
        fn files(folder: &Path) -> Vec<PathBuf> {
            let entries = fs::read_dir(folder).unwrap().map(|it| it.unwrap().path());
            entries.flat_map(|it| if it.is_dir() { files(&it) } else { vec![it] }).collect()
        }
        files(&self.target(linker))
    }

    /// How the programs were linked since the last build.
    pub fn linked(&self) -> Linked {
        let log = fs::read_to_string(self.path("log")).unwrap_or_default();
        let program = |line: &str| {
            let (path, how) = line.split_once(' ').unwrap();
            let name = Path::new(path).file_name().unwrap().to_str().unwrap();
            // Tests have a number after the name.
            (name.split('-').next().unwrap().to_owned(), (path.into(), how.to_owned()))
        };
        Linked(log.lines().map(program).collect())
    }

    pub fn run(&self, mut command: Command) -> Said {
        let output = command.output().unwrap();
        let [output_, errors] = [output.stdout, output.stderr].map(|it| self.without_what_changes(&it));
        Said { status: output.status, output: output_, errors }
    }

    /// Times, the numbers of threads, addresses, and the folder of the programs.
    fn without_what_changes(&self, text: &[u8]) -> String {
        let text = String::from_utf8_lossy(text).replace("with-ours", "with-cc--");
        let line = |line: &str| {
            let line = line.split_once("finished in ").map_or(line, |(before, _)| before);
            if let Some((frame, code)) = line.split_once(" - ")
                && let Some((number, _)) = frame.split_once("0x")
            {
                return format!("{number} {code}\n");
            }
            match line.split_once("' (").and_then(|(before, after)| Some((before, after.split_once(") ")?.1))) {
                Some((before, after)) if before.trim_start().starts_with("thread '") => format!("{before}' {after}\n"),
                _ => format!("{line}\n"),
            }
        };
        text.lines().map(line).collect()
    }
}
