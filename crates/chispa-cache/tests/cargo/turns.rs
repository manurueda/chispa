//! All the builds of a machine together run no more compilers than it has room for.
//!
//! Here the machine is the cache of a test, and the test is a build among others.

use std::fs;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::thread;
use std::time::Duration;

use chispa_cache::{PRIORITY_VARIABLE, permits};
use chispa_permits::{Capacity, Permit, Priority, Request, Turn};

use crate::desk::{Desk, wait_for};

/// Takes all the cores but some, as another build would.
fn take_all_but(cores: u32, desk: &Desk) -> Permit {
    let all = Capacity::here(0).unwrap().cores;
    let request =
        Request { name: "all".into(), client: 1, cores: all - cores, bytes: Some(0), priority: Priority::Answer };
    match permits(&desk.path("cache")).unwrap().ask(request, Duration::ZERO).unwrap() {
        Turn::Now(permit) => permit,
        Turn::NotYet(_) => panic!("nobody else is here"),
    }
}

/// A library as Cargo asks for it, which can be shared.
fn library(desk: &Desk, name: &str) -> Command {
    let (cache, out_dir) = (desk.path("cache"), desk.path("repository/target/debug/deps"));
    [&cache, &out_dir].into_iter().for_each(|it| fs::create_dir_all(it).unwrap());
    desk.rustc(&format!(
        "--crate-name {name} --edition=2021 leaf/src/lib.rs --error-format=json --json=artifacts --crate-type lib \
         --emit=dep-info,metadata,link -C metadata=1 --out-dir {}",
        out_dir.display()
    ))
}

/// The same library in words that we do not share, because they hide what the compiler reads.
fn unshared(desk: &Desk, name: &str) -> Command {
    let mut command = library(desk, name);
    command.arg("--emit=obj");
    command
}

/// A program that is not the same in any two worktrees, because each one has its own edits.
fn program(desk: &Desk, worktree: &str) -> Command {
    let out_dir = desk.path("repository/target").join(worktree).join("deps");
    fs::create_dir_all(&out_dir).unwrap();
    desk.write("tool.rs", "fn main() {}\n");
    desk.rustc(&format!(
        "--crate-name tool --edition=2021 tool.rs --error-format=json --json=artifacts --crate-type bin \
         --emit=dep-info,link -C metadata=1 --cfg {worktree} --out-dir {}",
        out_dir.display()
    ))
}

fn unshared_program(desk: &Desk, worktree: &str) -> Command {
    let mut command = program(desk, worktree);
    command.arg("--emit=obj");
    command
}

/// A shell in the place of Cargo, which starts a command line as `script` says.
fn build(desk: &Desk, script: &str, command: &Command) -> Command {
    let mut build = Command::new("/bin/sh");
    build.args(["-c", script, "build"]).arg(command.get_program()).args(command.get_args());
    build.envs(command.get_envs().filter_map(|(name, value)| Some((name, value?))));
    build.current_dir(desk.path("repository"));
    build
}

/// Something that does not end by itself. When this goes, so does all that it started.
struct Endless(Child);

impl Endless {
    fn start(desk: &Desk, mut command: Command) -> Self {
        let flag = desk.path("endless");
        command.env("MEANWHILE", format!("touch '{}'; sleep 100", flag.display()));
        let endless = Self(command.process_group(0).spawn().unwrap());
        wait_for(|| flag.exists());
        endless
    }
}

impl Drop for Endless {
    fn drop(&mut self) {
        Command::new("kill").args(["-KILL", "--", &format!("-{}", self.0.id())]).status().unwrap();
        self.0.wait().unwrap();
    }
}

/// How many are waiting for their turn.
fn waiting(desk: &Desk) -> usize {
    let claims = permits(&desk.path("cache")).unwrap().claims().unwrap();
    claims.iter().filter(|it| !it.is_held()).count()
}

fn compiled(desk: &Desk) -> Vec<String> {
    let log = fs::read_to_string(desk.path("compiled")).unwrap_or_default();
    log.lines().filter(|it| *it != "___").map(str::to_owned).collect()
}

#[test]
fn many_at_once_never_run_more_compilers_than_there_is_room_for() {
    let desk = Desk::new();
    let _others = take_all_but(2, &desk);
    let names: Vec<_> = (0..10).map(|it| format!("leaf{it}")).collect();
    let started = names.iter().enumerate().map(|(at, name)| {
        let mut command = if at % 2 == 0 { library(&desk, name) } else { unshared(&desk, name) };
        command.env("MEANWHILE", "sleep 0.2; echo - >> \"$CHISPA_COMPILED\"").spawn().unwrap()
    });
    for mut wrapper in started.collect::<Vec<_>>() {
        assert!(wrapper.wait().unwrap().success());
    }
    let (mut now, mut most, log) = (0, 0, compiled(&desk));
    for line in &log {
        now = if line == "-" { now - 1 } else { now + 1 };
        most = most.max(now);
    }
    assert!(most <= 2, "{most} at once: {log:?}");
    assert!(names.iter().all(|it| log.contains(it)), "{log:?}");
}

#[test]
fn nobody_waits_for_ever_for_one_that_is_killed() {
    for command in [library, unshared] {
        let desk = Desk::new();
        let _others = take_all_but(0, &desk);
        let mut endless = Endless::start(&desk, command(&desk, "endless"));
        let mut next = command(&desk, "next").spawn().unwrap();
        thread::sleep(Duration::from_millis(500));
        assert!(next.try_wait().unwrap().is_none(), "there is no room for it");
        assert_eq!(compiled(&desk), ["endless"]);
        // Its compiler goes on, but there is nobody left to say so.
        endless.0.kill().unwrap();
        assert!(next.wait().unwrap().success());
        assert_eq!(compiled(&desk), ["endless", "next"]);
    }
}

/// Nobody knows how much memory it takes, so all of them at once could be far too much.
#[test]
fn many_worktrees_wait_until_one_of_them_has_linked_a_new_program() {
    for program in [program, unshared_program] {
        let desk = Desk::new();
        let mut first = Endless::start(&desk, program(&desk, "first"));
        // One ends, and those that come after it do not.
        let one_ends = "if grep -q - \"$CHISPA_COMPILED\"; then sleep 100; else echo - >> \"$CHISPA_COMPILED\"; fi";
        let _others = ["second", "third", "fourth"].map(|worktree| {
            let mut command = program(&desk, worktree);
            Endless(command.env("MEANWHILE", one_ends).process_group(0).spawn().unwrap())
        });
        thread::sleep(Duration::from_millis(500));
        assert_eq!(compiled(&desk), ["tool"], "the others wait for the first");
        first.0.kill().unwrap();
        // Another one is the first now. When it ends the others know what it takes, and nobody waits for anybody.
        wait_for(|| compiled(&desk).len() == 5);
        assert_eq!(compiled(&desk), ["tool", "tool", "-", "tool", "tool"]);
    }
}

/// In one build, all the build scripts are called the same.
#[test]
fn programs_of_two_packages_with_the_same_name_do_not_wait_for_each_other() {
    for program in [program, unshared_program] {
        let desk = Desk::new();
        let of = |package: &str| {
            let mut command = program(&desk, package);
            command.env("CARGO_PKG_NAME", package);
            command
        };
        let _first = Endless::start(&desk, of("first"));
        let mut second = of("second").spawn().unwrap();
        wait_for(|| second.try_wait().unwrap().is_some_and(|it| it.success()));
    }
}

#[test]
fn what_compiles_nothing_waits_for_nobody() {
    let desk = Desk::new();
    assert!(library(&desk, "leaf").status().unwrap().success());
    let _others = take_all_but(0, &desk);
    let _ours = Endless::start(&desk, library(&desk, "endless"));
    let print = "--print=native-static-libs --crate-name ___ --crate-type lib leaf/src/lib.rs";
    for mut quick in [library(&desk, "leaf"), desk.rustc("-vV"), desk.rustc("--explain E0599"), desk.rustc(print)] {
        assert!(quick.status().unwrap().success(), "{quick:?}");
    }
    assert_eq!(compiled(&desk), ["leaf", "endless"]);
}

#[test]
fn what_is_urgent_does_not_wait_for_what_is_not() {
    let desk = Desk::new();
    let others = take_all_but(0, &desk);
    let start = |priority| library(&desk, "leaf").env(PRIORITY_VARIABLE, priority).spawn().unwrap();
    let mut background = [1, 2].map(|_| start("background"));
    // One of them waits for its turn, and the other one for the first.
    wait_for(|| waiting(&desk) == 1);
    thread::sleep(Duration::from_millis(200));
    let mut urgent = start("awaited");
    wait_for(|| urgent.try_wait().unwrap().is_some_and(|it| it.success()));
    assert!(background.iter_mut().all(|it| it.try_wait().unwrap().is_none()));
    drop(others);
    assert!(background.iter_mut().all(|it| it.wait().unwrap().success()));
    assert_eq!(compiled(&desk), ["leaf"], "what somebody else did in the meantime counts");
}

#[test]
fn what_nobody_waits_for_any_more_is_not_compiled() {
    let desk = Desk::new();
    let _others = take_all_but(0, &desk);
    // Two compiles, and room for one.
    let two = "\"$@\" -Cextra-filename=1 & \"$@\" -Cextra-filename=2 & wait";
    let mut build = Endless::start(&desk, build(&desk, two, &library(&desk, "part")));
    wait_for(|| waiting(&desk) == 1);
    build.0.kill().unwrap();
    wait_for(|| waiting(&desk) == 0);
    assert_eq!(compiled(&desk), ["part"]);
}

/// It writes in the target directory, where the next build does.
#[test]
fn what_links_or_is_not_shared_ends_with_the_cargo_that_wanted_it() {
    for command in [program, unshared, unshared_program] {
        let desk = Desk::new();
        let mut build = Endless::start(&desk, build(&desk, "\"$@\" & wait", &command(&desk, "part")));
        build.0.kill().unwrap();
        build.0.wait().unwrap();
        // All that it has started is in its group.
        let group = format!("-{}", build.0.id());
        let is_there = || Command::new("kill").args(["-0", "--", &group]).output().unwrap().status.success();
        wait_for(|| !is_there());
        // macOS stops finding a process a moment before it takes its locks away.
        wait_for(|| permits(&desk.path("cache")).unwrap().claims().unwrap().is_empty());
    }
}

#[test]
fn without_permits_it_compiles_as_ever() {
    let desk = Desk::new();
    fs::write(desk.path("cache/permits"), "a file").unwrap();
    fs::create_dir(desk.path("cache/peaks")).unwrap();
    let one = desk.worktree("one");
    one.build("build");
    one.output("app");
}

#[test]
fn the_compiler_gets_the_threads_that_it_may_use() {
    let desk = Desk::new();
    let one = desk.worktree("one");
    // Cargo says which files the threads come from, and they have to be open.
    let is_there = "files=${CARGO_MAKEFLAGS##*auth=}; files=${files%% *}; \
        test -p /dev/fd/${files%,*} && test -p /dev/fd/${files#*,}";
    let mut cargo = one.cargo("build");
    cargo.env("MEANWHILE", is_there);
    let built = one.run(cargo);
    assert!(built.success && !built.said.contains("jobserver"), "{}", built.said);

    // As long as somebody else works, they are fewer than Cargo thinks, and they come from us.
    let mut alone = library(&desk, "alone");
    alone.env("MEANWHILE", is_there).env_remove("CARGO_MAKEFLAGS").env_remove("MAKEFLAGS");
    assert!(!alone.status().unwrap().success(), "without Cargo there are none");
    let _others = take_all_but(1, &desk);
    assert!(alone.status().unwrap().success());
}
