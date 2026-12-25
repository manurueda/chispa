//! The directories that are not the same in every worktree, and the names that stand for them.
//!
//! What we store or compare says `<workspace>` and `<profile>`, and `<repository>` if the workspace is only a part of
//! it, and `<target>` if Cargo builds somewhere else. What rustc writes into its outputs says `.` and `./target/debug`:
//! a debugger that finds a relative directory looks for the sources from where it was started, and a panic shows the
//! path it would show without us, unless a build script wrote that source or `cargo vendor` left it there.

use std::collections::BTreeSet;
use std::fs::File;
use std::io;
use std::iter;
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::{Component, Path, PathBuf};

use chispa_store::Digest;
use memchr::memmem;

use crate::arguments::{Compile, Reason};
use crate::bitcode;
use crate::called;
use crate::key::Key;
use crate::shared::Shared;

pub(crate) const WORKSPACE: &str = "<workspace>";
pub(crate) const PROFILE: &str = "<profile>";
const REPOSITORY: &str = "<repository>";
/// Where Cargo builds every profile.
const TARGET: &str = "<target>";
/// The profile of what Cargo compiles for this machine, if somebody names another one for the rest. Only build scripts
/// hear of this and of the next one.
pub(crate) const HOST: &str = "<host>";
/// Where the temporary files of a worktree or a terminal go.
pub(crate) const TEMPORARY: &str = "<temporary>";

/// How much of a file is searched at a time. It fits in the first caches of a processor.
pub(crate) const PIECE: usize = 64 * 1024;

/// Where this compile runs and where its results go.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Roots {
    /// Where rustc runs, which is what its relative paths are relative to.
    here: PathBuf,
    /// How rustc writes the directory of the profile.
    pub written_profile: String,
    /// Whether Cargo downloaded the package. Then every worktree shares its sources, and nobody edits them.
    pub is_download: bool,
    shared: Shared,
    /// The more precise ones come first.
    directories: Vec<Directory>,
}

/// A directory that is somewhere else in another worktree.
#[derive(Debug, Clone, PartialEq)]
struct Directory {
    path: String,
    /// The same without links, if that is another one. The system names files like that, and rustc the macros.
    real: Option<String>,
    /// What we call it.
    name: &'static str,
    /// What rustc writes in its place, unless it goes on writing the whole path or the next directory says it already.
    shown: Option<String>,
    /// Whether another worktree can have it somewhere else. A package outside is in one place for all that use it.
    moves: bool,
}

impl Directory {
    /// It is an error if its path is not text.
    fn new(path: &Path, name: &'static str, shown: Option<String>, moves: bool) -> Result<Self, Reason> {
        let text = |path: &Path| path.to_str().map(str::to_owned).ok_or_else(|| format!("odd path {}", path.display()));
        let real = path.canonicalize().ok().filter(|it| it != path).map(|it| text(&it)).transpose()?;
        Ok(Self { path: text(path)?, real, name, shown, moves })
    }

    /// Both ways to say where it is, the usual one first.
    fn paths(&self) -> impl Iterator<Item = &String> {
        iter::once(&self.path).chain(&self.real)
    }

    /// The folder that it is in, unless that is the whole disk. If this one is a link, that is not where it leads.
    fn folder(&self, name: &'static str) -> Option<Self> {
        let folder = Path::new(&self.path).parent().filter(|it| it.parent().is_some())?;
        Self::new(folder, name, None, true).ok()
    }

    /// Whether another one is in this one, whichever way somebody gets to it.
    fn has(&self, other: &Self) -> bool {
        other.paths().all(|path| self.paths().any(|it| Path::new(path).starts_with(it)))
    }
}

/// Adds where Cargo builds to these directories, of which the first one is the profile. If it is in the worktree, it
/// has a name already. Otherwise whoever goes up from what Cargo makes gets there, and then to what is around it. If
/// the profile is in the folder of a machine, it is one step higher.
fn with_target(mut directories: Vec<Directory>, is_of_a_machine: bool) -> Vec<Directory> {
    let is_new = |it: &Directory| !directories[1..].iter().any(|other| other.moves && other.has(it));
    let folder = directories[0].folder(TARGET);
    let target = if is_of_a_machine { folder.and_then(|it| it.folder(TARGET)) } else { folder };
    directories.extend(target.filter(is_new));
    directories
}

impl Roots {
    /// Those of a compile that runs `here`.
    pub fn new(here: &Path, compile: &Compile, shared: &Shared) -> Result<Self, Reason> {
        let out_dir = &compile.out_dir;
        let profile = profile(out_dir).ok_or_else(|| format!("unknown layout of {}", out_dir.display()))?;
        let is_download = shared.has_package(here);
        let sources = (!is_download).then(|| match workspace(here, &compile.source, profile) {
            Some(workspace) => (workspace, Some(".".to_owned())),
            // Whoever has it somewhere else gets something else, so what is in it can say where it is.
            None => (here, None),
        });
        // What is for a machine that somebody has named is in a folder of its own. The macros are for this one, so they
        // are next to it.
        let machine =
            profile.parent().filter(|it| compile.target.as_ref().is_some_and(|machine| it.ends_with(machine)));
        let usual = Path::new("target").join(machine.and_then(Path::file_name).unwrap_or_default());
        let usual = usual.join(profile.file_name().unwrap_or_default());
        // Then what it writes for the workspace is right for the profile too.
        let is_usual = sources.as_ref().is_some_and(|(sources, _)| sources.join(&usual) == profile);
        let usual = format!("./{}", usual.display());
        let shown = (!is_usual).then(|| usual.clone());
        if has_links(profile, out_dir) || machine.is_some_and(|it| has_links(it.parent().unwrap_or(it), it)) {
            return Err(format!("{} is behind a link", out_dir.display()));
        }
        let mut directories = vec![Directory::new(profile, PROFILE, shown, true)?];
        if let Some((path, shown)) = sources {
            let moves = shown.is_some();
            directories.push(Directory::new(path, WORKSPACE, shown, moves)?);
            // What is next to the workspace moves with it too.
            if let Some(repository) = repository(path).filter(|it| moves && *it != path) {
                directories.push(Directory::new(repository, REPOSITORY, None, moves)?);
            }
        }
        let (shared, directories) = (shared.clone(), with_target(directories, machine.is_some()));
        Ok(Self { here: here.into(), written_profile: usual, is_download, shared, directories })
    }

    /// Those of a program that somebody runs in a worktree, and that may have a temporary directory only for it.
    /// Nothing if some of them is not text, if Cargo did not make the program, or if it is behind a link inside the
    /// profile.
    pub fn of_program(program: &Path, worktree: &Path, temporary: Option<&Path>, shared: Shared) -> Option<Self> {
        let directory = |path: &Path, name| Directory::new(path, name, None, true).ok();
        let folder = program.parent()?;
        let profile = profile(folder).filter(|it| !has_links(it, folder))?;
        let mut directories = vec![directory(profile, PROFILE)?, directory(worktree, WORKSPACE)?];
        if let Some(temporary) = temporary {
            // The slash at the end is not part of its name.
            directories.push(directory(&temporary.components().collect::<PathBuf>(), TEMPORARY)?);
        }
        let directories = with_target(directories, false);
        Some(Self { here: worktree.into(), written_profile: String::new(), is_download: false, shared, directories })
    }

    /// Where Cargo leaves what it makes.
    pub fn profile(&self) -> Option<&Path> {
        self.directories.iter().find(|it| it.name == PROFILE).map(|it| Path::new(&it.path))
    }

    /// The ways to say where that is.
    pub fn paths_of_profile(&self) -> Vec<String> {
        self.directories.iter().filter(|it| it.name == PROFILE).flat_map(Directory::paths).cloned().collect()
    }

    /// Those of a build script that runs in the directory of its package, which every worktree shares. Each one comes
    /// with its name, and the more precise ones come first. None of them moves here, because what is around them counts
    /// for a script in another way (`way_up` in `script/places`).
    pub fn of_script(package: &Path, directories: impl IntoIterator<Item = (&'static str, String)>) -> Self {
        let directory = |(name, path)| Directory { path, real: None, name, shown: None, moves: false };
        let directories = directories.into_iter().map(directory).collect();
        let (shared, here) = (Shared::default(), package.into());
        // rustc writes nothing here.
        Self { here, written_profile: String::new(), is_download: true, shared, directories }
    }

    /// The text with the directories as we got them, where they are written without their links.
    pub fn given(&self, text: &str) -> String {
        let reals = self.directories.iter().filter_map(|it| Some((it.real.as_ref()?, &it.path)));
        reals.fold(text.into(), |text, (real, given)| replace_path(&text, real, given))
    }

    /// The text with names instead of directories.
    pub fn neutral(&self, text: &str) -> String {
        self.directories.iter().fold(text.into(), |text, it| replace_path(&text, &it.path, it.name))
    }

    /// The text with the directories of this worktree instead of names.
    pub fn local(&self, text: &str) -> String {
        self.directories.iter().fold(text.into(), |text, it| text.replace(it.name, &it.path))
    }

    /// The one neutral name of a file, however rustc wrote it: what is where rustc runs is relative to it.
    /// The sources that every worktree shares have their whole path.
    pub fn name(&self, path: &str) -> String {
        let (neutral, here) = (self.neutral(&self.given(path)), self.neutral(&self.here.to_string_lossy()));
        match neutral.strip_prefix(&here) {
            Some(rest) if here.starts_with(WORKSPACE) && (rest.is_empty() || rest.starts_with('/')) => {
                rest.trim_start_matches('/').into()
            }
            _ => neutral,
        }
    }

    /// The file that a neutral path stands for here.
    pub fn path(&self, neutral: &str) -> PathBuf {
        self.here.join(self.local(neutral))
    }

    /// The folders on the way from the top of the worktree to something in it, given its name. None for what Cargo
    /// makes: there they change all the time, and nobody moves them.
    pub fn leading_to(&self, name: &str) -> Vec<PathBuf> {
        if name.starts_with('/') || name.starts_with(PROFILE) || name.starts_with(TARGET) {
            return Vec::new();
        }
        let is_inside = |it: &&Path| it.starts_with(&self.here) || self.outermost().any(|top| it.starts_with(top));
        self.path(name).ancestors().skip(1).take_while(is_inside).map(Path::to_owned).collect()
    }

    /// A path from where rustc runs, if it is below.
    pub fn below_here<'a>(&self, path: &'a Path) -> Option<&'a Path> {
        path.strip_prefix(&self.here).ok()
    }

    /// Where the package is, if it is outside the workspace and nobody downloaded it.
    pub fn package_outside(&self) -> Option<&str> {
        self.directories.iter().find(|it| !it.moves).map(|it| &*it.path)
    }

    /// What tells this worktree from others.
    pub fn digest(&self) -> Digest {
        let mut key = Key::new("roots");
        let moving = self.directories.iter().filter(|it| it.moves);
        moving.for_each(|it| it.paths().for_each(|path| key.add(it.name, path)));
        key.digest()
    }

    /// Whether one of the directories of this worktree is written in here.
    pub fn are_in(&self, bytes: &[u8]) -> bool {
        let mut moving = self.directories.iter().filter(|it| it.moves).flat_map(Directory::paths);
        moving.any(|it| memmem::find(bytes, it.as_bytes()).is_some())
    }

    /// The same for some parts of a file, which can be long.
    pub fn are_in_file(&self, file: &File, parts: &[Range<u64>]) -> io::Result<bool> {
        is_in_file(file, parts, self.longest(), |piece| self.are_in(piece))
    }

    /// The same for the [bitcode] of a library.
    pub fn are_in_bitcode(&self, library: &File) -> io::Result<bool> {
        let moving = self.outermost().map(Path::to_string_lossy).collect::<Vec<_>>();
        bitcode::has_any(library, &moving.iter().map(|it| &**it).collect::<Vec<_>>())
    }

    /// The digest of some parts of a file, whatever the directories are called. Their names can be longer in another
    /// worktree, and then so much else is different that the digest is another one.
    pub fn digest_of_file(&self, file: &File, parts: &[Range<u64>]) -> io::Result<Digest> {
        let mut digest = blake3::Hasher::new();
        read(file, parts, self.longest(), &mut |piece, new| {
            self.hide(piece);
            digest.update(&piece[..new]);
            true
        })?;
        Ok(digest.into())
    }

    /// Puts as many bytes that are in no path in the place of each directory.
    fn hide(&self, bytes: &mut [u8]) {
        for (path, mark) in self.directories.iter().flat_map(Directory::paths).zip((0..=u8::MAX).rev()) {
            let mut rest = &mut *bytes;
            while let Some(at) = memmem::find(rest, path.as_bytes()) {
                let (found, after) = rest[at..].split_at_mut(path.len());
                found.fill(mark);
                rest = after;
            }
        }
    }

    /// How long the longest of them is written.
    fn longest(&self) -> usize {
        self.directories.iter().flat_map(Directory::paths).map(String::len).max().unwrap_or(1)
    }

    /// Whether something [is near](is_near) this worktree or where it builds, given its name. If so, it can be
    /// something else for one that is in another [folder](Self::parents).
    pub fn is_near(&self, name: &str) -> bool {
        self.parents().any(|it| is_near(Path::new(name), it, &self.shared))
    }

    /// The folders of what is somewhere else in another worktree: the worktree itself, and the target directory if that
    /// is not in it. For what everybody shares, such as a download, that is all that there is. If there are links in
    /// between, also the folders where they really are. What we give the tests for their temporary files does not
    /// count, because it is always in the same one.
    pub fn parents(&self) -> impl Iterator<Item = &Path> {
        self.outermost().filter_map(Path::parent)
    }

    /// Those that are in no other one, whichever way somebody gets to them.
    fn outermost(&self) -> impl Iterator<Item = &Path> {
        let moving = || {
            let moving = self.directories.iter().filter(|it| it.moves && it.name != TEMPORARY);
            moving.flat_map(Directory::paths).map(Path::new)
        };
        let is_in_another = move |path: &Path| moving().any(|it| path != it && path.starts_with(it));
        moving().filter(move |it| !is_in_another(it))
    }

    /// All the folders that those are in, the nearest first. The whole disk does not count as one.
    pub fn folders(&self) -> impl Iterator<Item = &Path> {
        self.parents().flat_map(Path::ancestors).filter(|it| it.parent().is_some())
    }

    /// Where the directory with this name is in the others, if it is in any of them. Whoever goes up from there gets to
    /// the same places if this is the same.
    pub fn way_up(&self, name: &str) -> Option<String> {
        let (its, others): (Vec<_>, Vec<_>) = self.directories.iter().partition(|it| it.name == name);
        let path = its.first()?.path.clone();
        let path = others.iter().fold(path, |path, it| replace_path(&path, &it.path, it.name));
        path.starts_with('<').then_some(path)
    }

    /// What a place is called from each of the folders that this worktree is in too.
    pub fn names_from_above<'a>(&'a self, place: &'a str) -> impl Iterator<Item = &'a str> {
        self.folders().filter_map(|it| Path::new(place).strip_prefix(it).ok()?.to_str())
    }

    /// The folders on the way to this worktree, and to where it builds, [after which](called) something outside is
    /// called, given its name. For whoever has others, that can be something else.
    pub fn called_after(&self, name: &str) -> BTreeSet<&str> {
        let place = self.outside(name);
        place.iter().flat_map(|place| self.outermost().flat_map(|it| called::names_in(place, it))).collect()
    }

    /// Where a folder with this name is on those ways.
    pub fn where_called(&self, name: &str) -> Vec<String> {
        self.outermost().map(|it| called::where_is(name, it)).collect()
    }

    /// The place that a name stands for, if it is in none of these directories and does not belong to everybody.
    pub fn outside(&self, name: &str) -> Option<PathBuf> {
        let leaves =
            |name: &str| name.starts_with('/') || Path::new(name).components().any(|it| it == Component::ParentDir);
        let place = leaves(name).then(|| without_dots(&self.path(name)))?;
        let is_inside = self.directories.iter().flat_map(Directory::paths).any(|it| place.starts_with(it));
        (!is_inside && !self.shared.has(&place)).then_some(place)
    }

    /// What makes rustc write the same into its outputs in every worktree.
    pub fn neutral_options(&self) -> Vec<String> {
        // rustc uses the last one that fits, so the more precise ones come later.
        let shown = self.directories.iter().rev().filter_map(|it| Some((&it.path, it.shown.as_ref()?)));
        shown.map(|(path, shown)| format!("--remap-path-prefix={path}={shown}")).collect()
    }

    /// The directory behind a path that rustc wrote because of those options, and the rest of the path.
    pub fn behind<'a>(&self, written: &'a str) -> Option<(&str, &'a str)> {
        self.directories.iter().find_map(|it| {
            let rest = written.strip_prefix(it.shown.as_ref()?)?.strip_prefix('/')?;
            Some((it.path.as_str(), rest))
        })
    }
}

#[cfg(test)]
impl Roots {
    /// Those of a crate in a workspace, for the tests of other modules.
    pub fn of_member(workspace: &Path) -> Self {
        let compile = Compile { out_dir: workspace.join("target/debug/deps"), ..Compile::default() };
        Self::new(workspace, &compile, &Shared::default()).unwrap()
    }
}

/// The workspace that a package is a part of, given where rustc runs, what Cargo tells it to compile and where it
/// builds. Nothing if the package is outside.
///
/// For everything in the folder of the workspace Cargo runs rustc in its root, with a relative source. For the rest it
/// does so in the package, and gives the whole path. That one is in the panics and in the errors of whoever uses the
/// package, and `trybuild` looks for it there. Where Cargo builds does not say where the workspace is, because it can
/// be any folder.
fn workspace<'a>(here: &'a Path, source: &str, profile: &Path) -> Option<&'a Path> {
    if Path::new(source).is_relative() {
        return Some(here);
    }
    // What `cargo vendor` puts in a folder is the same package for Cargo in every worktree, and it wants this file
    // there.
    let is_vendored = here.join(".cargo-checksum.json").is_file();
    workspace_around(here).filter(|it| is_vendored && !is_for_another(it, profile))
}

/// The first one above a place.
fn workspace_around(place: &Path) -> Option<&Path> {
    place.ancestors().skip(1).find(|it| it.join("Cargo.lock").is_file())
}

/// Whether Cargo builds there for another workspace that is inside of this one, or for the one that `trybuild` makes.
/// rustc runs in the folder of that one, and does not find there what is in this one.
fn is_for_another(workspace: &Path, profile: &Path) -> bool {
    let is_inside = |it: PathBuf| workspace.canonicalize().is_ok_and(|this| it != this && it.starts_with(this));
    let is_of_trybuild = profile.ancestors().any(|it| it.ends_with("tests/trybuild"));
    is_of_trybuild || workspace_around(profile).and_then(|it| it.canonicalize().ok()).is_some_and(is_inside)
}

/// Whether somebody has put a link between a directory and a folder in it. Then the system has names for the files
/// there that we do not know.
fn has_links(directory: &Path, folder: &Path) -> bool {
    let (Ok(real), Ok(inside)) = (directory.canonicalize(), folder.canonicalize()) else { return false };
    inside.strip_prefix(real).ok() != folder.strip_prefix(directory).ok()
}

/// Whether something is in some parts of a file, which can be long. `is_in` looks for it in a piece, and it is not
/// longer than `longest`.
pub(crate) fn is_in_file(
    file: &File,
    parts: &[Range<u64>],
    longest: usize,
    is_in: impl Fn(&[u8]) -> bool,
) -> io::Result<bool> {
    let mut found = false;
    read(file, parts, longest, &mut |piece, _| {
        found = is_in(piece);
        !found
    })?;
    Ok(found)
}

/// Reads some parts of a file in pieces, so that whatever is not longer than `longest` is whole in one of them. `look`
/// gets each piece and how much of it will not come again, and says whether to go on.
fn read(
    file: &File,
    parts: &[Range<u64>],
    longest: usize,
    look: &mut dyn FnMut(&mut [u8], usize) -> bool,
) -> io::Result<()> {
    // It can start in one piece and end in the next, so each one begins with the end of another.
    let mut piece = vec![0; PIECE + longest];
    for part in parts {
        let (mut at, mut kept) = (part.start, 0);
        while at < part.end {
            let size = PIECE.min((part.end - at) as usize);
            file.read_exact_at(&mut piece[kept..kept + size], at)?;
            at += size as u64;
            let end = kept + size;
            kept = if at == part.end { 0 } else { end.min(longest - 1) };
            if !look(&mut piece[..end], end - kept) {
                return Ok(());
            }
            piece.copy_within(end - kept..end, 0);
        }
    }
    Ok(())
}

/// Whether something is near a worktree, given any directory of that one: there is a folder that both are in, and that
/// is not the whole disk. If the worktree was somewhere else, whoever goes up from there would find another one. What
/// belongs to everybody is in one place for all.
pub(crate) fn is_near(path: &Path, worktree: &Path, shared: &Shared) -> bool {
    let top = |path: &Path| path.components().nth(1).map(|it| it.as_os_str().to_owned());
    path.is_absolute() && top(path) == top(worktree) && !shared.has(path)
}

/// The path that is left if every step up takes away the one before.
pub(crate) fn without_dots(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => _ = clean.pop(),
            Component::CurDir => {}
            _ => clean.push(part),
        }
    }
    clean
}

/// The worktree of Git or Jujutsu that a directory is in.
pub(crate) fn repository(directory: &Path) -> Option<&Path> {
    directory.ancestors().find(|it| [".git", ".jj"].iter().any(|own| it.join(own).exists()))
}

/// The directory of the profile, from where Cargo wants the outputs of one crate.
///
/// Today that is `<profile>/build/<package>/<hash>/out`. Before it was `<profile>/deps`, `<profile>/examples`
/// or, for a build script, `<profile>/build/<package>-<hash>`. Build scripts compile things too, inside the
/// directory they were given.
pub(crate) fn profile(out_dir: &Path) -> Option<&Path> {
    let is_hash = |name: &str| name.len() == 16 && name.bytes().all(|it| it.is_ascii_hexdigit());
    let name = |path: &Path| path.file_name().and_then(|it| it.to_str()).map(str::to_owned).unwrap_or_default();
    if !out_dir.is_absolute() {
        return None;
    }
    if ["deps", "examples"].contains(&name(out_dir).as_str()) {
        return out_dir.parent();
    }
    out_dir.ancestors().find_map(|package| {
        let (name, above) = (name(package), package.parent()?);
        let build = match name.rsplit_once('-') {
            _ if is_hash(&name) => above.parent()?,
            Some((_, hash)) if is_hash(hash) => above,
            _ => return None,
        };
        build.ends_with("build").then(|| build.parent())?
    })
}

/// Replaces a directory where it is a whole path, or the beginning of one.
fn replace_path(text: &str, directory: &str, name: &str) -> String {
    let continues = |it: char| it.is_alphanumeric() || ['.', '_', '-'].contains(&it);
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(directory) {
        let (before, after) = (&rest[..at], &rest[at + directory.len()..]);
        let previous = before.chars().next_back().or_else(|| result.chars().next_back());
        let is_whole = !previous.is_some_and(continues) && !after.starts_with(continues);
        result.push_str(before);
        result.push_str(if is_whole { name } else { directory });
        rest = after;
    }
    result + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT: &str = "/home/w/target/debug/build/leaf/2bc67de9803cd479/out";

    fn shared() -> Shared {
        Shared::new(&[("HOME".to_owned(), "/home".to_owned())].into())
    }

    /// For a source and the directory where its outputs go, as Cargo gives them to a rustc that runs `here`.
    fn roots(here: &str, source: &str, out_dir: &str) -> Result<Roots, Reason> {
        let compile = Compile { source: source.into(), out_dir: out_dir.into(), ..Compile::default() };
        Roots::new(Path::new(here), &compile, &shared())
    }

    fn member() -> Roots {
        roots("/home/w", "leaf/src/lib.rs", OUT).unwrap()
    }

    /// What rustc is told, without the name of the option.
    fn told(roots: &Roots) -> Vec<String> {
        roots.neutral_options().iter().map(|it| it.replace("--remap-path-prefix=", "")).collect()
    }

    fn profile(out_dir: &str) -> Result<String, Reason> {
        roots("/home/w", "leaf/src/lib.rs", out_dir).map(|it| it.directories[0].path.clone())
    }

    #[test]
    fn the_directory_of_the_profile_is_found_in_every_layout() {
        for (out_dir, found) in [
            (OUT, "/home/w/target/debug"),
            ("/t/aarch64-apple-darwin/release/build/build/2bc67de9803cd479/out", "/t/aarch64-apple-darwin/release"),
            ("/t/debug/deps", "/t/debug"),
            ("/t/debug/examples", "/t/debug"),
            ("/t/debug/build/proc-macro2-6e94a2ccab7367b4", "/t/debug"),
            // What a build script compiles to find out what the compiler can do.
            ("/t/debug/build/anyhow-6e94a2ccab7367b4/out", "/t/debug"),
            ("/t/debug/build/anyhow/6e94a2ccab7367b4/out/probe", "/t/debug"),
        ] {
            assert_eq!(profile(out_dir).as_deref(), Ok(found), "{out_dir}");
        }
        let (without_build, no_hash) = ("/t/debug/leaf/6e94a2ccab7367b4/out", "/t/debug/build/leaf/cafe/out");
        for strange in ["/somewhere", "/t/build/x/out", "relative/debug/deps", without_build, no_hash] {
            assert!(profile(strange).is_err(), "{strange}");
        }
    }

    #[test]
    fn names_stand_for_directories_and_back() {
        let text = "a=/home/w/target/debug/build/x/out, b=/home/w/leaf/src/lib.rs, c=/home/w";
        let neutral = member().neutral(text);
        assert_eq!(neutral, "a=<profile>/build/x/out, b=<workspace>/leaf/src/lib.rs, c=<workspace>");
        assert_eq!(member().local(&neutral), text);
    }

    #[test]
    fn a_longer_name_is_another_directory() {
        let twice = "/private/home/w/home/w";
        for other in
            ["/home/w2/x", "/home/w-old", "/home/w_2/x", "/home/w.bak/x", "/home/wñ/x", "/private/home/w/x", twice]
        {
            assert_eq!(member().neutral(other), other);
        }
    }

    #[test]
    fn paths_are_found_from_where_rustc_runs() {
        assert_eq!(member().path("leaf/src/lib.rs"), Path::new("/home/w/leaf/src/lib.rs"));
        assert_eq!(member().path("<profile>/build/x/out/t.rs"), Path::new("/home/w/target/debug/build/x/out/t.rs"));
        assert_eq!(member().path("/usr/include/x.h"), Path::new("/usr/include/x.h"));
    }

    #[test]
    fn a_file_has_one_name() {
        for path in ["leaf/src/lib.rs", "/home/w/leaf/src/lib.rs"] {
            assert_eq!(member().name(path), "leaf/src/lib.rs");
        }
        assert_eq!(member().name("/home/w"), "");
        assert_eq!(member().name("/home/w/target/debug/build/x/out/t.rs"), "<profile>/build/x/out/t.rs");
        assert_eq!(member().name("/usr/include/x.h"), "/usr/include/x.h");
    }

    #[test]
    fn a_file_behind_a_link_has_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
        for folder in ["w", "disk/debug/deps"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        std::os::unix::fs::symlink(dir.join("disk"), dir.join("w/target")).unwrap();
        let roots = roots(&path("w"), "leaf/src/lib.rs", &path("w/target/debug/deps")).unwrap();
        for file in ["w/target/debug/deps/libmac.dylib", "disk/debug/deps/libmac.dylib"] {
            assert_eq!(roots.name(&path(file)), "<profile>/deps/libmac.dylib");
        }
        assert_eq!(roots.path("<profile>/deps/x"), dir.join("w/target/debug/deps/x"));
        assert_eq!(roots.name(&path("disk/release/x")), "target/release/x");
        assert_eq!(roots.parents().collect::<Vec<_>>(), [&dir, &dir], "the worktree and the disk are both there");
        let word = |folder: &str| format!("-Wl,-exported_symbols_list,{}/list", path(folder));
        assert_eq!(roots.given(&word("disk/debug/deps")), word("w/target/debug/deps"));
        assert_eq!(roots.paths_of_profile(), [path("w/target/debug"), path("disk/debug")]);
        assert!(roots.are_in(path("disk/debug/x").as_bytes()));
        // In a text it is something else, because the code could tell.
        assert_eq!(roots.neutral(&path("disk/debug")), path("disk/debug"));
        let moved = Directory { real: None, ..roots.directories[0].clone() };
        assert_ne!(
            Roots { directories: vec![moved, roots.directories[1].clone()], ..roots.clone() }.digest(),
            roots.digest()
        );
    }

    #[test]
    fn a_worktree_behind_a_link_is_in_two_folders() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
        std::fs::create_dir_all(dir.join("disk/deep/w")).unwrap();
        std::os::unix::fs::symlink(dir.join("disk/deep"), dir.join("link")).unwrap();
        let roots = roots(&path("link/w"), "leaf/src/lib.rs", &path("link/w/target/debug/deps")).unwrap();
        assert_eq!(roots.parents().collect::<Vec<_>>(), [dir.join("link"), dir.join("disk/deep")]);
        assert!(roots.names_from_above(&path("disk/.env")).any(|it| it == ".env"), "it is there if they really go up");
        assert!(roots.names_from_above(&path("link/.env")).any(|it| it == ".env"));
    }

    #[test]
    fn a_link_below_the_profile_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
        let own = "leaf/2bc67de9803cd479/out";
        for folder in [&format!("w/target/debug/build/{own}"), &format!("disk/{own}"), "w/target/release"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for link in ["w/target/debug/deps", "w/target/release/build"] {
            std::os::unix::fs::symlink(dir.join("disk"), dir.join(link)).unwrap();
        }
        let roots = |out_dir: &str| roots(&path("w"), "leaf/src/lib.rs", &path(out_dir));
        for out_dir in ["w/target/debug/deps", &format!("w/target/release/build/{own}")] {
            assert_eq!(roots(out_dir), Err(format!("{} is behind a link", path(out_dir))));
            assert_eq!(Roots::of_program(&dir.join(out_dir).join("leaf"), &dir.join("w"), None, shared()), None);
        }
        assert!(roots(&format!("w/target/debug/build/{own}")).is_ok());
    }

    #[test]
    fn downloaded_sources_are_the_same_for_everybody() {
        let here = "/home/.cargo/registry/src/index.crates.io-1949/serde-1.0.228";
        let serde = roots(here, &format!("{here}/src/lib.rs"), OUT).unwrap();
        assert_eq!(serde.name(&format!("{here}/src/lib.rs")), format!("{here}/src/lib.rs"));
        assert!(!serde.are_in(here.as_bytes()));
        assert!(serde.is_download && !member().is_download);
        assert_eq!(told(&serde), ["/home/w/target/debug=./target/debug"]);
    }

    #[test]
    fn rustc_writes_relative_paths_wherever_the_target_directory_is() {
        assert_eq!(told(&member()), ["/home/w=."]);
        for profile in ["/fast/w1/debug", "/home/target/debug", "/home/w/target/agents/one/debug", "/home/w/out/debug"]
        {
            let elsewhere = roots("/home/w", "leaf/src/lib.rs", &format!("{profile}/deps")).unwrap();
            assert_eq!(told(&elsewhere), ["/home/w=.".to_owned(), format!("{profile}=./target/debug")]);
            assert_eq!(elsewhere.name("/home/w/leaf/src/lib.rs"), "leaf/src/lib.rs");
            assert_eq!(elsewhere.name(&format!("{profile}/build/x")), "<profile>/build/x");
            assert_eq!(elsewhere.behind("./target/debug/build/x"), Some((profile, "build/x")));
        }
    }

    #[test]
    fn a_vendored_package_is_a_part_of_the_workspace_wherever_cargo_builds() {
        let dir = tempfile::tempdir().unwrap();
        let around = dir.path().canonicalize().unwrap();
        let workspace = around.join("w");
        let path = |name: &str| workspace.join(name).to_str().unwrap().to_owned();
        let (serde, source) = (path("vendor/serde"), path("vendor/serde/src/lib.rs"));
        std::fs::create_dir_all(&serde).unwrap();
        for file in ["Cargo.lock", "vendor/serde/.cargo-checksum.json", "vendor/serde/Cargo.lock"] {
            std::fs::write(path(file), "").unwrap();
        }
        // The worktree of an agent can be inside of the main one, and build there too.
        std::fs::write(around.join("Cargo.lock"), "").unwrap();
        let theirs = around.join("target/agents/one/debug").to_str().unwrap().to_owned();
        let of = |profile: &str| roots(&serde, &source, &format!("{profile}/deps")).unwrap();
        for profile in [path("target/debug"), path("target/chispa/a-machine/debug"), "/fast/w1/debug".into(), theirs] {
            // Cargo runs rustc in the directory of the package.
            let vendored = of(&profile);
            assert_eq!(told(&vendored)[0], format!("{}=.", workspace.display()), "{profile}");
            let its = (workspace.to_str().unwrap(), "vendor/serde/src/lib.rs");
            assert_eq!(vendored.behind("./vendor/serde/src/lib.rs"), Some(its));
            let name = vendored.name(&source);
            assert_eq!(name, vendored.name("src/lib.rs"));
            let next_to_it = vendored.name(&path("vendor/serde_derive/src/lib.rs"));
            assert_eq!(next_to_it, "<workspace>/vendor/serde_derive/src/lib.rs");
            assert_eq!(vendored.path(&name), Path::new(&source));
        }
        // Another workspace has its packages from there, and rustc runs in the folder of that one.
        std::fs::create_dir(path("fuzz")).unwrap();
        std::fs::write(path("fuzz/Cargo.lock"), "").unwrap();
        for profile in ["fuzz/target/debug", "target/tests/trybuild/debug", "target/tests/trybuild/a-machine/debug"] {
            assert_eq!(of(&path(profile)).package_outside(), Some(&*serde), "{profile}");
        }
        for folder in [&around, &workspace] {
            std::fs::remove_file(folder.join("Cargo.lock")).unwrap();
        }
        assert_eq!(of("/fast/w1/debug").package_outside(), Some(&*serde), "nobody knows whose it is");
    }

    #[test]
    fn a_package_outside_the_workspace() {
        let outside = roots("/home/libs/shared", "/home/libs/shared/src/lib.rs", OUT).unwrap();
        assert_eq!(told(&outside), ["/home/w/target/debug=./target/debug"], "it says where it is");
        assert!(!outside.are_in(b"/home/libs/shared/src/lib.rs") && outside.are_in(b"/home/w/target/debug/build/x"));
        assert_eq!(outside.behind("./target/debug/build/x"), Some(("/home/w/target/debug", "build/x")));
        assert_eq!(outside.name("/home/libs/shared/src/lib.rs"), "src/lib.rs");
        assert_eq!((outside.package_outside(), member().package_outside()), (Some("/home/libs/shared"), None));
        // The last one is how `trybuild` builds the crate that it tests.
        for profile in ["/fast/w1/debug", "/home/target/debug", "/home/libs/shared/target/tests/trybuild/debug"] {
            let outside =
                roots("/home/libs/shared", "/home/libs/shared/src/lib.rs", &format!("{profile}/deps")).unwrap();
            assert_eq!(told(&outside), [format!("{profile}=./target/debug")]);
        }
    }

    #[test]
    fn a_workspace_that_is_only_a_part_of_a_repository() {
        let dir = tempfile::tempdir().unwrap();
        let (repository, workspace) = (dir.path().join("one"), dir.path().join("one/rust"));
        std::fs::create_dir_all(workspace.join("leaf")).unwrap();
        // In a worktree this is a file.
        std::fs::write(repository.join(".git"), "").unwrap();
        let roots = Roots::of_member(&workspace);
        let words = repository.join("shared/words.txt").display().to_string();
        assert_eq!(roots.name(&words), "<repository>/shared/words.txt");
        assert_eq!(roots.path("<repository>/shared/words.txt"), Path::new(&words));
        assert_eq!(roots.name(&workspace.join("leaf/src/lib.rs").to_string_lossy()), "leaf/src/lib.rs");
        assert_eq!(told(&roots), [format!("{}=.", workspace.display())], "its files have their whole path");
        assert!(roots.are_in(words.as_bytes()));
        assert!(!roots.is_near("<repository>/.env") && !roots.is_near("leaf/.env") && !roots.is_near("build.rs"));
        assert_eq!(roots.way_up(WORKSPACE).as_deref(), Some("<repository>/rust"));
        assert_eq!(roots.way_up(PROFILE).as_deref(), Some("<workspace>/target/debug"));
        assert_eq!(roots.leading_to("<repository>/shared/words.txt"), [repository.join("shared"), repository.clone()]);
        assert_eq!(roots.leading_to("leaf/lib.rs"), [workspace.join("leaf"), workspace.clone(), repository.clone()]);
        assert_eq!(roots.leading_to("<profile>/build/leaf/out/table.rs"), [""; 0].map(PathBuf::from), "Cargo makes it");
        assert_eq!(roots.leading_to("/usr/share/dict/words"), [""; 0].map(PathBuf::from), "it is outside");
        std::fs::rename(repository.join(".git"), repository.join(".jj")).unwrap();
        assert_eq!(Roots::of_member(&workspace).name(&words), "<repository>/shared/words.txt");
        std::fs::rename(repository.join(".jj"), workspace.join(".git")).unwrap();
        assert_eq!(Roots::of_member(&workspace).name(&words), words);
    }

    #[test]
    fn what_is_near_a_worktree_is_not_the_same_for_all() {
        let roots = roots("/home/me/w", "leaf/src/lib.rs", "/home/me/w/target/debug/deps").unwrap();
        for near in ["/home/me/.env", "/home/me/shared/deep/words.txt", "/home/other/x", "/home/.cargo/config.toml"] {
            assert!(roots.is_near(near), "{near}");
        }
        let shared_by_all =
            ["/home/.cargo/registry/src/index/serde-1.0.0/README.md", "/home/.rustup/toolchains/1.100.1/lib/x"];
        for far in ["/usr/share/words.txt", "leaf/.env", "/"].into_iter().chain(shared_by_all) {
            assert!(!roots.is_near(far), "{far}");
        }
        assert!(!is_near(Path::new("/x"), Path::new("/"), &shared()), "the whole disk");
        let from_above = |place| roots.names_from_above(place).collect::<Vec<_>>();
        assert_eq!(from_above("/home/me/shared/words.txt"), ["shared/words.txt", "me/shared/words.txt"]);
        assert_eq!(from_above("/home/other/x"), ["other/x"]);
        assert_eq!(from_above("/usr/share/words.txt"), [""; 0]);
    }

    #[test]
    fn a_place_outside_can_be_called_after_the_worktree_or_after_where_it_builds() {
        let roots = roots("/home/me/one", "leaf/src/lib.rs", "/fast/of-1/debug/deps").unwrap();
        let names = |place: &str| roots.called_after(place).into_iter().collect::<Vec<_>>();
        for place in ["/home/me/one.txt", "/tmp/one", "../data/one", "leaf/src/../../../one.txt", "<profile>/../../one"]
        {
            assert_eq!(names(place), ["one"], "{place}");
        }
        assert_eq!(names("/tmp/of-1/x"), ["of-1"]);
        assert_eq!(names("/tmp/me/one"), ["me", "one"]);
        let toolchain = "/home/.rustup/toolchains/one/lib";
        for place in ["config/one.toml", "leaf/../one.toml", "<profile>/one", "/home/me/one", "/usr/bin/one", toolchain]
        {
            assert_eq!(names(place), [""; 0], "{place}");
        }
        assert_eq!(roots.where_called("one"), ["*/*/*/one", "*/*/*"]);
    }

    #[test]
    fn where_cargo_builds_moves_too_if_it_is_not_in_the_worktree() {
        let elsewhere = roots("/home/w", "leaf/src/lib.rs", "/fast/of-w/debug/deps").unwrap();
        assert_eq!(elsewhere.name("/fast/of-w/flavour.txt"), "<target>/flavour.txt");
        assert_eq!(elsewhere.name("/fast/of-w/debug/x"), "<profile>/x");
        assert!(elsewhere.is_near("/fast/flavour.txt") && elsewhere.is_near("/home/flavour.txt"));
        assert!(elsewhere.are_in(b"/fast/of-w/flavour.txt"));
        assert_eq!(elsewhere.parents().collect::<Vec<_>>(), [Path::new("/home"), Path::new("/fast")]);

        // Of these we only know where they are built, which is in some worktree.
        for here in ["/home/.cargo/registry/src/index/serde-1.0.228", "/libs/shared"] {
            let shared = roots(here, &format!("{here}/src/lib.rs"), OUT).unwrap();
            assert!(shared.is_near("/home/w/flavour.txt"), "{here}");
            assert_eq!(shared.parents().collect::<Vec<_>>(), [Path::new("/home/w")]);
        }

        let program = Path::new("/fast/of-w/debug/deps/leaf");
        let of_program = Roots::of_program(program, Path::new("/home/w"), None, shared());
        assert_eq!(of_program.unwrap().parents().collect::<Vec<_>>(), [Path::new("/home"), Path::new("/fast")]);
        let at_the_top = roots("/home/w", "leaf/src/lib.rs", "/debug/deps").unwrap();
        assert_eq!(at_the_top.name("/usr/include/x.h"), "/usr/include/x.h", "the whole disk is no target directory");
    }

    #[test]
    fn whoever_goes_up_gets_to_the_same_places_if_the_way_is_the_same() {
        let way_up = |here: &str, target: &str| {
            let roots = roots(here, "leaf/src/lib.rs", &format!("{target}/deps")).unwrap();
            [PROFILE, WORKSPACE].map(|it| roots.way_up(it))
        };
        let from_profile = |target: &str| way_up("/home/w", target)[0].clone().unwrap();
        assert_eq!(from_profile("/home/w/target/debug"), "<workspace>/target/debug");
        assert_eq!(from_profile("/home/w/target/chispa/debug"), "<workspace>/target/chispa/debug");
        for elsewhere in ["/fast/of-w/debug", "/home/another/debug"] {
            assert_eq!(from_profile(elsewhere), "<target>/debug", "what is around that one is near");
        }
        assert_eq!(way_up("/home/w", "/home/w/target/debug")[1], None, "it is in none of the others");
        // As `trybuild` has it.
        let inside = way_up("/t/tests/trybuild/leaf", "/t/tests/trybuild/debug");
        assert_eq!(inside, ["<target>/debug", "<target>/leaf"].map(|it| Some(it.into())));
    }

    #[test]
    fn what_is_around_a_profile_that_is_a_link_keeps_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
        for folder in ["w/target", "disk/of-w/deps"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        std::os::unix::fs::symlink(dir.join("disk/of-w"), dir.join("w/target/debug")).unwrap();
        let roots = roots(&path("libs/shared"), &path("libs/shared/src/lib.rs"), &path("w/target/debug/deps")).unwrap();
        assert_eq!(roots.name(&path("disk/of-w/x")), "<profile>/x");
        assert_eq!(roots.name(&path("w/target/flavour.txt")), "<target>/flavour.txt");
        assert_eq!(roots.name(&path("disk/flavour.txt")), path("disk/flavour.txt"), "that is another file");
        assert!(roots.is_near(&path("disk/flavour.txt")));
    }

    #[test]
    fn a_build_for_another_machine() {
        let triple = "aarch64-apple-ios";
        let told = |here: &str, source: &str, target: &str| {
            let out_dir = format!("{target}/{triple}/debug/build/leaf/2bc67de9803cd479/out").into();
            let compile = Compile { source: source.into(), out_dir, target: Some(triple.into()), ..Compile::default() };
            told(&Roots::new(Path::new(here), &compile, &shared()).unwrap())
        };
        assert_eq!(told("/home/w", "leaf/src/lib.rs", "/home/w/target"), ["/home/w=."]);
        let elsewhere = ["/home/w=.", "/fast/aarch64-apple-ios/debug=./target/aarch64-apple-ios/debug"];
        assert_eq!(told("/home/w", "leaf/src/lib.rs", "/fast"), elsewhere);
    }

    /// It is for this one, so it is not in the folder of the other.
    #[test]
    fn a_macro_has_the_same_name_everywhere_in_a_build_for_another_machine() {
        let build = |here: &str, target: &str| {
            let out_dir = format!("{target}/aarch64-apple-ios/debug/build/leaf/2bc67de9803cd479/out").into();
            let compile = Compile { source: "src/lib.rs".into(), out_dir, ..Compile::default() };
            let compile = Compile { target: Some("aarch64-apple-ios".into()), ..compile };
            Roots::new(Path::new(here), &compile, &shared())
        };
        let download = "/home/.cargo/registry/src/index/serde-1.0.228";
        for (here, target, name) in [
            (download, "/home/w/target", "<target>"),
            (download, "/fast/of-w", "<target>"),
            ("/home/w", "/fast/of-w", "<target>"),
            ("/home/w", "/home/w/target", "target"),
        ] {
            let roots = build(here, target).unwrap();
            let library = format!("{target}/debug/build/mac/1/out/libmac.dylib");
            assert_eq!(roots.name(&library), format!("{name}/debug/build/mac/1/out/libmac.dylib"));
            assert!(roots.are_in(library.as_bytes()), "whoever has this inside is only good here");
            assert_eq!(roots.name(&format!("{target}/aarch64-apple-ios/debug/x")), "<profile>/x");
        }

        let dir = tempfile::tempdir().unwrap();
        let (dir, target) = (dir.path(), dir.path().join("w/target"));
        for folder in [dir.join("disk/debug"), target.clone()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::os::unix::fs::symlink(dir.join("disk"), target.join("aarch64-apple-ios")).unwrap();
        let why = build(download, target.to_str().unwrap()).unwrap_err();
        assert!(why.ends_with("is behind a link"), "{why}");
    }

    #[test]
    fn a_directory_is_noticed_anywhere_in_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        // It is longer than the one of the profile, which comes first.
        let root = b"/home/of/somebody/w";
        let roots = roots("/home/of/somebody/w", "leaf/src/lib.rs", "/t/debug/deps").unwrap();
        for at in [0, 1, PIECE - root.len(), PIECE - 3, PIECE - 1, PIECE, 2 * PIECE - 2, 3 * PIECE] {
            let mut bytes = vec![b'/'; 3 * PIECE + 50];
            bytes[at..at + root.len()].copy_from_slice(root);
            std::fs::write(&path, bytes).unwrap();
            let file = File::open(&path).unwrap();
            let (at, size) = (at as u64, root.len() as u64);
            assert!(roots.are_in_file(&file, &[0..0, 0..3 * PIECE as u64 + 50]).unwrap(), "{at}");
            assert!(roots.are_in_file(&file, &[0..0, at..at + size]).unwrap(), "{at}");
            assert!(!roots.are_in_file(&file, &[0..at + size - 1, at + 1..3 * PIECE as u64]).unwrap(), "{at}");
        }
    }

    #[test]
    fn whoever_builds_outside_the_worktree_has_two_places_that_tell_it_from_others() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        let roots = roots("/home/of/w", "leaf/src/lib.rs", "/targets/of/w/debug/deps").unwrap();
        for (place, is_ours) in
            [("/home/of/w/leaf", true), ("/targets/of/w/debug/leaf", true), ("/home/of/v/leaf", false)]
        {
            std::fs::write(&path, place).unwrap();
            let (file, whole) = (File::open(&path).unwrap(), 0..place.len() as u64);
            assert_eq!(roots.are_in(place.as_bytes()), is_ours, "{place}");
            assert_eq!(roots.are_in_file(&file, &[whole]).unwrap(), is_ours, "{place}");
            assert_eq!(roots.are_in_bitcode(&file).unwrap(), is_ours, "{place}");
        }
    }

    #[test]
    fn a_file_has_the_same_digest_wherever_the_worktree_is() {
        let dir = tempfile::tempdir().unwrap();
        let digest = |worktree: &str, at: usize, text: &str| {
            let program = format!("{worktree}/target/debug/deps/leaf-2bc67de9803cd479");
            let roots =
                Roots::of_program(Path::new(&program), Path::new(worktree), Some(Path::new("/tmp/w/")), shared())
                    .unwrap();
            let mut bytes: Vec<u8> = (0..3 * PIECE + 100).map(|it| it as u8 & 127).collect();
            bytes[at..at + text.len()].copy_from_slice(text.as_bytes());
            let path = dir.path().join("file");
            std::fs::write(&path, &bytes).unwrap();
            roots
                .digest_of_file(
                    &File::open(&path).unwrap(),
                    &[0..PIECE as u64 + 9, PIECE as u64 + 9..bytes.len() as u64],
                )
                .unwrap()
        };
        for at in [0, 1, PIECE - 40, PIECE - 3, PIECE - 1, PIECE + 9, 2 * PIECE - 2, 2 * PIECE + 7, 3 * PIECE] {
            for rest in ["", "/leaf/data", "/target/debug/leaf", "/target/debug/home/w /home/w"] {
                let one = digest("/home/w", at, &format!("/home/w{}", rest));
                assert_eq!(
                    digest("/home/v", at, &format!("/home/v{}", rest.replace("/home/w", "/home/v"))),
                    one,
                    "{at} {rest}"
                );
                assert_ne!(digest("/home/v", at, &format!("/home/w{rest}")), one, "another place: {at} {rest}");
            }
            assert_ne!(digest("/home/w", at, "/home/w/target/debug"), digest("/home/w", at, "/home/w/target/relea"));
            assert_ne!(digest("/home/w", at, "/home/w"), digest("/home/w", at, "/tmp/w/"), "each one has its own mark");
        }
    }

    #[test]
    fn a_program_has_a_place_for_what_it_needs_for_a_moment() {
        let program = Path::new("/home/w/target/chispa/debug/build/leaf/2bc67de9803cd479/out/leaf-2bc67de9803cd479");
        let of = |temporary| Roots::of_program(program, Path::new("/home/w"), temporary, shared()).unwrap();
        let roots = of(Some(Path::new("/tmp/chispa-7/")));
        assert_eq!(roots.neutral("/tmp/chispa-7/"), "<temporary>/");
        assert_eq!(roots.neutral("/home/w/target/chispa/debug/leaf:/home/w/leaf"), "<profile>/leaf:<workspace>/leaf");
        assert_eq!(roots.name("/home/w/leaf/data"), "leaf/data");
        assert_eq!(roots.path("leaf/data"), Path::new("/home/w/leaf/data"));
        assert_eq!(of(None).neutral("/tmp/chispa-7/"), "/tmp/chispa-7/");
        assert!(Roots::of_program(Path::new("/usr/bin/true"), Path::new("/home/w"), None, shared()).is_none());
    }

    #[test]
    fn a_directory_is_noticed_in_the_middle_of_anything() {
        assert!(member().are_in(b"\x00\x01/home/w/here\xff"));
        assert!(member().are_in(b"xx/home/w"));
        assert!(!member().are_in(b"/home/"));
        assert!(!member().are_in(b""));
    }
}
