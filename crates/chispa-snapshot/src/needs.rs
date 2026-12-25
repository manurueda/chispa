//! What a file of the source needs from other places.
//!
//! Manifests, Cargo's configuration and links say where other files are.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::paths::{before, plain};
use crate::snapshot::Kind;

/// How a file says where others are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Says {
    Link,
    Manifest,
    Configuration,
}

impl Says {
    /// Whether a file says where others are, and how.
    pub fn of(path: &[u8], kind: Kind) -> Option<Self> {
        match kind {
            Kind::Submodule | Kind::Absent => None,
            Kind::Link => Some(Self::Link),
            _ => Self::by_name(path),
        }
    }

    /// What Cargo takes a file with this name for.
    pub fn by_name(path: &[u8]) -> Option<Self> {
        let is_called = |name: &[u8]| before(path, name).is_some_and(|it| it.is_empty() || it.ends_with(b"/"));
        let is_config = || is_called(b".cargo/config") || is_called(b".cargo/config.toml");
        if is_called(b"Cargo.toml") { Some(Self::Manifest) } else { is_config().then_some(Self::Configuration) }
    }
}

/// What one file needs.
#[derive(Debug)]
pub(crate) struct Needs {
    /// The name by which somebody reads it, from the top of the worktree. The paths in it start there.
    pub from: PathBuf,
    pub says: Says,
    pub paths: Vec<Need>,
    /// For a manifest, whether its package does not look for a workspace in the directories above.
    pub has_workspace: bool,
    /// Patterns for the directories that are crates of the workspace, and directories that are not.
    pub crates: Vec<PathBuf>,
    pub no_crates: Vec<PathBuf>,
}

#[derive(Debug)]
pub(crate) struct Need {
    pub written: PathBuf,
    /// The same from the top of the worktree, unless it is a whole path.
    pub place: PathBuf,
    pub role: Role,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// A program that Cargo runs. Of several configurations, only the nearest one names it.
    Tool,
    /// Another configuration, which counts as if it was written in this one.
    Included,
    /// A crate that a configuration puts in the place of another one. Each time, Cargo looks whether its files have
    /// changed.
    Crate,
    Other,
}

impl Needs {
    /// Reads what a file says, or where a link leads.
    pub fn read(from: &Path, says: Says, text: &[u8]) -> Self {
        let dir = from.parent().unwrap_or(from);
        let (paths, crates, no_crates) = Default::default();
        let mut needs = Self { from: from.into(), says, paths, has_workspace: false, crates, no_crates };
        match says {
            Says::Link => needs.add(dir, OsStr::from_bytes(text), Role::Other),
            Says::Manifest => needs.add_manifest(dir, &table(text)),
            Says::Configuration => needs.add_config(dir, &table(text)),
        }
        needs
    }

    fn add(&mut self, dir: &Path, written: impl AsRef<Path>, role: Role) {
        self.paths.push(Need { place: dir.join(&written), written: written.as_ref().into(), role });
    }

    fn add_manifest(&mut self, dir: &Path, manifest: &Table) {
        let package = |key: &str| manifest.get("package").and_then(|it| it.get(key));
        let workspace = |key: &str| manifest.get("workspace").and_then(|it| it.get(key)).into_iter().flat_map(texts);
        self.has_workspace = package("workspace").is_some() || manifest.contains_key("workspace");
        for written in [package("workspace"), package("build")].into_iter().flatten().flat_map(texts) {
            self.add(dir, written, Role::Other);
        }
        for written in workspace("members") {
            let start = without_pattern(written);
            self.paths.push(Need { place: dir.join(start), written: written.into(), role: Role::Other });
            if start != written {
                self.crates.push(plain(&dir.join(written)));
            }
        }
        self.no_crates = workspace("exclude").map(|it| plain(&dir.join(it))).collect();
        for (key, value) in manifest {
            each_text(key, value, &mut |key, written| {
                if key == "path" {
                    self.add(dir, written, Role::Other);
                }
            });
        }
    }

    /// Most paths start two directories above the file, which usually is where `.cargo` is. Those of included files
    /// start next to it.
    fn add_config(&mut self, dir: &Path, config: &Table) {
        let base = &plain(&dir.join(".."));
        for (key, value) in config {
            let is_include = key == "include";
            each_text(key, value, &mut |key, written| match key {
                _ if is_include => self.add(dir, written, Role::Included),
                "paths" | "path" => self.add(base, written, Role::Crate),
                "directory" | "local-registry" => self.add(base, written, Role::Other),
                // What is built goes there. Nobody reads it from there.
                "target-dir" | "build-dir" => {}
                // Without a slash it is a name, and somebody finds it in `PATH`. A whole path belongs to the machine.
                "linker" | "runner" | "rustc" | "rustc-wrapper" | "rustc-workspace-wrapper" | "rustdoc" => {
                    // A runner may have its arguments behind it.
                    let program = if key == "runner" { written.split(' ').next().unwrap_or(written) } else { written };
                    if program.contains('/') && !program.starts_with('/') {
                        self.add(base, program, Role::Tool);
                    }
                }
                // Whatever this is, it is a path. Those that do not go up are inside, or belong to the machine.
                _ if Path::new(written).starts_with("..") => self.add(base, written, Role::Other),
                _ => {}
            });
        }
    }

    /// Whether a configuration says the same from another directory. If the one of the worktree is equal, it is the one
    /// that names the programs.
    pub fn mean_the_same_elsewhere(&self, is_equal_to_ours: bool) -> bool {
        self.paths.iter().all(|it| it.role == Role::Tool && is_equal_to_ours)
    }
}

/// Every text below a value, with its key. What is under `metadata` is for other tools.
fn each_text<'a>(key: &'a str, value: &'a Value, found: &mut impl FnMut(&'a str, &'a str)) {
    match value {
        Value::String(text) => found(key, text),
        Value::Array(items) => items.iter().for_each(|it| each_text(key, it, found)),
        Value::Table(table) => {
            let is_for_others = |it: &str| it == "metadata" && matches!(key, "package" | "workspace");
            table.iter().filter(|(it, _)| !is_for_others(it)).for_each(|(key, it)| each_text(key, it, found));
        }
        _ => {}
    }
}

/// The build scripts of the package with this manifest, for whoever is in its directory. If it names none, Cargo looks
/// for one with the usual name, which may not be there.
pub(crate) fn build_scripts(manifest: &[u8]) -> Vec<String> {
    let manifest = table(manifest);
    // Old packages may still say `project`.
    let builds = ["package", "project"].iter().filter_map(|it| manifest.get(*it)?.get("build"));
    let named: Vec<_> = builds.flat_map(texts).map(Into::into).collect();
    if named.is_empty() { vec!["build.rs".into()] } else { named }
}

/// What a file says. With one that makes no sense Cargo stops, here and in a copy. So it needs nothing.
fn table(text: &[u8]) -> Table {
    std::str::from_utf8(text).ok().and_then(|it| it.parse().ok()).unwrap_or_default()
}

/// A text or a list of them.
fn texts(value: &Value) -> impl Iterator<Item = &str> {
    let items = value.as_array().map(Vec::as_slice).unwrap_or_default();
    value.as_str().into_iter().chain(items.iter().filter_map(Value::as_str))
}

/// The directory where all that matches a pattern has to be.
fn without_pattern(text: &str) -> &str {
    match text.find(['*', '?', '[']) {
        Some(at) => text[..at].rfind('/').map_or("", |end| &text[..end]),
        None => text,
    }
}
