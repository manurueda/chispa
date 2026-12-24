//! The programs for which we answer, because what a script tells them says what they read and what they write.
//!
//! The lists come from what the scripts of some sixty well-known packages do. Whatever is not in them is not an error:
//! that script runs in every worktree, and the journal says because of what.

mod c;
mod git;
mod rust;

use std::path::Path;

use super::log::Start;
use super::looked::Looks;
use crate::arguments::Reason;

/// The programs that let us in, so what they looked at is with what the script did. The library knows them too.
const OPEN: [&str; 2] = ["pkg-config", "pkgconf"];

/// Adds what the programs looked at. `open` of them let us in. It is an error if we cannot answer for all of them.
pub(super) fn follow(starts: &[Start], open: usize, looks: &mut Looks) -> Result<(), Reason> {
    let mut expected = 0;
    for start in starts {
        expected += usize::from(follow_one(start, looks)? == Known::Open);
    }
    if expected != open {
        return Err(format!("it runs {}, and we cannot look into it", OPEN[0]));
    }
    Ok(())
}

/// Adds what C compilers wrote down that they included.
pub(super) fn included(report: &str, starts: &[Start], looks: &mut Looks) -> Result<(), Reason> {
    c::included(report, starts, looks)
}

/// How we know what a program does.
#[derive(Debug, PartialEq)]
enum Known {
    /// By its words.
    Told,
    /// It let us in.
    Open,
}

fn follow_one(start: &Start, looks: &mut Looks) -> Result<Known, Reason> {
    if start.gives("PATH") {
        return Err(format!("it runs {} with another PATH", start.program));
    }
    let package = looks.places.package.clone();
    let folder = start.folder(&package);
    if let Some(words) = rust::words(start, looks.environment) {
        return rust::follow(words, folder, looks).map(|()| Known::Told);
    }
    // A program that is not there does nothing.
    let Some(program) = looks.program(start)? else { return Ok(Known::Told) };
    let name = program.file_name().and_then(|it| it.to_str()).unwrap_or_default();
    let is_of_the_system = program.parent() == Some(Path::new("/usr/bin"));
    match name {
        _ if is_of_the_system && c::COMPILERS.contains(&name) => c::compiles(start, folder, looks)?,
        "ar" if is_of_the_system => c::archives(start, folder, looks)?,
        "xcrun" if is_of_the_system => c::asks(start, looks)?,
        "git" => git::follow(start, folder, looks)?,
        // What it writes down is from where it works, and we take it for what the script does.
        _ if OPEN.contains(&name) && folder == package => return Ok(Known::Open),
        _ => return Err(format!("it runs {}", start.program)),
    }
    Ok(Known::Told)
}

#[cfg(test)]
mod tests {
    use super::super::bench::{Bench, ran, start};
    use super::super::log::Acts;
    use super::super::looked::Looked;
    use super::*;

    /// What becomes of a script that starts a program which somebody has installed.
    fn installed(name: &str, words: &str, open: usize, change: fn(&mut Start)) -> Result<Looked, Reason> {
        let bench = Bench::new();
        let (tools, program) = (bench.text("tools"), format!("tools/{name}"));
        bench.program(&program);
        let mut starts = vec![Start { found: Some(bench.text(&program)), ..start(name, words) }];
        change(&mut starts[0]);
        let (acts, path) = (Acts { starts, open, ..Acts::default() }, format!("{tools}:/usr/bin"));
        bench.at("one", &[("PATH", &path)], |places, here| {
            Looked::take(&ran(Acts::default()), &acts, places, here).map(|it| it.0)
        })
    }

    #[test]
    fn we_only_know_the_compilers_of_the_system() {
        let by_path = |it: &mut Start| it.program = it.found.clone().unwrap();
        for change in [(|_| ()) as fn(&mut Start), by_path] {
            for (name, words) in
                [("clang", "-c src/a.c -o /dev/null"), ("ar", "cq /dev/null"), ("xcrun", "--show-sdk-path")]
            {
                let why = installed(name, words, 0, change).unwrap_err();
                assert!(why.contains("it runs") && why.ends_with(name), "{why}");
            }
        }
    }

    #[test]
    fn whoever_should_let_us_in_has_to_do_it() {
        let asks = |open, change| installed("pkg-config", "--libs a", open, change);
        assert!(asks(1, |_| ()).is_ok());
        for (open, change, reason) in [
            (0, (|_| ()) as fn(&mut Start), "cannot look into it"),
            // What it says is from where it works.
            (1, |it| it.folder = Some("/".into()), "it runs pkg-config"),
            // Then it may have found another one than we do.
            (1, |it| it.given = vec!["PATH=/usr/bin".into()], "another PATH"),
        ] {
            let why = asks(open, change).unwrap_err();
            assert!(why.contains(reason), "{why}");
        }
    }
}
