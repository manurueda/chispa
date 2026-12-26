//! Whoever ends what we had started, if somebody kills us.
//!
//! What we [`run`](crate::run) is in groups of its own, so that we can stop all of it. But when a command takes too
//! long, some agents send its own group [a signal that leaves no time for anything][codex]. Then a test that never ends
//! would go on for ever, and each new try would add another one.
//!
//! Nobody can do anything after their own death, so a shell does it. It reads from a pipe that only we can write to.
//! When that ends, we are gone, however it was.
//!
//! It takes half a millisecond, measured on the Linux of GitHub on 25 December 2026, and an indication. Whoever only
//! hears what is known already runs nothing, and starts no shell.
//!
//! [codex]:
//! https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/core/src/exec.rs#L1004

use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError};

/// Hears which groups begin and which have ended, and in the end it kills those that are left. On a Mac whoever was
/// just starting can get away, so it does that until there is nobody.
const SCRIPT: &str = "
left=' '
while read -r what group; do
    case $what in
        begins) left=\"$left$group \" ;;
        ended) left=\"${left%% $group *} ${left#* $group }\" ;;
    esac
done
for group in $left; do
    tries=0
    while [ $tries -lt 100 ] && kill -s KILL -- \"-$group\"; do tries=$((tries + 1)); done
done
";

/// A process group, by the number of the one that leads it. It ends when we do, unless we have let go of it before.
pub(crate) struct Group(pub u32);

impl Group {
    /// Nobody else may be starting a program at this moment. It could get our end of the pipe, and then that would stay
    /// open without us.
    pub fn new(leader: u32) -> Self {
        tell("begins", leader);
        Self(leader)
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        tell("ended", self.0);
    }
}

/// If there is no shell, or no room for one more process, it is as it would be without all this.
fn tell(what: &str, group: u32) {
    static PIPE: OnceLock<Option<Mutex<ChildStdin>>> = OnceLock::new();
    let Some(pipe) = PIPE.get_or_init(|| start().map(Mutex::new)) else { return };
    // In one piece, or half a number would be another one.
    let line = format!("{what} {group}\n");
    _ = pipe.lock().unwrap_or_else(PoisonError::into_inner).write_all(line.as_bytes());
}

/// It has a group of its own too, and nothing of ours that somebody may be waiting for.
fn start() -> Option<ChildStdin> {
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", SCRIPT]).env_clear().current_dir("/").process_group(0);
    shell.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?.stdin.take()
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::sync::atomic::AtomicBool;
    use std::thread;
    use std::time::Duration;

    use super::*;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn what_was_running_ends_with_us_and_nothing_else_does() {
        const ASKED: &str = "CHISPA_PROCESS_KILLED";
        if std::env::var_os(ASKED).is_some() {
            let run = |script| crate::run(sh(script), &AtomicBool::new(false), &mut |line| println!("\n{line}"));
            thread::scope(|scope| {
                for script in ["sleep 60 & echo goes $!; wait", "echo goes $$; trap '' TERM HUP INT; sleep 60; :"] {
                    scope.spawn(move || run(script).unwrap());
                }
                run("sleep 60 > /dev/null 2>&1 & echo stays $!").unwrap();
                println!("\nready");
            });
            return;
        }
        let mut us = Command::new(std::env::current_exe().unwrap());
        us.args(["--exact", "keeper::tests::what_was_running_ends_with_us_and_nothing_else_does", "--nocapture"]);
        let mut us = us.env(ASKED, "1").process_group(0).stdout(Stdio::piped()).spawn().unwrap();
        let (mut goes, mut stays, mut is_ready) = (Vec::new(), String::new(), false);
        for line in BufReader::new(us.stdout.take().unwrap()).lines() {
            let line = line.unwrap();
            match line.split_once(' ') {
                Some(("goes", one)) => goes.push(one.to_owned()),
                Some(("stays", one)) => stays = one.into(),
                _ => is_ready |= line == "ready",
            }
            if is_ready && goes.len() == 2 {
                break;
            }
        }
        let is_there = |it: &String| sh(&format!("kill -s 0 {it} 2> /dev/null")).status().unwrap().success();
        assert!(goes.iter().chain([&stays]).all(is_there), "{goes:?} {stays}");
        assert!(sh(&format!("kill -s KILL -- -{}", us.id())).status().unwrap().success());
        us.wait().unwrap();
        let is_over = || {
            (0..1000).any(|_| {
                thread::sleep(Duration::from_millis(10));
                !goes.iter().any(is_there)
            })
        };
        assert!(is_over(), "{goes:?} are still running");
        assert!(is_there(&stays), "a shell would leave it running too");
        sh(&format!("kill {stays}")).status().unwrap();
    }
}
