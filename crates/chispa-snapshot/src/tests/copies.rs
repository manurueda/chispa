//! What is in a copy, whatever people do to a repository and tests to the copy of it.
//!
//! `CHISPA_TEST_ROUNDS` makes them try more, and `CHISPA_SEED` others.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::thread;
use std::time::{Duration, SystemTime};

use chispa_vandal::{Dice, seed};

use super::random::{DIRECTORIES, disturb, file, rounds, some_repository, text};
use super::shadow::{Tree, seen, tree};
use super::*;
use crate::Shadow;
use crate::content::Format;
use crate::ignored::translate;
use crate::snapshot::Kind;

/// What [`tree`] says of a link and of a directory with nothing in it, in the place of permissions.
pub(super) const LINK: u32 = 1;
const EMPTY: u32 = 0;

/// Takes away whatever is in the way of a file, and makes the directories that it needs.
fn clear(top: &Path, path: &Path) {
    let is_directory = |it: &Path| fs::symlink_metadata(it).is_ok_and(|it| it.is_dir());
    let above: Vec<_> = path.ancestors().skip(1).take_while(|it| *it != top).collect();
    for it in above.into_iter().rev().filter(|it| !is_directory(it)) {
        _ = fs::remove_file(it);
        _ = fs::create_dir(it);
    }
    _ = if is_directory(path) { fs::remove_dir_all(path) } else { fs::remove_file(path) };
}

/// Does something to a copy, as tests and builds do, and says where. What it cannot do, because of what it has done
/// before, it does not.
fn spoil(copy: &Path, original: &Path, dice: &mut Dice) -> PathBuf {
    let directory = dice.pick(&DIRECTORIES[1..]).trim_end_matches('/');
    let name = PathBuf::from(if dice.once_in(4) { directory.into() } else { file(dice) });
    let path = copy.join(&name);
    let mut above = path.ancestors().take_while(|it| *it != copy);
    let is_there = above.all(|it| fs::symlink_metadata(it).is_ok_and(|it| !it.is_symlink()));
    match dice.roll(8) {
        0 | 1 => {
            clear(copy, &path);
            _ = fs::write(path, text(dice));
        }
        2 if is_there => {
            // The size stays as it was.
            _ = fs::read(&path).and_then(|it| fs::write(&path, vec![b'x'; it.len()]));
        }
        3 if is_there => clear(copy, &path),
        4 if is_there => {
            let mode = *dice.pick(&[&0, &0o444, &0o500, &0o755]);
            _ = fs::set_permissions(path, Permissions::from_mode(mode));
        }
        5 => {
            clear(copy, &path);
            _ = symlink(dice.pick(&[Path::new("a"), original, &original.join(&name)]), path);
        }
        6 => {
            clear(copy, &path);
            _ = fs::create_dir(&path);
            _ = dice.once_in(2).then(|| fs::write(path.join("left"), "by a test\n"));
        }
        _ => {
            let path = copy.join("left/over/file");
            clear(copy, &path);
            _ = fs::write(path, "by a test\n");
        }
    }
    name
}

/// What the links of a copy lead to in it now. If one of them changes, what is behind it gets another date.
fn behind_links(copy: &Path) -> Vec<PathBuf> {
    let Ok(top) = fs::canonicalize(copy) else { return Vec::new() };
    let links = tree(copy).into_iter().filter(|it| it.1.0 == LINK);
    let places = links.filter_map(|(link, _)| fs::canonicalize(copy.join(link)).ok());
    places.filter_map(|it| Some(it.strip_prefix(&top).ok()?.to_path_buf())).collect()
}

/// What Git would write for a commit made now.
fn committed(repo: &Repo) -> Tree {
    let (index, place) = (repo.beside("another index"), repo.beside("committed"));
    let git = repo.asked([("GIT_INDEX_FILE", &index)]);
    git.ask(&repo.dir, ["read-tree", &repo.git(["write-tree"])]).unwrap();
    fs::create_dir(&place).unwrap();
    git.ask(&repo.dir, ["checkout-index", "--all", &format!("--prefix={}/", place.display())]).unwrap();
    let mut files = tree(&place);
    files.remove(Path::new(""));
    fs::remove_dir_all(place).unwrap();
    fs::remove_file(index).unwrap();
    files
}

/// What is on disk in the place of what Git would write there in another way than it stores it. If it takes the two for
/// the same, a copy may have either.
fn converted(repo: &Repo, committed: &Tree) -> Tree {
    let list = |command: &[&str]| -> Vec<String> {
        let listing = repo.asked([]).ask(&repo.dir, command.to_vec()).unwrap();
        String::from_utf8(listing).unwrap().split_terminator('\0').map(Into::into).collect()
    };
    let has_changed: BTreeSet<_> = list(&["diff-files", "--name-only", "-z"]).into_iter().collect();
    let mut here = tree(&repo.dir);
    // `100644 name 0<tab>path`.
    for entry in list(&["ls-files", "--stage", "-z"]) {
        let (about, path) = entry.split_once('\t').unwrap();
        let name = committed.get(Path::new(path)).map(|it| Format::Sha1.name_bytes(&it.1).to_hex(Format::Sha1));
        let is_as_stored = name.as_deref() == about.split(' ').nth(1);
        // Those may have an `$Id$`, and Git has to read them to know it.
        let may_have_name = Path::new(path).ends_with("b");
        if has_changed.contains(path) || is_as_stored && !may_have_name {
            here.remove(Path::new(path));
        }
    }
    here
}

/// What has to be in a copy.
fn wanted(repo: &Repo, copy: &Path, is_staged: bool) -> Tree {
    let listing = repo.asked([]).ask(&repo.dir, ["ls-files", "-z", "-o", "-i", "--exclude-standard"]).unwrap();
    let ignored: BTreeSet<_> = listing.split(|it| *it == 0).map(|it| Path::new(OsStr::from_bytes(it))).collect();
    let mut wanted = if is_staged { committed(repo) } else { Tree::new() };
    let committed: BTreeSet<_> = wanted.keys().cloned().collect();
    for (path, (mode, mut content)) in tree(&repo.dir) {
        let is_ignored = ignored.contains(&*path);
        // Git only says that there is one.
        let is_of_others = path.iter().any(|it| it == "repository");
        // Of what Git does not know, there is what is on disk, unless a commit has something else there.
        let is_known = is_staged && !is_ignored && !is_of_others && mode != EMPTY;
        if is_known || committed.iter().any(|it| it.starts_with(&path) || path.starts_with(it)) {
            continue;
        }
        if is_ignored && mode == LINK {
            let target = translate(&repo.dir, copy, &path, Path::new(OsStr::from_bytes(&content)));
            content = target.into_os_string().into_encoded_bytes();
        }
        wanted.insert(path, (mode, content));
    }
    wanted
}

fn try_one(seed: u64) {
    let mut dice = Dice(seed);
    let (repo, _) = some_repository(&mut dice);
    let goes_by_git = dice.once_in(4);
    if goes_by_git {
        repo.git(["config", "core.fileMode", "false"]);
    }
    let mut copy = Shadow::open(&repo.beside("copies"), &repo.worktree()).unwrap();
    let root = copy.root().to_path_buf();
    // Nobody can ask about what is in a folder that a test has closed.
    let time = |path: &Path| fs::symlink_metadata(root.join(path)).ok().map(|it| it.modified().unwrap());
    // What a build has seen, and when.
    let mut last: Option<(Tree, BTreeMap<PathBuf, Option<SystemTime>>, SystemTime)> = None;
    for round in 0..8 {
        (0..dice.roll(12)).for_each(|_| disturb(&repo, &mut dice));
        let mut behind = behind_links(&root);
        let mut spoiled = Vec::new();
        for _ in 0..dice.roll(5) {
            spoiled.push(spoil(&root, &repo.dir, &mut dice));
            // Each time, because the next one may close the folder of a link, and then nobody sees where it leads.
            behind.extend(behind_links(&root));
        }
        let is_staged = dice.once_in(3);
        let name = format!("seed {seed}, round {round}, staged: {is_staged}");
        let take = || if is_staged { repo.staged() } else { repo.snapshot() };
        let older = take();
        (0..dice.roll(3)).for_each(|_| disturb(&repo, &mut dice));
        let now = take();
        // If the files are the same, an older one does too, once it has looked at what is around them.
        let snapshot = if older.id() == now.id() { older.with_what_is_around().unwrap() } else { now };
        let mut wanted = wanted(&repo, &root, is_staged);
        let on_disk = tree(&repo.dir);
        // Nobody else may do anything with it, but perhaps execute it.
        let is_private = |mode: u32| mode & 0o066 == 0;
        let is_closed = |path: &Path| on_disk.get(path).is_some_and(|it| it.0 > LINK && is_private(it.0));
        let here = if is_staged { converted(&repo, &wanted) } else { Tree::new() };
        let original = seen(&repo.dir);
        copy.update(&snapshot).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(seen(&repo.dir), original, "{name}: it has changed the original");
        behind.extend(behind_links(&root));
        let now = tree(&root);
        for (path, (_, content)) in &mut wanted {
            if let (Some((_, there)), Some((_, here))) = (now.get(path), here.get(path))
                && there == here
            {
                content.clone_from(here);
            }
        }
        for (path, (mode, content)) in &wanted {
            let (is_mode, is_content) = now.get(path).map_or((false, false), |(it, there)| {
                // A commit only says whether a file can be executed. Who can read it is as on disk.
                let is_like = || it & 0o100 == mode & 0o100 && is_private(*it) == is_closed(path);
                let is_mode = if is_staged && *mode > LINK { is_like() } else { it == mode };
                // Then the disk may not know who can execute it, and `random` says when that is so.
                let is_mode = is_mode || goes_by_git && *mode > LINK && !is_staged && it & !0o111 == mode & !0o111;
                (is_mode, there == content)
            });
            assert!(is_mode && is_content, "{name}: {path:?} is {:?} and not {:?}", now.get(path), (mode, content));
        }
        let more: Vec<_> = now.keys().filter(|it| !wanted.contains_key(*it)).collect();
        assert!(more.is_empty(), "{name}: a test has left {more:?} there");
        if !is_staged {
            let status = |dir: &Path| repo.run(dir, &["status", "--porcelain", "--untracked-files=all"]).unwrap();
            assert_eq!(status(&root), status(&repo.dir), "{name}");
        }

        // What Git would write there, nobody has seen. So nobody knows that it is the same, and it is written again.
        let is_unseen = |path: &Path| {
            let of_path = snapshot.files.iter().find(|it| it.0 == path.as_os_str().as_bytes());
            of_path.is_some_and(|it| matches!(it.1.kind, Kind::Unseen | Kind::UnseenExecutable))
        };
        for (path, (mode, content)) in wanted.iter().filter(|it| it.1.0 != EMPTY) {
            let Some((before, times, moment)) = &last else { break };
            let is_same = before.get(path).is_some_and(|it| it.1 == *content && (it.0 == LINK) == (*mode == LINK));
            let is_spoiled = spoiled.iter().any(|it| it.starts_with(path) || path.starts_with(it));
            let is_spoiled = is_spoiled || behind.iter().any(|it| path.starts_with(it));
            assert!(
                is_same || time(path) > Some(*moment),
                "{name}: a build would not see that {path:?} is another one"
            );
            let may_be_new = !is_same || is_spoiled || is_unseen(path);
            assert!(may_be_new || time(path) == times[path], "{name}: nothing has happened to {path:?}");
        }
        // A clock that moves in steps has to be in another one before and after this.
        thread::sleep(Duration::from_millis(10));
        let times = now.keys().map(|it| (it.clone(), time(it))).collect();
        last = Some((now, times, SystemTime::now()));
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_copy_is_the_source_whatever_has_happened() {
    let (first, count) = (seed(0), rounds(8) as u64);
    thread::scope(|scope| {
        for part in 0..4 {
            scope.spawn(move || (0..count).filter(|it| it % 4 == part).for_each(|it| try_one(first + it)));
        }
    });
}
