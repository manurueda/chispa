//! What Cargo has downloaded and makes with something that people edit here.
//!
//! Most of what it downloads is made once. But a workspace can say that a package of its own takes the place of the
//! published one, with `[patch.crates-io]`, and then what is above that one has to be made again after an edit. In the
//! workspace of serde that is `serde_test`. If it is a macro, nobody else would notice: rustc runs the one that it is
//! given.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use super::by_cargo::Did;
use super::files::Files;
use super::part;
use super::reason::Reason;
use crate::cargo;

/// Each package of some lock files, as `leaf@0.1.0`, with what it needs.
type Locked = BTreeMap<String, Vec<String>>;

/// The packages that Cargo has downloaded and that need one of the person, also through others. Each one is called
/// `leaf@0.1.0`. A lock file names some that this build does not use, and one too many only makes us look at more.
pub(super) fn above_ours(did: &Did, files: &Files) -> Result<HashSet<String>, Reason> {
    let artifacts = did.artifacts.iter().map(|it| &it.0);
    let (ours, others): (Vec<_>, Vec<_>) = artifacts.partition(|it| cargo::is_local(&it.package_id));
    if others.is_empty() {
        return Ok(HashSet::new());
    }
    let locked = locked(files);
    let above = above(ours.iter().map(|it| part::label(&it.package_id)).collect(), &locked);
    let mut found = HashSet::new();
    for artifact in others {
        let label = part::label(&artifact.package_id);
        if !locked.contains_key(&label) {
            // Somebody keeps the lock file where we do not look.
            return Err(Reason::Unread(part::name(artifact)));
        }
        found.extend(Some(label).filter(|it| above.contains(it)));
    }
    Ok(found)
}

/// What there is in all the lock files that we see.
fn locked(files: &Files) -> Locked {
    let inside = files.iter().map(|it| it.0);
    let locks = inside.chain(files.above().iter().map(|it| it.0)).filter(|it| it.ends_with("Cargo.lock"));
    let mut all = Locked::new();
    locks.for_each(|it| _ = read(it, &mut all));
    all
}

/// Adds what there is in a lock file. If we cannot read it, its packages are missing.
fn read(lock: &Path, all: &mut Locked) -> Option<()> {
    let lock: toml::Table = fs::read_to_string(lock).ok()?.parse().ok()?;
    for package in lock.get("package")?.as_array()? {
        let text = |key: &str| package.get(key)?.as_str();
        let label = format!("{}@{}", text("name")?, text("version")?);
        let needs = package.get("dependencies").and_then(|it| it.as_array()).into_iter().flatten();
        all.entry(label).or_default().extend(needs.filter_map(|it| it.as_str()).map(str::to_owned));
    }
    Some(())
}

/// These packages with all those above them.
fn above(mut found: HashSet<String>, locked: &Locked) -> HashSet<String> {
    loop {
        let needs_one = |needs: &Vec<String>| needs.iter().any(|it| is_one(it, &found));
        let more = locked.iter().filter(|it| !found.contains(it.0) && needs_one(it.1));
        let more: Vec<_> = more.map(|it| it.0.clone()).collect();
        if more.is_empty() {
            return found;
        }
        found.extend(more);
    }
}

/// Whether what a package needs is one of these. It is `leaf`, or `leaf 0.1.0` if there are several.
fn is_one(needed: &str, these: &HashSet<String>) -> bool {
    let mut words = needed.split(' ');
    let name = words.next().unwrap_or_default();
    match words.next() {
        Some(version) => these.contains(&format!("{name}@{version}")),
        None => these.iter().any(|it| it.strip_prefix(name).is_some_and(|it| it.starts_with('@'))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"
version = 4

[[package]]
name = "leaf"
version = "0.1.0"

[[package]]
name = "leaf"
version = "0.2.0"
source = "registry+https://x/index"

[[package]]
name = "leaf-tools"
version = "1.0.0+spec"
source = "registry+https://x/index"
dependencies = ["leaf 0.1.0"]

[[package]]
name = "macros"
version = "1.0.0"
source = "registry+https://x/index"
dependencies = ["leaf-tools", "other"]

[[package]]
name = "other"
version = "1.0.0"
source = "registry+https://x/index"
dependencies = ["leaf 0.2.0"]
"#;

    #[test]
    fn what_needs_ours_is_above_also_through_others() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Cargo.lock"), LOCK).unwrap();
        let locked = locked(&Files::read(dir.path()));
        assert_eq!(locked.len(), 5);
        let above = |ours: &str| {
            let mut above: Vec<_> = above([ours.to_owned()].into(), &locked).into_iter().collect();
            above.sort();
            above
        };
        assert_eq!(above("leaf@0.1.0"), ["leaf-tools@1.0.0+spec", "leaf@0.1.0", "macros@1.0.0"]);
        assert_eq!(above("leaf@0.2.0"), ["leaf@0.2.0", "macros@1.0.0", "other@1.0.0"]);
        assert_eq!(above("nobody@0.1.0"), ["nobody@0.1.0"]);
    }

    #[test]
    fn a_lock_file_that_we_cannot_read_names_nobody() {
        let dir = tempfile::tempdir().unwrap();
        for text in ["", "[[package]", "package = 1", "[[package]]\nname = \"leaf\"\n"] {
            fs::write(dir.path().join("Cargo.lock"), text).unwrap();
            assert_eq!(locked(&Files::read(dir.path())), Locked::new(), "{text}");
        }
    }
}
