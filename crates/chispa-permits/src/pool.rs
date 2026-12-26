//! Keeps what runs under a permit within its threads, whether or not it knows about permits.

use std::io;
use std::process::Command;

use jobserver::Client;

use crate::Permit;
use crate::permits::VARIABLE;

impl Permit {
    /// How many threads it may use, with all that it starts. Nothing if no other build is as urgent: then it may use as
    /// many as it wants.
    pub fn threads(&self) -> Option<u32> {
        self.threads
    }

    /// The memory that it counts for, in bytes.
    pub fn bytes(&self) -> u64 {
        self.line.claim.bytes
    }

    /// For one compiler: it may use the threads that its build still has, and not those of every core. If
    /// no other build is as urgent nothing changes, and it goes on sharing the threads of its own Cargo.
    pub fn limit(&self, command: &mut Command) -> io::Result<()> {
        if let Some(threads) = self.threads {
            pool(threads)?.configure(command);
        }
        Ok(())
    }

    /// For a program that starts others, such as Cargo, `make` or a script. All of them together may use the
    /// cores of this permit, and what asks for permits inside shares its cores and its memory.
    pub fn cover(&self, command: &mut Command) -> io::Result<()> {
        command.env(VARIABLE, self.line.claim.id.to_string());
        pool(self.line.claim.cores)?.configure_make(command);
        Ok(())
    }
}

/// A pool that only one program knows. It is a pipe with a token for each thread but the first, which every
/// program has by itself. The command keeps it open until it has started.
fn pool(threads: u32) -> io::Result<Client> {
    Client::new(threads.saturating_sub(1) as usize)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use tempfile::TempDir;

    use super::*;
    use crate::{Capacity, Permits, Pressure, Priority, Request, Turn};

    fn four_cores() -> (TempDir, Permits) {
        let dir = tempfile::tempdir().unwrap();
        let mut permits = Permits::new(dir.path().join("permits"), Capacity { cores: 4, bytes: 1 << 40 });
        permits.pressure = || Pressure::Normal;
        (dir, permits)
    }

    fn ask(permits: &Permits, client: u32, cores: u32) -> Permit {
        let request = Request { name: "job".into(), client, cores, bytes: Some(1), priority: Priority::Answer };
        match permits.ask(request, Duration::ZERO).unwrap() {
            Turn::Now(permit) => permit,
            Turn::NotYet(_) => panic!("there is room"),
        }
    }

    /// How many jobs the system's `make` runs at once, out of five, if it goes by this variable.
    fn at_once(dir: &TempDir, variable: &str, prepare: impl FnOnce(&mut Command)) -> usize {
        let (log, makefile) = (dir.path().join("log"), dir.path().join("Makefile"));
        fs::write(&log, "").unwrap();
        let recipe = "\t@echo + >> $(LOG); sleep 0.1; echo - >> $(LOG)";
        fs::write(&makefile, format!("all: 1 2 3 4 5\n1 2 3 4 5:\n{recipe}\n")).unwrap();
        let mut command = Command::new("sh");
        command.args(["-c", &format!("MAKEFLAGS=\"${variable}\" exec make -f \"$0\" LOG=\"$1\"")]);
        command.arg(&makefile).arg(&log).env_remove("MAKEFLAGS").env_remove("MFLAGS").env_remove("CARGO_MAKEFLAGS");
        prepare(&mut command);
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let (mut now, mut most) = (0, 0);
        for line in fs::read_to_string(&log).unwrap().lines() {
            now = if line == "+" { now + 1 } else { now - 1 };
            most = most.max(now);
        }
        most
    }

    #[test]
    fn what_runs_under_a_permit_shares_its_cores() {
        let (dir, permits) = four_cores();
        let three = ask(&permits, 1, 3);
        assert_eq!(at_once(&dir, "MAKEFLAGS", |it| three.cover(it).unwrap()), 3);
        drop(three);
        let one = ask(&permits, 1, 1);
        assert_eq!(at_once(&dir, "MAKEFLAGS", |it| one.cover(it).unwrap()), 1);
        // Cargo looks at its own variable first.
        assert_eq!(at_once(&dir, "CARGO_MAKEFLAGS", |it| one.cover(it).unwrap()), 1);
    }

    #[test]
    fn a_compiler_uses_what_its_build_has_left() {
        let (dir, permits) = four_cores();
        let _other = ask(&permits, 2, 1);
        let ours = ask(&permits, 1, 1);
        assert_eq!(at_once(&dir, "CARGO_MAKEFLAGS", |it| ours.limit(it).unwrap()), 2, "two builds and four cores");
        let second = ask(&permits, 1, 1);
        assert_eq!(at_once(&dir, "CARGO_MAKEFLAGS", |it| second.limit(it).unwrap()), 1, "the first one has the rest");
    }

    #[test]
    fn a_build_that_is_alone_is_left_as_it_was() {
        let (_dir, permits) = four_cores();
        let mut command = Command::new("true");
        ask(&permits, 1, 1).limit(&mut command).unwrap();
        assert_eq!(command.get_envs().count(), 0);
    }
}
