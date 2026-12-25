//! Programs that somebody links in a thread of theirs, and not Cargo with a process for each of them.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

use chispa_cache::{Journal, Linked, Links, PRIORITY_VARIABLE, RELINK_VARIABLE, permits};
use chispa_permits::{Capacity, Permit, Priority, Request, Turn};

use super::relink::{compiled, parts, quickly, remembered, with_a_download};
use crate::desk::{Compiled, Desk, Start, Worktree, files, links_again, wait_for};

/// How a crate is called whose program has the name that Cargo gives it.
fn program(start: &Start) -> PathBuf {
    let after = |word: &str| start.words.iter().skip_while(|it| *it != word).nth(1).unwrap().to_str().unwrap();
    let extra = start.words.iter().find_map(|it| it.to_str()?.strip_prefix("extra-filename="));
    // Since 1.100 a program has a folder for itself, and no more than its name there.
    let extra = extra.unwrap_or_default();
    Path::new(after("--out-dir")).join(format!("{}{extra}", after("--crate-name")))
}

/// The file that Cargo writes when it starts a compile of this package. Its name is another one since 1.102.
fn notes(worktree: &Worktree, package: &str) -> PathBuf {
    let is_it = |it: &PathBuf| {
        let folder = it.to_string_lossy().contains(&format!("/{package}"));
        folder && it.extension().is_some_and(|it| it == "timestamp")
    };
    files(worktree.path.join("target/debug")).into_iter().find(is_it).unwrap()
}

fn printed(start: &Start) -> String {
    String::from_utf8(Command::new(program(start)).output().unwrap().stdout).unwrap()
}

/// Builds everything, and says how Cargo starts us for these programs.
#[track_caller]
fn starts<const N: usize>(worktree: &Worktree, programs: [&str; N]) -> [Start; N] {
    worktree.starts(worktree.cargo("build -p tool").env(RELINK_VARIABLE, remembered(worktree)), programs)
}

/// Compiles what is below the programs, as whoever links them does before.
#[track_caller]
fn compiled_below(worktree: &Worktree) -> Compiled {
    let built = quickly(worktree, "build -p leaf -p mid -p generated");
    assert!(built.success, "{}", built.said);
    built.compiled
}

fn nobody_has_read_anything() -> Links {
    Links::new(env!("CARGO_BIN_EXE_chispa-rustc").into())
}

/// Nobody says stop.
static GO_ON: AtomicBool = AtomicBool::new(false);

fn link(links: &Links, start: &Start) -> Option<Linked> {
    links.link(&start.words, &start.here, &start.variables, &GO_ON)
}

/// Takes all the cores for the build of this process.
fn take_all(desk: &Desk) -> Permit {
    let (name, cores) = ("all".into(), Capacity::here(0).unwrap().cores);
    let request = Request { name, client: process::id(), cores, bytes: Some(0), priority: Priority::Answer };
    match permits(&desk.path("cache")).unwrap().ask(request, Duration::ZERO).unwrap() {
        Turn::Now(permit) => permit,
        Turn::NotYet(_) => panic!("nobody else is here"),
    }
}

/// What the journal says that happened with the program, each time that somebody wanted it.
fn outcomes(desk: &Desk) -> Vec<String> {
    let entries = Journal::new(&desk.path("cache")).entries();
    entries.iter().filter(|it| it.what == "tool").map(|it| format!("{:?}", it.outcome)).collect()
}

#[test]
fn a_program_is_linked_without_anybody_starting_us() {
    let main = "fn main() {\n    let unused = 1;\n    println!(\"{}\", mid::next(2));\n}\n";
    let desk = Desk::with(&[("tool/src/main.rs", main)]);
    let one = desk.worktree("one");
    let ([tool], links) = (starts(&one, ["tool"]), nobody_has_read_anything());
    let edit = |from: &str, to: &str| {
        one.edit("leaf/src/lib.rs", from, to);
        compiled_below(&one)
    };
    assert_eq!(edit("add(b)", "add(b + 40)"), ["leaf"]);
    let linked = link(&links, &tool);
    if !links_again() {
        assert!(linked.is_none(), "here only the compiler does");
        return;
    }
    let linked = linked.unwrap();
    assert_eq!(printed(&tool), "43\n");
    assert!(linked.stderr.contains("unused variable") && linked.cpu_seconds > 0.0, "{linked:?}");
    let linked = link(&links, &tool).unwrap();
    assert!(linked.stderr.contains("unused variable") && linked.cpu_seconds == 0.0, "it is there: {linked:?}");
    // What is known of the libraries is of before each edit.
    for (from, to, expected) in [("b + 40", "b + 50", "53\n"), ("b + 50", "b + 60", "63\n")] {
        assert_eq!(edit(from, to), ["leaf"]);
        assert!(link(&links, &tool).is_some());
        assert_eq!(printed(&tool), expected);
    }
    // Somebody undoes it all, and the compiler has made that one.
    assert_eq!(edit("add(b + 60)", "add(b)"), [""; 0]);
    assert_eq!(link(&links, &tool).unwrap().cpu_seconds, 0.0);
    assert_eq!(printed(&tool), "3\n");
    assert_eq!(outcomes(&desk), ["Kept", "Linked", "Reused", "Linked", "Linked", "Reused"]);
    // And whoever comes with Cargo goes on from there.
    assert_eq!(edit("add(b)", "add(b + 1)"), ["leaf"]);
    assert!(link(&links, &tool).is_some());
    assert_eq!(compiled(&one), [""; 0]);
    assert_eq!(one.output("tool"), "4\n");
}

#[test]
fn what_nobody_edits_is_read_once_for_all_the_programs() {
    if !links_again() {
        return;
    }
    let desk = with_a_download();
    // Three programs more, which do the same.
    let main = fs::read_to_string(desk.path("repository/tool/src/main.rs")).unwrap();
    ["one", "two", "three"].iter().for_each(|it| desk.write(&format!("tool/src/bin/{it}.rs"), &main));
    desk.commit();
    let worktree = desk.worktree("one");
    let (programs, links) = (starts(&worktree, ["tool", "one", "two", "three"]), &nobody_has_read_anything());
    // Adds one more to what they say, links them all at the same time, and gives how many bytes the largest one has.
    let link_all = |said: &str| {
        worktree.edit("leaf/src/lib.rs", "a.checked_add(", "a.checked_add(1 + ");
        let below = quickly(&worktree, "build -p leaf");
        assert!(below.success && below.compiled == ["leaf"], "{below:?}");
        thread::scope(|scope| programs.iter().for_each(|it| _ = scope.spawn(move || link(links, it).unwrap())));
        assert_eq!(programs.each_ref().map(printed), [said; 4]);
        programs.iter().map(|it| program(it).metadata().unwrap().len()).max().unwrap()
    };
    let whole = link_all("4 [3]\n");
    wait_for(|| parts(&desk) == [true]);
    for said in ["5 [3]\n", "6 [3]\n", "7 [3]\n"] {
        let small = link_all(said);
        assert!(small < whole / 2, "{small} of {whole}: the rest is not in the programs any more");
    }
}

#[test]
fn what_only_the_compiler_can_do_is_left_to_it() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    let ([mut tool, leaf], links) = (starts(&one, ["tool", "leaf"]), nobody_has_read_anything());
    let (before, entries) = (printed(&tool), outcomes(&desk).len());
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    compiled_below(&one);
    // It would never be the turn of whoever waits for one here only to find that out.
    let all = take_all(&desk);

    let say = |start: &mut Start, name: &str, value: &str| start.variables.insert(name.into(), value.into());
    // Nobody has asked for a quick answer.
    let place = tool.variables.remove(OsStr::new(RELINK_VARIABLE)).unwrap();
    assert!(link(&links, &tool).is_none());
    tool.variables.insert(RELINK_VARIABLE.into(), place);
    // Whoever confirms compiles some of them again.
    say(&mut tool, PRIORITY_VARIABLE, "background");
    assert!(link(&links, &tool).is_none());
    say(&mut tool, PRIORITY_VARIABLE, "answer");
    // There is no cache.
    say(&mut tool, "CHISPA_CACHE", "off");
    assert!(link(&links, &tool).is_none());
    say(&mut tool, "CHISPA_CACHE", "on");
    // It would lead to another place from here.
    let path = tool.variables[OsStr::new("PATH")].to_str().unwrap().to_owned();
    say(&mut tool, "PATH", &format!("./bin:{path}"));
    assert!(link(&links, &tool).is_none());
    say(&mut tool, "PATH", &path);
    // Somebody has made another target directory with the same files, and Cargo is going to write in this one.
    let (notes, other) = (notes(&one, "tool"), one.path.join("target/other"));
    fs::hard_link(&notes, &other).unwrap();
    assert!(link(&links, &tool).is_none());
    fs::remove_file(other).unwrap();
    let stop = AtomicBool::new(true);
    assert!(links.link(&tool.words, &tool.here, &tool.variables, &stop).is_none(), "nobody wants it any more");
    // The program is another one.
    one.edit("tool/src/main.rs", "mid::next(2)", "mid::next(3)");
    assert!(link(&links, &tool).is_none());
    one.edit("tool/src/main.rs", "mid::next(3)", "mid::next(2)");
    // It is no program, or no compile.
    one.edit("leaf/src/lib.rs", "b + 40", "b + 41");
    assert!(link(&links, &leaf).is_none());
    let another = |words: &[OsString], here: &str| links.link(words, here.as_ref(), &tool.variables, &GO_ON);
    assert!(another(&[tool.words[0].clone(), "-vV".into()], tool.here.to_str().unwrap()).is_none());
    assert!(another(&tool.words, "/nowhere").is_none());

    assert_eq!((printed(&tool), outcomes(&desk).len()), (before, entries), "nobody has done anything");
    drop(all);
    compiled_below(&one);
    assert_eq!(link(&links, &tool).is_some(), links_again(), "and there was no other reason");
}
