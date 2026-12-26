//! Another version of Chispa, newer or older, in the same home and also while somebody confirms behind. What it has
//! written is understood or left alone, and nobody takes it for something else.

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

use common::Desk;

/// Something that only a newer version would write where every line is a fact.
const NEWER: &str = "\n{\"at\":1,\"dreamt\":{\"of\":\"sheep\"}}\n";

/// How `docs/versions.md` goes back to an older version. Whoever changes it there has to do the same in the last test.
const GUIDE: [&str; 7] = [
    "`chispa guard remove`",
    "\ncargo install --path crates/chispa --locked\n",
    "`chispa guard install`",
    "\nrm -rf ~/Library/\"Application Support\"/chispa\n",
    "\nrm -rf ~/Library/Caches/chispa\n",
    "type it once more",
    "`cargo clean`",
];

/// An edit of somebody who is always right.
fn edit(desk: &Desk) {
    let lib = fs::read_to_string(desk.project.root().join("leaf/src/lib.rs")).unwrap();
    desk.project.write("leaf/src/lib.rs", &(lib + "// More.\n"));
}

/// The only thing that there is in a directory.
fn only(directory: &Path) -> PathBuf {
    fs::read_dir(directory).unwrap().next().unwrap().unwrap().path()
}

/// Changes a file into one that only a newer version would write, and returns what it says then.
fn write_as_a_newer_one(file: &Path) -> String {
    let old = fs::read_to_string(file).unwrap_or_default();
    let (ours, theirs) = ("\"schema\":2", "\"schema\":3");
    let newer = if old.contains(ours) { old.replace(ours, theirs) } else { old + NEWER };
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, &newer).unwrap();
    newer
}

/// Somebody has used a newer version, which has written in one file of the state, and now they use this one. `finds`
/// that file, given the state and the name of the repository. Then `test` has this verdict, and `wait` ends with this
/// code.
fn after_a_newer_one(finds: impl Fn(&Path, &str) -> PathBuf, verdict: &str, code: i32) {
    let desk = Desk::new();
    desk.chispa(&["test"]);
    assert_eq!(desk.chispa(&["wait"]).code, Some(0));
    // They would take turns to write, and this test does not.
    desk.until("nobody is behind", || desk.processes().is_empty());
    let repository = blake3::hash(desk.project.root().join(".git").as_os_str().as_encoded_bytes()).to_hex();
    let file = finds(&desk.home.path().join("chispa/state"), &repository);
    let name = file.display();
    let old = fs::read_to_string(&file).unwrap_or_default();
    let newer = write_as_a_newer_one(&file);

    edit(&desk);
    assert_eq!(desk.json(&["test"])["verdict"], verdict, "{name}");
    let said = desk.chispa(&["wait"]);
    assert_eq!(said.code, Some(code), "{name}: {}{}", said.out, said.err);
    for command in ["status", "explain", "engines"] {
        let said = desk.chispa(&[command]);
        let is_known = said.code == Some(0) || said.err.contains("version");
        assert!(is_known && !said.out.contains("sheep"), "{command} with {name}: {}{}", said.out, said.err);
    }
    assert!(fs::read_to_string(&file).unwrap().starts_with(&newer), "{name} is as that one left it");

    fs::write(&file, old).unwrap();
    desk.chispa(&["test"]);
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_pass", "without what was in {name} all is as before");
}

#[test]
fn what_a_newer_version_has_written_is_left_alone() {
    thread::scope(|scope| {
        // Nothing can be written down, or nobody knows whom or which tests to trust, so this is plain Cargo.
        scope.spawn(|| after_a_newer_one(|state, _| state.join("book/book"), "unanswered", 2));
        scope.spawn(|| after_a_newer_one(|state, _| only(&state.join("ledger")), "unanswered", 2));
        scope.spawn(|| after_a_newer_one(|state, name| state.join("flaky").join(name), "unanswered", 2));
        // There is an answer, and nobody can confirm it.
        let diary = |state: &Path, _: &str| only(&state.join("worktrees")).join("diary");
        scope.spawn(move || after_a_newer_one(diary, "provisional_pass", 2));
        // What does not decide anything does not stop anybody.
        scope.spawn(|| after_a_newer_one(|state, _| only(&state.join("costs")), "provisional_pass", 0));
        scope.spawn(|| after_a_newer_one(|state, name| state.join("unconfirmed").join(name), "provisional_pass", 0));
    });
}

/// Puts a program where another one was, as installers do: it is never there by half.
fn install(place: &Path, program: &[u8]) {
    let [written, new] = ["written", "new"].map(|it| place.with_extension(it));
    fs::write(&written, program).unwrap();
    fs::set_permissions(&written, fs::Permissions::from_mode(0o755)).unwrap();
    // Somebody else writes the one that runs. What another test starts at this moment has our open files too, for an
    // instant, and Linux runs nothing that is open to write in it.
    assert!(Command::new("cp").args([&written, &new]).status().unwrap().success());
    fs::rename(new, place).unwrap();
}

/// Whoever confirms behind started with the program of before. When it gets to the second question, its build starts
/// whatever is in that place then.
fn while_somebody_confirms(replaces: impl Fn(&Path)) {
    let desk = Desk::new();
    let place = desk.home.path().join("bin/chispa");
    // It was a link, and Linux says of a process where the real program is.
    let program = fs::read(&place).unwrap();
    install(&place, &program);
    desk.close_gate();
    desk.chispa(&["test"]);
    desk.until("stock has built all that the first one needs", || desk.is_at_the_gate());
    desk.chispa(&["test", "-p", "leaf"]);
    replaces(&place);
    desk.open_gate();
    desk.until("the second one could not start", || desk.diary().contains("\"failed\""));

    install(&place, &program);
    let answers = desk.json(&["explain"])["answers"].clone();
    let words: Vec<_> = answers.as_array().unwrap().iter().map(|it| &it["verdict"]).collect();
    assert_eq!(words, ["provisional_pass", "confirmed_pass"], "nobody is to blame: {}", desk.diary());
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_pass");
}

#[test]
fn when_the_program_changes_under_somebody_who_confirms_nobody_is_to_blame() {
    let another = b"#!/bin/sh\necho 'this is another chispa, and it does not know that' >&2\nexit 2\n";
    thread::scope(|scope| {
        scope.spawn(|| while_somebody_confirms(|place| install(place, another)));
        // As in the middle of an update.
        scope.spawn(|| while_somebody_confirms(|place| fs::remove_file(place).unwrap()));
    });
}

/// It reads the diary all the time, and from one moment to the next it does not understand it.
#[test]
fn whoever_confirms_finishes_that_when_a_newer_version_starts_to_write() {
    let desk = Desk::new();
    desk.close_gate();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    desk.until("somebody confirms it", || desk.diary().contains("started"));
    let diary = only(&desk.home.path().join("chispa/state/worktrees")).join("diary");
    fs::File::options().append(true).open(&diary).unwrap().write_all(NEWER.as_bytes()).unwrap();
    desk.open_gate();
    desk.until("nobody is in charge", || desk.processes().is_empty());
    assert_eq!(desk.json(&["status"])["verdict"], "confirmed_pass");
    let said = desk.diary();
    assert!(said.contains(NEWER.trim()) && said.contains("settled"), "{said}");
    assert!(desk.about_worktrees("behind.log").contains("a newer version has written in"));
}

/// A rehearsal, with somebody of the newer version still at work behind.
#[test]
fn whoever_follows_the_guide_comes_back_to_an_older_version() {
    let page = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/versions.md")).unwrap();
    let guide = page.split_once("## Going back to an older version").unwrap().1;
    GUIDE.iter().for_each(|it| assert!(guide.contains(it), "the page says something else than {it}"));

    let desk = Desk::new();
    let does = |args: &[&str]| assert_eq!(desk.chispa(args).code, Some(0), "{args:?}");
    does(&["guard", "install"]);
    desk.close_gate();
    does(&["test"]);
    desk.until("the newer one is confirming", || desk.is_at_the_gate());

    does(&["guard", "remove"]);
    let place = desk.home.path().join("bin/chispa");
    install(&place, &fs::read(&place).unwrap());
    let home = desk.home.path().join("chispa");
    write_as_a_newer_one(&home.join("state/book/book"));
    let said = desk.chispa(&["test"]);
    assert!(
        said.code == Some(0) && said.err.contains("is from another version"),
        "it is plain Cargo, and says why: {}",
        said.err
    );

    // Whoever is still behind can write there at that very moment, and the guide says to do it once more then.
    for folder in ["state", "cache"].map(|it| home.join(it)) {
        desk.until("nothing is left", || fs::remove_dir_all(&folder).is_ok() || !folder.exists());
    }
    assert!(desk.command("cargo").arg("clean").status().unwrap().success());
    desk.until("whoever was behind has given up", || desk.processes().is_empty());
    assert!(!home.join("state").exists(), "and does not bring back what was deleted");
    desk.open_gate();
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    assert_eq!(desk.json(&["wait"])["verdict"], "confirmed_pass");
    does(&["guard", "install"]);
    assert!(desk.commit("with the older one").status.success());
}
