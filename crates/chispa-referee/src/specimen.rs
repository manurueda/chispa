//! A small workspace made of everything that caches get wrong.
//!
//! Its program prints one `name=value` line for each thing that could be stale, so that a wrong
//! answer has a name. Each [`Knob`] changes one of them. The files are in `specimen/`, where:
//!
//! - `«literal»` is the value of a knob, always four digits, so that the size does not change;
//! - a line that starts with `//?fields` or `#?fields` exists only while that knob is odd, and one
//!   with `//?!fields` only while it is even;
//! - `«above»` is how a package of the workspace gets to the root of the worktree, where the files of
//!   [`OUTSIDE`] are.
//!
//! One package is not in any worktree: `fetched` is where Cargo leaves what it downloads.

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::errand::Errand;
use crate::lab::Given;
use crate::layout::Layout;
use crate::project::Project;
use crate::rng::Rng;
use crate::tree::{Entry, Tree};

/// One thing that an edit can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[allow(missing_docs, reason = "`Knob::about` says what each one is")]
pub enum Knob {
    Literal,
    Statement,
    PrivateFunction,
    Signature,
    Method,
    Generic,
    Inlined,
    Fields,
    Macro,
    Comment,
    Feature,
    Dependency,
    IncludedText,
    IncludedCode,
    Variable,
    DeclaredFile,
    QuietVariable,
    QuietFile,
    QuietScriptFile,
    OptionalFile,
    Shadow,
    Warning,
    Error,
    Folder,
    FoundAbove,
    SharedText,
    Outside,
    LongType,
    Native,
    Assembled,
    Clippy,
    Fetched,
    QuietFetched,
    CFlags,
}

impl Knob {
    /// All of them.
    pub const ALL: [Self; KNOBS.len()] = {
        let (mut all, mut index) = ([Self::Literal; KNOBS.len()], 0);
        while index < all.len() {
            all[index] = KNOBS[index].0;
            index += 1;
        }
        all
    };

    /// Its name, as people and reports write it.
    pub fn name(self) -> &'static str {
        KNOBS[self as usize].1
    }

    /// What it changes. The numbers are those of the catalogue in the benchmark protocol.
    pub fn about(self) -> &'static str {
        KNOBS[self as usize].2
    }
}

/// In the order in which [`Knob`] declares them.
const KNOBS: [(Knob, &str, &str); 34] = [
    (Knob::Literal, "literal", "E1, a literal in a private function"),
    (Knob::Statement, "statement", "E2, a statement that calls a function that exists"),
    (Knob::PrivateFunction, "private-function", "E3, a new private function and its use"),
    (Knob::Signature, "signature", "E4, the signature of a public function and its caller"),
    (Knob::Method, "method", "E5, a method in the implementation of a trait"),
    (Knob::Generic, "generic", "E6, the body of a generic function that another crate copies"),
    (Knob::Inlined, "inlined", "the body of an inlined function that another crate copies"),
    (Knob::Fields, "fields", "E7, the fields of a public type"),
    (Knob::Macro, "macro", "E8, a macro used across crates"),
    (Knob::Comment, "comment", "E9, lines of comment at the top of a file"),
    (Knob::Feature, "feature", "E10, a feature"),
    (Knob::Dependency, "dependency", "E12, the version of a dependency"),
    (Knob::IncludedText, "included-text", "a file read with include_str!"),
    (Knob::IncludedCode, "included-code", "a file read with include!"),
    (Knob::Variable, "variable", "a variable read with option_env!, which rustc reports"),
    (Knob::DeclaredFile, "declared-file", "a file that a build script reads and declares"),
    (Knob::QuietVariable, "quiet-variable", "a variable that a macro reads and nobody reports"),
    (Knob::QuietFile, "quiet-file", "a file that a macro reads and nobody reports"),
    (Knob::QuietScriptFile, "quiet-script-file", "a file that a build script reads and does not declare"),
    (Knob::OptionalFile, "optional-file", "a file that a macro looks for and may not find"),
    (Knob::Shadow, "shadow", "a second file for one module, which is an error"),
    (Knob::Warning, "warning", "a function that nobody calls, which is a warning"),
    (Knob::Error, "error", "an error of types"),
    (Knob::Folder, "folder", "which files there are in a folder that a macro reads whole"),
    (Knob::FoundAbove, "found-above", "a file that a macro looks for from its package upwards, or finds higher"),
    (
        Knob::SharedText,
        "shared-text",
        "a file of the repository that a macro includes, which may not be in the workspace",
    ),
    (Knob::Outside, "outside", "a literal in a package that is not in the workspace"),
    (Knob::LongType, "long-type", "a warning with a type so long that rustc writes it in a file"),
    (Knob::Native, "native", "a library in C, which is always as long and as old"),
    (Knob::Assembled, "assembled", "a file that only the assembler reads"),
    (Knob::Clippy, "clippy", "what a file tells Clippy, if it is there"),
    (Knob::Fetched, "fetched", "a variable that the build script of a downloaded package reads and declares"),
    (Knob::QuietFetched, "quiet-fetched", "a variable that it reads and does not declare"),
    (Knob::CFlags, "c-flags", "what the compiler of C gets from it"),
];

/// Those that Cargo has no way to notice: it trusts what rustc and build scripts report, and nobody
/// reports these.
const HIDDEN: [Knob; 10] = [
    Knob::QuietVariable,
    Knob::QuietFile,
    Knob::QuietScriptFile,
    Knob::OptionalFile,
    Knob::Shadow,
    Knob::Folder,
    Knob::FoundAbove,
    Knob::Assembled,
    Knob::Clippy,
    Knob::QuietFetched,
];

/// Those that stop the build while they are odd.
const BREAKS: [Knob; 2] = [Knob::Shadow, Knob::Error];

/// One version of the workspace: where each knob is. Those that are missing are at zero.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Version(BTreeMap<Knob, u32>);

impl Version {
    /// The same version with one knob elsewhere.
    pub fn with(&self, knob: Knob, value: u32) -> Self {
        let mut changed = self.clone();
        match value {
            0 => changed.0.remove(&knob),
            _ => changed.0.insert(knob, value),
        };
        changed
    }

    /// Where a knob is.
    pub fn at(&self, knob: Knob) -> u32 {
        self.0.get(&knob).copied().unwrap_or(0)
    }

    fn is_on(&self, knob: Knob) -> bool {
        self.at(knob) % 2 == 1
    }

    fn digits(&self, knob: Knob) -> String {
        format!("{:04}", self.at(knob) % 10_000)
    }

    fn next(&self, knob: Knob) -> Change {
        Change::one(knob, self.at(knob) + 1)
    }

    /// What turns this version into another one.
    fn way_to(&self, other: &Self) -> Change {
        let moved = Knob::ALL.into_iter().filter(|knob| self.at(*knob) != other.at(*knob));
        Change(moved.map(|knob| (knob, other.at(knob))).collect())
    }

    /// Every file of the workspace, by its path from there.
    pub fn files(&self) -> BTreeMap<&'static str, String> {
        self.chosen(ALWAYS, SOMETIMES)
    }

    /// Every other file of the worktree.
    pub fn files_outside(&self) -> BTreeMap<&'static str, String> {
        self.chosen(OUTSIDE, SOMETIMES_OUTSIDE)
    }

    fn chosen(
        &self,
        always: &[(&'static str, &str)],
        sometimes: &[(Knob, &'static str, &str)],
    ) -> BTreeMap<&'static str, String> {
        let sometimes = sometimes.iter().filter(|(knob, ..)| self.is_on(*knob)).map(|(_, path, text)| (*path, *text));
        always.iter().copied().chain(sometimes).map(|(path, text)| (path, self.render(text))).collect()
    }

    fn render(&self, template: &str) -> String {
        let comment = "// One more line.\n".repeat(self.at(Knob::Comment) as usize % 100);
        let mut text = template.replace("«comment»", &comment);
        for knob in Knob::ALL {
            let name = knob.name();
            text = text.replace(&format!("«{name}»"), &self.digits(knob));
            for comment in ["//", "#"] {
                let mark = if self.is_on(knob) { format!("{comment}?{name} ") } else { format!("{comment}?!{name} ") };
                text = text.replace(&mark, &" ".repeat(mark.len()));
            }
        }
        text
    }
}

/// Knobs that go somewhere else, at the same time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change(BTreeMap<Knob, u32>);

impl Change {
    /// Only one of them.
    pub fn one(knob: Knob, value: u32) -> Self {
        Self(BTreeMap::from([(knob, value)]))
    }

    /// The knobs that it moves.
    pub fn touches(&self) -> impl Iterator<Item = Knob> {
        self.0.keys().copied()
    }
}

impl Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let knobs: Vec<_> = self.0.iter().map(|(knob, value)| format!("{} = {value}", knob.name())).collect();
        f.write_str(&knobs.join(" and "))
    }
}

/// The workspace as something to build.
#[derive(Debug, Clone, Default)]
pub struct Specimen {
    /// Knobs that nobody touches, because we know already what happens.
    pub without: Vec<Knob>,
    /// Where the worktrees are. In some of them the workspace is only a folder.
    pub layout: Layout,
}

impl Project for Specimen {
    type Version = Version;
    type Edit = Change;

    fn start(&self) -> Version {
        Version::default()
    }

    fn after(&self, version: &Version, edit: &Change) -> Version {
        edit.0.iter().fold(version.clone(), |version, (knob, value)| version.with(*knob, *value))
    }

    fn tree(&self, version: &Version) -> io::Result<Tree> {
        let above = Path::new("..").join(self.workspace().iter().map(|_| "..").collect::<PathBuf>());
        let above = above.to_string_lossy();
        let inside = version.files().into_iter().map(|(path, text)| (self.workspace().join(path), text));
        let outside = version.files_outside().into_iter().map(|(path, text)| (path.into(), text));
        let entry = |text: String| Entry::File(text.replace("«above»", above.trim_end_matches('/')).into_bytes());
        Ok(inside.chain(outside).map(|(path, text)| (path, entry(text))).collect())
    }

    fn workspace(&self) -> &Path {
        self.layout.folder()
    }

    /// Each folder has its own words for whoever comes looking from a worktree.
    fn around(&self, folder: &Path) -> Tree {
        let words = format!("/{}", folder.display());
        FOUND_ABOVE.map(|path| (path.into(), Entry::File(words.clone().into_bytes()))).into()
    }

    fn downloads(&self) -> Tree {
        let files = FETCHED.iter().map(|(path, text)| (Path::new(REGISTRY).join(path), *text));
        let all = files.chain([("config.toml".into(), INSTEAD_OF_CRATES_IO)]);
        all.map(|(path, text)| (path, Entry::File(text.into()))).collect()
    }

    fn errands(&self) -> &'static [Errand] {
        &Errand::ALL
    }

    fn shown_by(&self, edit: &Change) -> Option<Errand> {
        edit.touches().eq([Knob::Clippy]).then_some(Errand::Clippy)
    }

    fn propose(&self, seen: &[Version], rng: &mut Rng) -> Change {
        let now = seen.last().cloned().unwrap_or_default();
        // Nothing else shows while there is an error, so most of them do not last.
        let broken = BREAKS.into_iter().find(|knob| now.is_on(*knob));
        if let Some(knob) = broken.filter(|_| rng.below(4) > 0) {
            return now.next(knob);
        }
        let earlier: Vec<_> = seen.iter().filter(|version| **version != now).collect();
        if let Some(version) = rng.pick(&earlier).filter(|_| seen.len().is_multiple_of(6)) {
            return now.way_to(version);
        }
        // Those that moved the fewest times go first.
        let moves = |knob: &Knob| seen.windows(2).filter(|pair| pair[0].at(*knob) != pair[1].at(*knob)).count();
        let mut allowed: Vec<_> = Knob::ALL.into_iter().filter(|knob| !self.without.contains(knob)).collect();
        let fewest = allowed.iter().map(moves).min();
        allowed.retain(|knob| Some(moves(knob)) == fewest);
        rng.pick(&allowed).map_or_else(Change::default, |knob| now.next(*knob))
    }

    fn propose_again(&self, seen: &[Version], edit: &Change, rng: &mut Rng) -> Change {
        let now = seen.last().cloned().unwrap_or_default();
        let same = edit.touches().next().filter(|_| rng.below(4) > 0);
        same.map_or_else(|| self.propose(seen, rng), |knob| now.next(knob))
    }

    fn given(&self, version: &Version) -> Given {
        let set = VARIABLES.iter().filter(|(knob, ..)| version.at(*knob) != 0);
        let arguments: &[&str] = if version.is_on(Knob::Feature) { &["--features", "app/extra"] } else { &[] };
        Given {
            env: set.map(|(knob, name, text)| ((*name).into(), text.replace('#', &version.digits(*knob)))).collect(),
            arguments: arguments.iter().copied().map(Into::into).collect(),
        }
    }

    fn is_hidden(&self, before: &Version, after: &Version) -> bool {
        HIDDEN.into_iter().any(|knob| before.at(knob) != after.at(knob))
    }

    fn simpler(&self, edit: &Change) -> Vec<Change> {
        if edit.0.len() > 1 {
            let without = |left: Knob| edit.0.iter().filter(move |(knob, _)| **knob != left);
            return edit
                .touches()
                .map(|left| Change(without(left).map(|(knob, value)| (*knob, *value)).collect()))
                .collect();
        }
        // A switch does the same with any other number that is as odd.
        edit.0.iter().filter(|(_, value)| **value > 2).map(|(knob, value)| Change::one(*knob, 2 - value % 2)).collect()
    }

    fn is_safe_to_run(&self) -> bool {
        true
    }
}

macro_rules! specimen {
    ($path:literal) => {
        ($path, include_str!(concat!("../specimen/", $path, ".in")))
    };
}

const ALWAYS: &[(&str, &str)] = &[
    // The compiler of this repository, and not whatever is there.
    ("rust-toolchain.toml", include_str!("../../../rust-toolchain.toml")),
    specimen!("Cargo.toml"),
    specimen!("above/Cargo.toml"),
    specimen!("above/src/lib.rs"),
    specimen!("app/Cargo.toml"),
    specimen!("app/note.txt"),
    specimen!("app/quiet.txt"),
    specimen!("app/src/main.rs"),
    specimen!("app/table.rs"),
    specimen!("assembled/Cargo.toml"),
    specimen!("assembled/number.txt"),
    specimen!("assembled/src/lib.rs"),
    specimen!("base/Cargo.toml"),
    specimen!("base/folder/one.txt"),
    specimen!("base/src/flat.rs"),
    specimen!("base/src/lib.rs"),
    specimen!("base/src/nested/deep.rs"),
    specimen!("base/src/nested/mod.rs"),
    specimen!("clippy.toml"),
    specimen!("generated/Cargo.toml"),
    specimen!("generated/build.rs"),
    specimen!("generated/declared.txt"),
    specimen!("generated/native.txt"),
    specimen!("generated/quiet.txt"),
    specimen!("generated/src/lib.rs"),
    specimen!("macros/Cargo.toml"),
    specimen!("macros/src/lib.rs"),
    specimen!("pause/here.txt"),
    specimen!("pause/until.txt"),
    specimen!("tool/Cargo.toml"),
    specimen!("tool/src/main.rs"),
    specimen!("vendor/one/Cargo.toml"),
    specimen!("vendor/one/src/lib.rs"),
    specimen!("vendor/two/Cargo.toml"),
    specimen!("vendor/two/src/lib.rs"),
    specimen!("words/Cargo.toml"),
    specimen!("words/src/lib.rs"),
];

/// The files that exist only while a knob is odd.
const SOMETIMES: &[(Knob, &str, &str)] = &[
    (Knob::OptionalFile, "app/optional.txt", "found\n"),
    (Knob::Shadow, "base/src/nested.rs", "pub fn added() -> u32 { 0 }\n"),
    (Knob::Folder, "base/folder/two.txt", "two\n"),
    // There is another one above. Clippy says which one it has read, and not that it looked here first.
    (Knob::Clippy, "generated/clippy.toml", "too-many-arguments-threshold = 1\n"),
];

/// Those that are not in the workspace, by their path from the root of the worktree.
const OUTSIDE: &[(&str, &str)] =
    &[specimen!("outside/Cargo.toml"), specimen!("outside/src/lib.rs"), specimen!("shared/words.txt")];

/// What some macros look for from their package upwards.
const FOUND_ABOVE: [&str; 2] = ["above.txt", "settings/above.txt"];

/// The knobs that are variables of the environment: how each one is called, and what is in it. `#` is the number.
const VARIABLES: [(Knob, &str, &str); 5] = [
    (Knob::Variable, "REFEREE_VARIABLE", "#"),
    (Knob::QuietVariable, "REFEREE_QUIET", "#"),
    (Knob::Fetched, "REFEREE_FETCHED", "#"),
    (Knob::QuietFetched, "REFEREE_QUIET_FETCHED", "#"),
    (Knob::CFlags, "CFLAGS", "-DNUMBER=\"#\""),
];

/// Where Cargo keeps what it downloads, from its home.
const REGISTRY: &str = "registry/src/specimen/fetched-1.0.0";

/// It would look for the package in crates.io. The path is from the folder where its home is.
const INSTEAD_OF_CRATES_IO: &str = "[source.crates-io]\nreplace-with = \"specimen\"\n\n\
     [source.specimen]\ndirectory = \"cargo/registry/src/specimen\"\n";

/// The files of the package that is downloaded, and the one that Cargo wants with them.
const FETCHED: &[(&str, &str)] = &[
    (".cargo-checksum.json", "{\"files\":{}}"),
    ("Cargo.toml", include_str!("../specimen/fetched/Cargo.toml.in")),
    ("build.rs", include_str!("../specimen/fetched/build.rs.in")),
    ("native/number.c", include_str!("../specimen/fetched/native/number.c.in")),
    ("native/number.h", include_str!("../specimen/fetched/native/number.h.in")),
    ("src/lib.rs", include_str!("../specimen/fetched/src/lib.rs.in")),
];

const SOMETIMES_OUTSIDE: &[(Knob, &str, &str)] =
    &[(Knob::FoundAbove, FOUND_ABOVE[0], "in the worktree\n"), (Knob::FoundAbove, FOUND_ABOVE[1], "in the worktree\n")];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{HERE, UNTIL};

    fn file(version: &Version, path: &str) -> String {
        version.files().get(path).unwrap_or_else(|| panic!("there is no {path}")).clone()
    }

    #[test]
    fn a_number_changes_its_own_file_and_not_its_size() {
        let (first, second) = (Version::default(), Version::default().with(Knob::Generic, 7));
        let changed: Vec<_> = first.files().into_iter().filter(|(path, text)| second.files()[path] != *text).collect();
        assert_eq!(changed.len(), 1);
        let (path, before) = &changed[0];
        assert_eq!(*path, "base/src/nested/mod.rs");
        assert!(before.contains("value.into() * 0000"));
        assert!(second.files()[path].contains("value.into() * 0007"));
        assert_eq!(before.len(), second.files()[path].len());
    }

    #[test]
    fn a_switch_is_a_line_that_comes_and_goes() {
        let line = |version: &Version| {
            let app = file(version, "app/src/main.rs");
            app.lines().filter(|line| !line.trim_start().starts_with("//") && line.contains("base::widen")).count()
        };
        let off = Version::default();
        let on = off.with(Knob::Signature, 1);
        assert_eq!((line(&off), line(&on)), (1, 1));
        assert!(file(&off, "app/src/main.rs").contains("    println!(\"signature={}\", base::widen(7u32));"));
        assert!(file(&on, "app/src/main.rs").contains("    println!(\"signature={}\", base::widen(7u8));"));
        assert_eq!(file(&off, "base/src/flat.rs").len(), file(&on, "base/src/flat.rs").len());
    }

    #[test]
    fn some_files_are_not_always_there() {
        for (knob, path) in [(Knob::OptionalFile, "app/optional.txt"), (Knob::Shadow, "base/src/nested.rs")] {
            assert!(!Version::default().files().contains_key(path));
            assert!(Version::default().with(knob, 1).files().contains_key(path));
            assert!(!Version::default().with(knob, 2).files().contains_key(path));
        }
    }

    #[test]
    fn every_knob_changes_something_and_has_the_name_it_is_written_with() {
        assert_eq!(Knob::ALL.len(), 34);
        for knob in Knob::ALL {
            let name = serde_json::to_string(&knob).unwrap();
            assert_eq!(name.trim_matches('"'), knob.name());
            let changed = Version::default().with(knob, 1);
            // Some are given to the build and are not in any file.
            let all = |it: &Version| (Specimen::default().tree(it).unwrap(), Specimen::default().given(it));
            assert_ne!(all(&changed), all(&Version::default()), "{name}");
        }
    }

    #[test]
    fn only_one_program_has_tests_to_build() {
        let version = Version::default();
        for (path, text) in version.files().into_iter().chain(version.files_outside()) {
            let has_tests = text.contains("#[test]");
            assert_eq!(has_tests, path == "app/src/main.rs", "{path}");
            if path.ends_with("/Cargo.toml") && path != "app/Cargo.toml" {
                let nothing =
                    if text.contains("[[bin]]") { "\ntest = false\n" } else { "\ntest = false\ndoctest = false\n" };
                assert!(text.contains(nothing), "{path}: {text}");
            }
        }
    }

    #[test]
    fn nothing_of_our_notation_is_left_and_every_path_leads_somewhere() {
        for layout in Layout::ALL {
            let specimen = Specimen { layout: *layout, ..Specimen::default() };
            let tree = specimen.tree(&Version::default()).unwrap();
            for (path, entry) in &tree {
                let Entry::File(text) = entry else { panic!("{path:?} is not a file") };
                let text = std::str::from_utf8(text).unwrap();
                assert!(!text.contains(['«', '»']), "{path:?}: {text}");
            }
            // The package that is not in the workspace is where the program says.
            let root = if layout.folder() == Path::new("") { "../outside" } else { "../../outside" };
            let app = &tree[&layout.folder().join("app/Cargo.toml")];
            let line = format!("outside = {{ path = {root:?} }}");
            assert!(matches!(app, Entry::File(text) if String::from_utf8_lossy(text).contains(&line)), "{line}");
            assert!(tree.contains_key(Path::new("outside/Cargo.toml")));
        }
    }

    #[test]
    fn whoever_looks_above_finds_something_else_in_each_folder() {
        let around = |folder: &str| Specimen::default().around(Path::new(folder));
        assert_eq!(around("some"), around("some"));
        assert_ne!(around("some"), around("other"));
        assert_eq!(around("some").len(), 2);
    }

    #[test]
    fn cargo_finds_the_downloaded_package_where_its_home_says() {
        let files = Specimen::default().downloads();
        let Entry::File(config) = &files[Path::new("config.toml")] else { panic!("it is a file") };
        let config = String::from_utf8_lossy(config);
        let folder = config.rsplit('"').nth(1).unwrap().strip_prefix("cargo/").unwrap();
        for file in [".cargo-checksum.json", "Cargo.toml", "build.rs", "src/lib.rs"] {
            assert!(files.contains_key(&Path::new(folder).join("fetched-1.0.0").join(file)), "{file}");
        }
    }

    fn change(knobs: &[(Knob, u32)]) -> Change {
        Change(knobs.iter().copied().collect())
    }

    #[test]
    fn an_edit_says_where_it_ends() {
        let edit = change(&[(Knob::Generic, 7), (Knob::Feature, 1)]);
        assert_eq!(edit.to_string(), "generic = 7 and feature = 1");
        assert_eq!(serde_json::to_string(&edit).unwrap(), r#"{"generic":7,"feature":1}"#);
        let version = Specimen::default().after(&Version::default().with(Knob::Generic, 3), &edit);
        assert_eq!((version.at(Knob::Generic), version.at(Knob::Feature)), (7, 1));
        // Back to zero is the first version again, and not one that only looks like it.
        let back = change(&[(Knob::Generic, 0), (Knob::Feature, 0)]);
        assert_eq!(Specimen::default().after(&version, &back), Version::default());
    }

    #[test]
    fn some_of_it_is_not_in_the_files() {
        let given = |knob, value| Specimen::default().given(&Version::default().with(knob, value));
        assert_eq!(given(Knob::Generic, 1), Given::default());
        assert_eq!(given(Knob::Variable, 7).env["REFEREE_VARIABLE"], "0007");
        assert_eq!(given(Knob::QuietVariable, 7).env["REFEREE_QUIET"], "0007");
        assert_eq!(given(Knob::CFlags, 7).env["CFLAGS"], "-DNUMBER=\"0007\"");
        assert_eq!(given(Knob::Feature, 1).arguments, ["--features", "app/extra"]);
        assert_eq!(given(Knob::Feature, 2), Given::default());
    }

    #[test]
    fn a_compiler_can_wait_in_it() {
        let files = Version::default().files();
        assert!(files.contains_key(HERE) && files.contains_key(UNTIL));
    }

    #[test]
    fn cargo_does_not_notice_what_nobody_tells_it() {
        let hidden: Vec<_> = Knob::ALL
            .into_iter()
            .filter(|knob| Specimen::default().is_hidden(&Version::default(), &Version::default().with(*knob, 1)))
            .map(Knob::name)
            .collect();
        let expected = [
            "quiet-variable",
            "quiet-file",
            "quiet-script-file",
            "optional-file",
            "shadow",
            "folder",
            "found-above",
            "assembled",
            "clippy",
            "quiet-fetched",
        ];
        assert_eq!(hidden, expected);
    }

    fn versions(specimen: &Specimen, seed: u64, count: usize) -> Vec<Version> {
        let (mut rng, mut seen) = (Rng::new(seed), vec![specimen.start()]);
        for _ in 0..count {
            let edit = specimen.propose(&seen, &mut rng);
            seen.push(specimen.after(seen.last().unwrap(), &edit));
        }
        seen
    }

    #[test]
    fn it_goes_through_every_knob_and_back_and_does_not_stay_broken() {
        for seed in 0..50 {
            let seen = versions(&Specimen::default(), seed, 80);
            assert!(seen.windows(2).all(|pair| pair[0] != pair[1]), "an edit that changes nothing, with seed {seed}");
            for knob in Knob::ALL {
                assert!(seen.iter().any(|version| version.at(knob) != 0), "{} with seed {seed}", knob.name());
            }
            let again = seen.iter().enumerate().filter(|(index, version)| seen[..*index].contains(version)).count();
            assert!(again >= 3, "back {again} times with seed {seed}");
            let broken = seen.iter().filter(|it| it.at(Knob::Error) % 2 == 1 || it.at(Knob::Shadow) % 2 == 1).count();
            assert!(broken <= 20, "broken {broken} times with seed {seed}");
        }
    }

    #[test]
    fn it_leaves_alone_what_it_is_told_to() {
        let without = vec![Knob::Generic, Knob::Shadow, Knob::Error];
        let specimen = Specimen { without, ..Specimen::default() };
        for version in versions(&specimen, 1, 80) {
            assert!(specimen.without.iter().all(|knob| version.at(*knob) == 0));
        }
    }

    #[test]
    fn a_simpler_edit_moves_fewer_knobs_and_not_so_far() {
        let simpler = |knobs| Specimen::default().simpler(&change(knobs));
        assert_eq!(
            simpler(&[(Knob::Generic, 7), (Knob::Macro, 1)]),
            [change(&[(Knob::Macro, 1)]), change(&[(Knob::Generic, 7)])]
        );
        assert_eq!(simpler(&[(Knob::Generic, 7)]), [change(&[(Knob::Generic, 1)])]);
        assert_eq!(simpler(&[(Knob::Generic, 8)]), [change(&[(Knob::Generic, 2)])]);
        assert_eq!(simpler(&[(Knob::Generic, 1)]), []);
    }
}
