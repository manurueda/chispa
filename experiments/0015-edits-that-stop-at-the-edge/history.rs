//! history REPOSITORY COMMITS: what the last commits of a project left as it was in each library that they changed.
//!
//! `run.sh` compiles it as an example of `chispa-edge`. It compiles nothing of the project.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::process::Command;

use chispa_edge::{Compile, Edge, File, Summary, edge};

/// What git says, or nothing if it fails: a file that is not there yet, for example.
fn git(repository: &str, arguments: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new("git").arg("-C").arg(repository).args(arguments).output().unwrap();
    output.status.success().then_some(output.stdout)
}

fn lines(repository: &str, arguments: &[&str]) -> Vec<String> {
    let said = git(repository, arguments).unwrap_or_default();
    String::from_utf8_lossy(&said).lines().map(str::to_owned).collect()
}

/// The names of what a package can use. It is better to have too many: then more things count.
fn externs(manifests: &[String]) -> Vec<String> {
    let mut is_inside = false;
    let mut names = BTreeSet::new();
    for line in manifests.iter().flat_map(|it| it.lines()).map(str::trim) {
        if let Some(section) = line.strip_prefix('[') {
            is_inside = section.contains("dependencies");
            names.extend(section.split_once("dependencies.").map(|(_, it)| it.trim_end_matches(']').to_owned()));
        } else if is_inside && !line.starts_with('#') {
            names.extend(line.split(['=', '.', ' ']).next().map(|it| it.trim_matches('"').to_owned()));
        }
    }
    names.into_iter().filter(|it| !it.is_empty()).map(|it| it.replace('-', "_")).collect()
}

struct History<'a> {
    repository: &'a str,
    /// By the name that git gives to what a file holds.
    summaries: HashMap<String, Summary>,
}

impl History<'_> {
    fn text(&self, commit: &str, path: &str) -> Option<String> {
        git(self.repository, &["show", &format!("{commit}:{path}")]).map(|it| String::from_utf8_lossy(&it).into_owned())
    }

    /// The digests of the library of a package in a commit.
    fn digests(&mut self, commit: &str, package: &str) -> Result<Edge, String> {
        let source = if package.is_empty() { "src/".to_owned() } else { format!("{package}/src/") };
        let mut files = Vec::new();
        for line in lines(self.repository, &["ls-tree", "-r", commit, "--", &source]) {
            let (object, path) = line.split_once('\t').unwrap();
            let (object, name) = (object.split(' ').nth(2).unwrap().to_owned(), path[source.len()..].to_owned());
            // Those are other crates.
            if !name.ends_with(".rs") || name == "main.rs" || name.starts_with("bin/") {
                continue;
            }
            if !self.summaries.contains_key(&object) {
                let holds = git(self.repository, &["cat-file", "blob", &object]).unwrap();
                self.summaries.insert(object.clone(), Summary::of(&holds));
            }
            files.push((name, object));
        }
        files.sort_by_key(|it| it.0 != "lib.rs");
        if files.first().is_none_or(|it| it.0 != "lib.rs") {
            return Err("it has no src/lib.rs".into());
        }
        let own = self.text(commit, &Path::new(package).join("Cargo.toml").display().to_string()).unwrap_or_default();
        let has_macros = own.replace([' ', '-', '_'], "").contains("procmacro=true");
        let externs = externs(&[own, self.text(commit, "Cargo.toml").unwrap_or_default()]);
        let externs: Vec<_> = externs.iter().map(String::as_str).collect();
        let files: Vec<_> =
            files.iter().map(|(name, object)| File { name, summary: &self.summaries[object] }).collect();
        edge(&files, &Compile { has_macros, externs: &externs, is_stable: true, ..Compile::default() })
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [repository, commits] = arguments.as_slice() else { panic!("history REPOSITORY COMMITS") };
    let mut history = History { repository, summaries: HashMap::new() };
    let mut counts = BTreeMap::<&str, u32>::new();
    for commit in lines(repository, &["rev-list", "--first-parent", "-n", commits, "HEAD"]) {
        let parent = format!("{commit}^");
        let changed = lines(repository, &["diff-tree", "-r", "--no-renames", "--name-only", &parent, &commit]);
        let packages: BTreeSet<&str> = changed
            .iter()
            .filter(|it| it.ends_with(".rs"))
            .filter_map(|it| it.strip_prefix("src/").map(|_| "").or(it.split_once("/src/").map(|(package, _)| package)))
            .collect();
        for package in packages {
            let manifest = if package.is_empty() { "Cargo.toml".to_owned() } else { format!("{package}/Cargo.toml") };
            let is_there = |it: &str| git(repository, &["cat-file", "-e", &format!("{it}:{manifest}")]).is_some();
            if !is_there(&commit) || !is_there(&parent) {
                continue;
            }
            let what = if changed.contains(&manifest) {
                "its Cargo.toml changed too"
            } else {
                match (history.digests(&parent, package), history.digests(&commit, package)) {
                    (Ok(before), Ok(after)) if before.placed == after.placed => "nothing to compile",
                    (Ok(before), Ok(after)) if before.code == after.code => "only positions",
                    (Ok(before), Ok(after)) if before.interface == after.interface => "only this crate",
                    (Ok(_), Ok(_)) => "others too",
                    (Err(why), _) | (_, Err(why)) if why == "it has no src/lib.rs" => continue,
                    _ => "we cannot read it",
                }
            };
            *counts.entry(what).or_default() += 1;
            println!("CRATE\t{commit}\t{package}\t{what}");
        }
    }
    println!("COUNT\t{repository}\t{counts:?}");
}
