//! What Git's configuration says about files.

use std::path::{Path, PathBuf};
use std::thread;

use crate::Error;
use crate::git::Git;

/// What Git's configuration says about files.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    /// The user's own ignore file. If the path is not a whole one, it starts at the top of the worktree.
    pub ignore_file: PathBuf,
    /// The attributes of the user and those of the machine, in the same way. Nothing, if this Git cannot say where they
    /// are.
    pub attribute_files: Option<[PathBuf; 2]>,
    /// Whether a commit gets every text without its carriage returns.
    pub removes_returns: bool,
    /// Whether texts get carriage returns on disk.
    pub adds_returns: bool,
    /// Whether the executable bit on disk means something.
    pub trusts_modes: bool,
    /// Whether names that differ only in case are the same.
    pub any_case: bool,
    /// Whether accents are written in one part, however the disk has them. Only a Mac does this.
    pub composes: bool,
}

impl Settings {
    /// Asks Git, with two processes at the same time.
    pub fn ask(git: &Git, dir: &Path) -> Result<Self, Error> {
        // Git fails if it finds nothing, so there is always one of ours to find.
        let names =
            "^(chispa\\.here|core\\.(autocrlf|eol|excludesfile|attributesfile|filemode|ignorecase|precomposeunicode))$";
        let of_config = ["-c", "chispa.here=1", "config", "-z", "--type=path", "--get-regexp", names];
        let (config, machine) = thread::scope(|scope| {
            let machine = scope.spawn(|| git.ask(dir, ["var", "GIT_ATTR_SYSTEM"]));
            (git.ask(dir, of_config), machine.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
        });
        let config = config?;
        let home = |name: &str| {
            let base = git.variable("XDG_CONFIG_HOME").filter(|it| !it.is_empty()).map(PathBuf::from);
            let base = base.or_else(|| Some(Path::new(git.variable("HOME")?).join(".config")));
            base.unwrap_or_default().join("git").join(name)
        };
        let value = |name| value(&config, name);
        let is_on =
            |name| value(name).map(|it| !matches!(&it.to_ascii_lowercase()[..], "false" | "no" | "off" | "0" | ""));
        // Git does not mind capital letters in these.
        let is = |name, word| value(name).is_some_and(|it| it.eq_ignore_ascii_case(word));
        let input_only = is("core.autocrlf", "input");
        let removes_returns = is_on("core.autocrlf") == Some(true);
        Ok(Self {
            ignore_file: value("core.excludesfile").map_or_else(|| home("ignore"), PathBuf::from),
            attribute_files: machine.ok().map(|machine| {
                let machine = String::from_utf8_lossy(&machine);
                [
                    value("core.attributesfile").map_or_else(|| home("attributes"), PathBuf::from),
                    machine.trim_end().into(),
                ]
            }),
            removes_returns,
            adds_returns: !input_only && (removes_returns || is("core.eol", "crlf")),
            trusts_modes: is_on("core.filemode") != Some(false),
            any_case: is_on("core.ignorecase") == Some(true),
            composes: cfg!(target_os = "macos") && is_on("core.precomposeunicode") == Some(true),
        })
    }
}

/// The last value of a setting, which is the one that counts.
fn value<'a>(config: &'a [u8], name: &str) -> Option<&'a str> {
    let of_name = |it: &'a [u8]| it.strip_prefix(name.as_bytes())?.strip_prefix(b"\n");
    config.split(|it| *it == 0).rev().find_map(of_name).and_then(|it| std::str::from_utf8(it).ok())
}
