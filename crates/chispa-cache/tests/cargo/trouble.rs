//! When several builds run at once, when one is killed, and when the cache itself is broken. A build may be
//! slower because of us, but it does not fail and it does not give anything wrong.

use std::fs::{self, File, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use chispa_cache::{Journal, Size, clear, size};

use crate::desk::{ALL, Compiled, Desk, files, wait_for};

#[test]
fn two_builds_at_once_compile_every_crate_once() {
    let desk = Desk::new();
    let worktrees = [desk.worktree("one"), desk.worktree("two"), desk.worktree("three")];
    let compiled = thread::scope(|scope| {
        let builds: Vec<_> = worktrees.iter().map(|it| scope.spawn(|| it.build("build -p tool"))).collect();
        Compiled::all(builds.into_iter().map(|it| it.join().unwrap()))
    });
    assert_eq!(compiled, ["build_script_build", "generated", "leaf", "mac", "mid", "tool"]);
    worktrees.iter().for_each(|it| drop(it.output("tool")));
}

#[test]
fn two_people_who_change_the_same_crate_do_not_wait_for_each_other() {
    let desk = Desk::new();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    one.build("build -p leaf");
    one.write("leaf/src/parser.rs", "pub fn largest(_: &[u64]) -> Option<u64> { None }\n");
    two.write("leaf/src/parser.rs", "pub fn largest(_: &[u64]) -> Option<u64> { Some(1) }\n");
    let (flag, both) = (desk.path("flag"), desk.path("both"));
    let mut slow = one.cargo("build -p leaf");
    // It is not over until the other one is.
    slow.env(
        "MEANWHILE",
        format!("touch '{}'; while [ ! -e '{}' ]; do sleep 0.05; done", flag.display(), both.display()),
    );
    thread::scope(|scope| {
        let slow = scope.spawn(|| one.run(slow));
        wait_for(|| flag.exists());
        assert_eq!(two.build("build -p leaf"), ["leaf"]);
        fs::write(both, "").unwrap();
        assert!(slow.join().unwrap().success);
    });
}

#[test]
fn a_build_that_is_killed_leaves_nothing_wrong_behind() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    let flag = desk.path("flag");
    let mut cargo = one.cargo("build");
    // Every compile stops for a moment at the end, so some of them are always halfway.
    cargo
        .env("MEANWHILE", format!("touch '{}'; sleep 0.3", flag.display()))
        .env("CHISPA_COMPILED", desk.path("killed"));
    let mut build = cargo.process_group(0).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    wait_for(|| flag.exists());
    thread::sleep(Duration::from_millis(200));
    // Everything it started goes with it, us included.
    assert!(Command::new("kill").args(["-KILL", "--", &format!("-{}", build.id())]).status().unwrap().success());
    build.wait().unwrap();

    let (started, two) = (Instant::now(), desk.worktree("two"));
    for worktree in [&one, &two] {
        worktree.build("build");
        worktree.output("app");
        assert_eq!(worktree.build("build"), [""; 0]);
    }
    assert!(started.elapsed() < Duration::from_secs(100), "nobody waits for the dead");
}

/// Starts a build, and kills Cargo when it is time, but nothing of what Cargo started. A tool with a time limit does
/// that.
fn abandon(desk: &Desk, mut cargo: Command, mut is_time: impl FnMut() -> bool) {
    let said = desk.path("abandoned.said");
    cargo.env("CHISPA_COMPILED", desk.path("abandoned")).stdout(Stdio::null()).stderr(File::create(&said).unwrap());
    let mut cargo = cargo.spawn().unwrap();
    wait_for(|| {
        let is_over = cargo.try_wait().unwrap().is_some();
        assert!(!is_over || is_time(), "Cargo ended by itself: {}", fs::read_to_string(&said).unwrap());
        is_time()
    });
    cargo.kill().unwrap();
    cargo.wait().unwrap();
}

/// Has the compiler of `mid` say with one file that it is done, and wait for another one before we know.
fn hold(desk: &Desk, cargo: &mut Command) {
    let [held, go] = ["held", "go"].map(|it| desk.path(it).display().to_string());
    let wait = format!("touch '{held}'; while [ ! -e '{go}' ]; do sleep 0.05; done");
    cargo.env("MEANWHILE", format!("test $0 != mid || {{ {wait}; }}"));
}

/// How many times a crate was asked for, and whoever asked has gone.
fn asked_for(desk: &Desk, name: &str) -> usize {
    Journal::new(&desk.path("cache")).entries().iter().filter(|it| it.what == name).count()
}

/// Cargo goes away while a crate is compiled, and the next build compiles it from other sources. `set` can change how
/// the first one starts.
fn leave_a_compiler(set: impl Fn(&Desk, &mut Command)) {
    // This one keeps the compiler waiting when it has read its sources.
    let macros = "use proc_macro::TokenStream;\n\n\
        #[proc_macro]\npub fn one(_: TokenStream) -> TokenStream {\n    \"1u64\".parse().unwrap()\n}\n\n\
        #[proc_macro]\npub fn forty(go: TokenStream) -> TokenStream {\n    \
        let go = go.to_string().replace('\"', \"\");\n    \
        std::fs::write(go.replace(\"go\", \"held\"), \"\").unwrap();\n    \
        while !std::path::Path::new(&go).exists() {\n        \
        std::thread::sleep(std::time::Duration::from_millis(10));\n    }\n    \"40u64\".parse().unwrap()\n}\n";
    let desk = Desk::with(&[("mac/src/lib.rs", macros)]);
    let one = desk.worktree("one");
    one.build("build -p tool");
    let forty = format!("mac::forty!({:?})", desk.path("go"));
    one.edit("mid/src/lib.rs", "mac::one!()", &forty);
    let mut cargo = one.cargo("build -p tool");
    set(&desk, &mut cargo);
    abandon(&desk, cargo, || desk.path("held").exists());
    one.edit("mid/src/lib.rs", &forty, "mac::one!()");
    assert_eq!(one.build("build -p tool"), [""; 0]);
    fs::write(desk.path("go"), "").unwrap();
    wait_for(|| asked_for(&desk, "mid") == 3);
    one.build("build -p tool");
    assert!(one.output("tool").starts_with("3 "));
}

#[test]
fn an_abandoned_compiler_does_not_write_over_the_next_build() {
    leave_a_compiler(|_, _| ());
}

/// Whoever starts us and waits stays there when Cargo goes.
#[test]
fn another_program_between_cargo_and_us_does_not_hide_that_cargo_is_gone() {
    leave_a_compiler(|desk, cargo| {
        let between = desk.program("between", "#!/bin/sh\n\"$US\" \"$@\"\nexit $?\n");
        cargo.env("US", env!("CARGO_BIN_EXE_chispa-rustc")).env("RUSTC_WRAPPER", between);
    });
}

/// A tool with a time limit can kill Cargo when that has just started us, and then we never see it.
#[test]
fn whoever_has_lost_cargo_before_it_begins_compiles_nothing() {
    // The first one becomes us, and the second one waits for us.
    for start in [r#"exec "$US" "$@""#, "\"$US\" \"$@\"\nexit $?"] {
        let desk = Desk::new();
        let one = desk.worktree("one");
        one.build("build -p tool");
        let us = desk.path("us");
        let kill = "kill -9 $PPID; while kill -0 $PPID 2> /dev/null; do sleep 0.05; done";
        let late = format!(
            "#!/bin/sh\ncase \" $* \" in *' --crate-name leaf '*) echo $$ > '{}'; {kill};; esac\n{start}\n",
            us.display()
        );
        let mut cargo = one.cargo("build -p tool");
        cargo.env("US", env!("CARGO_BIN_EXE_chispa-rustc")).env("RUSTC_WRAPPER", desk.program("late", &late));
        one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
        assert!(!one.run(cargo).success);
        let us = fs::read_to_string(us).unwrap();
        wait_for(|| !is_there(us.trim()));
        assert_eq!(asked_for(&desk, "leaf"), 1, "{start}");
    }
}

/// Whether there is a process with this number.
fn is_there(process: &str) -> bool {
    Command::new("kill").args(["-0", process]).stderr(Stdio::null()).status().unwrap().success()
}

/// The linker is a program of its own, and it can take longer than everything else. This one waits for a list of
/// symbols.
#[test]
#[cfg(target_os = "macos")]
fn an_abandoned_linker_does_not_write_over_the_next_build() {
    let desk = Desk::new();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    one.build("build -p tool");
    let list = desk.path("list").display().to_string();
    assert!(Command::new("mkfifo").arg(&list).status().unwrap().success());
    let is_linking = format!("pgrep -f '/ld .*{list}' > /dev/null");
    let mut cargo = one.cargo("build -p tool");
    cargo.env("CCC_OVERRIDE_OPTIONS", format!("+-Wl,-order_file,{list}"));
    one.edit("mac/src/lib.rs", "1u64", "2u64");
    abandon(&desk, cargo, || Command::new("sh").args(["-c", &is_linking]).status().unwrap().success());
    one.edit("mac/src/lib.rs", "2u64", "3u64");
    // If it is still there, it ends when the next one has just made the same library and we do not know yet.
    let end = format!("while {is_linking}; do : <> '{list}'; sleep 0.05; done");
    let mut cargo = one.cargo("build -p tool");
    cargo.env("MEANWHILE", format!("test $0 != mac || {{ {end}; }}"));
    assert!(one.run(cargo).success);
    two.edit("mac/src/lib.rs", "1u64", "3u64");
    two.build("build -p tool");
    for worktree in [&two, &one] {
        assert!(worktree.output("tool").starts_with("5 "));
    }
}

#[test]
fn what_is_there_after_cargo_is_gone_is_not_kept() {
    let desk = Desk::new();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    one.build("build -p tool");
    one.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    let mut cargo = one.cargo("build -p tool");
    hold(&desk, &mut cargo);
    abandon(&desk, cargo, || desk.path("held").exists());
    // Now there is another `mid` in its place, which goes with the first `leaf`.
    one.edit("leaf/src/lib.rs", "a.checked_add(b + 40)", "a.checked_add(b)");
    one.build("build -p tool");
    fs::write(desk.path("go"), "").unwrap();
    wait_for(|| asked_for(&desk, "mid") == 3);
    two.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    two.build("build -p tool");
    assert!(two.output("tool").starts_with("43 "));
}

#[test]
fn whoever_waits_for_the_same_and_is_abandoned_does_not_use_it() {
    let desk = Desk::new();
    let (one, two) = (desk.worktree("one"), desk.worktree("two"));
    two.build("build -p tool");
    for worktree in [&one, &two] {
        worktree.edit("leaf/src/lib.rs", "a.checked_add(b)", "a.checked_add(b + 40)");
    }
    let mut cargo = one.cargo("build -p tool");
    hold(&desk, &mut cargo);
    thread::scope(|scope| {
        let first = scope.spawn(|| one.run(cargo));
        wait_for(|| desk.path("held").exists());
        abandon(&desk, two.cargo("build -p tool"), || {
            let has_leaf = asked_for(&desk, "leaf") == 3;
            // Then it asks for `mid` at once.
            thread::sleep(Duration::from_secs(has_leaf.into()));
            has_leaf
        });
        two.edit("leaf/src/lib.rs", "a.checked_add(b + 40)", "a.checked_add(b)");
        two.build("build -p tool");
        fs::write(desk.path("go"), "").unwrap();
        assert!(first.join().unwrap().success);
    });
    // Whoever was abandoned has had time to notice.
    thread::sleep(Duration::from_secs(1));
    two.build("build -p tool");
    assert!(two.output("tool").starts_with("3 "));
}

#[test]
fn a_damaged_store_is_like_an_empty_one() {
    type Damage = fn(&PathBuf);
    let damages: [(&str, Damage); 4] = [
        ("cut short", |file| fs::write(file, &fs::read(file).unwrap()[..10]).unwrap()),
        ("one bit", |file| {
            let mut bytes = fs::read(file).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
            fs::write(file, bytes).unwrap();
        }),
        ("empty", |file| fs::write(file, "").unwrap()),
        ("deleted", |file| fs::remove_file(file).unwrap()),
    ];
    let desk = Desk::new();
    desk.worktree("one").build("build -p tool");
    for (at, (what, damage)) in damages.iter().enumerate() {
        for kind in ["blobs", "records"] {
            let damaged = files(desk.path("cache/store").join(kind));
            assert!(!damaged.is_empty(), "there is something to damage");
            for file in damaged {
                fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
                damage(&file);
            }
            let worktree = desk.worktree(&format!("{kind}-{at}"));
            let compiled = worktree.build("build -p tool");
            assert_eq!(compiled, ["build_script_build", "generated", "leaf", "mac", "mid", "tool"], "{what} {kind}");
            worktree.output("tool");
            // And that repaired it.
            assert_eq!(desk.worktree(&format!("{kind}-{at}-again")).build("build -p tool"), [""; 0], "{what} {kind}");
        }
    }
}

/// Whoever makes room can take a part of a result when somebody has just put the rest in its place.
#[test]
fn half_of_a_result_is_like_none() {
    let desk = Desk::new();
    desk.worktree("one").build("build -p tool");
    // A library comes after its metadata, and the objects of a program after the program.
    let is_second = |it: &PathBuf| fs::read(it).unwrap().starts_with(b"!<arch>");
    let seconds = || files(desk.path("cache/store/blobs")).into_iter().filter(is_second).collect::<Vec<_>>();
    let gone = seconds();
    gone.iter().for_each(|it| fs::remove_file(it).unwrap());
    let two = desk.worktree("two");
    assert_eq!(two.build("build -p tool"), ["generated", "leaf", "mid", "tool"]);
    two.output("tool");
    // On Linux the names of the objects in a library are others each time, so they are not the same files.
    assert_eq!(seconds().len(), gone.len(), "whoever compiled it has kept it again");
    assert_eq!(desk.worktree("three").build("build -p tool"), [""; 0]);
}

#[test]
fn without_a_place_for_the_store_cargo_works_as_ever() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    fs::write(desk.path("a-file"), "").unwrap();
    for place in [desk.path("a-file"), desk.path("a-file/below"), "/dev/null/x".into(), "relative".into()] {
        let mut cargo = one.cargo("build");
        cargo.env("CHISPA_CACHE_DIR", place);
        let built = one.run(cargo);
        assert!(built.success, "{}", built.said);
        assert_eq!(built.compiled, ALL);
        // Cargo says where each crate is, and Chispa has the tests that it runs work in a folder with its name.
        let said = built.said.replace(one.path.to_str().unwrap(), "");
        assert!(!said.contains("chispa"), "it is not the person's problem: {said}");
        one.output("app");
        fs::remove_dir_all(one.path.join("target")).unwrap();
    }
}

#[test]
fn what_nobody_uses_goes_when_there_is_too_much() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    one.build("build -p tool");
    one.edit("leaf/src/parser.rs", ".max()", ".min()");
    one.build("build -p tool");
    let old = [files(desk.path("cache/store/blobs")), files(desk.path("cache/edits/blobs"))].concat();
    let an_hour_ago = SystemTime::now() - Duration::from_secs(3600);
    for file in ["store/blobs", "store/records", "edits/blobs", "edits/records"]
        .iter()
        .flat_map(|it| files(desk.path("cache").join(it)))
    {
        File::open(file).unwrap().set_modified(an_hour_ago).unwrap();
    }
    let two = desk.worktree("two");
    two.write("leaf/src/parser.rs", "pub fn largest(_: &[u64]) -> Option<u64> {\n    None\n}\n");
    let mut cargo = two.cargo("build -p leaf");
    cargo.env("CHISPA_CACHE_LIMIT", "0");
    assert_eq!(two.run(&mut cargo).compiled, ["leaf"]);
    assert!(old.iter().all(|it| it.exists()), "it was not much");
    // What a worktree still has gives nothing back where files share their blocks.
    fs::remove_dir_all(one.path.join("target")).unwrap();
    // As if somebody had stored a lot since the last time.
    fs::write(desk.path("cache/grown"), [b'.'; 1000]).unwrap();
    two.edit("leaf/src/parser.rs", "None", "Some(1)");
    assert_eq!(two.run(&mut cargo).compiled, ["leaf"]);
    wait_for(|| !old.iter().any(|it| it.exists()));
    assert_eq!(fs::metadata(desk.path("cache/grown")).unwrap().len(), 0);
    two.edit("leaf/src/parser.rs", "Some(1)", "None");
    assert_eq!(two.build("build -p leaf"), [""; 0], "what is new stays");
}

/// Then nothing is stored, and what one worktree had too may be only here by now.
#[test]
fn whoever_finds_everything_has_somebody_look_too() {
    let desk = Desk::new();
    desk.worktree("one").build("build -p tool");
    let looked = File::create(desk.path("cache/looked")).unwrap();
    let long_ago = SystemTime::now() - Duration::from_secs(2 * 3600);
    looked.set_modified(long_ago).unwrap();
    assert_eq!(desk.worktree("two").build("build -p tool"), [""; 0]);
    wait_for(|| looked.metadata().unwrap().modified().unwrap() > long_ago + Duration::from_secs(3600));
}

#[test]
fn clearing_the_cache_bothers_nobody() {
    let desk = Desk::new();
    let (cache, is_over) = (desk.path("cache"), AtomicBool::new(false));
    let clear_all_the_time = || {
        let mut freed = 0;
        while !is_over.load(Ordering::Relaxed) {
            // On a very busy machine nobody gets to keep anything if it goes away all the time.
            if size(&cache).unwrap() != Size::default() {
                freed += clear(&cache).unwrap();
            }
            thread::sleep(Duration::from_millis(30));
        }
        freed
    };
    thread::scope(|scope| {
        let clearing = [scope.spawn(clear_all_the_time), scope.spawn(clear_all_the_time)];
        let builds = ["one", "two"].map(|name| {
            let worktree = desk.worktree(name);
            scope.spawn(move || {
                worktree.build("build");
                worktree.output("app");
                assert_eq!(worktree.build("build"), [""; 0]);
            })
        });
        let builds = builds.map(|it| it.join());
        is_over.store(true, Ordering::Relaxed);
        assert!(clearing.map(|it| it.join().unwrap()).iter().sum::<u64>() > 0);
        assert!(builds.iter().all(Result::is_ok));
    });
    clear(&cache).unwrap();
    assert_eq!(size(&cache).unwrap(), Size::default());
    let three = desk.worktree("three");
    assert_eq!(three.build("build -p tool"), ["build_script_build", "generated", "leaf", "mac", "mid", "tool"]);
    assert_eq!(desk.worktree("four").build("build -p tool"), [""; 0]);
}

#[test]
fn it_can_be_turned_off() {
    let desk = Desk::new();
    desk.worktree("one").build("build");
    let two = desk.worktree("two");
    let mut cargo = two.cargo("build");
    cargo.env("CHISPA_CACHE", "off");
    assert_eq!(two.run(cargo).compiled, ALL);
}

#[test]
fn errors_are_shown_every_time_and_never_kept() {
    let desk =
        Desk::with(&[("leaf/src/parser.rs", "pub fn largest(xs: &[u64]) -> Option<u64> {\n    xs.nothing()\n}\n")]);
    for name in ["one", "two"] {
        let worktree = desk.worktree(name);
        let built = worktree.run(worktree.cargo("build -p leaf"));
        assert!(!built.success);
        assert_eq!(built.compiled, ["leaf"]);
        assert!(built.said.contains("E0599") && built.said.contains("--> leaf/src/parser.rs:2:8"), "{}", built.said);
    }
}

#[test]
fn warnings_are_shown_in_every_worktree_as_the_compiler_shows_them() {
    let script = "fn main() {\n    println!(\"cargo::rerun-if-changed=build.rs\");\n    \
        let out = std::path::PathBuf::from(std::env::var_os(\"OUT_DIR\").unwrap());\n    \
        std::fs::write(out.join(\"table.rs\"), \"pub const TABLE: [u8; 2] = [1, 2];\\nfn generated() {}\\n\").unwrap();\n}\n";
    let desk = Desk::with(&[
        ("generated/build.rs", script),
        (
            "leaf/src/parser.rs",
            "pub fn largest(xs: &[u64]) -> Option<u64> {\n    \
             let unused = \"a line that is so long that not even half of it is shown in a narrow terminal\";\n    \
             xs.first().copied()\n}\n",
        ),
    ]);
    // The compiler draws them for a terminal, and cuts what does not fit.
    for (name, width, is_drawn) in [("one", "100", true), ("two", "100", false), ("three", "50", true)] {
        let worktree = desk.worktree(name);
        // Cargo has this for its own tests. Here there is no terminal.
        let draw = |mut cargo: Command| worktree.run(cargo.env("__CARGO_TEST_TTY_WIDTH_DO_NOT_USE_THIS", width));
        let ours = draw(worktree.cargo("build -p leaf -p generated"));
        let theirs = draw(worktree.plain_cargo("build -p leaf -p generated --target-dir target/plain"));
        let warnings = |said: &str| {
            let mut lines: Vec<_> =
                said.lines().filter(|it| !it.contains("Compiling") && !it.contains("Finished")).collect();
            lines.sort_unstable();
            lines.join("\n").replace("/target/plain/", "/target/")
        };
        // The hash in the directory of a build script depends on the target directory.
        let without_hashes =
            |said: &str| warnings(said).split('/').filter(|it| it.len() != 16).collect::<Vec<_>>().join("/");
        assert_eq!(without_hashes(&ours.said), without_hashes(&theirs.said), "{name}");
        assert!(ours.said.contains("unused variable") && ours.said.contains("function `generated` is never used"));
        assert_eq!(ours.compiled.has("leaf"), is_drawn, "{name}");
        // Cargo keeps them too, and shows them again when there is nothing to do.
        let again = draw(worktree.cargo("build -p leaf -p generated"));
        assert_eq!(warnings(&again.said), warnings(&ours.said));
    }
}

#[test]
fn everything_else_that_cargo_does_works() {
    let test = "#[test]\nfn adds() { assert_eq!(leaf::add(2, 2), 4); }\n";
    let desk = Desk::with(&[
        ("leaf/tests/adds.rs", test),
        ("leaf/examples/shows.rs", "fn main() { println!(\"{}\", leaf::add(1, 1)); }"),
    ]);
    for name in ["one", "two"] {
        let worktree = desk.worktree(name);
        for command in [
            "check --all-targets",
            "test",
            "build --release",
            "run -p leaf --example shows",
            "clippy",
            "doc --no-deps",
            "rustc -p tool -- -C link-arg=-s",
        ] {
            let built = worktree.run(worktree.cargo(command));
            assert!(built.success, "{command}: {}", built.said);
        }
    }
}

#[test]
fn nothing_of_ours_is_left_among_the_sources() {
    // Cargo has had folders with these two names for what it builds, and a project can have them too.
    let script = "fn main() {\n    let here = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap();\n    \
        println!(\"cargo::rustc-link-search=native={here}/deps\");\n}\n";
    let desk = Desk::with(&[
        ("leaf/examples/shows.rs", "fn main() { println!(\"{}\", leaf::add(1, 1)); }"),
        ("tool/build.rs", script),
        ("tool/deps/libz.a", "!<arch>\n"),
    ]);
    let worktree = desk.worktree("one");
    worktree.build("build --all-targets");
    let git =
        chispa_process::command("git").args(["status", "--porcelain"]).current_dir(&worktree.path).output().unwrap();
    assert_eq!(String::from_utf8(git.stdout).unwrap(), "?? Cargo.lock\n", "that one is Cargo's");
}
