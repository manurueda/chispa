//! Files that were cut short, or that somebody wrote to trick us.

use std::sync::Arc;

use chispa_vandal::read_damaged;

use super::*;
use crate::content::Format;
use crate::index::Index;
use crate::needs::{Needs, Says};
use crate::rules::Rules;

const MANIFEST: &str = r#"
[package]
name = "leaf"
workspace = "../.."
build = ["build.rs", 'other.rs']
metadata.a.b.c.d.e.f.g.h.i.j.k.l.m.n.o.p.q.r.s.t.u.v.w.x.y.z = { path = "no" }
[workspace]
members = ["crates/*", "tools/one"]
exclude = ["crates/old"]
[dependencies]
other = { version = "1.0", path = "../other", features = [["a"], [["b"]]] }
[target.'cfg(unix)'.dev-dependencies.third]
path = "../third"
"#;

const CONFIGURATION: &str = r#"
include = [{ path = "more.toml", optional = true }]
paths = ["../patched"]
[build]
rustc-wrapper = "tools/wrap"
target-dir = "../target"
[target.aarch64-apple-darwin]
linker = "tools/ld"
runner = "tools/run --fast"
[source.crates-io]
directory = "vendor"
"#;

const IGNORED: &str = "\u{feff}# text\n*.log\n!keep.log\n/target/\na/**/b\n[a-c]x[[:digit:]]\\ \n**/x?\n";

#[test]
fn a_damaged_index_breaks_nothing() {
    let repo = Repo::new();
    for path in ["a", "a.d/b", "crates/one/src/lib.rs", "crates/one/src/main.rs"] {
        repo.write(path, path);
    }
    repo.commit();
    let path = repo.dir.join(".git/index");
    let samples = ["2", "4"].map(|version| {
        repo.git(["update-index", "--index-version", version]);
        // Its last bytes are the sum of the others.
        fs::read(&path).unwrap().split_last_chunk::<20>().unwrap().0.to_vec()
    });
    let listing = repo.git(["ls-files", "-z", "--stage", "--debug"]);
    read_damaged(&samples, move |bytes| {
        // Git leaves zeros there if somebody does not want a sum.
        fs::write(&path, [bytes, &[0; 20]].concat()).unwrap();
        let index = Index::read(&path, Format::Sha1).unwrap().unwrap_or_default();
        assert!(index.entries.iter().all(|it| !it.path.starts_with(b"/") && it.path != b".."));
        let _ = &repo;
    });
    read_damaged(&[listing], |bytes| _ = Index::from_git(bytes));
    let commit = format!("100644 blob {0}\ta b\0120000 blob {0}\tb/c\0", "0".repeat(40));
    read_damaged(&[commit], |bytes| _ = Index::from_commit(bytes));
}

#[test]
fn a_damaged_manifest_or_configuration_breaks_nothing() {
    let read = |bytes: &[u8]| {
        for (path, says) in [("a/Cargo.toml", Says::Manifest), (".cargo/config.toml", Says::Configuration)] {
            let _ = Needs::read(Path::new(path), says, bytes).mean_the_same_elsewhere(true);
        }
    };
    let whole = [(MANIFEST, Says::Manifest, 7), (CONFIGURATION, Says::Configuration, 6)];
    for (text, says, paths) in whole {
        assert_eq!(Needs::read(Path::new("a/b"), says, text.as_bytes()).paths.len(), paths, "{says:?}");
    }
    read_damaged(&[MANIFEST, CONFIGURATION], read);
}

#[test]
fn a_damaged_list_of_ignored_files_breaks_nothing() {
    let path = [&b"a/".repeat(100)[..], b"keep.log"].concat();
    read_damaged(&[IGNORED], move |bytes| {
        let rules = Rules::read(bytes, 0, Arc::default());
        for any_case in [true, false] {
            let _ = rules.ignore(&path, false, any_case);
        }
    });
}
