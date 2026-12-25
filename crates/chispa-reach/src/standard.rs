//! What the standard library keeps for itself.
//!
//! Two tests that reach the same of it do not go together, so somebody has to have read what each piece is. Whatever is
//! not in this list counts as data of the program, which is always right and lets fewer tests be left out. So a new
//! version of Rust can make us slower and not wrong.

use crate::pieces::Piece;

/// Pieces of names, with the reason why no test can tell by them that another one has run.
const KNOWN: &[(&str, &[&str])] = &[
    (
        "It asks the system something once, and that is the same for everybody.",
        &[
            "10std_detect6detect5cache5CACHE",
            "have_lse_atomics",
            "HAVE_LSE_ATOMICS",
            "__aarch64_cpu_features",
            "15CURRENT_VERSION",
            "9try_statx17STATX_SAVED_STATE",
            "6random5linux9getrandom",
            "19HAS_COPY_FILE_RANGE",
            "16HAS_FCLONEFILEAT",
            "15PIDFD_SUPPORTED",
            // Where a function of the system is, if this version of it has that one.
            "5DLSYM",
            "15sendfile_splice",
            "3key6enable5DTORS",
            "22register_dtor_fallback5DTORS",
            // Which instructions this processor has, or the function that goes with them.
            "9libm_math4arch3x86",
            "6memchr4arch6x86_646memchr",
            "15spawn_unchecked03MIN",
            "closure$u7d$$u7d$3MIN",
            "9min_stack3MIN",
            "14stack_overflow",
            "19ON_BROKEN_PIPE_USED",
            "24ON_BROKEN_PIPE_FLAG_USED",
            "27UNIX_SIGPIPE_ATTR_SPECIFIED",
            "21GETRANDOM_UNAVAILABLE",
            // The file that gives numbers by chance, which stays open.
            "4rand4read4FILE",
            "23GRND_INSECURE_AVAILABLE",
            "5guard9PAGE_SIZE",
            "12OS_FUNCTIONS",
        ],
    ),
    (
        "Whoever changes it reaches one of `CHANGES`, and then all go together. So does whoever reads the arguments.",
        &["9panicking4HOOK", "5alloc4HOOK", "4args4unix3imp", "4args3imp4ARG"],
    ),
    (
        "It is what a variable of the environment said the first time. Whoever reads that goes together with whoever \
         changes one.",
        &["5panic14SHOULD_CAPTURE", "9Backtrace7enabled7ENABLED"],
    ),
    (
        "Only what it prints depends on it, or when.",
        &[
            "11FIRST_PANIC",
            "24default_alloc_error_hook18PREV_ALLOC_FAILURE",
            "9symbolize",
            "9backtrace4lock4LOCK",
            "5stdio6STDOUT",
            "5stdio6stderr8INSTANCE",
            "5stdio19OUTPUT_CAPTURE_USED",
            "8ENV_LOCK",
        ],
    ),
    (
        "It counts the panics of all the threads, and nobody gets an answer before those of its own are counted.",
        &["18GLOBAL_PANIC_COUNT"],
    ),
    (
        "It is another number each time, because the tests run at the same time.",
        &["8ThreadId3new7COUNTER", "18STATIC_INNER_SLICE"],
    ),
    (
        "It is for the start or for the end of the program.",
        &["11main_thread4MAIN", "16MAIN_THREAD_INFO", "7cleanup7CLEANUP", "17EXITING_THREAD_ID"],
    ),
    (
        "Only the macros of rustc get to it, and in a test program there is no rustc that they could talk to. Whoever \
         tries reaches `set_hook`, or panics.",
        &[
            "10proc_macro6bridge6server",
            "10proc_macro6bridge6client8COUNTERS",
            "14HandleCounters3get8COUNTERS",
            "24maybe_install_panic_hook28HIDE_PANICS_DURING_EXPANSION",
        ],
    ),
    ("Whoever reads the input counts as if it changed something.", &["5stdio5stdin8INSTANCE"]),
    ("Only the loader writes in it.", &["DW.ref.", "_rust_extern_with_linkage_", ".init_array"]),
    (
        "Several that LLVM has put together, for macOS only. From Rust 1.93 to 1.101 those who use it are what starts the \
         program, what catches a stack that is too long, what starts other programs, and what prints a panic. The bitcode \
         of 1.93 has the names that they had before, and those are here.",
        &["_MergedGlobals"],
    ),
];

/// Whether some data that can change is of those that we have read. rustc writes the name in the section too, or only
/// there.
pub(crate) fn is_known(piece: &Piece) -> bool {
    let names = [piece.name, piece.label, piece.section];
    KNOWN.iter().flat_map(|it| it.1).any(|known| names.iter().any(|it| it.contains(known)))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use object::read::archive::ArchiveFile;

    use super::*;
    use crate::COUNTER;
    use crate::pieces::{Kind, read};

    /// The libraries that come with Rust, for all the machines for which they are here.
    fn libraries() -> Vec<PathBuf> {
        let said = Command::new("rustc").args(["--print", "sysroot"]).output().unwrap();
        let files = |folder: &Path| fs::read_dir(folder).into_iter().flatten().map(|it| it.unwrap().path());
        let machines = files(&Path::new(String::from_utf8(said.stdout).unwrap().trim()).join("lib/rustlib"));
        let is_library = |it: &PathBuf| {
            let name = it.file_name().unwrap().to_string_lossy();
            name.ends_with(".rlib") && !name.starts_with(COUNTER)
        };
        machines.flat_map(|it| files(&it.join("lib")).collect::<Vec<_>>()).filter(is_library).collect()
    }

    /// How much data there is that a library can change, but for what each thread has for itself, and what of it we do
    /// not know.
    fn state(library: &[u8]) -> (usize, Vec<String>) {
        let (mut count, mut unknown) = (0, Vec::new());
        for member in ArchiveFile::parse(library).unwrap().members() {
            // What rustc says of the library is there too, and that is no object file.
            let Ok(object) = read(member.unwrap().data(library).unwrap()) else { continue };
            for it in object.pieces.iter().filter(|it| it.kind == Kind::State && it.size > 0) {
                count += 1;
                unknown.extend((!is_known(it)).then(|| format!("{} {}{}", it.section, it.name, it.label)));
            }
        }
        (count, unknown)
    }

    /// If this fails, nothing is wrong yet, but tests go together that would not have to.
    #[test]
    fn we_have_read_all_that_the_standard_library_can_change() {
        let (mut all, mut unknown) = (0, Vec::new());
        for path in libraries() {
            let name = path.file_name().unwrap().to_string_lossy();
            let (count, left) = state(&fs::read(&path).unwrap());
            all += count;
            unknown.extend(left.into_iter().map(|it| format!("{name} {it}")));
        }
        assert!(all > 10, "there is more than that");
        assert!(unknown.is_empty(), "{unknown:#?}");
    }
}
