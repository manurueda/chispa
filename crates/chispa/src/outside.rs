//! What a package reads that is not in it, as far as somebody can know that.
//!
//! A macro can read a file or a folder anywhere, as `sqlx::migrate!("../../migrations")` does. On a stable compiler
//! nobody hears of it, so when something changes there Cargo finds nothing to do. But whoever calls the macro has
//! written the path in a string, in a source or in a file with settings for it such as `askama.toml`, or has a link to
//! that place in the package. Some macros begin at the package, and others where the source is.
//!
//! A path in a string can be there for something else. Then the package is made again once more than it had to be.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::Bound;
use std::path::{Component, Path, PathBuf};

use chispa_snapshot::Snapshot;

/// Where there is a hash of all data, among the packages in a note. Nothing in a worktree has this path, nor any below
/// the other one.
const DATA: &str = "/[data]";
/// Below this there is for each package that names a place a hash of what is there.
const NAMED: &str = "/[named]";

/// A hash of the `data` in the places outside of each package that it names, by [what it is called in a note](package).
/// Those are what Cargo does not see by itself, each one with what it says.
///
/// To know what a package names somebody has to read all the sources. If no data have changed since the note of
/// `before`, nobody has to, and all of it is as it was.
pub fn hashes(
    root: &Path,
    snapshot: &Snapshot,
    data: &[(&Path, Vec<u8>)],
    before: &BTreeMap<PathBuf, String>,
) -> BTreeMap<PathBuf, String> {
    let mut all = Vec::new();
    data.iter().for_each(|(path, says)| add(&mut all, (path, says)));
    let all = hash(&all);
    if before.get(Path::new(DATA)) == Some(&all) {
        let is_ours = |it: &(&PathBuf, &String)| it.0.starts_with(DATA) || it.0.starts_with(NAMED);
        return before.iter().filter(is_ours).map(|(path, hash)| (path.clone(), hash.clone())).collect();
    }
    let named = named(root, snapshot);
    let mut hashes = BTreeMap::<&Path, Vec<u8>>::new();
    // One that names other places has another hash, also if there is nothing there now.
    for (place, package) in named.iter().flat_map(|(place, all)| all.iter().map(move |it| (place, it))) {
        add(hashes.entry(package).or_default(), (place, &[]));
    }
    for (file, says) in data {
        let theirs: BTreeSet<_> = file.ancestors().filter_map(|it| named.get(it)).flatten().collect();
        theirs.into_iter().for_each(|it| add(hashes.entry(it).or_default(), (file, says)));
    }
    let name = |(package, counts): (&Path, Vec<u8>)| (Path::new(NAMED).join(package), hash(&counts));
    hashes.into_iter().map(name).chain([(DATA.into(), all)]).collect()
}

/// The package that a path in a note is about. The others are packages themselves, or something that is in no worktree.
pub fn package(noted: &Path) -> &Path {
    noted.strip_prefix(NAMED).unwrap_or(noted)
}

/// Adds a path to what [counts](hash), with what there is.
pub fn add(counts: &mut Vec<u8>, (path, says): (&Path, &[u8])) {
    counts.extend_from_slice(path.as_os_str().as_encoded_bytes());
    counts.push(0);
    counts.extend_from_slice(says);
}

/// A hash of all that counts, as it is written down. It takes a fraction of the time if it is all there from the start.
pub fn hash(counts: &[u8]) -> String {
    blake3::hash(counts).to_hex().to_string()
}

/// The places in the worktree that some packages name and do not have, each one with those packages. A folder with
/// packages in it is none of them: many sources name the top of the workspace, and nearly everything is there.
fn named(root: &Path, snapshot: &Snapshot) -> BTreeMap<PathBuf, BTreeSet<PathBuf>> {
    let packages: BTreeSet<_> = snapshot.packages().collect();
    let has_packages = |place: &Path| {
        let next = packages.range::<Path, _>((Bound::Included(place), Bound::Unbounded)).next();
        next.is_some_and(|it| it.starts_with(place))
    };
    let mut named = BTreeMap::<_, BTreeSet<_>>::new();
    for (file, is_link, _) in snapshot.names() {
        let folder = file.parent().unwrap_or(file);
        let Some(package) = folder.ancestors().find(|it| packages.contains(*it)) else { continue };
        let places = if is_link { behind(root, file) } else { in_strings(root, file, [package, folder]) };
        for place in places.into_iter().filter(|it| !it.starts_with(package) && !has_packages(it)) {
            named.entry(place).or_default().insert(package.to_owned());
        }
    }
    named
}

/// Where a link leads.
fn behind(root: &Path, link: &Path) -> Vec<PathBuf> {
    let there = fs::read_link(root.join(link)).ok().filter(|it| it.is_relative());
    there.and_then(|it| place(link.parent()?, &it)).into_iter().collect()
}

/// Where the paths in the strings of a file lead from these folders. The manifest is not read: Cargo sees by itself
/// what it says, and in many workspaces each one names the same README.
fn in_strings(root: &Path, file: &Path, from: [&Path; 2]) -> Vec<PathBuf> {
    let is_one = file.extension().is_some_and(|it| it == "rs" || it == "toml") && !file.ends_with("Cargo.toml");
    let text = if is_one { fs::read_to_string(root.join(file)).unwrap_or_default() } else { String::new() };
    paths(&text).flat_map(|path| from.map(|it| place(it, path))).flatten().collect()
}

/// The paths in the strings of a text that go up, without what stands for the package at the beginning: they can be in
/// `include_dir!("$CARGO_MANIFEST_DIR/../assets")` and in `concat!(env!("CARGO_MANIFEST_DIR"), "/../assets")`. All that
/// is between two quotes counts, because only rustc knows which one begins a string.
///
/// Some macros take a pattern, as `#[files("../../cases/*.json")]` of `rstest` does. The folder where it begins is one
/// too.
fn paths(text: &str) -> impl Iterator<Item = &Path> {
    let strings = text.split(['"', '\'']).filter(|it| it.contains("..") && !it.contains('\n'));
    let paths = strings.map(|it| it.trim_start_matches("$CARGO_MANIFEST_DIR").trim_start_matches('/'));
    let above = |it: &str| it.find(['*', '?', '[', '{']).and_then(|at| it[..at].rfind('/'));
    paths.flat_map(move |it| [Some(it), above(it).map(|at| &it[..at])]).flatten().map(Path::new)
}

/// Where a path leads from a folder of the worktree, if that is in the worktree too. It does not look at links.
fn place(from: &Path, path: &Path) -> Option<PathBuf> {
    let mut place = from.to_owned();
    for part in path.components() {
        match part {
            Component::Normal(name) => place.push(name),
            Component::ParentDir if place.pop() => {}
            Component::ParentDir => return None,
            _ => {}
        }
    }
    Some(place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_can_begin_at_the_package_or_at_the_source() {
        let (package, source) = (Path::new("crates/db"), Path::new("crates/db/src"));
        for (text, from, to) in [
            (r#"sqlx::migrate!("../../migrations");"#, package, &["migrations"][..]),
            (r#"include_dir!("$CARGO_MANIFEST_DIR/../assets")"#, package, &["crates/assets"]),
            (r#"concat!(env!("CARGO_MANIFEST_DIR"), "/../words.txt")"#, package, &["crates/words.txt"]),
            ("dirs = ['templates', './../templates']", package, &["crates/templates"]),
            (r#"// It "is" in "../../../words.txt"."#, source, &["words.txt"]),
            (r#"read("../../../words.txt")"#, package, &[]),
            (r#"#[files("../../cases/**/one-*.json")]"#, package, &["cases/**/one-*.json", "cases"]),
            (r#"#[files("../../cases/one-?.json")]"#, package, &["cases/one-?.json", "cases"]),
            (r#"page!("../pages/[id]/one.html")"#, package, &["crates/pages/[id]/one.html", "crates/pages"]),
        ] {
            let places: Vec<_> = paths(text).filter_map(|it| place(from, it)).collect();
            assert_eq!(places, to.iter().map(PathBuf::from).collect::<Vec<_>>(), "{text}");
        }
    }
}
