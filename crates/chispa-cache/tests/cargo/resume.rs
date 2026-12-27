//! What the compiler remembers of a crate, in a worktree where nobody has compiled it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use chispa_cache::{Entry, Journal};

use crate::desk::{ABOVE_C, Built, Desk, Worktree, answering, files, is_before, shares_everything, wait_for};

/// Builds with a cache that keeps what the compiler remembers of every crate, also of these, which are small.
fn cargo(worktree: &Worktree) -> Command {
    let mut cargo = worktree.cargo("build -p tool");
    cargo.env("CHISPA_SESSION_COST", "0");
    cargo
}

#[track_caller]
fn build(worktree: &Worktree) -> Built {
    let built = worktree.run(cargo(worktree));
    assert!(built.success, "{}", built.said);
    built
}

/// The last time that a crate went through the cache.
pub fn last(desk: &Desk, what: &str) -> Entry {
    Journal::new(&desk.path("cache")).entries().into_iter().rfind(|it| it.what == what).unwrap()
}

/// Waits until what the compiler remembers of so many libraries, and of so many programs and macros, is in the store.
pub fn wait_for_sessions(desk: &Desk, libraries: usize, linked: usize) {
    let records = desk.path("cache/edits/records");
    let is_session = |file: &PathBuf| fs::read_to_string(file).is_ok_and(|it| it.contains("dep-graph.bin"));
    let count = || files(records.clone()).iter().filter(|it| is_session(it)).count();
    wait_for(|| records.exists() && count() == libraries + linked);
}

/// Makes sure that every crate has started from what is remembered in another worktree, but for those that had to be
/// compiled here before: what uses a macro, where nobody can watch one, and the program that is linked with that.
#[track_caller]
fn assert_starts_from_others(desk: &Desk) {
    let has_started = ["leaf", "mid", "tool"].map(|it| last(desk, it).resumed);
    assert_eq!(has_started, [true, shares_everything(), shares_everything()]);
}

/// The folders where the compiler remembers something of a crate, and the files in them.
fn remembered(target: &Path, name: &str) -> Vec<PathBuf> {
    let all = files(target.join("debug/incremental"));
    all.into_iter().filter(|it| it.to_string_lossy().contains(&format!("/{name}-"))).collect()
}

/// Has everything that is remembered of `leaf` before the compiler starts be older than what it writes. In the rest of
/// the target directory others are being compiled, and there files come and go.
const AGE: &str = "test $0 != leaf || for it in \"${CARGO_TARGET_DIR:-target}\"/debug/incremental/leaf-*; do \
    test ! -d \"$it\" || find \"$it\" -name '*.o' -exec touch -t 200001010000 {} + || exit; done";

/// Makes sure that the compiler has used what somebody else had left of a crate, and not only read it.
#[track_caller]
fn assert_uses_old_objects(target: &Path, name: &str) {
    let is_old = |it: &PathBuf| fs::metadata(it).unwrap().modified().unwrap().elapsed().unwrap().as_secs() > 1 << 25;
    let objects = remembered(target, name).into_iter().filter(|it| it.extension().is_some_and(|it| it == "o"));
    let (old, new): (Vec<_>, Vec<_>) = objects.partition(is_old);
    let (old, new) = (old.len(), new.len());
    assert!(0 < old && 0 < new, "{old} were there and {new} are new: the compiler uses what did not change");
}

/// A desk with a worktree where everything has been compiled, and somebody has kept what the compiler remembers.
fn desk_with_sessions() -> Desk {
    let desk = Desk::new();
    build(&desk.worktree("first"));
    wait_for_sessions(&desk, 3, 3);
    desk
}

#[test]
fn the_first_edit_in_a_new_worktree_starts_from_what_is_remembered_in_another() {
    if is_before(88) {
        return;
    }
    let desk = desk_with_sessions();
    let one = desk.worktree("one");
    assert_eq!(build(&one).compiled, [""; 0]);
    let target = one.path.join("target");
    assert!(remembered(&target, "leaf").is_empty(), "nobody pays for it before it is of any use");

    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    let built = one.run(cargo(&one).env("BEFOREHAND", AGE));
    assert!(built.success, "{}", built.said);
    assert_eq!(built.compiled, ["leaf", "mid", "tool"]);
    assert_starts_from_others(&desk);
    assert_uses_old_objects(&target, "leaf");
    assert!(one.output("tool").starts_with("43 "));

    one.edit("leaf/src/lib.rs", "b + 40", "b + 50");
    assert_eq!(build(&one).compiled, ["leaf", "mid", "tool"]);
    assert!(!last(&desk, "leaf").resumed, "now it remembers something here");
    assert!(one.output("tool").starts_with("53 "));
}

#[test]
fn whoever_installs_a_library_goes_on_starting_from_what_is_remembered() {
    if is_before(88) {
        return;
    }
    let desk = desk_with_sessions();
    let one = desk.worktree("one");
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    fs::create_dir(desk.path("installed")).unwrap();
    fs::write(desk.path("installed/libnew.a"), "!<arch>\n").unwrap();
    let built = one.run(cargo(&one).env("LIBRARY_PATH", desk.path("installed")));
    assert!(built.success, "{}", built.said);
    assert_eq!(["leaf", "mid", "tool"].map(|it| last(&desk, it).resumed), [true; 3]);
    assert!(one.output("tool").starts_with("43 "));
}

/// The compiler would make every object again if it knew that they go to a folder with another name.
#[test]
fn the_target_directories_can_be_outside_with_a_name_for_each_worktree() {
    if is_before(93) {
        return;
    }
    let desk = Desk::new();
    let build = |worktree: &Worktree, target: &str, cache: &str| {
        let target = desk.path(target);
        let mut cargo = cargo(worktree);
        cargo.env("CARGO_TARGET_DIR", &target).env("CHISPA_CACHE_DIR", desk.path(cache)).env("BEFOREHAND", AGE);
        let built = worktree.run(cargo);
        assert!(built.success, "{}", built.said);
        target
    };
    build(&desk.worktree("first"), "first-target", "cache");
    wait_for_sessions(&desk, 3, 3);
    let one = desk.worktree("one");
    build(&one, "target of one", "cache");
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    let target = build(&one, "target of one", "cache");
    assert_starts_from_others(&desk);
    assert_uses_old_objects(&target, "leaf");
    assert!(one.output_in(&target, "tool").starts_with("43 "));

    // In the usual place it is the same crate too.
    let usual = desk.worktree("usual");
    build(&usual, "usual/target", "cache");
    usual.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 50)");
    let its_own = build(&usual, "usual/target", "cache");
    assert!(last(&desk, "leaf").resumed);
    assert_uses_old_objects(&its_own, "leaf");

    // Nothing that it used again says where the first one was.
    let alone = build(&one, "alone", "another-cache");
    for name in ["leaf", "mid"] {
        assert!(library(&target, name) == library(&alone, name), "{name}");
    }
}

/// Everything that is in a library, but for something random that rustc puts in the names of its objects.
fn library(target: &Path, name: &str) -> String {
    let is_it = |it: &PathBuf| {
        let file = it.file_name().unwrap().to_string_lossy();
        file.starts_with(&format!("lib{name}-")) && file.ends_with(".rlib")
    };
    let library = files(target.join("debug")).into_iter().find(is_it).unwrap();
    let ar = |option| {
        let output = Command::new("ar").arg(option).arg(&library).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        output.stdout.escape_ascii().to_string()
    };
    let names = ar("-t");
    let (object, _) = names.split_once(".rcgu.o").unwrap();
    ar("-p").replace(object.rsplit('.').next().unwrap(), "")
}

#[test]
fn a_worktree_where_much_is_another_way_gets_what_its_sources_say() {
    if is_before(88) {
        return;
    }
    let desk = desk_with_sessions();
    let one = desk.worktree("one");
    one.write("leaf/src/parser.rs", "pub fn smallest(xs: &[u64]) -> Option<u64> {\n    xs.iter().copied().min()\n}\n");
    one.write(
        "leaf/src/lib.rs",
        "//! Another crate, with other lines.\n\nmod parser;\npub use parser::smallest;\n\n\
         #[inline]\npub fn add<T: Into<u64>>(a: u64, b: T) -> u64 {\n    a * 2 + b.into()\n}\n\n\
         pub fn this_file() -> &'static str {\n    concat!(file!(), \":\", line!())\n}\n",
    );
    one.edit("app/src/main.rs", "leaf::largest", "leaf::smallest");
    build(&one);
    assert!(last(&desk, "leaf").resumed);
    assert_eq!(one.output("tool"), "5 [1, 2] leaf/src/lib.rs:12\n");
}

#[test]
fn what_the_compiler_says_does_not_change_when_it_crashes_because_of_us() {
    if is_before(88) {
        return;
    }
    let desk = desk_with_sessions();
    let edit = |worktree: &Worktree| {
        worktree.edit("leaf/src/lib.rs", "a.checked_add(b)", "let unused = 1;\n    a.checked_add(b + 40)")
    };
    let one = desk.worktree("one");
    edit(&one);
    // It crashes at the end, when Cargo has already heard of the metadata, if it started from something of others.
    let mut cargo = cargo(&one);
    cargo.env("BEFOREHAND", "ls -d target/debug/incremental/$0-*/s-* > $0.flag 2>&1 || rm $0.flag");
    cargo.env("MEANWHILE", "test $0 != leaf || test ! -e leaf.flag");
    let built = one.run(cargo);
    assert!(built.success, "{}", built.said);
    assert!(!built.said.contains("panicked"), "{}", built.said);
    assert_eq!(built.said.matches("unused variable").count(), 1, "{}", built.said);
    assert_eq!(built.compiled, ["leaf", "leaf", "mid", "tool"]);
    assert!(!last(&desk, "leaf").resumed);
    assert!(one.output("tool").starts_with("43 "));

    let two = desk.worktree("two");
    two.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 50)");
    build(&two);
    assert!(!last(&desk, "leaf").resumed && last(&desk, "mid").resumed, "nobody else tries with that one");
}

/// Has the compiler remember the parts of a crate, and not where their objects are. That is what it leaves if somebody
/// deletes the target directory while it is writing there.
fn lose_objects(target: &Path, name: &str) {
    // How a part ends that has one file, before the name of that file. If it has none, there is only a zero.
    const WITH_OBJECT: &[u8] = b"\x01\x01o\xc1";
    let list = remembered(target, name).into_iter().find(|it| it.ends_with("work-products.bin")).unwrap();
    let all = fs::read(&list).unwrap();
    let (mut rest, mut without) = (&all[..], Vec::new());
    while let Some(at) = rest.windows(WITH_OBJECT.len()).position(|it| it == WITH_OBJECT) {
        without.extend_from_slice(&rest[..at]);
        without.push(0);
        // Before the name there is its length, and after it a mark.
        let name = &rest[at + WITH_OBJECT.len()..];
        rest = &name[usize::from(name[0]) + 2..];
    }
    assert!(!without.is_empty(), "this compiler writes it in another way");
    without.extend_from_slice(rest);
    fs::remove_file(&list).unwrap();
    fs::write(list, without).unwrap();
}

#[test]
fn whoever_deletes_the_target_directory_during_a_compile_does_not_break_the_next_one() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    one.build("build -p tool");
    lose_objects(&one.path.join("target"), "leaf");
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "let unused = 1;\n    a.checked_add(b + 40)");
    let built = one.run(one.cargo("build -p tool"));
    assert!(built.success && !built.said.contains("object file"), "{}", built.said);
    assert_eq!(built.said.matches("unused variable").count(), 1, "{}", built.said);
    assert_eq!(built.compiled, ["leaf", "leaf", "mid", "tool"]);
    assert!(one.output("tool").starts_with("43 "));

    one.edit("leaf/src/lib.rs", "b + 40", "b + 50");
    assert_eq!(one.build("build -p tool"), ["leaf", "mid", "tool"]);
}

#[test]
fn nothing_appears_in_a_target_directory_after_cargo_is_over() {
    if is_before(88) {
        return;
    }
    let desk = Desk::new();
    let one = desk.worktree("one");
    let [asked, go] = ["asked", "go"].map(|it| desk.path(it).display().to_string());
    let mut cargo = one.cargo("build -p leaf");
    cargo.env("CHISPA_SESSION_COST", "0");
    cargo.env("WHEN_ASKED", format!("touch '{asked}'; while [ ! -e '{go}' ]; do sleep 0.05; done"));
    assert!(one.run(cargo).success);
    // Somebody keeps what the compiler remembers, and nobody waits for that.
    wait_for(|| desk.path("asked").exists());
    let target = one.path.join("target");
    fs::remove_dir_all(&target).unwrap();
    fs::write(go, "").unwrap();
    thread::sleep(Duration::from_secs(3));
    assert!(!target.exists(), "{:?}", files(target));
    let is_left = |it: fs::DirEntry| it.file_name().to_string_lossy().contains("asked");
    assert!(!fs::read_dir(desk.path("cache")).unwrap().any(|it| is_left(it.unwrap())));
}

#[test]
fn what_is_damaged_or_gone_is_not_brought() {
    if is_before(88) {
        return;
    }
    let desk = desk_with_sessions();
    let blobs = files(desk.path("cache/edits/blobs"));
    let damage = |worktree: &str, damage: &dyn Fn(&PathBuf)| {
        blobs.iter().filter(|it| it.exists()).for_each(damage);
        let worktree = desk.worktree(worktree);
        worktree.edit(
            "leaf/src/lib.rs",
            "a.checked_add(b)",
            &format!("a.checked_add(b + {})", worktree.path.as_os_str().len()),
        );
        build(&worktree);
        assert!(!last(&desk, "leaf").resumed);
        assert!(
            files(worktree.path.join("target/debug/incremental")).iter().all(|it| !it.iter().any(|it| it == "coming"))
        );
        worktree.output("tool");
    };
    damage("damaged", &|blob| {
        let mut bytes = fs::read(blob).unwrap();
        if let Some(byte) = bytes.last_mut() {
            *byte ^= 1;
        }
        fs::remove_file(blob).unwrap();
        fs::write(blob, bytes).unwrap();
    });
    damage("gone, and with a longer name", &|blob| fs::remove_file(blob).unwrap());
}

/// A desk where the assembler puts what `mid/words.txt` says in `mid`.
fn desk_with_words() -> Desk {
    let words = "std::arch::global_asm!(\".globl _words\", \"_words:\", \".incbin \\\"mid/words.txt\\\"\");\n\n\
        unsafe extern \"C\" {\n    #[link_name = \"\\u{1}_words\"]\n    static WORDS: [u8; 3];\n}\n\n\
        pub fn words() -> &'static str {\n    std::str::from_utf8(unsafe { &WORDS }).unwrap()\n}\n";
    Desk::with(&[
        ("mid/src/lib.rs", "pub mod words;\n\npub fn next(x: u64) -> u64 {\n    x + 1\n}\n"),
        ("mid/src/words.rs", words),
        ("mid/words.txt", "one"),
        ("tool/src/main.rs", "fn main() {\n    println!(\"{} {}\", mid::next(2), mid::words::words());\n}\n"),
    ])
}

/// rustc does not know what the assembler reads, so it uses the object again when another file has changed.
#[test]
fn what_the_assembler_read_stays_where_it_was() {
    if is_before(88) {
        return;
    }
    let desk = desk_with_words();
    build(&desk.worktree("first"));
    wait_for_sessions(&desk, 2, 3);
    let one = desk.worktree("one");
    one.write("mid/words.txt", "two");
    one.edit("mid/src/lib.rs", "x + 1", "x + 2");
    build(&one);
    assert_eq!(one.output("tool"), "4 two\n");
    assert!(!last(&desk, "mid").resumed);
    assert!(last(&desk, "tool").resumed);
}

/// Whoever keeps what rustc remembers comes when it has finished, and looks for such a file in the source that is there
/// then. The program would say the words of the first worktree.
#[test]
fn a_source_that_changes_meanwhile_does_not_hide_what_the_assembler_read() {
    if is_before(88) {
        return;
    }
    let desk = desk_with_words();
    let [without, asked] = ["without.rs", "asked"].map(|it| desk.path(it));
    fs::write(&without, "pub fn words() -> &'static str {\n    \"none\"\n}\n").unwrap();
    let first = desk.worktree("first");
    let mut cargo = cargo(&first);
    cargo.env("MEANWHILE", format!("test $0 != mid || cp '{}' mid/src/words.rs", without.display()));
    cargo.env("WHEN_ASKED", format!("echo >> '{}'", asked.display()));
    let built = first.run(cargo);
    assert!(built.success, "{}", built.said);
    // Whoever keeps it asks first, once for each of the six crates.
    wait_for(|| fs::read_to_string(&asked).is_ok_and(|it| it.lines().count() == 6));
    thread::sleep(Duration::from_secs(1));

    let one = desk.worktree("one");
    one.write("mid/words.txt", "two");
    build(&one);
    assert_eq!(one.output("tool"), "3 two\n");
    assert!(!last(&desk, "mid").resumed);
}

/// The compiler can take the metadata of a crate from what somebody remembered before anything was built here. For
/// Cargo they have to be newer than what was built from others.
#[test]
fn metadata_that_come_from_another_worktree_are_new_for_all_that_is_above() {
    // Before, a library with C in it is compiled in each worktree, so there it remembers something already.
    if is_before(100) {
        return;
    }
    let desk = Desk::with(&[&ABOVE_C[..], &[("leaf/native.c", &answering(0))]].concat());
    build(&desk.worktree("first"));
    wait_for_sessions(&desk, 2, 3);
    let [other, one] = ["other", "one"].map(|it| desk.worktree(it));
    for worktree in [&other, &one] {
        worktree.edit("leaf/src/lib.rs", "STEP: u64 = 1", "STEP: u64 = 7");
        build(worktree);
    }
    one.edit("leaf/src/lib.rs", "STEP: u64 = 7", "STEP: u64 = 1");
    one.write("leaf/native.c", &answering(40));
    let mut cargo = one.cargo("build -p leaf");
    let built = one.run(cargo.env("CHISPA_SESSION_COST", "0"));
    assert!(built.success, "{}", built.said);
    assert!(last(&desk, "leaf").resumed);
    build(&one);
    assert_eq!(one.output("tool"), "43\n");
}

/// The compiler remembers its warnings too, and says them again as they were.
#[test]
fn a_warning_names_a_file_that_is_there() {
    if is_before(88) {
        return;
    }
    let results = "Vec<Option<Result<String, std::io::Error>>>";
    let long = format!("({results}, {results}, {results}, {results}, {results}, {results})");
    let source = format!("pub fn next(x: u64) -> u64 {{\n    x\n}}\n\npub fn gone(it: &{long}) {{\n    drop(it)\n}}\n");
    let main = "fn main() {\n    println!(\"{}\", mid::next(1));\n}\n";
    let desk = Desk::with(&[("mid/src/lib.rs", &source), ("tool/src/main.rs", main)]);
    for name in ["first", "one"] {
        let said = build(&desk.worktree(name)).said;
        wait_for_sessions(&desk, 2, 3);
        let (_, file) = said.split_once("the full name for the type has been written to '").expect(&said);
        let file = Path::new(file.split('\'').next().unwrap());
        assert!(file.is_absolute() && file.exists(), "{name}: {}", file.display());
    }
    assert!(!last(&desk, "mid").resumed);
}

#[test]
fn a_crate_that_costs_little_is_compiled_from_nothing() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    one.build("build -p tool");
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    one.build("build -p tool");
    let entries = Journal::new(&desk.path("cache")).entries();
    // On a slow machine even these crates can cost more than what it takes to bring that.
    if entries.iter().all(|it| it.cost < 500) {
        assert!(entries.iter().all(|it| !it.resumed));
        assert!(!desk.is_written_in("cache/edits/records", "dep-graph.bin"));
    }
}
