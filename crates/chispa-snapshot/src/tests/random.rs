//! Git itself says what is right, on many repositories that nobody would write by hand.
//!
//! `CHISPA_TEST_ROUNDS` makes them try more.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::*;
use crate::content::Format;
use crate::rules::Rules;
use crate::snapshot::Kind;

/// Numbers that look random and are the same every time.
pub(crate) struct Dice(pub u64);

impl Dice {
    /// A number below this one.
    pub fn roll(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut it = self.0;
        it = (it ^ (it >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        it = (it ^ (it >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((it ^ (it >> 31)) % below as u64) as usize
    }

    pub fn pick<'a, T: ?Sized>(&mut self, from: &[&'a T]) -> &'a T {
        from[self.roll(from.len())]
    }

    /// Whether something that happens once in so many times happens now.
    pub fn once_in(&mut self, times: usize) -> bool {
        self.roll(times) == 0
    }
}

pub(crate) fn rounds(usual: usize) -> usize {
    std::env::var("CHISPA_TEST_ROUNDS").map_or(usual, |it| it.parse().unwrap())
}

const PIECES: [&str; 38] = [
    "a",
    "b",
    "c",
    "ab",
    "abc",
    "A",
    "B",
    ".a",
    "#",
    "!",
    " ",
    "\\ ",
    "\t",
    "*",
    "*",
    "*",
    "**",
    "**",
    "?",
    "/",
    "/",
    "/",
    "/**/",
    "**/",
    "/**",
    "\\a",
    "\\A",
    "\\*",
    "\\\\",
    "\\/",
    "[ab]",
    "[!a]",
    "[^b-c]",
    "[A-B]",
    "[]a]",
    "[[:alpha:]]",
    "[[:upper:]a]",
    "[",
];

fn line(dice: &mut Dice) -> String {
    (0..=dice.roll(5)).map(|_| dice.pick(&PIECES)).collect()
}

fn path(dice: &mut Dice) -> String {
    let names =
        ["a", "b", "c", "ab", "ba", "abc", "aab", "A", "aB", ".a", "#", "!", "!a", "a ", "a b", "*", "[", "a\\", "]"];
    let names: Vec<_> = (0..=dice.roll(4)).map(|_| dice.pick(&names)).collect();
    names.join("/")
}

/// What Git ignores, among paths that need not exist.
fn ignored_by_git(repo: &Repo, any_case: bool, paths: &[String]) -> BTreeSet<String> {
    let case = format!("core.ignorecase={any_case}");
    let command = ["-c", &case, "check-ignore", "--no-index", "--stdin", "-z", "-v", "-n"];
    let said = repo.asked([]).ask_about(&repo.dir, command, paths.join("\0").as_bytes()).unwrap();
    let said = String::from_utf8(said).unwrap();
    let columns: Vec<_> = said.split_terminator('\0').collect();
    assert_eq!(columns.len(), paths.len() * 4);
    // The file, the line and the pattern that decided, and the path.
    let is_ignored = |it: &&[&str; 4]| !it[2].is_empty() && !it[2].starts_with('!');
    columns.as_chunks().0.iter().filter(is_ignored).map(|it| it[3].to_owned()).collect()
}

#[test]
fn ignore_files_mean_what_git_says() {
    let mut dice = Dice(1);
    for _ in 0..rounds(1) {
        let repo = Repo::new();
        let mut asked = Vec::new();
        for directory in 0..400 {
            let text = (0..=dice.roll(3)).map(|_| line(&mut dice)).collect::<Vec<_>>().join(dice.pick(&["\n", "\r\n"]));
            repo.write(&format!("{directory}/.gitignore"), &text);
            let paths: BTreeSet<_> = (0..30).map(|_| format!("{directory}/{}", path(&mut dice))).collect();
            asked.push((text, paths));
        }
        let all: Vec<_> = asked.iter().flat_map(|(_, paths)| paths.iter().cloned()).collect();
        for any_case in [false, true] {
            let git = ignored_by_git(&repo, any_case, &all);
            assert!(git.len() > 1000 && all.len() - git.len() > 1000);
            for (text, paths) in &asked {
                for path in paths {
                    let depth = path.find('/').unwrap() + 1;
                    let rules = Rules::read(text.as_bytes(), depth, Arc::default());
                    let above = path.match_indices('/').skip(1).map(|(at, _)| &path[..at]);
                    let ours = above.into_iter().any(|it| rules.ignore(it.as_bytes(), true, any_case))
                        || rules.ignore(path.as_bytes(), false, any_case);
                    assert_eq!(ours, git.contains(path), "{text:?} and {path:?}, any case: {any_case}");
                }
            }
        }
    }
}

const FILES: [&str; 12] = ["a", "b", "ab", "a.rs", "b.rs", "a.log", "x y", "-n", ".hidden", "Q", "ü", ".gitkeep"];
const DIRECTORIES: [&str; 8] = ["", "d/", "d/e/", "d/e/f/", "d.e/", "build/", "a.d/", "d/build/"];

fn file(dice: &mut Dice) -> String {
    format!("{}{}", dice.pick(&DIRECTORIES), dice.pick(&FILES))
}

fn text(dice: &mut Dice) -> String {
    let end = dice.pick(&["\n", "\n", "\r\n"]);
    (0..dice.roll(4)).map(|_| format!("{}{end}", dice.pick(&["one", "two", "$Id$", "six"]))).collect()
}

/// Does something to a file or to the index, as people and tools do.
fn disturb(repo: &Repo, dice: &mut Dice) {
    let name = file(dice);
    let path = repo.dir.join(&name);
    let is_file = fs::symlink_metadata(&path).is_ok_and(|it| it.is_file());
    let clear = |path: &Path| {
        // Whatever is in the way, above or at the path itself.
        for it in path.ancestors().take_while(|it| *it != repo.dir).collect::<Vec<_>>().into_iter().rev() {
            match fs::symlink_metadata(it) {
                Ok(about) if about.is_dir() && it == path => fs::remove_dir_all(it).unwrap(),
                Ok(about) if !about.is_dir() => fs::remove_file(it).unwrap(),
                _ => {}
            }
        }
        fs::create_dir_all(path.parent().unwrap()).unwrap();
    };
    match dice.roll(20) {
        0..=6 => {
            clear(&path);
            fs::write(&path, text(dice)).unwrap();
        }
        7 if is_file => repo.mode(&name, dice.pick(&[&0o755, &0o644, &0o600]).to_owned()),
        8 if is_file => fs::remove_file(&path).unwrap(),
        9 => {
            clear(&path);
            symlink(dice.pick(&["a", "d", "../nowhere", "/nowhere"]), &path).unwrap();
        }
        10 => {
            let ignore = format!("{}.gitignore", dice.pick(&DIRECTORIES));
            let known = ["*.log", "/a", "build/", "d/e", "!a.log", "!b", "**/e/*", "*.rs", "x*", "\u{fc}"];
            clear(&repo.dir.join(&ignore));
            repo.write(&ignore, &(0..3).map(|_| format!("{}\n", dice.pick(&known))).collect::<String>());
        }
        11 => drop(repo.git(["add", "-A", "--", ".", ":(exclude)*repository*"])),
        12 | 13 => drop(repo.try_git(["add", "-f", "--", &name])),
        14 => drop(repo.try_git(["add", "-N", "-f", "--", &name])),
        15 => drop(repo.try_git(["update-index", dice.pick(&["--assume-unchanged", "--skip-worktree"]), "--", &name])),
        16 => drop(repo.try_git(["rm", "-q", "-f", "--cached", "--", &name])),
        17 => drop(repo.git(["update-index", "--index-version", dice.pick(&["2", "3", "4"])])),
        18 => drop(repo.git(["commit", "-q", "--allow-empty", "-m", "test"])),
        _ if dice.once_in(4) => {
            let inside = format!("{}repository", dice.pick(&DIRECTORIES));
            clear(&repo.dir.join(&inside));
            repo.write(&format!("{inside}/file"), "somebody else's");
            repo.git(["init", "-q", &inside]);
        }
        _ => {}
    }
}

/// The files that count and what they say, asking only Git.
fn on_disk_by_git(repo: &Repo) -> BTreeMap<String, (Kind, String)> {
    let list = |arguments: &[&str]| -> Vec<String> {
        let listing = repo.asked([]).ask(&repo.dir, [&["ls-files", "-z"], arguments].concat()).unwrap();
        String::from_utf8(listing).unwrap().split_terminator('\0').map(Into::into).collect()
    };
    let is_there = |path: &str| {
        let mut above = path.match_indices('/').map(|(at, _)| repo.dir.join(&path[..at]));
        above.all(|it| fs::symlink_metadata(it).is_ok_and(|it| it.is_dir()))
    };
    let mut found = BTreeMap::new();
    let mut to_read = Vec::new();
    // `S 100644 name 0<tab>path`, with `S` or `s` for those that need not be on disk.
    let tracked = list(&["-v", "--stage"]);
    let tracked = tracked.iter().map(|it| it.split_once('\t').unwrap()).map(|(about, path)| (about, path.to_owned()));
    let others = list(&["--others", "--exclude-standard"]).into_iter().filter(|it| !it.ends_with('/'));
    for (about, path) in tracked.chain(others.map(|it| ("?", it))) {
        let stat = fs::symlink_metadata(repo.dir.join(&path)).ok().filter(|_| is_there(&path));
        match stat {
            Some(stat) if stat.is_symlink() => {
                let target = fs::read_link(repo.dir.join(&path)).unwrap();
                let name = Format::Sha1.name_bytes(target.as_os_str().as_encoded_bytes()).to_hex(Format::Sha1);
                found.insert(path, (Kind::Link, name));
            }
            Some(stat) if stat.is_file() => {
                let is_executable = stat.permissions().mode() & 0o100 != 0;
                found.insert(path.clone(), (if is_executable { Kind::Executable } else { Kind::File }, String::new()));
                to_read.push(path);
            }
            _ if about.starts_with(['S', 's']) => {
                found.insert(path, (Kind::Absent, about.split(' ').nth(2).unwrap().into()));
            }
            _ => {}
        }
    }
    let command = ["hash-object", "--no-filters", "--stdin-paths"];
    let names = repo.asked([]).ask_about(&repo.dir, command, to_read.join("\n").as_bytes()).unwrap();
    for (path, name) in to_read.iter().zip(String::from_utf8(names).unwrap().lines()) {
        found.get_mut(path).unwrap().1 = name.into();
    }
    found
}

/// What a commit would contain, from the tree that Git writes for it.
fn staged_by_git(repo: &Repo, on_disk: &BTreeMap<String, (Kind, String)>) -> BTreeMap<String, (Kind, String)> {
    let tree = repo.git(["write-tree"]);
    let listing = repo.git(["ls-tree", "-r", "-z", &tree]);
    let entry = |it: &str| {
        let (about, path) = it.split_once('\t').unwrap();
        let [mode, _, name] = about.split(' ').collect::<Vec<_>>()[..] else { panic!("{it}") };
        let kind = match mode {
            _ if on_disk.get(path).is_some_and(|it| it.0 == Kind::Absent) => Kind::Absent,
            "100755" => Kind::Executable,
            "120000" => Kind::Link,
            _ => Kind::File,
        };
        (path.to_owned(), (kind, name.to_owned()))
    };
    listing.split_terminator('\0').map(entry).collect()
}

fn try_one(seed: u64) {
    let mut dice = Dice(seed);
    let repo = Repo::new();
    let has_attributes = dice.once_in(3);
    if has_attributes {
        let known = ["* text=auto", "*.rs text", "*.log -text", "a eol=crlf", "b ident", "*.rs !text"];
        let lines: String = (0..3).map(|_| format!("{}\n", dice.pick(&known))).collect();
        repo.write(dice.pick(&[".gitattributes", "d/.gitattributes", ".git/info/attributes"]), &lines);
    }
    if dice.once_in(6) {
        repo.git(["config", "core.autocrlf", dice.pick(&["true", "input"])]);
    }
    if dice.once_in(4) {
        repo.write(".git/info/exclude", "b*\n!b.rs\n");
    }
    if dice.once_in(4) {
        repo.write("../home/.config/git/ignore", "*.log\nd/e/\n");
    }
    if dice.once_in(5) {
        repo.git(["config", "core.splitIndex", "true"]);
    }
    for _ in 0..3 {
        for _ in 0..20 {
            disturb(&repo, &mut dice);
        }
        let git = on_disk_by_git(&repo);
        let ours = |it: &Snapshot| -> BTreeMap<_, _> {
            let file = |(path, file): &(Vec<u8>, crate::snapshot::File)| {
                (String::from_utf8(path.clone()).unwrap(), (file.kind, file.content.to_hex(Format::Sha1)))
            };
            it.files.iter().map(file).collect()
        };
        let snapshot = repo.snapshot();
        assert_eq!(ours(&snapshot), git, "seed {seed}, on disk");
        let remembering = repo.worktree().remembering(repo.beside("names"));
        assert_eq!(ours(&remembering.snapshot().unwrap()), git, "seed {seed}, with a memory");
        assert_eq!(remembering.staged().unwrap().id(), repo.staged().id(), "seed {seed}, staged with a memory");
        assert_eq!(snapshot.changed_since().unwrap(), paths(&[]), "seed {seed}");
        if !has_attributes && repo.try_git(["config", "core.autocrlf"]) != Ok("true".into()) {
            assert_eq!(ours(&repo.staged()), staged_by_git(&repo, &git), "seed {seed}, staged");
        }
    }
}

#[test]
fn repositories_contain_what_git_says() {
    let count = rounds(12) as u64;
    std::thread::scope(|scope| {
        for part in 0..4 {
            scope.spawn(move || (0..count).filter(|it| it % 4 == part).for_each(try_one));
        }
    });
}
