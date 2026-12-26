//! What a set of stable libraries has, for the programs that are linked with all of it in one image.
//!
//! In a normal link, a file of a library is only there if somebody uses one of its names, and it brings those that it
//! uses itself. Whether a file is there or not is almost always the same to the program, because nobody misses what
//! nobody uses. The exception is a file with functions that the system calls before `main`. So we have to know which
//! names bring one of those.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::Reason;
use crate::members::{self, Defined, Member};
use crate::names::{Names, Role, STARTERS};
use crate::table::number;

/// What is known after reading every library.
#[derive(Debug)]
pub(crate) struct Stable {
    /// The names that a program can use.
    pub offered: Vec<Offered>,
    /// What every name that they mention is for them.
    pub names: Names,
    /// The names of the allocator, which rustc defines again in each program.
    pub shim: Vec<String>,
    /// How many functions start by themselves with each of the files that have some.
    pub starts: Vec<usize>,
}

/// A name that a program can use.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Offered {
    pub name: String,
    /// Which of [`Stable::starts`] come with it, as bits.
    pub starts: u64,
    /// Whether other images can see it.
    pub is_visible: bool,
    /// Whether it is one of several copies.
    pub is_copy: bool,
}

impl Offered {
    /// Whether another image may look for it. That is how plugins find what a program has for them. Nobody writes a
    /// name that Rust makes up.
    pub fn is_public(&self) -> bool {
        self.is_visible && !is_of_rust(&self.name)
    }

    /// Whether everything else can be found from it. What starts by itself has a name too, but the linker writes it in
    /// another way and it is nowhere.
    pub fn is_anchor(&self) -> bool {
        self.is_visible && !self.is_copy && self.starts == 0
    }
}

/// A file of a library, with the numbers of its names.
struct Node {
    starts: usize,
    has_state: bool,
    defines: Vec<u64>,
    wants: Vec<u64>,
}

/// What is known after some of the files.
#[derive(Default)]
struct Reading<'a> {
    nodes: Vec<Node>,
    /// The files of the functions that the processor lacks.
    builtins: Vec<Node>,
    /// Who defines each name.
    owners: HashMap<u64, Owner<'a>>,
    /// Each with the number of its file, because what starts with it is only known at the end.
    offered: Vec<(Offered, usize)>,
    roles: Vec<(u64, Role)>,
    shim: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
struct Owner<'a> {
    library: &'a Path,
    is_copy: bool,
}

/// Its functions are what the processor lacks. rustc hides them, so each image has its own.
pub(crate) fn is_builtins(library: &Path) -> bool {
    has_crate_name(library, "compiler_builtins")
}

/// Whether a library is the standard one. Whatever else is stable needs it.
pub(crate) fn is_std(library: &Path) -> bool {
    has_crate_name(library, "std")
}

fn has_crate_name(library: &Path, name: &str) -> bool {
    let stem = library.file_stem().and_then(|it| it.to_str()).and_then(|it| it.strip_prefix("lib"));
    stem.and_then(|it| it.rsplit_once('-')).is_some_and(|(it, _)| it == name)
}

/// Whether a name is one of those that a program gives to the standard library to ask for memory. The crate that they
/// say that they are in does not exist: rustc makes it up.
///
/// They are in `compiler/rustc_codegen_llvm/src/allocator.rs`. Until 1.93 there is one that says what to do if there is
/// no memory left, and until 1.91 one that does it. Later on both are only in the standard library.
fn is_shim(name: &str) -> bool {
    const FUNCTIONS: [&str; 7] = [
        "__rust_alloc",
        "__rust_alloc_error_handler",
        "__rust_alloc_error_handler_should_panic_v2",
        "__rust_alloc_zeroed",
        "__rust_dealloc",
        "__rust_no_alloc_shim_is_unstable_v2",
        "__rust_realloc",
    ];
    let Some((_, function)) = name.strip_prefix("__RNvC").and_then(|it| it.split_once("7___rustc")) else {
        return false;
    };
    let (length, function) = function.split_at(function.bytes().take_while(u8::is_ascii_digit).count());
    // One more underscore separates the length from a name that starts with another.
    let function = function.strip_prefix('_').unwrap_or(function);
    FUNCTIONS.contains(&function) && length.parse() == Ok(function.len())
}

/// Whether Rust has made up a name. In the older way they look like those of C++, but for the end.
fn is_of_rust(name: &str) -> bool {
    let hash = name.strip_prefix("__ZN").and_then(|it| it.strip_suffix('E')).and_then(|it| it.rsplit_once("17h"));
    name.starts_with("__R") || hash.is_some_and(|(_, it)| it.len() == 16 && it.bytes().all(|it| it.is_ascii_hexdigit()))
}

impl Stable {
    /// Reads them all. They are in the order in which they are linked.
    pub fn read(libraries: &[PathBuf]) -> Result<Self, Reason> {
        let mut reading = Reading::default();
        for library in libraries {
            let file = fs::read(library).map_err(|error| format!("we cannot read {}: {error}", library.display()))?;
            for member in members::read(library, &file)? {
                if is_builtins(library) {
                    reading.builtins.push(Node::new(&member));
                } else {
                    reading.add(library, &member)?;
                }
            }
        }
        reading.end()
    }
}

impl<'a> Reading<'a> {
    fn add(&mut self, library: &'a Path, member: &Member) -> Result<(), Reason> {
        for &Defined { name, is_visible, is_copy, is_here } in &member.defined {
            self.own(name, Owner { library, is_copy })?;
            // No crate can use what another one of Rust hides. But C hides things from other images that a crate uses
            // in generic code, and that is compiled in the program.
            if is_here && (is_visible || !is_copy && !is_of_rust(name)) {
                let offered = Offered { name: name.to_owned(), starts: 0, is_visible, is_copy };
                self.offered.push((offered, self.nodes.len()));
            } else {
                self.roles.push((number(name), Role::Kept));
            }
        }
        self.shim.extend(member.wanted.iter().filter(|it| is_shim(it)).map(|it| it.to_string()));
        self.roles.extend(member.wanted.iter().map(|it| (number(it), Role::Wanted)));
        self.nodes.push(Node::new(member));
        Ok(())
    }

    fn own(&mut self, name: &str, owner: Owner<'a>) -> Result<(), Reason> {
        // C++ has the same function in many files of a library. Anything else depends on which one the linker sees
        // first, and that is not the same for each program.
        match self.owners.insert(number(name), owner) {
            Some(other) if other != owner || !owner.is_copy => {
                Err(format!("{name} is in {} and in {}", other.library.display(), owner.library.display()))
            }
            _ => Ok(()),
        }
    }

    fn end(mut self) -> Result<Stable, Reason> {
        let (starts, brought) = what_starts(&self.nodes)?;
        let offered: Vec<_> =
            self.offered.into_iter().map(|(it, node)| Offered { starts: brought[node], ..it }).collect();
        self.roles.extend(offered.iter().map(|it| (number(&it.name), Role::Offered(it.starts))));
        self.roles.extend(roles_of_builtins(&self.builtins));
        self.shim.sort_unstable();
        self.shim.dedup();
        self.shim.retain(|it| !self.owners.contains_key(&number(it)));
        Ok(Stable { offered, names: self.roles.into_iter().collect(), shim: self.shim, starts })
    }
}

impl Node {
    fn new(member: &Member) -> Self {
        let defines = member.defined.iter().map(|it| number(it.name)).collect();
        let wants = member.wanted.iter().map(|it| number(it)).collect();
        Self { starts: member.starts, has_state: member.has_state, defines, wants }
    }
}

/// How many functions start by themselves with each of the files that have some, and which of those files come with
/// each file, as bits.
fn what_starts(nodes: &[Node]) -> Result<(Vec<usize>, Vec<u64>), Reason> {
    let starters: Vec<_> = (0..nodes.len()).filter(|it| nodes[*it].starts > 0).collect();
    if starters.len() > STARTERS {
        return Err(format!("{} files of the stable libraries start something", starters.len()));
    }
    let (users, mut brought) = (users_of_names(nodes), vec![0; nodes.len()]);
    for (bit, starter) in starters.iter().enumerate() {
        for (bits, brings) in brought.iter_mut().zip(brings(nodes, &users, vec![*starter])) {
            *bits |= u64::from(brings) << bit;
        }
    }
    Ok((starters.iter().map(|it| nodes[*it].starts).collect(), brought))
}

/// A program can have its own copy of these, but not define them for the others. If there is something that changes in
/// a file, there has to be only one, and it is not for the program.
fn roles_of_builtins(nodes: &[Node]) -> Vec<(u64, Role)> {
    let unique = (0..nodes.len()).filter(|it| nodes[*it].has_state || nodes[*it].starts > 0);
    let is_unique = brings(nodes, &users_of_names(nodes), unique.collect());
    let roles = nodes.iter().zip(is_unique).flat_map(|(node, is_unique)| {
        let role = if is_unique { Role::Kept } else { Role::Wanted };
        node.defines.iter().map(move |it| (*it, role))
    });
    roles.collect()
}

/// The files that use each name.
fn users_of_names(nodes: &[Node]) -> HashMap<u64, Vec<usize>> {
    let mut users: HashMap<_, Vec<_>> = HashMap::new();
    for (at, node) in nodes.iter().enumerate() {
        node.wants.iter().for_each(|it| users.entry(*it).or_default().push(at));
    }
    users
}

/// For each file, whether one of these is there because of it.
fn brings(nodes: &[Node], users: &HashMap<u64, Vec<usize>>, mut these: Vec<usize>) -> Vec<bool> {
    let mut brings = vec![false; nodes.len()];
    while let Some(at) = these.pop() {
        if !std::mem::replace(&mut brings[at], true) {
            these.extend(nodes[at].defines.iter().filter_map(|it| users.get(it)).flatten());
        }
    }
    brings
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::testing::{library, object, run};

    /// Libraries of C with these names, each with these files.
    fn stable(libraries: &[(&str, &[&str])]) -> (TempDir, Result<Stable, Reason>) {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<_> = libraries.iter().map(|(name, members)| library(dir.path(), name, members)).collect();
        (dir, Stable::read(&files))
    }

    fn sorted(names: &[Offered]) -> Vec<(&str, u64)> {
        let mut names: Vec<_> = names.iter().map(|it| (it.name.as_str(), it.starts)).collect();
        names.sort();
        names
    }

    #[test]
    fn every_name_has_a_role() {
        let (_dir, stable) = stable(&[
            ("a-1", &["int b(void); int a(void) { return b(); }", "__attribute__((common)) int h;"]),
            ("b-2", &["int printf(const char *, ...); int b(void) { return printf(\"b\"); }"]),
        ]);
        let stable = stable.unwrap();
        assert_eq!(sorted(&stable.offered), [("_a", 0), ("_b", 0)]);
        assert!(stable.starts.is_empty() && stable.shim.is_empty());
        for (name, role) in [
            ("_a", Some(Role::Offered(0))),
            ("_b", Some(Role::Offered(0))),
            ("_h", Some(Role::Kept)),
            ("_printf", Some(Role::Wanted)),
            ("_c", None),
        ] {
            assert_eq!(stable.names.role(name), role, "{name}");
        }
    }

    #[test]
    fn what_c_hides_is_for_programs_and_not_for_plugins() {
        let hidden = |name: &str| format!("__attribute__((visibility(\"hidden\"))) int {name}(void) {{ return 1; }}");
        let visible = |name: &str| format!("int {name}(void) {{ return 1; }}");
        let copy = "__attribute__((visibility(\"hidden\"), weak)) int copy(void) { return 1; }";
        let code = [
            hidden("zstd"),
            hidden("_RNvCs1234_3low4mine"),
            visible("sqlite"),
            visible("_RNvCs1234_3low5yours"),
            visible("_ZN3low5yours17h0123456789abcdefE"),
            visible("_ZN3app3runEv"),
            copy.into(),
        ];
        let stable = stable(&[("a-1", &[&code.concat()])]).1.unwrap();
        let mut offered: Vec<_> = stable.offered.iter().map(|it| (it.name.as_str(), it.is_public())).collect();
        offered.sort();
        let expected = [
            ("__RNvCs1234_3low5yours", false),
            ("__ZN3app3runEv", true),
            ("__ZN3low5yours17h0123456789abcdefE", false),
            ("_sqlite", true),
            ("_zstd", false),
        ];
        assert_eq!(offered, expected);
        assert_eq!(["__RNvCs1234_3low4mine", "_copy"].map(|it| stable.names.role(it)), [Some(Role::Kept); 2]);
    }

    #[test]
    fn more_files_that_start_something_than_fit_in_a_role_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let object = object(dir.path(), "starts", "__attribute__((constructor)) static void start(void) {}");
        let ask = |count: usize| {
            let library = format!("libmany-{count}.rlib");
            let copies: Vec<_> = (0..count).map(|it| format!("starts-{it}.o")).collect();
            for copy in &copies {
                fs::copy(&object, dir.path().join(copy)).unwrap();
            }
            let args = ["rcs", &library].into_iter().chain(copies.iter().map(String::as_str));
            run(dir.path(), "/usr/bin/ar", &args.collect::<Vec<_>>());
            Stable::read(&[dir.path().join(library)]).map(|it| it.starts.len())
        };
        assert_eq!(ask(STARTERS), Ok(STARTERS));
        assert!(ask(STARTERS + 1).unwrap_err().contains("63 files"));
    }

    #[test]
    fn a_name_brings_what_starts_with_it_even_from_far_away() {
        let (_dir, stable) = stable(&[
            ("top-1", &["int middle(void); int top(void) { return middle(); }", "int alone(void) { return 1; }"]),
            ("middle-1", &["int low(void); int middle(void) { return low(); }"]),
            (
                "low-1",
                &[
                    "int low(void) { return 1; } __attribute__((constructor)) static void a(void) {}",
                    "int top(void); int other(void) { return top(); } \
                     __attribute__((constructor)) static void b(void) {} \
                     __attribute__((constructor)) static void c(void) {}",
                ],
            ),
        ]);
        let stable = stable.unwrap();
        assert_eq!(stable.starts, [1, 2]);
        let expected = [("_alone", 0), ("_low", 0b01), ("_middle", 0b01), ("_other", 0b11), ("_top", 0b01)];
        assert_eq!(sorted(&stable.offered), expected);
        assert_eq!(stable.names.role("_other"), Some(Role::Offered(0b11)));
    }

    #[test]
    fn a_name_that_two_files_define_is_refused_unless_they_are_copies() {
        let same = "int same(void) { return 1; }";
        for libraries in [&[("a-1", &[same][..]), ("b-1", &[same])][..], &[("a-1", &[same, same])]] {
            let reason = stable(libraries).1.unwrap_err();
            assert!(reason.contains("_same") && reason.contains("liba-1.rlib"), "{reason}");
        }
        let copy = "__attribute__((weak)) int same(void) { return 1; }";
        assert_eq!(stable(&[("a-1", &[copy, copy])]).1.unwrap().names.role("_same"), Some(Role::Offered(0)));
        assert!(stable(&[("a-1", &[copy]), ("b-1", &[copy])]).1.is_err(), "of who knows which version");
        assert!(stable(&[("a-1", &[copy, same])]).1.is_err());
    }

    #[test]
    fn the_functions_that_the_processor_lacks_are_for_every_image() {
        let half = "__attribute__((visibility(\"hidden\"))) int __half(int n) { return n / 2; }";
        let count = "int calls; int __count(void) { return ++calls; }";
        let user = "int __half(int); int quarter(int n) { return __half(n) / 2; }";
        let names = stable(&[("a-1", &[user]), ("compiler_builtins-1", &[half, count])]).1.unwrap().names;
        assert_eq!(names.role("___half"), Some(Role::Wanted));
        assert_eq!(names.role("___count"), Some(Role::Kept), "there can only be one");
        let both = "int __count(void); int __half(int n) { return n / 2 + __count(); }";
        let names = stable(&[("compiler_builtins-1", &[both, count])]).1.unwrap().names;
        assert_eq!(names.role("___half"), Some(Role::Kept), "it brings the other");
    }

    #[test]
    fn the_names_of_the_allocator_are_known() {
        const PREFIX: &str = "__RNvCs6dWlJzLIJ2Z_7___rustc";
        for name in [
            "12___rust_alloc",
            "14___rust_dealloc",
            "26___rust_alloc_error_handler",
            "35___rust_no_alloc_shim_is_unstable_v2",
            "42___rust_alloc_error_handler_should_panic_v2",
        ] {
            assert!(is_shim(&format!("{PREFIX}{name}")), "{name}");
        }
        for name in [
            "__RNvCs6dWlJzLIJ2Z_7___rustc11___rdl_alloc",
            "__RNvCs6dWlJzLIJ2Z_7___rustc13___rust_alloc",
            "__RNvCs6dWlJzLIJ2Z_4rust12___rust_alloc",
            "___rust_alloc",
            "_malloc",
        ] {
            assert!(!is_shim(name), "{name}");
        }
    }

    #[test]
    fn a_library_has_the_name_of_its_crate() {
        assert!(is_std(Path::new("/lib/libstd-3bb7ccccee13ac74.rlib")));
        assert!(is_builtins(Path::new("/lib/libcompiler_builtins-7d3c5a9ad01e4f35.rlib")));
        assert!(!is_std(Path::new("/lib/libstd_detect-56e1ebc84b6b91be.rlib")) && !is_std(Path::new("libstd.rlib")));
    }
}
