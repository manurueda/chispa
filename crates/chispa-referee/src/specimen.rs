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
//! `leaf` has no macros and nothing that it uses has any, and `twig` only uses `leaf`. A cache that fears what macros
//! read may share nothing else, so they have the knobs of code once more.
//!
//! Three packages are not in any worktree: `fetched`, `stone` and `wall` are where Cargo leaves what it downloads.

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::errand::Errand;
use crate::lab::Given;
use crate::layout::Layout;
use crate::project::Project;
use crate::rng::Rng;
use crate::tree::Tree;

/// One thing that an edit can change. The numbers are those of the catalogue in the benchmark protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Knob {
    /// E1, a literal in a private function.
    Literal,
    /// E2, a statement that calls a function that exists.
    Statement,
    /// E3, a new private function and its use.
    PrivateFunction,
    /// E4, the signature of a public function and its caller.
    Signature,
    /// E5, a method in the implementation of a trait.
    Method,
    /// E6, the body of a generic function that another crate copies.
    Generic,
    /// The body of an inlined function that another crate copies.
    Inlined,
    /// E7, the fields of a public type.
    Fields,
    /// E8, a macro used across crates.
    Macro,
    /// E9, lines of comment at the top of a file.
    Comment,
    /// E10, a feature.
    Feature,
    /// E12, the version of a dependency.
    Dependency,
    /// A file read with `include_str!`.
    IncludedText,
    /// A file read with `include!`.
    IncludedCode,
    /// A variable read with `option_env!`, which rustc reports.
    Variable,
    /// A file that a build script reads and declares.
    DeclaredFile,
    /// A variable that a macro reads and nobody reports.
    QuietVariable,
    /// A file that a macro reads and nobody reports.
    QuietFile,
    /// A file that a build script reads and does not declare.
    QuietScriptFile,
    /// A file that a macro looks for and may not find.
    OptionalFile,
    /// A second file for one module, which is an error.
    Shadow,
    /// A function that nobody calls, which is a warning.
    Warning,
    /// An error of types.
    Error,
    /// Which files there are in a folder that a macro reads whole.
    Folder,
    /// A file that a macro looks for from its package upwards, or finds higher.
    FoundAbove,
    /// A file of the repository that a macro includes, which may not be in the workspace.
    SharedText,
    /// A literal in a package that is not in the workspace.
    Outside,
    /// A warning with a type so long that rustc writes it in a file.
    LongType,
    /// A library in C, which is always as long and as old.
    Native,
    /// A file that only the assembler reads.
    Assembled,
    /// What a file tells Clippy, if it is there.
    Clippy,
    /// A variable that the build script of a downloaded package reads and declares, and that another package has
    /// inside.
    Fetched,
    /// A variable that the same script reads and does not declare.
    QuietFetched,
    /// The variable with the options of the compiler of C.
    CFlags,
    /// The variable that chooses another version of Rust, if there is one.
    Toolchain,
}

impl Knob {
    /// All of them.
    pub fn all() -> impl Iterator<Item = Self> {
        KNOBS.iter().map(|(knob, _)| *knob)
    }

    /// Its name, as people and reports write it.
    pub fn name(self) -> &'static str {
        KNOBS[self as usize].1
    }
}

/// In the order in which [`Knob`] declares them.
const KNOBS: [(Knob, &str); 35] = [
    (Knob::Literal, "literal"),
    (Knob::Statement, "statement"),
    (Knob::PrivateFunction, "private-function"),
    (Knob::Signature, "signature"),
    (Knob::Method, "method"),
    (Knob::Generic, "generic"),
    (Knob::Inlined, "inlined"),
    (Knob::Fields, "fields"),
    (Knob::Macro, "macro"),
    (Knob::Comment, "comment"),
    (Knob::Feature, "feature"),
    (Knob::Dependency, "dependency"),
    (Knob::IncludedText, "included-text"),
    (Knob::IncludedCode, "included-code"),
    (Knob::Variable, "variable"),
    (Knob::DeclaredFile, "declared-file"),
    (Knob::QuietVariable, "quiet-variable"),
    (Knob::QuietFile, "quiet-file"),
    (Knob::QuietScriptFile, "quiet-script-file"),
    (Knob::OptionalFile, "optional-file"),
    (Knob::Shadow, "shadow"),
    (Knob::Warning, "warning"),
    (Knob::Error, "error"),
    (Knob::Folder, "folder"),
    (Knob::FoundAbove, "found-above"),
    (Knob::SharedText, "shared-text"),
    (Knob::Outside, "outside"),
    (Knob::LongType, "long-type"),
    (Knob::Native, "native"),
    (Knob::Assembled, "assembled"),
    (Knob::Clippy, "clippy"),
    (Knob::Fetched, "fetched"),
    (Knob::QuietFetched, "quiet-fetched"),
    (Knob::CFlags, "c-flags"),
    (Knob::Toolchain, "toolchain"),
];

/// Those that Cargo has no way to notice: it trusts what rustc and build scripts report, and nobody
/// reports these. It does notice another version of Rust, but not another compiler that says the same version.
const HIDDEN: [Knob; 11] = [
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
    Knob::Toolchain,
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
        let moved = Knob::all().filter(|knob| self.at(*knob) != other.at(*knob));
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
        for knob in Knob::all() {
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
    /// Another toolchain, by the name that it has for rustup. Without one, nobody changes it.
    pub other_rust: Option<String>,
}

impl Specimen {
    /// The command that shows what an edit does, if no build shows it.
    pub(crate) fn shown_by(&self, edit: &Change) -> Option<Errand> {
        edit.touches().eq([Knob::Clippy]).then_some(Errand::Clippy)
    }

    /// The next edit. `seen` has every version so far, and ends with the present one.
    pub(crate) fn propose(&self, seen: &[Version], rng: &mut Rng) -> Change {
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
        let is_there = |knob: &Knob| *knob != Knob::Toolchain || self.other_rust.is_some();
        let mut allowed: Vec<_> = Knob::all().filter(|it| !self.without.contains(it) && is_there(it)).collect();
        let fewest = allowed.iter().map(moves).min();
        allowed.retain(|knob| Some(moves(knob)) == fewest);
        rng.pick(&allowed).map_or_else(Change::default, |knob| now.next(*knob))
    }

    /// An edit that comes right after another one, often in the same place.
    pub(crate) fn propose_again(&self, seen: &[Version], edit: &Change, rng: &mut Rng) -> Change {
        let now = seen.last().cloned().unwrap_or_default();
        let same = edit.touches().next().filter(|_| rng.below(4) > 0);
        same.map_or_else(|| self.propose(seen, rng), |knob| now.next(knob))
    }

    /// An edit for whoever builds the libraries below first, and then the rest. It is often one that only matters
    /// there: of the library in C only the program shows that it is another one, and what a build script reads changes
    /// the code of its package too.
    pub(crate) fn propose_below(&self, seen: &[Version], rng: &mut Rng) -> Change {
        let now = seen.last().cloned().unwrap_or_default();
        let allowed: Vec<_> =
            [Knob::Native, Knob::DeclaredFile].into_iter().filter(|it| !self.without.contains(it)).collect();
        let is_broken = BREAKS.into_iter().any(|knob| now.is_on(knob));
        let knob = rng.pick(&allowed).filter(|_| !is_broken && rng.below(2) == 0);
        knob.map_or_else(|| self.propose(seen, rng), |knob| now.next(*knob))
    }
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

    fn tree(&self, version: &Version) -> Tree {
        let above = Path::new("..").join(self.workspace().iter().map(|_| "..").collect::<PathBuf>());
        let above = above.to_string_lossy();
        let inside = version.files().into_iter().map(|(path, text)| (self.workspace().join(path), text));
        let outside = version.files_outside().into_iter().map(|(path, text)| (path.into(), text));
        let content = |text: String| text.replace("«above»", above.trim_end_matches('/')).into_bytes();
        inside.chain(outside).map(|(path, text)| (path, content(text))).collect()
    }

    fn workspace(&self) -> &Path {
        self.layout.folder()
    }

    /// Each folder has its own words for whoever comes looking from a worktree.
    fn around(&self, folder: &Path) -> Tree {
        let words = format!("/{}", folder.display());
        FOUND_ABOVE.map(|path| (path.into(), words.clone().into_bytes())).into()
    }

    fn downloads(&self) -> Tree {
        let files = FETCHED.iter().map(|(path, text)| (Path::new(REGISTRY).join(path), *text));
        let all = files.chain([("config.toml".into(), INSTEAD_OF_CRATES_IO)]);
        all.map(|(path, text)| (path, text.into())).collect()
    }

    fn given(&self, version: &Version) -> Given {
        let set = VARIABLES.iter().filter(|(knob, ..)| version.at(*knob) != 0);
        let arguments: &[&str] = if version.is_on(Knob::Feature) { &["--features", "app/extra"] } else { &[] };
        let other_rust = self.other_rust.iter().filter(|_| version.is_on(Knob::Toolchain));
        let other_rust = other_rust.map(|name| ("RUSTUP_TOOLCHAIN".into(), name.clone()));
        let set = set.map(|(knob, name, text)| ((*name).into(), text.replace('#', &version.digits(*knob))));
        Given { env: set.chain(other_rust).collect(), arguments: arguments.iter().copied().map(Into::into).collect() }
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
}

macro_rules! specimen {
    ($path:literal) => {
        ($path, include_str!(concat!("../specimen/", $path, ".in")))
    };
}

const ALWAYS: &[(&str, &str)] = &[
    // The compiler of this repository, and not whatever is there.
    ("rust-toolchain.toml", include_str!("../../../rust-toolchain.toml")),
    specimen!("Cargo.lock"),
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
    specimen!("between/Cargo.toml"),
    specimen!("between/src/lib.rs"),
    specimen!("clippy.toml"),
    specimen!("generated/Cargo.toml"),
    specimen!("generated/build.rs"),
    specimen!("generated/declared.txt"),
    specimen!("generated/native.txt"),
    specimen!("generated/quiet.txt"),
    specimen!("generated/src/lib.rs"),
    specimen!("leaf/Cargo.toml"),
    specimen!("leaf/src/deep.rs"),
    specimen!("leaf/src/lib.rs"),
    specimen!("macros/Cargo.toml"),
    specimen!("macros/src/lib.rs"),
    specimen!("pause/here.txt"),
    specimen!("pause/until.txt"),
    specimen!("tool/Cargo.toml"),
    specimen!("tool/src/main.rs"),
    specimen!("twig/Cargo.toml"),
    specimen!("twig/src/lib.rs"),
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
const REGISTRY: &str = "registry/src/specimen";

/// It would look for the package in crates.io. The path is from the folder where its home is.
const INSTEAD_OF_CRATES_IO: &str = "[source.crates-io]\nreplace-with = \"specimen\"\n\n\
     [source.specimen]\ndirectory = \"cargo/registry/src/specimen\"\n";

/// We say nothing of what the files hold.
const CHECKSUM: &str = "{\"files\":{}}";

/// The files of the packages that are downloaded, and the one that Cargo wants with them.
const FETCHED: &[(&str, &str)] = &[
    ("wall-1.0.0/.cargo-checksum.json", CHECKSUM),
    ("wall-1.0.0/Cargo.toml", include_str!("../specimen/wall/Cargo.toml.in")),
    ("wall-1.0.0/src/lib.rs", include_str!("../specimen/wall/src/lib.rs.in")),
    ("fetched-1.0.0/.cargo-checksum.json", CHECKSUM),
    ("fetched-1.0.0/Cargo.toml", include_str!("../specimen/fetched/Cargo.toml.in")),
    ("fetched-1.0.0/build.rs", include_str!("../specimen/fetched/build.rs.in")),
    ("fetched-1.0.0/native/number.c", include_str!("../specimen/fetched/native/number.c.in")),
    ("fetched-1.0.0/native/number.h", include_str!("../specimen/fetched/native/number.h.in")),
    ("fetched-1.0.0/src/lib.rs", include_str!("../specimen/fetched/src/lib.rs.in")),
    ("stone-1.0.0/.cargo-checksum.json", CHECKSUM),
    ("stone-1.0.0/Cargo.toml", include_str!("../specimen/stone/Cargo.toml.in")),
    ("stone-1.0.0/src/lib.rs", include_str!("../specimen/stone/src/lib.rs.in")),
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
        assert_eq!(changed.iter().map(|it| it.0).collect::<Vec<_>>(), ["base/src/nested/mod.rs", "leaf/src/lib.rs"]);
        for (path, before) in &changed {
            assert!(before.contains("value.into() * 0000"));
            assert!(second.files()[path].contains("value.into() * 0007"));
            assert_eq!(before.len(), second.files()[path].len());
        }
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
        for knob in Knob::all() {
            let name = serde_json::to_string(&knob).unwrap();
            assert_eq!(name.trim_matches('"'), knob.name());
            let changed = Version::default().with(knob, 1);
            let specimen = Specimen { other_rust: Some("other".into()), ..Specimen::default() };
            // Some are given to the build and are not in any file.
            let all = |it: &Version| (specimen.tree(it), specimen.given(it));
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
            let tree = specimen.tree(&Version::default());
            for (path, text) in &tree {
                let text = std::str::from_utf8(text).unwrap();
                assert!(!text.contains(['«', '»']), "{path:?}: {text}");
            }
            // The package that is not in the workspace is where the program says.
            let root = if layout.folder() == Path::new("") { "../outside" } else { "../../outside" };
            let app = &tree[&layout.folder().join("app/Cargo.toml")];
            let line = format!("outside = {{ path = {root:?} }}");
            assert!(String::from_utf8_lossy(app).contains(&line), "{line}");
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
        let config = String::from_utf8_lossy(&files[Path::new("config.toml")]);
        let folder = config.rsplit('"').nth(1).unwrap().strip_prefix("cargo/").unwrap();
        for file in [".cargo-checksum.json", "Cargo.toml", "build.rs", "src/lib.rs"] {
            assert!(files.contains_key(&Path::new(folder).join("fetched-1.0.0").join(file)), "{file}");
        }
    }

    #[test]
    fn a_new_worktree_says_what_it_downloads_before_cargo_does() {
        let lock = file(&Version::default(), "Cargo.lock");
        let folders = FETCHED.iter().map(|(path, _)| path.split('/').next().unwrap());
        for folder in folders {
            let (name, version) = folder.rsplit_once('-').unwrap();
            assert!(lock.contains(&format!("name = {name:?}\nversion = {version:?}\nsource = ")), "{folder}");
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
        assert_eq!(given(Knob::Toolchain, 1), Given::default());
        let specimen = Specimen { other_rust: Some("1.96.0".into()), ..Specimen::default() };
        let rust = |value| specimen.given(&Version::default().with(Knob::Toolchain, value));
        assert_eq!((&*rust(1).env["RUSTUP_TOOLCHAIN"], rust(2)), ("1.96.0", Given::default()));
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
        let hidden: Vec<_> = Knob::all()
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
            "toolchain",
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
        let specimen = Specimen { other_rust: Some("other".into()), ..Specimen::default() };
        for seed in 0..50 {
            let seen = versions(&specimen, seed, 80);
            assert!(seen.windows(2).all(|pair| pair[0] != pair[1]), "an edit that changes nothing, with seed {seed}");
            for knob in Knob::all() {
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
            assert_eq!(version.at(Knob::Toolchain), 0, "there is no other one");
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
