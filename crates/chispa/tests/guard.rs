//! What may be committed and what may not, with the real command as a real hook.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use common::{Desk, LEAF, manifest_option};

/// A test that has a repository of its own, as the tests of any tool for Git do.
const USES_GIT: &str = r#"
use std::process::Command;

#[test]
fn a_repository_of_its_own() {
    let dir = std::env::temp_dir().join(format!("own-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git").args(args).current_dir(&dir).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "itself"]);
    git(&["config", "user.email", "itself@example.com"]);
    std::fs::write(dir.join("a file"), "").unwrap();
    git(&["add", "a file"]);
    git(&["commit", "-q", "-m", "its own"]);
    assert_eq!(git(&["log", "--format=%an: %s"]), "itself: its own\n");
}
"#;

#[test]
fn what_is_not_confirmed_is_not_committed() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    desk.breaks();
    let refused = desk.commit("wrong");
    let words = String::from_utf8(refused.stderr).unwrap();
    assert!(!refused.status.success() && words.contains("tests::adds"), "{words}");

    desk.is_right();
    desk.project.write("leaf/notes.txt", "a real change");
    let compiles = desk.json(&["check"]);
    assert_eq!((&compiles["verdict"], &compiles["may_commit"]), (&"confirmed_pass".into(), &false.into()));
    desk.chispa(&["test"]);
    assert!(desk.commit("right").status.success(), "it waits for the confirmation, and then it goes through");

    // What is added is not what is in the files: they work, and the commit would not.
    desk.breaks();
    assert!(desk.git(&["add", "-A"]).status.success());
    desk.is_right();
    desk.chispa(&["test"]);
    let partial = desk.git(&["commit", "-q", "-m", "not what was tested"]);
    let words = String::from_utf8(partial.stderr).unwrap();
    assert!(!partial.status.success() && words.contains("tests::adds"), "{words}");
    assert!(words.contains("different: leaf/src/lib.rs"), "it says which file is different: {words}");
}

/// Also when the guard has just heard it from stock Rust.
#[test]
fn a_program_reads_one_message_for_each_verdict_that_stops_a_commit() {
    let desk = Desk::new();
    desk.breaks();
    assert!(desk.git(&["add", "-A"]).status.success());
    for when in ["it asks", "it knows"] {
        let said = desk.chispa(&["guard", "--json"]);
        assert_eq!((said.code, said.out.lines().count()), (Some(1), 1), "{when}: {}", said.out);
    }
}

/// While a hook runs Git lets others add files, and then it commits those too.
#[test]
fn what_somebody_adds_while_the_guard_asks_is_not_committed_with_the_rest() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    desk.close_gate();
    let refused = thread::scope(|scope| {
        let commit = scope.spawn(|| desk.commit("one thing"));
        desk.until("stock Rust runs the tests", || desk.is_at_the_gate());
        desk.project.write("leaf/notes.txt", "another one");
        let added = desk.git(&["add", "-A"]);
        desk.open_gate();
        assert!(added.status.success());
        commit.join().unwrap()
    });
    let words = String::from_utf8(refused.stderr).unwrap();
    assert!(!refused.status.success() && words.contains("Commit again"), "{words}");
    assert!(desk.git(&["commit", "-q", "-m", "both"]).status.success(), "now it asks about both");
}

/// For these Git makes another index. The guard looks twice, and both times it has to be at that one.
#[test]
fn a_commit_of_some_files_is_only_about_those() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    desk.breaks();
    assert!(desk.git(&["add", "-A"]).status.success());
    desk.project.write(".gitignore", "/target\n/log\n");
    assert!(desk.git(&["commit", "-q", "-m", "one of them", ".gitignore"]).status.success(), "the other one is wrong");

    let refused = desk.git(&["commit", "-q", "-a", "-m", "all"]);
    let words = String::from_utf8(refused.stderr).unwrap();
    assert!(!refused.status.success() && words.contains("tests::adds"), "{words}");
    desk.project.write("leaf/src/lib.rs", &format!("{LEAF}// More.\n"));
    assert!(desk.git(&["commit", "-q", "-a", "-m", "all"]).status.success(), "nobody has added this, and `-a` does");
}

/// Some tests ask Git which files there are. In the copy that has to be what the commit has, and not what is staged:
/// for a commit of some files these are not the same.
#[test]
fn a_test_that_asks_git_for_the_files_hears_those_of_the_commit() {
    let desk = Desk::new();
    let test = "#[test]
fn git_has_what_is_named() {
    let names = std::fs::read_to_string(\"names.txt\").unwrap();
    let said = std::process::Command::new(\"git\").args([\"ls-files\", \"data\"]).output().unwrap();
    assert_eq!(String::from_utf8(said.stdout).unwrap(), names);
}
";
    desk.project.write("leaf/tests/names.rs", test);
    desk.project.write("leaf/names.txt", "data/one\n");
    desk.project.write("leaf/data/one", "");
    assert!(desk.commit("one").status.success());
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));

    desk.project.write("leaf/names.txt", "data/one\ndata/two\n");
    desk.project.write("leaf/data/two", "");
    assert!(desk.git(&["add", "-A"]).status.success());
    let refused = desk.git(&["commit", "-q", "-m", "without the other", "leaf/names.txt"]);
    let words = String::from_utf8(refused.stderr).unwrap();
    assert!(!refused.status.success() && words.contains("git_has_what_is_named"), "{words}");
    assert!(desk.git(&["commit", "-q", "-m", "both"]).status.success());

    desk.project.write("leaf/names.txt", "data/two\n");
    fs::remove_file(desk.project.root().join("leaf/data/one")).unwrap();
    let all = desk.git(&["commit", "-q", "-a", "-m", "nobody has said to Git that it is gone, and `-a` does"]);
    assert!(all.status.success(), "{}", String::from_utf8_lossy(&all.stderr));
}

/// Git says to its hooks in variables which repository, which files and whose commit it is about. With those, a test
/// that uses Git would work there, and change it.
#[test]
fn a_test_knows_nothing_of_the_commit_that_waits_for_it() {
    let desk = Desk::new();
    desk.project.write("leaf/tests/git.rs", USES_GIT);
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    assert!(desk.commit("here").status.success());
    // In another worktree Git says more.
    let other = desk.home.path().join("other");
    assert!(desk.git(&["worktree", "add", "-q", other.to_str().unwrap()]).status.success());
    let config = || fs::read_to_string(desk.project.root().join(".git/config")).unwrap();
    let before = config();
    let there = |args: &[&str]| succeeds(desk.command("git").arg("-C").arg(&other).args(args));
    fs::write(other.join("leaf/notes.txt"), "a real change").unwrap();
    there(&["add", "-A"]);
    there(&["-c", "user.name=a", "-c", "user.email=a@example.com", "commit", "-q", "-m", "there"]);
    assert_eq!((config(), there(&["log", "-1", "--format=%an: %s"])), (before, "a: there\n".into()));
}

/// The same for whoever asks in a hook of their own.
#[test]
fn whoever_asks_in_a_hook_hears_what_they_would_hear_in_their_shell() {
    let desk = Desk::new();
    desk.project.write("leaf/tests/git.rs", USES_GIT);
    let repository = desk.project.root().join(".git");
    let index = repository.join("index");
    let asks = |action: &str| {
        let mut chispa = desk.command("chispa");
        chispa.args([action, "--json"]).env("GIT_DIR", &repository).env("GIT_INDEX_FILE", &index);
        chispa.env("GIT_AUTHOR_NAME", "a").env("GIT_AUTHOR_EMAIL", "a@example.com").env("GIT_AUTHOR_DATE", "@1 +0000");
        serde_json::from_str::<serde_json::Value>(&succeeds(&mut chispa)).unwrap()
    };
    let before = fs::read(&index).unwrap();
    assert_eq!(asks("test")["verdict"], "provisional_pass");
    let known = asks("wait");
    assert_eq!((&known["verdict"], &known["alarms"]), (&"confirmed_pass".into(), &serde_json::json!([])), "{known}");
    assert_eq!(fs::read(&index).unwrap(), before);
}

#[test]
fn what_git_ignores_counts_for_a_commit_too() {
    let desk = Desk::new();
    desk.project.write(".gitignore", "/target\n/.env\n");
    desk.project.write(".env", "PORT=1");
    assert!(desk.git(&["add", "-A"]).status.success());
    assert_eq!(desk.chispa(&["test"]).code, Some(0));
    assert_eq!(desk.chispa(&["wait"]).code, Some(0));
    let guard = || {
        let said = desk.chispa(&["guard"]);
        assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
        said.err.contains("Asking stock Rust")
    };
    assert!(!guard(), "it is known");
    desk.project.write(".env", "PORT=2");
    assert!(guard(), "this is not");
    assert!(!guard());
}

/// Stock Rust answers about what there is around the source by then. Whoever has asked for the tests of one package
/// before that has not said that they are enough for it.
#[test]
fn what_comes_after_a_question_about_one_package_needs_every_test() {
    let desk = Desk::new();
    desk.project.write(".gitignore", "/target\n/.env\n");
    let test = "#[test]\nfn nothing_is_around() {\n    assert!(!std::path::Path::new(\"../.env\").exists());\n}\n";
    desk.project.write("leaf/tests/around.rs", test);
    desk.close_gate();
    assert!(desk.git(&["add", "-A"]).status.success());
    for question in [&["-p", "leaf", "--lib"][..], &["-p", "plain"]] {
        assert_eq!(desk.chispa(&[&["test"][..], question].concat()).code, Some(0));
    }
    let mut waits = desk.command("chispa");
    let mut waits = waits.arg("wait").stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    desk.until("stock Rust has both questions, and is busy with the first one", || {
        let diary = desk.diary();
        let last = diary.lines().rfind(|it| it.contains("\"started\"")).unwrap_or_default();
        last.contains("--lib") && last.contains("plain") && desk.is_at_the_gate()
    });
    desk.project.write(".env", "");
    desk.open_gate();
    assert!(waits.wait().unwrap().success());
    let said = desk.json(&["status"]);
    assert_eq!((&said["verdict"], &said["may_commit"]), (&"confirmed_pass".into(), &false.into()), "{said}");
    assert!(said["next"].as_str().unwrap().contains("nobody has asked"), "{said}");
    let ruling = desk.json(&["guard"]);
    assert!(ruling["may_commit"] == false && ruling.to_string().contains("nothing_is_around"), "{ruling}");
}

/// In a large repository somebody may only have the crate where they work. Whoever uses it is not there, and breaks.
#[test]
fn what_git_leaves_out_of_the_worktree_is_in_the_commit() {
    let desk = Desk::new();
    let manifest = |name: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    desk.project.write("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"3\"\n");
    // With some of the crates Cargo would write another one.
    desk.project.write(".gitignore", "/target\n/Cargo.lock\n");
    fs::remove_file(desk.project.root().join("Cargo.lock")).unwrap();
    desk.project.write("crates/one/Cargo.toml", &manifest("one"));
    desk.project.write("crates/one/src/lib.rs", "pub fn one() -> u64 {\n    1\n}\n");
    desk.project.write("crates/two/Cargo.toml", &(manifest("two") + "\n[dependencies]\none = { path = \"../one\" }\n"));
    desk.project.write("crates/two/src/lib.rs", "pub fn two() -> u64 {\n    2 * one::one()\n}\n");
    assert!(desk.commit("two crates").status.success());
    assert!(desk.git(&["sparse-checkout", "set", "--cone", "crates/one"]).status.success());
    assert!(!desk.project.root().join("crates/two").exists());
    assert!(desk.command("cargo").args(["generate-lockfile", "--offline"]).status().unwrap().success());
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));

    desk.project.write("crates/one/src/lib.rs", "pub fn uno() -> u64 {\n    1\n}\n");
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    let refused = desk.commit("another name");
    let words = String::from_utf8(refused.stderr).unwrap();
    assert!(!refused.status.success() && words.contains("cannot find function `one`"), "{words}");
    assert!(words.contains("Git leaves these out of your worktree: crates/two/Cargo.toml"), "{words}");
    desk.project.write("crates/one/src/lib.rs", "pub fn one() -> u64 {\n    3 - 2\n}\n");
    let committed = desk.commit("the same name");
    assert!(committed.status.success(), "{}", String::from_utf8_lossy(&committed.stderr));
}

/// Git was told not to look at a file, and somebody moves its module. On disk there is one, and a commit has both. When
/// the other one comes back in the copy, Cargo does not see it, because rustc had not read it. It is in a program,
/// because rustdoc reads a library again each time.
#[test]
fn nothing_that_somebody_hears_about_a_part_is_enough_for_a_commit() {
    let desk = Desk::new();
    let root = desk.project.root();
    desk.project.write("leaf/src/main.rs", "mod parts;\n\nfn main() {}\n");
    desk.project.write("leaf/src/parts.rs", "#[test]\nfn is_there() {}\n");
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    assert!(desk.commit("a module").status.success());
    assert!(desk.git(&["update-index", "--skip-worktree", "leaf/src/parts.rs"]).status.success());
    fs::create_dir(root.join("leaf/src/parts")).unwrap();
    fs::rename(root.join("leaf/src/parts.rs"), root.join("leaf/src/parts/mod.rs")).unwrap();
    assert!(desk.git(&["add", "-A"]).status.success());

    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    for command in [&["wait"][..], &["status"], &["test", "--engine", "stock"]] {
        let said = desk.json(command);
        assert_eq!((&said["verdict"], &said["may_commit"]), (&"confirmed_pass".into(), &false.into()), "{said}");
        assert!(said["next"].as_str().unwrap().ends_with("ask `chispa guard`."), "{said}");
    }
    let refused = desk.git(&["commit", "-q", "-m", "moved"]);
    let words = String::from_utf8(refused.stderr).unwrap();
    assert!(!refused.status.success() && words.contains("file for module `parts` found at both"), "{words}");
    let skipped = desk.git(&["commit", "-q", "--no-verify", "-m", "moved"]);
    let words = String::from_utf8(skipped.stderr).unwrap();
    assert!(skipped.status.success() && words.contains("has not confirmed"), "{words}");
}

/// Somebody keeps an edit for themselves, and told Git not to look at that file. What works here is in no commit.
#[test]
fn an_edit_that_git_does_not_see_is_in_no_commit() {
    let desk = Desk::new();
    let test = "#[test]\nfn they_agree() {\n    assert_eq!(include_str!(\"../notes.txt\"), \"yes\");\n}\n";
    desk.project.write("leaf/tests/notes.rs", test);
    desk.project.write("leaf/notes.txt", "no");
    assert!(desk.commit("notes").status.success());
    assert!(desk.git(&["update-index", "--assume-unchanged", "leaf/notes.txt"]).status.success());
    desk.project.write("leaf/notes.txt", "yes");
    assert!(desk.git(&["add", "-A"]).status.success());

    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    for command in ["wait", "status"] {
        let said = desk.json(&[command]);
        assert_eq!((&said["verdict"], &said["may_commit"]), (&"confirmed_pass".into(), &false.into()), "{said}");
        assert!(said["next"].as_str().unwrap().ends_with("ask `chispa guard`."), "{said}");
    }
    let refused = desk.chispa(&["guard"]);
    assert_eq!(refused.code, Some(1), "{}", refused.err);
    assert!(refused.err.contains("Your files are different: leaf/notes.txt"), "{}", refused.err);
    assert!(desk.git(&["update-index", "--no-assume-unchanged", "leaf/notes.txt"]).status.success());
    assert_eq!(desk.json(&["status"])["may_commit"], true);
}

/// Whoever told Git not to believe the disk about that has scripts that run here, and that nobody else can start.
#[test]
fn a_file_that_can_only_be_executed_here_lets_no_commit_through() {
    let desk = Desk::new();
    let test = "use std::os::unix::fs::PermissionsExt;

        #[test]
        fn somebody_can_execute_it() {
            assert_ne!(std::fs::metadata(\"tool.sh\").unwrap().permissions().mode() & 0o111, 0);
        }
";
    desk.project.write("leaf/tests/tool.rs", test);
    desk.project.write("leaf/tool.sh", "#!/bin/sh\n");
    let tool = desk.project.root().join("leaf/tool.sh");
    fs::set_permissions(tool, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(desk.git(&["config", "core.fileMode", "false"]).status.success());
    assert!(desk.git(&["add", "-A"]).status.success());

    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    let said = desk.json(&["wait"]);
    assert_eq!((&said["verdict"], &said["may_commit"]), (&"confirmed_pass".into(), &false.into()), "{said}");
    let refused = desk.chispa(&["guard"]);
    assert_eq!(refused.code, Some(1), "{}", refused.err);
    assert!(refused.err.contains("Your files are different: leaf/tool.sh"), "{}", refused.err);
    assert!(desk.git(&["update-index", "--chmod=+x", "leaf/tool.sh"]).status.success());
    assert_eq!(desk.json(&["status"])["may_commit"], true);
}

/// As in a partial clone. Git could ask a server for it, and it is not we who decide that.
#[test]
fn a_commit_that_nobody_has_whole_has_to_wait() {
    let desk = Desk::new();
    desk.project.write("leaf/notes.txt", "a real change");
    assert!(desk.commit("notes").status.success());
    assert!(desk.git(&["update-index", "--skip-worktree", "leaf/notes.txt"]).status.success());
    let name = String::from_utf8(desk.git(&["rev-parse", "HEAD:leaf/notes.txt"]).stdout).unwrap();
    let (folder, file) = name.trim().split_at(2);
    for file in ["leaf/notes.txt".into(), format!(".git/objects/{folder}/{file}")] {
        fs::remove_file(desk.project.root().join(file)).unwrap();
    }
    let ruling = desk.json(&["guard"]);
    assert_eq!(ruling["may_commit"], false, "{ruling}");
    let why = ruling["why"].as_str().unwrap();
    assert!(why.contains("leaf/notes.txt") && why.contains("partial clone"), "{why}");
}

/// Some programs refuse a key that others can read. Git does not know who can, and it was told not to look at the time
/// of such a change. So in a commit it is as on disk, and what stock Rust says there is about what there is on disk.
#[test]
fn who_can_read_a_file_counts_for_a_commit_too() {
    let desk = Desk::new();
    desk.project.write(
        "leaf/tests/key.rs",
        "use std::os::unix::fs::PermissionsExt;

        #[test]
        fn key() {
            let mode = std::fs::metadata(\"../key\").unwrap().permissions().mode();
            assert_eq!(format!(\"{:o}\", mode & 0o777), std::fs::read_to_string(\"../key\").unwrap());
        }
",
    );
    assert!(desk.git(&["config", "core.trustctime", "false"]).status.success());
    let permit = |mode| fs::set_permissions(desk.project.root().join("key"), fs::Permissions::from_mode(mode)).unwrap();
    for (wanted, ends, verdict) in [("600", 0, "confirmed_pass"), ("644", 1, "confirmed_fail")] {
        desk.project.write("key", wanted);
        permit(0o644);
        assert!(desk.git(&["add", "-A"]).status.success());
        permit(0o600);
        let said = desk.chispa(&["guard"]);
        assert_eq!(said.code, Some(ends), "{}{}", said.out, said.err);
        assert_eq!(desk.json(&["status"])["verdict"], verdict, "it wants {wanted}");
    }
}

/// A server does not stop writing because somebody commits.
#[test]
fn what_never_stays_still_keeps_nobody_from_committing() {
    let desk = Desk::new();
    desk.project.write(".gitignore", "/target\n/log\n");
    assert!(desk.git(&["add", "-A"]).status.success());
    let has_ended = AtomicBool::new(false);
    let said = thread::scope(|scope| {
        scope.spawn(|| {
            for line in 0.. {
                desk.project.write("log", &format!("line {line}"));
                thread::sleep(Duration::from_millis(5));
                if has_ended.load(Ordering::Relaxed) {
                    break;
                }
            }
        });
        let said = desk.chispa(&["guard"]);
        has_ended.store(true, Ordering::Relaxed);
        said
    });
    assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
}

#[test]
fn going_past_the_guard_leaves_a_trace() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    let trace = || desk.json(&["explain"])["unconfirmed_commits"].clone();
    desk.project.write("leaf/notes.txt", "a real change");
    assert!(desk.commit("right").status.success());
    assert!(desk.git(&["commit", "-q", "--amend", "--no-verify", "-m", "in other words"]).status.success());
    assert_eq!(trace(), serde_json::json!([]), "whoever skips it with something that is confirmed does no harm");

    desk.breaks();
    let skipped = desk.git(&["commit", "-q", "--no-verify", "-a", "-m", "wrong"]);
    let words = String::from_utf8(skipped.stderr).unwrap();
    assert!(skipped.status.success() && words.contains("has not confirmed"), "{words}");
    let commit = String::from_utf8(desk.git(&["rev-parse", "HEAD"]).stdout).unwrap();
    assert_eq!((trace().as_array().unwrap().len(), &trace()[0]["commit"]), (1, &commit.trim().into()));
    assert!(desk.chispa(&["explain"]).out.contains(&commit[..10]));

    assert!(desk.git(&["revert", "--no-edit", "HEAD"]).status.success());
    assert_eq!(trace().as_array().unwrap().len(), 1, "Git does not ask the guard about what it does by itself");
}

#[test]
fn tests_chosen_by_name_are_not_all_of_them() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    desk.breaks();
    let some = desk.json(&["test", "panics", "--engine", "stock"]);
    assert_eq!((&some["verdict"], &some["may_commit"]), (&"confirmed_pass".into(), &false.into()), "{some}");
    let refused = desk.commit("wrong");
    let words = String::from_utf8(refused.stderr).unwrap();
    assert!(!refused.status.success() && words.contains("tests::adds"), "{words}");
}

#[test]
fn nothing_goes_through_while_something_waits() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    desk.breaks();
    desk.close_gate();
    assert_eq!(desk.json(&["test", "-p", "plain", "--engine", "stock"])["may_commit"], true);
    desk.chispa(&["test", "-p", "leaf", "--lib", "--engine", "liar"]);
    let refused = thread::scope(|scope| {
        let commit = scope.spawn(|| desk.commit("wrong"));
        thread::sleep(Duration::from_secs(1));
        desk.open_gate();
        commit.join().unwrap()
    });
    let words = String::from_utf8(refused.stderr).unwrap();
    assert!(!refused.status.success() && words.contains("tests::adds"), "an engine said that it passes: {words}");
}

/// With the second commit it would find what it has left in the copy with the first one, also in the folder that Cargo
/// gives it for that. Whoever gets that commit does not have it.
#[test]
fn a_test_that_passes_the_second_time_lets_no_commit_through() {
    for folder in [common::LEFT, "env!(\"CARGO_TARGET_TMPDIR\")"] {
        let desk = Desk::new();
        assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
        desk.has_a_test_that_needs("itself", "itself", folder);
        for comment in ["", "// The first time it was refused.\n"] {
            desk.project.write("leaf/src/lib.rs", &format!("{LEAF}{comment}"));
            let refused = desk.commit("wrong");
            let words = String::from_utf8(refused.stderr).unwrap();
            assert!(!refused.status.success() && words.contains("tests/itself.rs"), "{folder}, {comment:?}: {words}");
        }
    }
}

/// Cargo goes on looking in the directories above, and those of the copy where stock Rust answers are of a person.
#[test]
fn the_tests_of_a_project_outside_say_nothing_about_a_commit() {
    let desk = Desk::new();
    desk.has_a_project_at_home("");
    // As where there is more than Rust, and each thing has a directory of its own.
    ["Cargo.toml", "Cargo.lock"].iter().for_each(|it| fs::remove_file(desk.project.root().join(it)).unwrap());
    desk.project.write(".gitignore", "target\n");
    desk.breaks();
    assert!(desk.git(&["add", "-A"]).status.success());
    let ruling = desk.json(&["guard"]);
    assert_eq!(ruling["may_commit"], false, "{ruling}");
    assert!(ruling["why"].as_str().unwrap().contains("no Cargo.toml at the top"), "{ruling}");

    // Whoever says where the project is has asked for all of its tests.
    desk.is_right();
    let said = desk.chispa(&["test", manifest_option(), "leaf/Cargo.toml"]);
    assert_eq!(said.code, Some(0), "{}{}", said.out, said.err);
    assert!(desk.git(&["add", "-A"]).status.success());
    let ruling = desk.json(&["guard"]);
    assert_eq!(ruling["may_commit"], true, "{ruling}");
}

/// Also if stock Rust has run every test that somebody else asked about, and they pass.
#[test]
fn what_nobody_can_tell_is_not_committed() {
    let desk = Desk::new();
    desk.needs_something_huge();
    assert!(desk.git(&["add", "-A"]).status.success());
    assert_eq!(desk.json(&["test", "-p", "plain", "--engine", "stock"])["may_commit"], true);
    assert_eq!(desk.json(&["test", "-p", "leaf"])["verdict"], "provisional_pass");
    let ruling = desk.json(&["guard"]);
    assert_eq!(ruling["may_commit"], false, "{ruling}");
    assert!(ruling["why"].as_str().unwrap().contains("huge"), "{ruling}");
}

/// Also if there is no verdict to blame.
#[test]
fn a_program_hears_from_the_guard_whether_it_may_commit() {
    let desk = Desk::new();
    assert_eq!(desk.json(&["guard"]), serde_json::json!({ "schema": 1, "may_commit": true }));
    desk.project.write("leaf/Cargo.toml", "this is no manifest");
    assert!(desk.git(&["add", "-A"]).status.success());
    let ruling = desk.json(&["guard"]);
    assert!(ruling["may_commit"] == false && ruling["why"].is_string(), "{ruling}");
}

#[test]
fn a_command_that_makes_no_sense_is_nobodys_problem() {
    let desk = Desk::new();
    assert_eq!(desk.chispa(&["guard", "install"]).code, Some(0));
    desk.project.write("leaf/notes.txt", "a real change");
    assert_eq!(desk.chispa(&["test", "-p", "tpyo"]).code, Some(101));
    assert_eq!(desk.json(&["test"])["verdict"], "provisional_pass");
    assert_eq!(desk.json(&["status"])["command"]["args"], serde_json::json!(["test"]));
    let known = desk.json(&["wait"]);
    assert_eq!(known["verdict"], "confirmed_pass", "{known}");
    assert!(desk.commit("right").status.success());
}

fn succeeds(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}
