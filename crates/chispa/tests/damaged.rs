//! Whatever is in the files that we keep, the answer is right, and what cannot be read counts as if it were not there.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use chispa_process::files::if_there;
use common::{Desk, Said};

type Damage = fn(Vec<u8>) -> Vec<u8>;

/// What a full disk, a machine that stops or another program can leave in the place of a file.
const DAMAGES: [(&str, Damage); 5] = [
    ("nothing", |_| Vec::new()),
    ("half of it", |it| it[..it.len() / 2].to_vec()),
    ("zeros", |it| vec![0; it.len()]),
    ("something that is not text", |it| [&it[..], &[0xff; 9], b"\n"].concat()),
    ("something else", |_| b"{\"a\":[1]}\n".to_vec()),
];

/// The files below a directory. What Cargo makes is its own business, and a link leads to what is somebody else's. What
/// works behind can delete any of them, and the directory too.
fn files(top: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(top).into_iter().flatten().map(|it| it.unwrap().path());
    let ours = entries.filter(|it| !it.is_symlink() && !it.ends_with("copies") && !it.ends_with("quick"));
    ours.flat_map(|it| if it.is_dir() { files(&it) } else { vec![it] }).collect()
}

/// Puts something else in the place of a file, with the same permissions.
fn replace(file: &Path, damage: Damage) {
    // What works behind may have just deleted it.
    let (Ok(bytes), Ok(about)) = (fs::read(file), fs::metadata(file)) else { return };
    let new = file.with_extension("new");
    let replaced = fs::write(&new, damage(bytes))
        .and_then(|()| fs::set_permissions(&new, about.permissions()))
        .and_then(|()| fs::rename(new, file));
    // Or the whole folder, and made another one: a folder of a worktree that does not say whose it is begins again.
    if_there(replaced).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
}

/// Somebody asks about a source that is right, or that is not. Cargo would say the same.
fn ask(desk: &Desk, is_right: bool, action: &str) -> Said {
    if is_right {
        desk.is_right()
    } else {
        desk.breaks()
    }
    let said = desk.chispa(&[action]);
    assert_eq!(said.code, Some(if is_right { 0 } else { 101 }), "{action}: {}{}", said.out, said.err);
    said
}

#[test]
fn whatever_is_in_our_files_the_answer_is_right() {
    thread::scope(|scope| {
        for (what, damage) in DAMAGES {
            let work = move || {
                let desk = Desk::new();
                let home = desk.home.path().join("chispa");
                for is_right in [true, false] {
                    // As the hook of an editor does.
                    assert_eq!(desk.chispa(&["ahead"]).code, Some(0));
                    ask(&desk, is_right, "test");
                    ask(&desk, is_right, "wait");
                }
                assert!(files(&home).len() > 5, "there is too little to damage: {:?}", files(&home));
                // A whole line that means nothing to us can be from a newer version, so we step aside.
                let is_strange = what == "something else";
                for is_right in [true, false] {
                    // Without its cover nobody can read the book, and there would be nothing else to see.
                    let ours = files(&home).into_iter().filter(|it| !it.ends_with("book/book"));
                    ours.for_each(|it| replace(&it, damage));
                    let said = ask(&desk, is_right, "test");
                    assert!(is_strange || !said.err.contains("plain Cargo"), "{}", said.err);
                }
                replace(&home.join("state/book/book"), damage);
                assert_eq!(ask(&desk, true, "test").err.contains("plain Cargo"), is_strange);
                if !is_strange {
                    ask(&desk, true, "wait");
                }
            };
            thread::Builder::new().name(what.into()).spawn_scoped(scope, work).unwrap();
        }
    });
}
