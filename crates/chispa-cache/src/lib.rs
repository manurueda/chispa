//! Reuses what rustc already compiled, in any worktree of the same person.
//!
//! Cargo runs [`stand_in`] in the place of the compiler. If somebody has compiled the same thing, the outputs appear
//! where Cargo wants them, as copies that take no room, and the compiler does not even start. If nobody has, it
//! compiles and keeps the result. There is no daemon.
//!
//! # How it finds a result
//!
//! 1. The compiler, its options and the variables that rustc reads give a name, in which the directories that each
//!    worktree has somewhere else are only `<workspace>`, `<repository>`, `<target>` and `<profile>`. Under that name
//!    there is a list of what such a compile looks at: files, folders, variables, and the places where a file could
//!    have been and was not.
//! 2. How all of that is here, with the contents of the libraries, gives a second name. The result is under it.
//!
//! A file that is as it was costs one `stat`. What we do not understand is never left out of a name: then the
//! compiler runs as if we were not here, and the journal says why.
//!
//! If several builds want the same thing, one compiles it and the others wait. Then it waits for its turn among all
//! the builds of the machine (`chispa-permits`), in that order, because whoever has a turn must not wait for others.
//! What is more urgent does not wait for what is less so.
//!
//! # What is shared
//!
//! - **Incremental crates**, with the `-C incremental` of Cargo as it comes, because it makes the next edit fast. We
//!   compiled a crate from scratch, after an edit and after undoing it. The metadata, which is all that the libraries
//!   above get, was the same byte by byte. The objects get other names every time, so what is linked with them is not.
//! - **Edits**, in a store of their own, so that a day of work does not push out what every new worktree needs.
//! - **Programs and tests**, but only the first time in each worktree. After that they are large, change with every
//!   edit and are seldom wanted twice. Who compiles one gets exactly what Cargo asked for. On a Mac a copy for another
//!   worktree has to name the objects of that one, for debuggers and backtraces (`mach`).
//! - **Static and dynamic libraries** for programs in other languages, in the same way. rustc writes the static ones
//!   without the linker, with the code of all the libraries that they use, so all of those count. On a Mac a dynamic
//!   one says where it is, and a copy for another worktree says that it is in that one.
//! - **Macros and build scripts**, as programs that nobody debugs.
//! - **What the build scripts of downloaded packages do**, on Macs with Apple processors: the files that they leave and
//!   all that they say ([below](#what-a-build-script-does)). Those of the person run in every worktree, and what they
//!   leave there counts as an input.
//! - **Crates with their own directory inside**, only with the worktree where they were compiled. rustc says who asks
//!   for such a variable, and we look for the directories in all that comes out. To include a file leaves nothing of
//!   them. But a macro of another crate can have asked for the same one, so then we look for its name in the libraries.
//! - **Packages that are not in the folder of their workspace**, and what uses them, with whoever has them in the same
//!   place. Cargo gives rustc their whole path, and everybody has to see the one that stock Cargo shows.
//! - **Crates in which a macro finds something near the worktree**, as those do that search for a `.env` upwards, with
//!   the worktrees in the same folder (`around` in `inputs`). If it finds nothing, with all those from which it would
//!   not find anything either.
//! - **Crates in which a macro looks at something outside that has the name of the worktree**, or of a folder that it
//!   is in, with the worktrees that have a folder with that name in the same position (`called`).
//! - **Crates in which a macro may have gone from where Cargo builds to the worktree, or the other way**, with whoever
//!   builds in the same place of the worktree (`ways_up` in `inputs`).
//! - **What Clippy says** of the crates of the workspace, with everything that its opinion depends on (`clippy`). That
//!   is only so where we can see what macros do, because there we also see whether it starts Cargo to ask about the
//!   packages.
//!
//! # The first edit in a new worktree
//!
//! What a worktree gets from the store is what came out of a compile, and rustc would start from nothing the next time.
//! So for the crates that take long we also keep what it remembers for its next edit, at most once an hour and when
//! nobody waits for it any more, and whoever compiles one for the first time somewhere starts from there (`resume` in
//! `unit`). It is the same work for rustc as an edit in the old worktree.
//!
//! For rustc every object depends on where its outputs go. So if the target directory has another name here, we change
//! the number that says so in what it remembers (`filenames`). That needs Rust 1.93.
//!
//! On Linux, before Rust 1.102, that first edit still makes all the objects of a program with debug information again,
//! and only those of libraries are used. Each object of a program carries a list of helpers for the debugger, and to
//! put it together rustc [asks where every library is][gdb], which in another worktree is somewhere else. Later it
//! [only asks whether there is one][presence]. We leave the older ones as they are: what they already know of the types
//! and of the borrows is still used, and it would take one more number of theirs for each library.
//!
//! [gdb]: https://github.com/rust-lang/rust/blob/1.100.1/compiler/rustc_codegen_ssa/src/base.rs#L641
//! [presence]: https://github.com/rust-lang/rust/pull/166074
//!
//! # What a build script does
//!
//! Cargo asks nobody before it runs one. So when the build script of a downloaded package is ready, a very small
//! program takes its place, and the script stays next to it (`script`). That program starts us. If somebody has run the
//! same script, we leave the same files and say the same. If nobody has, we run it and keep what it does. trucker had
//! the idea first. The small program has to work without us too: if Cargo does not work with this cache any more, or if
//! Chispa is gone, it runs the script and nothing else.
//!
//! There are two names here too. In the first one are the script, the compiler, the version of the system and all that
//! Cargo tells the script. In the second one is how all that it looked at is here. We see that with a library of ours
//! in the script, as with macros. But a script also starts programs, and those of the system do not let anybody in.
//! **So we answer for a few of them by what we know, and not by what we see**, which is an exception to our own rule:
//!
//! - `cc`, `ar` and `xcrun` of Apple, if every word that they get is in our lists. The compiler writes down which
//!   headers it reads. All the names in the folders where it looks count, and so do all the variables that we do not
//!   know.
//! - rustc, if it does not link anything. If what the script starts is rustup, it can have it choose another toolchain
//!   without our seeing it, so there we do not answer.
//! - Git, where there is no repository, because there it only says so.
//! - `pkg-config` does let us in.
//!
//! A script runs in every worktree if it starts any other program (`make`, `cmake`, `sh`), writes outside of its
//! directory, uses the network, asks for the time, looks at all the variables or can call a function that we do not
//! know. The same goes for one that leaves the path of its directory in a file, because there we cannot put another
//! one, except in the descriptions for `pkg-config`. A C compiler does that for the debugger, if a header that it
//! includes was made by a build script. If the profile takes its symbols away (`strip`), a script that starts any
//! program runs in every worktree, because then we cannot tell who looks at the variables. And so does one that takes
//! less time than we do. The journal says why.
//!
//! What a script finds in its worktree is only of that one, so then it runs in every worktree too. That also goes for
//! what is in the repository next to the workspace. If it looks at something near the worktree, only the worktrees that
//! are in the same folder use the same result, because from another one the way up leads somewhere else.
//!
//! If somebody kills Cargo, we end, and with us the script and all that it has started: the next build writes in the
//! same directory. For as long as any of them is there, nobody uses or keeps anything in it.
//!
//! If a script fails, that can be because of our library, so the next time it runs without it. If it crashed before it
//! told Cargo anything, that is at once.
//!
//! # Worktrees under review
//!
//! What a worktree with the code of somebody else compiles is not for the others, because that code can have changed
//! what lies next to it. So it has a cache of its own, in `review`, and also takes what is in the one of everybody
//! (`review`). Here `place` is always the one of everybody, and a `Cache` can be the other.
//!
//! # What an edit does not change for others
//!
//! For every library of the person we also write down what it shows to those that use it (`chispa-edge`). To read that
//! takes a while, so after an edit without quick answers the next one of those does it. With [`RELINK_VARIABLE`], one
//! that shows the same as before an edit goes on having the metadata that they have already seen, with its new code
//! (`relink`). They find what they were, and only the programs are linked again. The compiler does not even start for
//! them (`link` in `unit`), and what nobody edits is linked once for all of them (`chispa-link`). None of that is what
//! rustc makes, so it is for whoever has the answer confirmed later, and for nobody else.
//!
//! Cargo starts us once for each of those programs. Whoever knows how it does that can have them linked in one process
//! ([`Links`]), where what they share is read once.
//!
//! Many edits do not even change the crate: a comment, or a unit test for whoever compiles it without them. If all its
//! code is where it was, they get what rustc made of the first version (`same` in `unit`), with the date that it had
//! (`stay` in `unit`). Then there is nothing to compile, to link or to run again.
//!
//! All of it holds for the first edit in a new worktree. What a crate has shown is in the store by its name, so
//! everybody sees the same, and what was compiled above it is there. With each program goes what it was linked from.
//!
//! # What a test program said
//!
//! That is not a compile, but it is found in the same way ([`Runs`]): the first name has the program and how it starts,
//! and the second one how everything that it looked at is. It is only for quick answers, which somebody confirms later
//! by running all the tests.
//!
//! After an edit a program is another one. Then the tests that can reach nothing that has changed (`chispa-reach`) do
//! not run, if the program would find everything else as it was.
//!
//! # How we know that it is right
//!
//! We cannot know what we do not see. So whoever confirms an answer compiles one in a hundred results again before
//! using it, as if there were no cache, and compares (`check` in `unit`). If the cache is wrong, nothing of that
//! package is shared any more, and there is a report about it ([`wrong()`]). What the scripts of downloaded packages do
//! is not run again, and neither is what a test program said, because whoever confirms runs all the tests.
//!
//! # What is not
//!
//! - Anything with a Rust newer than [`NEWEST_RUST`], because our lists were written by looking at another one.
//! - Anything of a compiler that is not where a toolchain has it (`toolchain`), because something is in front of it
//!   that is neither rustup nor a script of Homebrew (`chispa-toolchain`).
//! - Any option that is not in the lists of `arguments`, and sources that come from standard input.
//! - Anything for a target that can be a file of the person: by its path, or by its name while there is a
//!   `RUST_TARGET_PATH`, because rustc does not say that it has read one (`toolchain`).
//! - Anything that is made while there is a variable that is not text, because no name can say what it is.
//! - What has its debug information in other files, because rustc does not say that it makes them: with
//!   `split-debuginfo = "packed"`, with `"unpacked"` except on a Mac, and there also if only rustc is asked for it
//!   (`RUSTFLAGS="-C debuginfo=2"`). A check has none, so it is shared.
//! - What goes to a folder that somebody has put on another disk with a link inside the target directory. If the whole
//!   directory is behind a link, that is fine (`roots`).
//! - What rustdoc compiles to test documentation. It does that by itself, so it does not wait for a turn either.
//! - What another linker makes than Apple's `/usr/bin/cc`, than the GCC of a distribution of Linux for the machine
//!   itself, or, on a Mac, than the one that comes with the compiler for `wasm32-unknown-unknown` (`linker`): programs,
//!   dynamic libraries, macros and build scripts.
//! - Anything with Rust older than 1.78 (`toolchain`). And of Cargo older than 1.100, which keeps the libraries of a
//!   profile together, what is linked where we cannot see which of them the compiler opens (`libraries`): everywhere
//!   but on Macs with Apple processors.
//! - Crates that can get at a macro, where we cannot see what macros do: everywhere but on Macs with Apple processors.
//!   Of what Cargo downloads that is only so if the package has a build script, because then Cargo also says where it
//!   builds (`OUT_DIR`), and from there a macro gets to the worktree. The rest is trusted there, as other caches trust
//!   everything.
//! - What the build scripts of the person do, and those of packages that are inside the workspace (`cargo vendor`).
//! - What a macro makes after running a program, changing a file, using the network, asking for the time or about the
//!   machine, looking at all the variables or at the arguments of the compiler, or calling something that we do not
//!   know. And what a compiler makes that runs a program for anything but linking.
//! - Crates in which the assembler may read more files (`.incbin`), because rustc does not say which. Those of a
//!   download are always the same, unless its build script leaves them. If a program with `lto` uses such a crate, the
//!   assembler reads them for the program, so then that one is not shared either (`bitcode`).
//! - Crates that name a library as its file is called, with `+verbatim` or with a colon before the name, if they have a
//!   folder with libraries: it can be called in any way there.
//! - What changed while it was being compiled, what did not compile, and what Cargo did not wait for. The files in a
//!   folder keep their times when somebody moves it, so for that we look at the folders that lead to them (`moved` in
//!   `inputs`).
//!
//! # Where a wrong result could still come from
//!
//! - **Macros** that go by chance or by the date of a file, that call the kernel with code that they make while they
//!   run, or that take the arguments or the variables of the compiler from whoever loads them (`chispa-witness`). Also
//!   one that makes something out of its directory in which the directory cannot be seen any more, such as its length,
//!   or out of its name alone, unless that is the name of something outside. Those by example can do it with `OUT_DIR`,
//!   or with a variable whose name they write in pieces while the crate includes a file with it. And where we cannot
//!   watch them, those of a download that find the worktree without `OUT_DIR`, or look at something that changes by
//!   itself. We know the dates that `rust-embed` writes, and they count (`watched`). Those of `include_dir` with its
//!   feature `metadata` do not.
//! - **Build scripts** that go by chance, by the size or the date of a file, by how many things they can do at once, or
//!   by something of their directories in which one cannot see them any more. Also one that takes the name of the
//!   worktree from there, to look for something outside that is called like it, and those that hide how they call the
//!   kernel, because we only look for it in the code that is in the file of the program.
//! - **The programs that build scripts start**, if something that we say of them is not so: that a word means to `cc`
//!   what our lists say, that it writes down all that it includes, that no variable of those that we take for harmless
//!   means anything to it, and that the crate `cc` only looks for programs in `PATH`. We look into the sources with
//!   which a script tries out rustc, but not into what it says there through standard input.
//! - **The lists**: which options are harmless, which variables rustc reads and what Clippy looks at. They were written
//!   by hand for the versions from [`OLDEST_RUST`] to [`NEWEST_RUST`]. With a newer one they do not count, and nothing
//!   tells us if one in between needs more.
//! - **Clippy**, if a source is a link to another one in one worktree and a copy of it in the next: its lint
//!   `duplicate_mod` tells them apart, and we only look at what they say.
//! - **What is installed**: with many libraries in `/usr/local/lib`, a build looks at them only once (`installed`). On
//!   Linux that goes for each folder of the system, and for what GCC and `ld` say of where they look. If a build script
//!   writes in one of them meanwhile, in the same file, nobody sees it, and neither if it does so in a file elsewhere
//!   that one of them names, or in one with more options for GCC.
//! - **The compiler**: we look at everything in its own directory, and at the libraries that it loads from elsewhere,
//!   such as the LLVM of Homebrew (`chispa-toolchain`). If somebody has the system take another one in the place of one
//!   of them, with `DYLD_LIBRARY_PATH` or `LD_LIBRARY_PATH`, or on a Linux with musl with a file in a folder where it
//!   looks first, that one can change without our seeing it. And if what is in the `bin` of a toolchain is a script of
//!   theirs, we look at what it says, and not at what it starts.
//! - **The assembler**, if it reads a file because of what a macro wrote, or of a generic function of another crate. We
//!   only look for `.incbin` and `.include` in the sources of the crate itself and, with `lto`, in the bitcode of what
//!   the program uses.
//! - **A program with a library that is called in any way**, by the `#[link]` of a crate that it uses: with
//!   `-bundle,+verbatim`, on Linux with a colon before the name, and with a nightly by `kind = "link-arg"`. The crate
//!   is not shared, but the linker only reads the library for the program, and there we do not look for it.
//! - **A mistake of rustc's incremental compilation**, which without us stays in one target directory. Here others get
//!   it, and `cargo clean` does not help: [`clear`] does. A build with `CARGO_INCREMENTAL=0` never gets one of those.
//! - **What rustc remembers of another worktree**. We tell it that the options are the same, and one of them is not:
//!   the directory that it writes as a dot. In the sources of 1.88, 1.96, 1.100 and 1.101 that one leaves no other
//!   trace, and if another version crashes because of it, it starts again from nothing.
//! - **The clock**, if somebody sets it back in the middle of a compile in which a source changes. Or that of another
//!   computer, if it is behind and has the disk of the sources, and not the one of the target directory.
//!
//! # What is in its directory
//!
//! Only its owner can open any of this, also if they can all open the directory itself. If others can write in it,
//! nothing there is used.
//!
//! ```text
//! store, edits       results (`chispa-store`), and with the edits what rustc remembers
//! journal            a line for every compile and every build script, and `journal.old` with those of before
//! tests              the same for every test program (`runs`)
//! grown              how much was stored since the last time that somebody made room
//! secret             what hides the values of variables in the names
//! witness-….dylib    what goes into the compiler to see what macros do, and into test programs (`chispa-witness`)
//! watcher-….dylib    what goes into build scripts
//! linkers            our own program under the name of the linker
//! parts              what the programs of quick answers share (`chispa-link`)
//! wrong              what we were wrong about (`wrong`)
//! permits, peaks     who is compiling now, and the memory that it takes (`chispa-permits`)
//! review             a directory like this one for each worktree under review, without the secret, permits and peaks
//! cleared-…          a store that somebody is deleting
//! cleared-asked-…    what rustc leaves when we ask it for the name of its options, only for that moment, and in
//!                    `cleared-processor-…` when we ask it what this processor can do
//! cleared-check-…    what we compare to know whether we are right, only meanwhile (`check` in `unit`)
//! ```
//!
//! What is only there for a moment stays if somebody is killed. An hour or a day later `leftovers` takes it away, and
//! also the libraries and the links that no version of us uses any more.
//!
//! Next to the verdicts, which are somewhere else, there is the date when somebody did that, `cleaned`, and what we
//! know of the directories where Cargo builds ([`targets`]).
//!
//! Next to what Cargo builds there are a few files more, which start as those of their crate. The first two, and
//! the second names of libraries, are in a folder `chispa` if the crate has one of its own (`beside`):
//!
//! ```text
//! ….chispa       how everything that it looks at was the last time (`notes`)
//! ….summaries    what `chispa-edge` read in its sources
//! ….kept/        a second name for each output, because Cargo deletes them before it asks for them again
//! ….objects.a    the objects of a program that came from the store
//! ….linked       what a program was compiled from, if we can link it again
//! ….link/        what it is linked from (`chispa-link`)
//! ….looked       how everything that a test program looks at was the last time (`runs`)
//! ….parts        the same for whoever only has to run some of its tests
//! ….groups       which tests of a program run together, and the names of all that they can reach
//! ….watched      what its macros do and which libraries the compiler opens, only while it is compiled, or what a
//!                test program does, only while it runs
//! ….lender       a library with what others have seen of it, only while it is compiled
//! ```
//!
//! We never write in what is there already, because it can lead to somewhere else (`beside`). Cargo does, so what it
//! has in common with another target directory gets copies first (`apart`). And we make no folder above those of ours:
//! if it is gone when a compiler has ended, somebody has deleted it.
//!
//! And next to the build script of a downloaded package:
//!
//! ```text
//! real-build-script       the script itself. What has its name is only the small program that takes its place.
//! ….script-…              a copy of the script, only until it has that name
//! ….stand-in-…            the small program, only until it is in its place
//! chispa-script.watched   what the script does, next to its directory and only while it runs
//! chispa-script.included  what its C compilers include, in the same way
//! ```
//!
//! # For whoever changes it
//!
//! - Raise `SCHEMA` in `key` if a name covers something new, or if what is stored means something else.
//! - Look at the lists again for every new Rust. `scripts/new_rust.py` shows what has changed for each one, and
//!   `docs/new-rust.md` says what to do with that. Until somebody does it, nothing is shared with that version. Whoever
//!   writes one list more adds it to that script.
//! - Those about build scripts are in `script`: what a program can call (`imports`), what Cargo tells it (`variables`)
//!   and the words of other programs (`programs`). They also change with Apple's tools and with the crate `cc`, and
//!   `scripts/new_rust.py` does not look at those. If something is missing there, scripts run more often than they have
//!   to, and the journal says because of what.
//! - The small programs of earlier versions stay in target directories. So `--build-script` and what comes after it
//!   have to go on meaning the same.
//! - Our mistakes are panics that we catch, so a program with this inside cannot be compiled with `panic = "abort"`.
//! - A new kind of output has to be compared too (`versions`).
//! - The tests say what a Mac with an Apple processor compiles, and accept more elsewhere. What macros look at and what
//!   scripts do is only tested there. To run the others on one as if it were another machine, start the compiled test
//!   with `DYLD_INSERT_LIBRARIES=/usr/lib/libSystem.B.dylib` and `--skip macros:: --skip scripts::`.
//! - Those that run Cargo run twice, with the version of this project and with one that keeps the libraries together
//!   (`tests/older.rs`). That one has to be installed, and they say how.

#![deny(unsafe_code)]

mod alone;
mod apart;
mod archive;
mod arguments;
mod audience;
mod behind;
mod beside;
mod bitcode;
mod cache;
mod called;
mod clippy;
mod closed;
mod compiler;
mod dep_info;
mod digests;
mod elf;
mod family;
mod filenames;
mod inputs;
mod installed;
mod journal;
mod key;
mod leftovers;
mod libraries;
mod linker;
mod linking;
mod links;
mod lookup;
mod mach;
mod macros;
mod message;
mod nameless;
mod notes;
mod place;
mod program;
mod question;
mod queue;
mod quotes;
mod record;
mod relink;
pub mod review;
mod rlib;
mod room;
mod roots;
mod runs;
mod rustdoc;
mod script;
mod search;
mod secret;
mod serve;
mod session;
mod shared;
mod sources;
mod stamp;
mod started;
mod summaries;
mod sys;
mod target;
pub mod targets;
mod ties;
mod toolchain;
mod unit;
mod versions;
mod watched;
mod watcher;
mod worker;
mod wrong;

use std::ffi::{OsStr, OsString};
use std::panic;
use std::path::PathBuf;
use std::process::ExitCode;

use arguments::Reason;
pub use chispa_store::{Size, size_of};
use inputs::Environment;
pub use journal::{Cause, Entry, Journal, Outcome, Summary, Waited, summary};
pub use leftovers::{TIDY, is_time, is_time_to_tidy, sweep, sweep_unfinished};
pub use links::{Linked, Links};
pub use place::{
    CACHE_DIR_VARIABLE, CACHE_LIMIT_VARIABLE, OFF, check, directory, gigabytes, limit, place, state, whole_gigabytes,
};
use queue::Build;
pub use queue::{PRIORITY_VARIABLE, peaks, permits, room};
pub use relink::{RELINK_VARIABLE, undo_relinks};
pub use room::{clear, make_room, remove, size};
pub use runs::{Look, Parts, Run, Runs, Said};
pub use target::{create_own_target, create_target};
pub use toolchain::{NEWEST as NEWEST_RUST, OLDEST as OLDEST_RUST, is_no_toolchain};
pub use unit::is_one_to_check;
pub use wrong::{Wrong, forget_wrong, wrong};

/// Does what is asked of the program whose place we take: rustc, the linker that rustc starts, or the build script of a
/// package. These are all the words of the command line, and the first one is how we were called.
///
/// Whatever goes wrong with us, the real one runs, and what it says is what counts. It may take the place of this
/// process, and then this does not return.
///
/// From time to time this starts its own program again to do something behind, with words that are for this function
/// too ([`is_for_us`]), or with [`TIDY`], which is for the program.
pub fn stand_in(words: &[OsString]) -> ExitCode {
    let environment = environment(std::env::vars_os());
    let place = trusted_place(&environment);
    match words {
        [us, args @ ..] if linking::is_linker(us) => linking::link(args, place.as_deref(), &environment),
        [_, word, script @ ..] if word == script::WORD => script::run(script, &environment, place.as_deref()),
        [_, command @ ..] => rustc(command, &environment, place),
        [] => ExitCode::FAILURE,
    }
}

/// The variables that a compile can see, of those that are text.
fn environment(variables: impl IntoIterator<Item = (OsString, OsString)>) -> Environment {
    let text = |(name, value): (OsString, OsString)| name.into_string().ok().zip(value.into_string().ok());
    variables.into_iter().filter_map(text).collect()
}

/// It is an error if one of the variables is not text. We take it for one that is not there, and a macro, a build
/// script or the linker gets it as it is. So nothing that is made with it is for others.
fn are_text(variables: impl IntoIterator<Item = (impl AsRef<OsStr>, impl AsRef<OsStr>)>) -> Result<(), Reason> {
    let is_text = |it: &OsStr| it.to_str().is_some();
    let mut variables = variables.into_iter();
    let odd = variables.find(|(name, value)| !is_text(name.as_ref()) || !is_text(value.as_ref()));
    odd.map_or(Ok(()), |(name, _)| Err(format!("the variable {} is not text", name.as_ref().display())))
}

/// Where the cache is. Where others can write, there is nothing that we can believe.
fn trusted_place(environment: &Environment) -> Option<PathBuf> {
    place(environment).filter(|it| check(it).is_ok())
}

/// Does what a command line of rustc asks for, from the cache if it can. The first word is the compiler.
fn rustc(command: &[OsString], environment: &Environment, place: Option<PathBuf>) -> ExitCode {
    let build = place.as_ref().map(|it| Build::new(it, environment));
    if let Some((place, build)) = place.as_ref().zip(build.as_ref()) {
        hide_mistakes();
        let words: Option<Vec<String>> = command.iter().map(|it| it.to_str().map(str::to_owned)).collect();
        let words = words.unwrap_or_default();
        if let Some((what, rest)) = words.split_first().filter(|it| behind::is_ours(it.0.as_ref())) {
            // While whoever makes room waits for the processor, the others fill the disk.
            if what != behind::MAKE_ROOM {
                sys::give_way();
            }
            let done = serve::protected(|| match (what.as_str(), rest) {
                (behind::KEEP_SESSION, compile) => serve::keep_session(compile, environment, place),
                (behind::PREPARE_PART, [program]) => linking::prepare(program.as_ref(), place, environment),
                _ => room::make(place, limit(environment)).map_err(|error| format!("{what}: {error}")),
            });
            return if done.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
        }
        if let Ok(code) = serve::protected(|| serve::serve(&words, environment, place, build)) {
            return code;
        }
    }
    alone::run(command, build.as_ref())
}

/// Says nothing when we make a mistake. It would go to the person, in the middle of what Cargo says.
fn hide_mistakes() {
    panic::set_hook(Box::new(|_| {}));
}

/// Whether a command line is one for [`stand_in`], and not a command of a person.
///
/// Cargo gives the compiler as a path, or by its name if that is how somebody chose it.
pub fn is_for_us(words: &[OsString]) -> bool {
    let is_compiler = |it: &str| it.contains('/') || it.contains("rustc");
    let is_ours = |it: &OsString| behind::is_ours(it) || it == script::WORD;
    words.first().is_some_and(|us| linking::is_linker(us))
        || words.get(1).is_some_and(|it| is_compiler(&it.to_string_lossy()) || is_ours(it))
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    #[test]
    fn a_variable_that_is_not_text_is_not_taken_for_one_that_is_not_there() {
        let [name, text] = ["FLAVOUR", "jalapeño"].map(OsStr::new);
        let odd = OsStr::from_bytes(b"jalape\xf1o");
        assert_eq!(are_text([(name, text), (text, name)]), Ok(()));
        assert_eq!(are_text([(text, name), (name, odd)]), Err("the variable FLAVOUR is not text".into()));
        assert!(are_text([(odd, text)]).is_err());
    }

    #[test]
    fn a_compiler_is_never_taken_for_a_command() {
        let is_for_us = |line: &str| {
            let words = ["/usr/local/bin/chispa"].into_iter().chain(line.split_whitespace());
            is_for_us(&words.map(OsString::from).collect::<Vec<_>>())
        };
        for line in [
            "/home/a/.rustup/toolchains/1.100.1/bin/rustc -vV",
            "rustc - --crate-name ___ --print=file-names",
            "./rustc a.rs",
            "rustc-nightly a.rs",
            "/usr/bin/clippy-driver rustc a.rs",
            "--build-script /w/target/debug/build/a/0/out/real-build-script build-script-build",
            "--make-room",
            "--keep-session 1766620800000000000 /home/a/.rustup/toolchains/1.100.1/bin/rustc a.rs",
            "--prepare-part /w/target/debug/app",
        ] {
            assert!(is_for_us(line), "{line}");
        }
        for line in ["", "cache", "cache clear", "ask --engine cargo", "reserve -- /usr/bin/make", "--help", "-V", TIDY]
        {
            assert!(!is_for_us(line), "{line}");
        }
        assert!(super::is_for_us(&["/caches/linkers/1f/cc".into(), "a.o".into()]));
        assert!(!super::is_for_us(&[]));
    }
}
