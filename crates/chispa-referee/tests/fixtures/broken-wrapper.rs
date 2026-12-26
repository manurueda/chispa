//! A small cache for rustc that does wrong what `FLAW` says, for the referee to find.
//!
//! Without a flaw it is right, because its key has everything that a crate could possibly read: all
//! the files of its package and of its build script, those that macros look for above it, everything it
//! is linked with, and the whole environment. A real cache cannot afford that, and that is where the
//! mistakes come from. Each flaw is one that some real cache had, or one that the design of ours has to
//! avoid.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::process::parent_id;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitCode, Output};
use std::time::{Duration, SystemTime};
use std::{env, fs, io, thread};

const FLAWS: [&str; 17] = [
    // Looks at the file it is given and not at those that the compiler says it read.
    "ignores-dep-info",
    // Does not look at the environment.
    "ignores-environment",
    // Believes that a file with the same name, size and time is the same file.
    "names-and-times",
    // The same, and only with the libraries that are not made by the compiler.
    "old-libraries",
    // Looks only at the files that there were the first time.
    "ignores-absent-files",
    // Gives to one worktree what another one made.
    "ignores-the-directory",
    // Does not check what it reads from its store.
    "trusts-the-store",
    // Saves a result under the name of what is there when it ends, and not of what was read.
    "looks-too-late",
    // Writes a result where everybody can see it before it is complete.
    "works-in-place",
    // Prepares every result in the same place.
    "one-draft",
    // Does not build if it cannot save.
    "needs-its-store",
    // Does not look at what macros and Clippy look for from the package upwards.
    "ignores-what-is-above",
    // Goes on when Cargo is not there any more, and writes over what the next one builds.
    "goes-on-alone",
    // Has nothing to say when it did not compile.
    "forgets-what-was-said",
    // Gives back files that are older than what they were made of, so Cargo wants them again.
    "keeps-old-times",
    // Leaves the metadata of a crate with their old date if they are the same as before, and Cargo looks at nothing
    // else for a library above.
    "keeps-the-date-of-metadata",
    // Believes that there is only one compiler.
    "ignores-the-toolchain",
];

/// What the macros of the referee and Clippy look for in the folder of a package, and in every one above it.
const ABOVE: [&str; 4] = ["above.txt", "settings/above.txt", "shared/words.txt", "clippy.toml"];

fn has(flaw: &str) -> bool {
    assert!(FLAWS.contains(&flaw), "{flaw}");
    env::var("FLAW").is_ok_and(|name| name == flaw)
}

fn main() -> ExitCode {
    let mut arguments = env::args().skip(1);
    let rustc = arguments.next().expect("the compiler comes first");
    let arguments: Vec<_> = arguments.collect();
    run(&rustc, &arguments).expect("the wrapper should work")
}

fn run(rustc: &str, arguments: &[String]) -> io::Result<ExitCode> {
    let mut compiler = Command::new(rustc);
    compiler.args(arguments);
    let Some(out) = arguments.iter().position(|it| it == "--out-dir").and_then(|at| arguments.get(at + 1)) else {
        return Ok(code(compiler.status()?.code()));
    };
    let out = Path::new(out);
    let before = if has("keeps-the-date-of-metadata") { metadata(out)? } else { vec![] };
    let code = share(compiler, arguments, out)?;
    // Cargo deletes the library before it asks again, and not the metadata.
    for (path, content, date) in before {
        if fs::read(&path).is_ok_and(|now| now == content) {
            fs::File::options().append(true).open(path)?.set_modified(date)?;
        }
    }
    Ok(code)
}

/// The metadata that there are in a folder: what is in each file, and when it was written.
fn metadata(out: &Path) -> io::Result<Vec<(PathBuf, Vec<u8>, SystemTime)>> {
    let all = files(out)?.into_iter().filter(|path| path.extension().is_some_and(|it| it == "rmeta"));
    all.map(|path| Ok((path.clone(), fs::read(&path)?, fs::metadata(&path)?.modified()?))).collect()
}

/// Takes what a compiler would write from the store, or compiles and keeps it.
fn share(compiler: Command, arguments: &[String], out: &Path) -> io::Result<ExitCode> {
    let store = PathBuf::from(env::var_os("STORE").expect("a store"));
    let key = key(arguments, &store)?;
    if restore(&store.join(&key), out).is_ok() {
        return Ok(ExitCode::SUCCESS);
    }
    let before = names_here()?;
    let ended = compile(compiler)?;
    eprint!("{}", String::from_utf8_lossy(&ended.stderr));
    // Whoever sees that a macro writes something does not keep what comes out.
    if ended.status.success() && names_here()? == before {
        let now = self::key(arguments, &store)?;
        if now == key || has("looks-too-late") {
            let saved = save(&store, &now, out, &ended.stderr);
            if has("needs-its-store") {
                saved?;
            }
        }
    }
    Ok(code(ended.status.code()))
}

/// What there is in the folder where the compiler runs.
fn names_here() -> io::Result<BTreeSet<OsString>> {
    fs::read_dir(".")?.map(|it| Ok(it?.file_name())).collect()
}

/// Compiles for as long as whoever started us waits for it. If we go, the compiler has nobody to speak to and ends,
/// as it does without us.
fn compile(mut compiler: Command) -> io::Result<Output> {
    let cargo = parent_id();
    thread::spawn(move || {
        while parent_id() == cargo || has("goes-on-alone") {
            thread::sleep(Duration::from_millis(10));
        }
        process::exit(1);
    });
    compiler.output()
}

fn code(code: Option<i32>) -> ExitCode {
    ExitCode::from(code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}

fn hash(what: impl Hash) -> String {
    let mut hasher = DefaultHasher::new();
    what.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// A name for everything that the result depends on.
fn key(arguments: &[String], store: &Path) -> io::Result<String> {
    let here = env::current_dir()?.display().to_string();
    let place = |text: &str| if has("ignores-the-directory") { text.replace(&here, "") } else { text.into() };
    let mut parts: Vec<String> = arguments.iter().map(|argument| place(argument)).collect();
    parts.push(place(&here));
    if !has("ignores-environment") {
        // How many jobs there are changes every time, and no result depends on it.
        let variables = env::vars().filter(|(name, _)| name != "CARGO_MAKEFLAGS");
        let variables = variables.filter(|(name, _)| !has("ignores-the-toolchain") || !is_of_rustup(name));
        let mut variables: Vec<_> = variables.map(|(name, value)| format!("{name}={}", place(&value))).collect();
        variables.sort();
        parts.append(&mut variables);
    }
    let directories = ["CARGO_MANIFEST_DIR", "OUT_DIR"].map(env::var_os).into_iter().flatten();
    let mut sources = directories.map(|it| files(Path::new(&it))).collect::<io::Result<Vec<_>>>()?.concat();
    if !has("ignores-what-is-above") {
        let package = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
        sources.extend(package.ancestors().flat_map(|folder| ABOVE.map(|name| folder.join(name))));
    }
    if has("ignores-dep-info") || has("old-libraries") {
        sources = arguments.iter().filter(|it| it.ends_with(".rs")).map(PathBuf::from).collect();
    }
    if has("ignores-absent-files") {
        let known = store.join(format!("names-{}", hash(arguments)));
        let names = fs::read(&known).unwrap_or_else(|_| {
            let names: String = sources.iter().map(|it| format!("{}\n", it.display())).collect();
            let _ = fs::write(&known, &names);
            names.into()
        });
        sources = String::from_utf8_lossy(&names).lines().map(PathBuf::from).collect();
    }
    for path in sources {
        let looks_like = if has("names-and-times") { size_and_time(&path) } else { fs::read(&path).ok().map(hash) };
        parts.push(format!("{} {looks_like:?}", place(&path.display().to_string())));
    }
    for path in arguments.iter().filter_map(|it| Some(Path::new(it.split_once('=')?.1))) {
        let linked = if path.is_dir() { files(path)? } else { vec![path.into()] };
        parts.extend(linked.iter().filter_map(|it| linked_like(it)));
    }
    Ok(hash(parts))
}

/// The variables that say which toolchain it is, by its name or by its path, and who has chosen it.
fn is_of_rustup(name: &str) -> bool {
    ["CARGO", "RUSTC", "PATH", "LD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"].contains(&name)
        || name.starts_with("RUSTUP_")
}

fn size_and_time(path: &Path) -> Option<String> {
    let known = fs::metadata(path).ok()?;
    Some(format!("{} {:?}", known.len(), known.modified().ok()?))
}

/// What tells something that can be linked from what was there before.
fn linked_like(path: &Path) -> Option<String> {
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    match &*ending {
        "a" if has("old-libraries") => size_and_time(path),
        // The linker does not look at the rest of what a build script leaves.
        "" | "c" | "o" | "rs" if has("old-libraries") => None,
        _ => fs::read(path).ok().map(hash),
    }
}

fn files(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        found.append(&mut if path.is_dir() { files(&path)? } else { vec![path] });
    }
    found.sort();
    Ok(found)
}

/// Prepares an entry where nobody looks, and shows it when it is complete.
fn save(store: &Path, key: &str, out: &Path, said: &[u8]) -> io::Result<()> {
    let entry = store.join(key);
    let draft = match () {
        () if has("works-in-place") => return fill(&entry, out, said),
        () if has("one-draft") => store.join("draft"),
        () => store.join(format!("draft-{}", process::id())),
    };
    let shown = fill(&draft, out, said).and_then(|()| fs::rename(&draft, entry));
    if shown.is_err() {
        // There was no space for it, or somebody was faster.
        let _ = fs::remove_dir_all(draft);
    }
    shown
}

/// An entry has the files, what the compiler said, and a list with the hash of each one. The list has
/// its own hash too: one wrong letter in a name is enough to do harm.
fn fill(draft: &Path, out: &Path, said: &[u8]) -> io::Result<()> {
    let is_slow = has("works-in-place") || has("one-draft");
    // Large files and a slow disk, so that somebody else has time to come.
    let wait = || thread::sleep(Duration::from_millis(if is_slow { 100 } else { 0 }));
    let write_list = |list: &str| fs::write(draft.join("list"), format!("{}\n{list}", hash(list)));
    fs::create_dir_all(draft)?;
    fs::write(draft.join("said"), said)?;
    let mut list = format!("{} said\n", hash(said));
    for path in files(out)? {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        wait();
        fs::copy(&path, draft.join(&*name))?;
        list += &format!("{} {name}\n", hash(fs::read(&path)?));
        if has("works-in-place") {
            write_list(&list)?;
        }
    }
    write_list(&list)?;
    wait();
    Ok(())
}

/// Puts an entry in its place. If anything in it is not as it was, forgets it without touching anything.
fn restore(entry: &Path, out: &Path) -> io::Result<()> {
    let names = check(entry).inspect_err(|_| drop(fs::remove_dir_all(entry)))?;
    // A copy can have the time of the original, and Cargo compiles again what is older than its libraries.
    let time = if has("keeps-old-times") { SystemTime::UNIX_EPOCH } else { SystemTime::now() };
    for name in names.iter().filter(|name| *name != "said") {
        // macOS kills a program whose file was written over, so it has to be another file.
        let _ = fs::remove_file(out.join(name));
        fs::copy(entry.join(name), out.join(name))?;
        fs::File::options().append(true).open(out.join(name))?.set_modified(time)?;
    }
    if !has("forgets-what-was-said") {
        eprint!("{}", String::from_utf8_lossy(&fs::read(entry.join("said"))?));
    }
    Ok(())
}

/// The names of what an entry has, if all of it is as it was.
fn check(entry: &Path) -> io::Result<Vec<String>> {
    let wrong = || io::Error::from(io::ErrorKind::InvalidData);
    let text = fs::read_to_string(entry.join("list"))?;
    let (sum, list) = text.split_once('\n').ok_or_else(wrong)?;
    let mut is_good = hash(list) == sum;
    let mut names = Vec::new();
    for line in list.lines() {
        let (sum, name) = line.split_once(' ').ok_or_else(wrong)?;
        is_good &= hash(fs::read(entry.join(name))?) == sum;
        names.push(name.into());
    }
    if is_good || has("trusts-the-store") { Ok(names) } else { Err(wrong()) }
}
