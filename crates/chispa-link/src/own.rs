//! What a program has of its own, seen from the stable libraries.
//!
//! A program can be cut in two only if nobody notices. The linker gives each name to the first file that defines it, so
//! the two parts are the same as one if no name has a definition in both, and if the stable part wants nothing of the
//! other. The only names that it does want are those of the allocator, and it looks for them when the program starts.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fs, iter, mem, slice};

use crate::Reason;
use crate::members::{self, Defined, Member};
use crate::names::{Names, Role};
use crate::part::Inside;
use crate::table::number;

/// The object files of a program, or those of a library that changes, seen from the stable libraries.
#[derive(Debug, Default)]
pub(crate) struct Pieces {
    all: Vec<Piece>,
    /// Which one defines each name, by its number. If several do, the linker takes the first.
    owners: HashMap<u64, usize>,
    /// The names of the allocator that they define.
    shim: Vec<String>,
}

/// An object file, by itself or in a library.
#[derive(Debug)]
struct Piece {
    starts: usize,
    /// What starts by itself because of what it uses of the stable libraries, as bits.
    brings: u64,
    /// The numbers of what it uses that may be in the other pieces.
    wants: Vec<u64>,
    /// A name that it uses and the stable libraries do not offer to others.
    hidden: Option<String>,
}

/// Looks at a program, and says what starts by itself in the stable libraries because of it, as bits. If it cannot be
/// cut in two, it says the reason.
///
/// The objects are always in the program. From the libraries, only what somebody uses.
pub(crate) fn read(objects: &[PathBuf], libraries: &[PathBuf], stable: &Inside) -> Result<u64, Reason> {
    let own = Pieces::read(objects, stable)?;
    let library = |it: &PathBuf| stable.seen.get(it, || Pieces::read(slice::from_ref(it), stable));
    let libraries = libraries.iter().map(library).collect::<Result<Vec<_>, _>>()?;
    let is_defined =
        |name: &&String| own.shim.iter().chain(libraries.iter().flat_map(|it| &it.shim)).any(|it| it == *name);
    if let Some(name) = stable.about.shim.iter().find(|it| !is_defined(it)) {
        return Err(format!("the program does not define {name}"));
    }
    let there = there(&own, &libraries);
    if let Some(name) = there.iter().find_map(|it| it.hidden.as_ref()) {
        return Err(format!("the stable libraries keep {name} for themselves"));
    }
    let brings = there.iter().fold(0, |all, it| all | it.brings);
    if brings != 0 && there.iter().any(|it| it.starts > 0) {
        return Err("both the program and the stable libraries start something, and the order would change".into());
    }
    Ok(brings)
}

/// The pieces that are in the program: its own, and those of the libraries that another one uses.
fn there<'a>(own: &'a Pieces, libraries: &'a [Arc<Pieces>]) -> Vec<&'a Piece> {
    let files: Vec<&'a Pieces> = iter::once(own).chain(libraries.iter().map(|it| &**it)).collect();
    let mut is_there: Vec<Vec<bool>> = files.iter().map(|it| vec![false; it.all.len()]).collect();
    is_there[0].fill(true);
    let (mut queue, mut there): (Vec<&'a Piece>, Vec<&'a Piece>) = (own.all.iter().collect(), Vec::new());
    while let Some(piece) = queue.pop() {
        there.push(piece);
        for name in &piece.wants {
            let owner = files.iter().enumerate().find_map(|(file, it)| Some((file, *it.owners.get(name)?)));
            if let Some((file, at)) = owner
                && !mem::replace(&mut is_there[file][at], true)
            {
                queue.push(&files[file].all[at]);
            }
        }
    }
    there
}

impl Pieces {
    /// Reads some files. It is an error if they define something that the stable libraries know too.
    fn read(files: &[PathBuf], stable: &Inside) -> Result<Self, Reason> {
        let mut pieces = Self::default();
        for path in files {
            let file = fs::read(path).map_err(|error| format!("we cannot read {}: {error}", path.display()))?;
            for member in members::read(path, &file)? {
                pieces.add(path, &member, stable)?;
            }
        }
        Ok(pieces)
    }

    fn add(&mut self, path: &Path, member: &Member, stable: &Inside) -> Result<(), Reason> {
        for &Defined { name, .. } in &member.defined {
            if stable.about.shim.iter().any(|it| it == name) {
                self.shim.push(name.into());
            } else if stable.names.role(name).is_some() {
                return Err(format!("{} defines {name}, and the stable libraries use it too", path.display()));
            }
            self.owners.entry(number(name)).or_insert(self.all.len());
        }
        self.all.push(Piece::new(member, &stable.names));
        Ok(())
    }
}

impl Piece {
    fn new(member: &Member, names: &Names) -> Self {
        let mut piece = Self { starts: member.starts, brings: 0, wants: Vec::new(), hidden: None };
        for name in &member.wanted {
            match names.role(name) {
                Some(Role::Offered(starts)) => piece.brings |= starts,
                Some(Role::Kept) => piece.hidden = Some(name.to_string()),
                Some(Role::Wanted) | None => piece.wants.push(number(name)),
            }
        }
        piece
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
        look(&dir, own, changing, &inside(&dir, stable))
    }

    /// What there is to know about a stable library.
    fn inside(dir: &TempDir, stable: &[&str]) -> Inside {
        Stable::read(&[library(dir.path(), "stable-1", stable)]).unwrap().into()
    }

    fn look(dir: &TempDir, own: &str, changing: &[&str], stable: &Inside) -> Result<u64, Reason> {
        let changing = library(dir.path(), "changing-1", changing);
        read(&[object(dir.path(), "main", own)], &[changing], stable)
    }

    #[test]
    fn a_program_that_only_uses_what_is_offered_can_be_cut_in_two() {
        let main = "int middle(void); int main(void) { return middle(); }";
        let middle = "int low(void); int puts(const char *); int middle(void) { return low() + puts(\"\"); }";
        assert_eq!(ask(main, &[middle], &["int low(void) { return 1; }"]), Ok(0));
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
    fn a_library_is_looked_at_once_for_many_programs() {
        let dir = tempfile::tempdir().unwrap();
        let stable = inside(&dir, &[&format!("int low(void) {{ return 1; }} {STARTS}")]);
        let changing = [library(dir.path(), "changing-1", &["int low(void); int middle(void) { return low(); }"])];
        let user = object(dir.path(), "user", "int middle(void); int main(void) { return middle(); }");
        let other = object(dir.path(), "other", "int main(void) { return 0; }");
        let brings = |program: &PathBuf| read(slice::from_ref(program), &changing, &stable);
        assert_eq!(brings(&user), Ok(1));
        assert_eq!(brings(&other), Ok(0), "what the first one uses is not there for this one");
        assert!(stable.seen.get(&changing[0], || Err("it is read again".into())).is_ok());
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
        let stable = inside(&dir, &[&low]);
        assert_eq!(stable.about.shim, [ALLOC]);
        let ask_with = |own: &str| look(&dir, own, &["int other(void) { return 0; }"], &stable);
        let main = "int main(void) { return 0; }";
        let shim = format!("{main} int {}(void) {{ return 1; }}", &ALLOC[1..]);
        assert_eq!(ask_with(&shim), Ok(0));
        // rustc hides it if the program chooses its own, and our linker shows it to the shared part.
        assert_eq!(ask_with(&shim.replace(" int _", " __attribute__((visibility(\"hidden\"))) int _")), Ok(0));
        let reason = ask_with(main).unwrap_err();
        assert!(reason.contains(ALLOC), "{reason}");
    }
}
