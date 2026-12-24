//! What a program has of its own, seen from the stable libraries.
//!
//! A program can be cut in two only if nobody notices. The linker gives each name to the first file that defines it, so
//! the two parts are the same as one if no name has a definition in both, and if the stable part wants nothing of the
//! other. The only names that it does want are those of the allocator, and it looks for them when the program starts.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use crate::Reason;
use crate::members::{self, Defined, Member};
use crate::names::{Names, Role};
use crate::table::number;

/// An object file of the program or of a library that changes.
struct Piece {
    /// Only if somebody uses one of its names, unless it is of the program itself.
    is_there: bool,
    starts: usize,
    /// What starts by itself because of what it uses of the stable libraries, as bits.
    brings: u64,
    /// The numbers of what it uses that may be in the other pieces.
    wants: Vec<u64>,
    /// What it uses of the stable libraries.
    borrows: Vec<String>,
    /// A name that it uses and the stable libraries do not offer to others.
    hidden: Option<String>,
}

/// How a program is linked with the stable libraries in another image.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Own {
    /// The names of the stable libraries that it uses.
    pub borrows: Vec<String>,
    /// What starts by itself in the stable libraries because this program uses them, as bits.
    pub brings: u64,
    /// Its object files that define names of the allocator only for the program, as rustc does if it chooses its own.
    pub hiding: Vec<PathBuf>,
}

/// Looks at a program, and says the reason why it cannot be cut in two if there is one.
///
/// The objects are always in the program. From the libraries, only what somebody uses.
pub(crate) fn read(objects: &[PathBuf], libraries: &[PathBuf], names: &Names, shim: &[String]) -> Result<Own, Reason> {
    let (mut pieces, mut owners, mut missing) = (Vec::new(), HashMap::new(), shim.to_vec());
    let mut hiding = Vec::new();
    let files = objects.iter().map(|it| (it, true)).chain(libraries.iter().map(|it| (it, false)));
    for (path, is_there) in files {
        let file = fs::read(path).map_err(|error| format!("we cannot read {}: {error}", path.display()))?;
        for member in members::read(path, &file)? {
            for Defined { name, is_visible, .. } in &member.defined {
                if shim.iter().any(|it| it == name) {
                    missing.retain(|it| it != name);
                    match (is_visible, is_there) {
                        (true, _) => {}
                        (false, true) => hiding.push(path.clone()),
                        (false, false) => return Err(format!("{} keeps {name} for itself", path.display())),
                    }
                } else if names.role(name).is_some() {
                    return Err(format!("{} defines {name}, and the stable libraries use it too", path.display()));
                }
                owners.entry(number(name)).or_insert(pieces.len());
            }
            pieces.push(Piece::new(&member, is_there, names));
        }
    }
    if let Some(name) = missing.first() {
        return Err(format!("the program does not define {name}"));
    }
    bring_in(&mut pieces, &owners);
    let there = || pieces.iter().filter(|it| it.is_there);
    if let Some(name) = there().find_map(|it| it.hidden.as_ref()) {
        return Err(format!("the stable libraries keep {name} for themselves"));
    }
    let brings = there().fold(0, |all, it| all | it.brings);
    if brings != 0 && there().any(|it| it.starts > 0) {
        return Err("both the program and the stable libraries start something, and the order would change".into());
    }
    hiding.dedup();
    let mut borrows: Vec<_> = there().flat_map(|it| it.borrows.iter().cloned()).collect();
    borrows.sort_unstable();
    borrows.dedup();
    Ok(Own { borrows, brings, hiding })
}

impl Piece {
    fn new(member: &Member, is_there: bool, names: &Names) -> Self {
        let (wants, borrows) = (Vec::new(), Vec::new());
        let mut piece = Self { is_there, starts: member.starts, brings: 0, wants, borrows, hidden: None };
        for name in &member.wanted {
            match names.role(name) {
                Some(Role::Offered(starts)) => {
                    piece.brings |= starts;
                    piece.borrows.push(name.to_string());
                }
                Some(Role::Kept) => piece.hidden = Some(name.to_string()),
                Some(Role::Wanted) | None => piece.wants.push(number(name)),
            }
        }
        piece
    }
}

/// Finds the pieces that are there because another one uses them.
fn bring_in(pieces: &mut [Piece], owners: &HashMap<u64, usize>) {
    let mut queue: Vec<usize> = (0..pieces.len()).filter(|it| pieces[*it].is_there).collect();
    while let Some(at) = queue.pop() {
        for name in std::mem::take(&mut pieces[at].wants) {
            if let Some(owner) = owners.get(&name)
                && !std::mem::replace(&mut pieces[*owner].is_there, true)
            {
                queue.push(*owner);
            }
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::stable::Stable;
    use crate::testing::{library, object};

    const STARTS: &str = "__attribute__((constructor)) static void start(void) {}";

    /// Asks for a program with some code of its own and a library that changes, on top of a stable one. The answer is
    /// what starts by itself because of it.
    fn ask(own: &str, changing: &[&str], stable: &[&str]) -> Result<u64, Reason> {
        let dir = tempfile::tempdir().unwrap();
        let stable = Stable::read(&[library(dir.path(), "stable-1", stable)]).unwrap();
        ask_with(&dir, own, changing, &stable.names, &[])
    }

    fn ask_with(dir: &TempDir, own: &str, changing: &[&str], names: &Names, shim: &[String]) -> Result<u64, Reason> {
        look(dir, own, changing, names, shim).map(|it| it.brings)
    }

    fn look(dir: &TempDir, own: &str, changing: &[&str], names: &Names, shim: &[String]) -> Result<Own, Reason> {
        let changing = library(dir.path(), "changing-1", changing);
        read(&[object(dir.path(), "main", own)], &[changing], names, shim)
    }

    #[test]
    fn a_program_that_only_uses_what_is_offered_can_be_cut_in_two() {
        let main = "int middle(void); int main(void) { return middle(); }";
        let middle = "int low(void); int puts(const char *); int middle(void) { return low() + puts(\"\"); }";
        assert_eq!(ask(main, &[middle], &["int low(void) { return 1; }"]), Ok(0));
    }

    #[test]
    fn what_it_borrows_is_what_it_uses() {
        let stable = "int low(void) { return 1; } int other(void) { return 2; } int more(void) { return 3; }";
        let main = "int middle(void); int low(void); int main(void) { return middle() + low(); }";
        let middle = "int low(void); int puts(const char *); int middle(void) { return low() + puts(\"\"); }";
        let dir = tempfile::tempdir().unwrap();
        let stable = Stable::read(&[library(dir.path(), "stable-1", &[stable])]).unwrap();
        let unused = "int more(void); int alone(void) { return more(); }";
        let own = look(&dir, main, &[middle, unused], &stable.names, &[]).unwrap();
        assert_eq!(own.borrows, ["_low"]);
    }

    #[test]
    fn a_name_that_both_have_is_refused() {
        for (stable, what) in [
            ("int twice(void) { return 1; }", "defined"),
            ("__attribute__((visibility(\"hidden\"))) int twice(void) { return 1; }", "hidden"),
            ("int twice(void); int low(void) { return twice(); }", "wanted"),
        ] {
            let reason = ask("int main(void) { return 0; }", &["int twice(void) { return 2; }"], &[stable]);
            assert!(reason.clone().unwrap_err().contains("_twice"), "{what}: {reason:?}");
        }
    }

    #[test]
    fn a_name_that_is_not_offered_is_refused_if_it_is_used() {
        let stable = "__attribute__((visibility(\"hidden\"), weak)) int low(void) { return 1; }";
        let user = "int low(void); int middle(void) { return low(); }";
        let main = "int middle(void); int main(void) { return middle(); }";
        assert!(ask(main, &[user], &[stable]).unwrap_err().contains("_low"));
        assert_eq!(ask("int main(void) { return 0; }", &[user], &[stable]), Ok(0));
    }

    #[test]
    fn what_starts_by_itself_is_what_would_be_there() {
        let low = format!("int low(void) {{ return 1; }} {STARTS}");
        let user = "int low(void); int middle(void) { return low(); }";
        let main = "int middle(void); int main(void) { return middle(); }";
        assert_eq!(ask(main, &[user], &[&low]), Ok(1));
        assert_eq!(ask("int main(void) { return 0; }", &[user], &[&low]), Ok(0));
    }

    #[test]
    fn the_first_that_defines_a_name_is_the_one_that_is_there() {
        let low = format!("int low(void) {{ return 1; }} {STARTS}");
        let main = "int middle(void); int main(void) { return middle(); }";
        let [user, other] = ["int low(void); int middle(void) { return low(); }", "int middle(void) { return 2; }"];
        assert_eq!(ask(main, &[user, other], &[&low]), Ok(1));
        assert_eq!(ask(main, &[other, user], &[&low]), Ok(0));
    }

    #[test]
    fn only_one_of_the_two_can_start_something() {
        let low = format!("int low(void) {{ return 1; }} {STARTS}");
        let user = "int low(void); int middle(void) { return low(); }";
        let main = format!("int middle(void); int main(void) {{ return middle(); }} {STARTS}");
        assert!(ask(&main, &[user], &[&low]).unwrap_err().contains("order"));
        assert_eq!(ask(&main, &[user], &["int low(void) { return 1; }"]), Ok(0));
        assert_eq!(ask(&format!("int main(void) {{ return 0; }} {STARTS}"), &[user], &[&low]), Ok(0));
    }

    #[test]
    fn the_allocator_is_defined_by_the_program_and_used_by_all() {
        const ALLOC: &str = "__RNvCs6dWlJzLIJ2Z_7___rustc12___rust_alloc";
        let dir = tempfile::tempdir().unwrap();
        // C puts one underscore before each name.
        let low = format!("int {0}(void); int low(void) {{ return {0}(); }}", &ALLOC[1..]);
        let stable = Stable::read(&[library(dir.path(), "stable-1", &[&low])]).unwrap();
        assert_eq!(stable.shim, [ALLOC]);
        let main = "int main(void) { return 0; }";
        let shim = format!("{main} int {}(void) {{ return 1; }}", &ALLOC[1..]);
        assert_eq!(ask_with(&dir, &shim, &[main], &stable.names, &stable.shim), Ok(0));
        let reason = ask_with(&dir, main, &[main], &stable.names, &stable.shim).unwrap_err();
        assert!(reason.contains(ALLOC), "{reason}");

        let hidden = shim.replace(" int _", " __attribute__((visibility(\"hidden\"))) int _");
        let (own, empty) = (object(dir.path(), "main", &hidden), object(dir.path(), "empty", main));
        let looked = read(&[empty.clone(), own.clone()], &[], &stable.names, &stable.shim);
        assert_eq!(looked, Ok(Own { borrows: Vec::new(), brings: 0, hiding: vec![own] }));
        let changing = [library(dir.path(), "changing-1", &[&hidden])];
        assert!(read(&[empty], &changing, &stable.names, &stable.shim).unwrap_err().contains("for itself"));
    }
}
