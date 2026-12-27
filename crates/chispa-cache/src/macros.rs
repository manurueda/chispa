//! Sees what the macros of a crate look at, which rustc does not know and Cargo does not ask.
//!
//! The library that goes into test programs goes into the compiler too (`chispa-witness`). There it writes down what
//! the macros do, which programs the compiler starts and which libraries it opens. It also gives the compiler a clone
//! where it asks for a hard link. Today we only have it for Macs with Apple processors. Where we cannot see, what a
//! macro may have touched is not shared.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

use chispa_witness::{self as witness, Closed, Compiled, Known, Witness};

use crate::arguments::Reason;
use crate::inputs::Environment;
use crate::watcher::{Seen, can_look_into};

/// What a compiler runs to link. If it runs anything else, we do not know what it learns from that.
const TO_LINK: &[&str] = &["cc", "clang", "dsymutil", "ld", "rust-lld", "rust-objcopy", "strip", "xcrun"];

/// Why we do not know what macros looked at.
#[derive(Debug, PartialEq)]
pub(crate) enum Blind {
    /// The library did not start. If the compiler did not either, that is our fault.
    Outside,
    /// A macro did something with consequences that we cannot follow.
    Lost(Reason),
}

/// A way to look into one compile.
pub(crate) struct Macros {
    witness: Witness,
    log: PathBuf,
}

impl Macros {
    /// Prepares to look into a compiler that runs on `host`. `folder` is where the library stays, and `log` is a file
    /// for this time alone. Nothing if it cannot be done here.
    pub fn new(folder: &Path, log: PathBuf, host: &str, environment: &Environment) -> Option<Self> {
        let witness = can_look_into(host, environment).then(|| Witness::new(folder)).flatten()?;
        Some(Self { witness, log })
    }

    /// Makes a compiler take the library in when it starts.
    pub fn enter(&self, compiler: &mut Command) -> io::Result<()> {
        self.witness.enter_compiler(compiler, &self.log)
    }

    /// What macros have looked at so far. The compiler runs them all before it writes any metadata.
    pub fn seen_so_far(&self) -> Result<Seen, Blind> {
        match witness::read_compiler(&self.log, &knows) {
            Ok(Some(compiled)) => understand(compiled).map_err(Blind::Lost),
            Ok(None) => Err(Blind::Outside),
            Err(blind) => Err(Blind::Lost(format!("a macro {}", blind.why))),
        }
    }

    /// What macros looked at, once the compiler is over.
    pub fn seen(&self) -> Result<Seen, Blind> {
        let seen = self.seen_so_far();
        let _ = fs::remove_file(&self.log);
        seen
    }
}

/// What a program looks at that a macro runs, if we know. Some of them ask Cargo which workspace a package belongs to,
/// and it looks for that in every folder above.
fn knows(program: &Closed) -> Option<Known> {
    let args: Vec<_> = program.args.iter().map(|it| it.to_str()).collect::<Option<_>>()?;
    let ["locate-project", options @ ..] = args.as_slice() else { return None };
    let (mut options, mut package) = (options.iter(), program.folder.to_owned());
    while let Some(option) = options.next() {
        let (name, value) = option.split_once('=').map_or((*option, None), |(name, value)| (name, Some(value)));
        let mut value = || value.or_else(|| options.next().copied());
        match name {
            "--workspace" | "--quiet" | "-q" => {}
            "--message-format" => _ = value()?,
            "--manifest-path" => package = program.folder.join(value()?).parent()?.to_owned(),
            _ => return None,
        }
    }
    let files = package.ancestors().map(|it| it.join("Cargo.toml")).collect();
    program.program.ends_with("cargo").then_some(Known { files, variables: Vec::new() })
}

/// What all of that means for whoever wants the same result, or why it is only good for this one.
fn understand(compiled: Compiled) -> Result<Seen, Reason> {
    let Compiled { macros, opened, started } = compiled;
    let is_to_link = |it: &PathBuf| TO_LINK.iter().any(|name| it.file_name() == Some(name.as_ref()));
    if let Some(program) = started.iter().find(|it| !is_to_link(it)) {
        return Err(format!("the compiler runs {}", program.display()));
    }
    let witness::Seen {
        files,
        folders,
        dated,
        present,
        links,
        absent,
        variables,
        all_variables,
        clock,
        machine,
        known,
        written,
        // What has a folder of this worktree inside is not for others, wherever it comes from.
        place: _,
        // This can only be the compiler.
        programs: _,
    } = macros;
    for (does, what) in [
        (!written.is_empty(), "writes files"),
        (!all_variables.is_empty(), "looks at all the variables"),
        (clock, "asks for the time"),
    ] {
        if does {
            return Err(format!("a macro {what}"));
        }
    }
    if let Some(what) = machine.first() {
        return Err(format!("a macro asks the machine for {what}"));
    }
    Ok(Seen {
        files: names(files.into_iter().chain(known))?,
        folders: names(folders)?,
        present: names(present)?,
        sizes: names(dated)?,
        links: names(links)?,
        absent: names(absent)?,
        variables,
        opened: Some(names(opened)?),
    })
}

fn names(paths: impl IntoIterator<Item = PathBuf>) -> Result<BTreeSet<String>, Reason> {
    let name = |it: PathBuf| it.into_os_string().into_string();
    paths.into_iter().map(name).collect::<Result<_, _>>().map_err(|_| "a macro uses names that are not text".into())
}

#[cfg(test)]
mod tests {
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    #[test]
    fn a_workspace_can_be_in_every_folder_above() {
        let asks = |program: &str, words: &str| {
            let args: Vec<_> = words.split(' ').map(OsString::from).collect();
            let known = knows(&Closed { program: program.as_ref(), args: &args, folder: "/w/mid".as_ref() })?;
            Some(known.files.iter().map(|it| it.display().to_string()).collect::<Vec<_>>())
        };
        let found = |files: &[&str]| Some(files.iter().map(|it| it.to_string()).collect::<Vec<_>>());
        for words in ["--workspace --message-format=plain -q", "--message-format plain", "--manifest-path Cargo.toml"] {
            let files = ["/w/mid/Cargo.toml", "/w/Cargo.toml", "/Cargo.toml"];
            assert_eq!(asks("/bin/cargo", &format!("locate-project {words}")), found(&files), "{words}");
        }
        let elsewhere = "locate-project --workspace --manifest-path=/x/Cargo.toml";
        assert_eq!(asks("/bin/cargo", elsewhere), found(&["/x/Cargo.toml", "/Cargo.toml"]));
        for (program, words) in [
            ("/bin/git", "locate-project"),
            ("/bin/cargo", "metadata"),
            ("/bin/cargo", "-C .. locate-project"),
            ("/bin/cargo", "locate-project --config a.toml"),
            ("/bin/cargo", "locate-project --manifest-path"),
        ] {
            assert_eq!(asks(program, words), None, "{program} {words}");
        }
    }

    /// What it means for others if we saw this and nothing else.
    fn only(change: &dyn Fn(&mut Compiled)) -> Result<Seen, Reason> {
        let mut compiled = Compiled::default();
        change(&mut compiled);
        understand(compiled)
    }

    fn one<T: Ord + for<'a> From<&'a str>>(name: &str) -> BTreeSet<T> {
        [name.into()].into()
    }

    #[test]
    fn what_can_be_different_the_next_time_is_not_for_others() {
        let why = |change: &dyn Fn(&mut Compiled)| only(change).err().unwrap_or_default();
        assert_eq!(why(&|it| it.macros.written = one("/w/new")), "a macro writes files");
        assert_eq!(why(&|it| it.macros.all_variables = one("/bin/rustc")), "a macro looks at all the variables");
        assert_eq!(why(&|it| it.macros.clock = true), "a macro asks for the time");
        assert_eq!(why(&|it| it.macros.machine = one("its users")), "a macro asks the machine for its users");
        assert_eq!(why(&|it| it.started = ["cc".into(), "git".into()].into()), "the compiler runs git");
        let not_text = [OsStr::from_bytes(b"/w/\xff").into()];
        assert_eq!(why(&|it| it.macros.absent = not_text.clone().into()), "a macro uses names that are not text");
    }

    #[test]
    fn everything_that_they_look_at_counts() {
        let we_were_there = Seen { opened: Some([].into()), ..Seen::default() };
        assert_eq!(only(&|it| it.started = ["cc".into(), "/usr/bin/xcrun".into()].into()).unwrap(), we_were_there);
        let seen = only(&|it| {
            it.macros.files = one("/w/schema.txt");
            it.macros.known = one("/bin/cargo");
            it.macros.dated = one("/w/words.txt");
            it.macros.place = true;
            it.opened = one("/w/libmac.dylib");
        });
        let seen = seen.unwrap();
        assert_eq!(seen.files, ["/bin/cargo".into(), "/w/schema.txt".into()].into());
        assert_eq!((seen.sizes, seen.opened), (one("/w/words.txt"), Some(one("/w/libmac.dylib"))));
    }
}
