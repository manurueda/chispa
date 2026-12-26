//! The real compiler: rustc, or Clippy in its place. It runs as if we were not there.

use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::iter;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use chispa_toolchain::rustup::{self, Rustup};

use crate::arguments::Reason;
use crate::inputs::Environment;
use crate::{family, queue, search};

/// How often we look whether somebody still wants what the compiler makes.
const LOOK: Duration = Duration::from_millis(50);

/// A compiler, as Cargo names it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Compiler {
    pub program: PathBuf,
    /// The rustc whose place it takes, if it is Clippy. That is the first word that it gets.
    replaces: Option<String>,
}

impl Compiler {
    /// Tells the compiler from what it is told to do.
    pub fn split(words: &[String]) -> Option<(Self, &[String])> {
        let is = |word: &str, name: &str| Path::new(word).file_stem().is_some_and(|it| it == name);
        let (program, args) = words.split_first()?;
        Some(match args.split_first() {
            Some((rustc, args)) if is(program, "clippy-driver") && is(rustc, "rustc") => {
                (Self { program: program.into(), replaces: Some(rustc.clone()) }, args)
            }
            _ => (Self { program: program.into(), replaces: None }, args),
        })
    }

    /// The same one with its whole path. If that is rustup, it is the one that rustup would start, which has the same
    /// name for everybody and does not take the time of rustup. Nothing if there is no such program.
    pub fn find(self, environment: &Environment) -> Option<Self> {
        let program = search::find(&self.program, environment)?;
        let behind = rustup::behind(&program, variables(environment));
        Some(Self { program: behind.unwrap_or(program), ..self })
    }

    pub fn is_clippy(&self) -> bool {
        self.replaces.is_some()
    }

    /// Whether these are words for a compiler. Other programs than Clippy can take the place of rustc too, as the `dx`
    /// of Dioxus does, and only they know what they do with them.
    pub fn is_told(&self, args: &[String]) -> Result<(), Reason> {
        let is_rustc = |it: &String| Path::new(it).file_name().is_some_and(|it| it == "rustc");
        let name = self.program.file_name().unwrap_or_default().display();
        if args.first().is_some_and(is_rustc) { Err(format!("{name} takes the place of rustc")) } else { Ok(()) }
    }

    /// How a command line for it starts.
    pub fn words(&self) -> impl Iterator<Item = &OsStr> {
        iter::once(self.program.as_os_str()).chain(self.replaces.as_ref().map(OsStr::new))
    }

    /// A process of it that has not been told to do anything yet.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.replaces);
        command
    }
}

/// Whether somebody who starts this program may get rustup, which goes by the variables that it finds.
pub(crate) fn may_be_rustup(program: &Path, environment: &Environment) -> bool {
    let program = search::find(program, environment);
    program.is_some_and(|it| !matches!(Rustup::of(&it, variables(environment)), Ok(None)))
}

/// How others ask for a variable.
fn variables(environment: &Environment) -> impl Fn(&str) -> Option<OsString> {
    move |name| environment.get(name).map(OsString::from)
}

/// A compile that is over.
pub(crate) struct Compiled {
    pub status: ExitStatus,
    /// Processor time, in milliseconds.
    pub cost: u64,
    /// What the largest of its processes had in memory, in bytes.
    pub memory: u64,
    pub stdout: Vec<u8>,
}

/// Compiles, and hands over each line of its standard error as it comes, for as long as somebody wants what comes out.
/// Its standard output goes to `ours` too.
pub(crate) fn run(
    mut command: Command,
    is_wanted: impl Fn() -> bool + Send,
    ours: impl Write + Send + 'static,
    mut hear: impl FnMut(&str),
) -> io::Result<Compiled> {
    let mut child = queue::start(command.stdout(Stdio::piped()).stderr(Stdio::piped()))?;
    let (compiler, stdout, stderr) = (child.id(), child.stdout.take(), child.stderr.take());
    let stdout = thread::spawn(move || pass_on(stdout, ours));
    while_wanted(compiler, is_wanted, || {
        for line in stderr.into_iter().flat_map(|it| BufReader::new(it).split(b'\n')).map_while(Result::ok) {
            hear(&String::from_utf8_lossy(&line));
        }
    });
    let ended = chispa_process::wait(child)?;
    let (cost, memory) = ((ended.cpu_seconds() * 1000.0) as u64, ended.largest_process);
    Ok(Compiled { status: ended.status, cost, memory, stdout: stdout.join().unwrap_or_default() })
}

/// Listens to a compiler, and kills it if nobody wants what it makes any more. Without us it would die of that by
/// itself, the next time that it has something to say. It must not go on, and its linker neither, because the next
/// build may be writing where they would. Everybody would get what they leave there.
fn while_wanted(compiler: u32, is_wanted: impl Fn() -> bool + Send, listen: impl FnOnce()) {
    let (listening, listened) = mpsc::channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            while is_wanted() {
                if listened.recv_timeout(LOOK) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
            // Nobody has waited for it yet, so the number is still its own.
            family::end(compiler);
        });
        listen();
        drop(listening);
    });
}

/// Whether what failed is the compiler, and not what it compiled. If somebody killed it, neither did.
pub(crate) fn has_crashed(status: ExitStatus) -> bool {
    // A program in Rust that panics ends like this.
    status.code() == Some(101) || has_broken(status)
}

/// Whether a program ended in a way in which none wants to end, and nobody else ended it.
pub(crate) fn has_broken(status: ExitStatus) -> bool {
    const CRASHES: [i32; 5] = [libc::SIGABRT, libc::SIGBUS, libc::SIGILL, libc::SIGSEGV, libc::SIGTRAP];
    status.signal().is_some_and(|it| CRASHES.contains(&it))
}

/// Copies an output to ours as it comes, and gives it back at the end.
pub(crate) fn pass_on(output: Option<impl Read>, mut ours: impl Write) -> Vec<u8> {
    let (mut all, mut piece) = (Vec::new(), [0; 4096]);
    let Some(mut output) = output else { return all };
    while let Ok(size @ 1..) = output.read(&mut piece) {
        let _ = ours.write_all(&piece[..size]).and_then(|()| ours.flush());
        all.extend_from_slice(&piece[..size]);
    }
    all
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    #[test]
    fn a_compiler_works_for_as_long_as_somebody_wants_it() {
        let run = |is_wanted: bool| {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "echo it speaks >&2; exec sleep 1"]);
            run(command, move || is_wanted, io::sink(), |_| ()).unwrap().status
        };
        assert!(run(true).success());
        assert_eq!(run(false).signal(), Some(libc::SIGKILL));
    }

    #[test]
    fn clippy_is_told_from_rustc() {
        for (line, is_clippy, first) in [
            ("/bin/rustc -vV", false, "-vV"),
            ("/bin/clippy-driver /bin/rustc -vV", true, "-vV"),
            ("clippy-driver rustc a.rs", true, "a.rs"),
            // Then it does not take its place, and it understands other words.
            ("clippy-driver -vV", false, "-vV"),
            ("/bin/other-driver /bin/rustc -vV", false, "/bin/rustc"),
        ] {
            let words: Vec<_> = line.split(' ').map(str::to_owned).collect();
            let (compiler, args) = Compiler::split(&words).unwrap();
            assert_eq!((compiler.is_clippy(), args[0].as_str()), (is_clippy, first), "{line}");
            let again = compiler.words().map(|it| it.to_str().unwrap()).chain(args.iter().map(String::as_str));
            assert_eq!(again.collect::<Vec<_>>(), words);
        }
        assert_eq!(Compiler::split(&[]), None);
    }

    #[test]
    fn another_program_in_the_place_of_rustc_is_told_from_it() {
        for (line, why) in [
            ("/bin/rustc --crate-name rustc src/lib.rs", None),
            ("/bin/clippy-driver /bin/rustc --crate-name leaf src/lib.rs", None),
            ("/bin/dx /bin/rustc --crate-name leaf src/lib.rs", Some("dx takes the place of rustc")),
            ("/bin/dx rustc -vV", Some("dx takes the place of rustc")),
        ] {
            let words: Vec<_> = line.split(' ').map(str::to_owned).collect();
            let (compiler, args) = Compiler::split(&words).unwrap();
            assert_eq!(compiler.is_told(args).err().as_deref(), why, "{line}");
        }
    }

    #[test]
    fn the_compiler_is_the_one_that_rustup_would_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        for name in ["rustup/rustup", "home/toolchains/mine/bin/rustc", "home/toolchains/mine/bin/clippy-driver"] {
            fs::create_dir_all(path(name).parent().unwrap()).unwrap();
            fs::write(path(name), name).unwrap();
            fs::set_permissions(path(name), Permissions::from_mode(0o755)).unwrap();
        }
        ["rustc", "clippy-driver"].iter().for_each(|it| symlink("rustup", path("rustup").join(it)).unwrap());
        let text = |name: &str| path(name).display().to_string();
        let mut environment: Environment = [("PATH", text("rustup")), ("RUSTUP_HOME", text("home"))]
            .map(|(name, value)| (name.to_owned(), value))
            .into();
        let find = |words: &str, environment: &Environment| {
            let words: Vec<_> = words.split(' ').map(str::to_owned).collect();
            Compiler::split(&words).unwrap().0.find(environment).unwrap()
        };
        assert_eq!(find("rustc", &environment).program, path("rustup/rustc"), "only rustup knows which one");
        environment.insert("RUSTUP_TOOLCHAIN".into(), "mine".into());
        assert_eq!(find("rustc", &environment).program, path("home/toolchains/mine/bin/rustc"));
        let clippy = find(&format!("{} rustc", text("rustup/clippy-driver")), &environment);
        assert_eq!(clippy.program, path("home/toolchains/mine/bin/clippy-driver"));
        assert!(clippy.is_clippy());
    }

    #[test]
    fn a_crash_is_not_an_error_in_the_code_nor_somebody_stopping_it() {
        let has_crashed = |script: &str| {
            let status = Command::new("/bin/sh").args(["-c", script]).stderr(Stdio::null()).status().unwrap();
            super::has_crashed(status)
        };
        for crash in ["exit 101", "kill -SEGV $$", "kill -ABRT $$"] {
            assert!(has_crashed(crash), "{crash}");
        }
        for other in ["exit 0", "exit 1", "kill -TERM $$", "kill -KILL $$"] {
            assert!(!has_crashed(other), "{other}");
        }
    }
}
