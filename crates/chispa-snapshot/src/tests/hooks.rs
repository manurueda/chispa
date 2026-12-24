//! Inside of a real hook, where Git sets variables that would mislead us.

use super::cargo::tools;
use super::*;
use crate::{Environment, Key};

/// Where the hook writes what it sees. Only the hook below sets it.
const REPORT: &str = "CHISPA_TEST_REPORT";
/// Where the key is.
const STATE: &str = "CHISPA_TEST_STATE";

/// What the hook runs: this same program, with Git's variables. It is not a test.
#[test]
#[ignore = "only a hook runs it"]
fn what_the_hook_runs() {
    let Some(report) = std::env::var_os(REPORT) else { return };
    let look = |dir: &Path| {
        let worktree = Worktree::find(dir)?;
        let (staged, disk) = (worktree.staged()?, worktree.snapshot()?);
        let gap: Vec<_> = staged.difference(&disk).iter().map(|it| it.display().to_string()).collect();
        let tools = Environment::observe(dir, &Key::open(Path::new(&std::env::var_os(STATE).unwrap()))?)?;
        let names = [staged.id(), disk.id(), tools.id()].map(|it| it.to_string()).join("\n");
        Ok::<_, Error>(format!("{}\n{names}\n{}", worktree.root().display(), gap.join(" ")))
    };
    let here = std::env::current_dir().unwrap();
    let below = look(&here.join("src")).unwrap();
    assert_eq!(look(&here).unwrap(), below);
    let elsewhere = std::env::var_os("CHISPA_TEST_ELSEWHERE").map(|it| look(Path::new(&it)).unwrap());
    fs::write(report, [below, elsewhere.unwrap_or_default()].join("\n")).unwrap();
}

/// A repository whose hook writes down what `staged` and `snapshot` say.
fn watched() -> Repo {
    let mut repo = Repo::new();
    repo.write("src/lib.rs", "one\n");
    repo.write("src/other.rs", "one\n");
    repo.commit();
    let hook = repo.dir.join(".git/hooks/pre-commit");
    let program = std::env::current_exe().unwrap();
    let test = "tests::hooks::what_the_hook_runs";
    let script = format!("#!/bin/sh\nexec '{}' --exact {test} --ignored >&2\n", program.display());
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, script).unwrap();
    fs::set_permissions(&hook, Permissions::from_mode(0o755)).unwrap();
    let (report, state) = (repo.beside("report"), repo.beside("state"));
    repo.set(REPORT, &report);
    repo.set(STATE, &state);
    // The tools that run this test, because rustup knows nothing about the home of the repository.
    let path = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths([tools()].into_iter().chain(std::env::split_paths(&path))).unwrap();
    repo.set("PATH", Path::new(&path));
    repo
}

/// What the hook wrote down: the top directory, the names of the commit, of the disk and of the tools, and the files
/// that are not the same in the first two.
fn report(repo: &Repo) -> [String; 5] {
    let path = repo.beside("report");
    let report = fs::read_to_string(&path).expect("the hook did not run");
    fs::remove_file(path).unwrap();
    let lines: Vec<_> = report.lines().map(str::to_owned).chain([String::new(), String::new()]).take(5).collect();
    lines.try_into().unwrap()
}

/// The name of the tools, seen from outside of the hook, with the variables that whoever commits has.
fn name_of_tools(repo: &Repo) -> String {
    let key = Key::open(&repo.beside("state")).unwrap();
    Environment::observe_with(&repo.environment, &repo.dir, &key, true).unwrap().id().to_string()
}

/// The name of a commit, seen from a new clone where it is all that there is.
fn name_of_commit(repo: &Repo, commit: &str) -> String {
    let clone = repo.beside("fresh");
    repo.git(["clone", "-q", "--no-checkout", ".", clone.to_str().unwrap()]);
    let commit = repo.git(["rev-parse", commit]);
    repo.git_in(&clone, ["checkout", "-q", "--detach", &commit]);
    let name = repo.worktree_at(&clone).snapshot().unwrap().id().to_string();
    fs::remove_dir_all(clone).unwrap();
    name
}

#[test]
fn it_sees_the_commit_that_is_being_made() {
    let repo = watched();
    let commit = |arguments: &[&str], unstaged: &str| {
        let disk = repo.snapshot().id().to_string();
        let index = fs::read(repo.dir.join(".git/index")).unwrap();
        repo.run(&repo.dir, &[&["commit", "-q", "-m", "test"], arguments].concat()).unwrap();
        let seen = report(&repo);
        assert_eq!(seen[0], repo.dir.to_str().unwrap());
        assert_eq!(seen[1], name_of_commit(&repo, "HEAD"), "{arguments:?}");
        assert_eq!(seen[1], repo.worktree().committed().unwrap().id().to_string(), "{arguments:?}");
        assert_eq!(seen[2], disk, "{arguments:?}");
        assert_eq!(seen[3], name_of_tools(&repo), "{arguments:?}");
        assert_eq!(seen[4], unstaged, "{arguments:?}");
        index
    };
    repo.write("src/lib.rs", "two\n");
    repo.write("src/other.rs", "two\n");
    repo.git(["add", "src/lib.rs"]);
    commit(&[], "src/other.rs");

    repo.write("src/new.rs", "new\n");
    commit(&["-a"], "src/new.rs");

    repo.write("src/lib.rs", "three\n");
    repo.write("src/other.rs", "three\n");
    repo.git(["add", "src/other.rs", "src/new.rs"]);
    commit(&["src/lib.rs"], "src/new.rs src/other.rs");
    commit(&["--amend"], "");

    repo.write("src/lib.rs", "four\n");
    repo.write("src/other.rs", "four\n");
    commit(&["--amend", "--include", "src/lib.rs"], "src/other.rs");
    commit(&["--amend", "--only", "src/other.rs"], "");
}

#[test]
fn it_sees_one_piece_of_a_file() {
    let repo = watched();
    let lines = |first: &str, last: &str| format!("{first}\n{}{last}\n", "same\n".repeat(20));
    repo.write("src/lib.rs", &lines("one", "one"));
    repo.git(["commit", "-q", "--no-verify", "-a", "-m", "test"]);
    repo.write("src/lib.rs", &lines("two", "two"));
    repo.answer(&["commit", "-q", "-p", "-m", "test"], "y\nn\n");
    let seen = report(&repo);
    assert_eq!((&seen[1], &seen[4][..]), (&name_of_commit(&repo, "HEAD"), "src/lib.rs"));
}

#[test]
fn it_knows_how_the_last_commit_came_about() {
    let repo = Repo::new();
    repo.write("src/lib.rs", "one\n");
    repo.commit();
    let last = || repo.worktree().last_step().unwrap();
    assert_eq!(last().0, repo.git(["rev-parse", "HEAD"]));
    assert!(last().1.starts_with("commit (initial): "), "{}", last().1);
    repo.git(["commit", "-q", "--allow-empty", "--no-verify", "-m", "two"]);
    assert_eq!(last(), (repo.git(["rev-parse", "HEAD"]), "commit: two".into()));
    repo.git(["revert", "--no-edit", "HEAD~1"]);
    assert!(last().1.starts_with("revert: "), "{}", last().1);
}

#[test]
fn a_linked_worktree_and_a_command_with_its_own_settings_make_no_difference() {
    let mut repo = watched();
    let linked = repo.beside("linked");
    repo.git(["worktree", "add", "-q", "-b", "linked", linked.to_str().unwrap()]);
    let (one, other) = (linked.join("src/lib.rs"), linked.join("src/other.rs"));
    fs::write(&one, "linked\n").unwrap();
    fs::write(&other, "linked\n").unwrap();
    // The hook also asks about a repository that has nothing to do with the commit.
    let elsewhere = Repo::new();
    elsewhere.write("src/file", "elsewhere\n");
    repo.set("CHISPA_TEST_ELSEWHERE", &elsewhere.dir);
    for arguments in [["src/lib.rs", "--"], ["--all", "--"]] {
        let disk = repo.worktree_at(&linked).snapshot().unwrap().id().to_string();
        let excludes = "core.excludesFile=/dev/null";
        let command = ["-c", excludes, "-c", "core.autocrlf=input", "commit", "-q", "-m", "test"];
        repo.run(&linked, &[&command[..], &arguments[..]].concat()).unwrap();
        let text = fs::read_to_string(repo.beside("report")).unwrap();
        let seen = report(&repo);
        assert_eq!(seen[0], linked.to_str().unwrap());
        assert_eq!((&seen[1], &seen[2]), (&name_of_commit(&repo, "linked"), &disk));
        let about_elsewhere = [elsewhere.dir.to_str().unwrap(), &elsewhere.staged().id().to_string()].join("\n");
        assert!(text.contains(&about_elsewhere), "{text}");
    }
}
