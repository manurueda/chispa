//! Links the programs above an edit in the process of whoever wants them, several at a time.
//!
//! Cargo starts us once for each program. After an edit that others do not see there can be fifty of them, each one
//! with the same libraries below, and all of them are only linked again (`link` in `unit`). In one process nobody
//! starts for nothing, and what they share is read once. It is the same work, in the same order and with the same
//! notes, so it does not matter who does the next one.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chispa_link::Shelf;
use chispa_permits::Priority;

use crate::digests::Digests;
use crate::queue::Build;
use crate::worker::Worker;
use crate::{are_text, behind, environment, serve, trusted_place};

/// What the threads that link programs share. The programs can be of different worktrees, and it goes on being good
/// after many edits.
pub struct Links {
    /// Whom to start for what nobody waits for.
    ourselves: PathBuf,
    digests: Arc<Digests>,
    shelf: Arc<Shelf>,
}

/// A program that is there now.
#[derive(Debug, Default)]
pub struct Linked {
    /// What the compiler said through its standard output when it ran.
    pub stdout: String,
    /// The same for its standard error, where Cargo reads what there is to know about the program.
    pub stderr: String,
    /// Processor time of the linker of the system. Our own one takes some milliseconds of this process.
    pub cpu_seconds: f64,
}

impl Links {
    /// Nobody has read anything yet. `ourselves` is a program that calls [`stand_in`](crate::stand_in).
    pub fn new(ourselves: PathBuf) -> Self {
        Self { ourselves, digests: Arc::default(), shelf: Arc::default() }
    }

    /// Does what Cargo wants from [`stand_in`](crate::stand_in) with these words after its own name, if it starts in
    /// `here` with these variables. Nothing if the compiler may have to run: then nobody has done anything that whoever
    /// starts it could mind. Once `stop` is set, the linker ends, and so does this.
    pub fn link(
        &self,
        words: &[OsString],
        here: &Path,
        variables: &BTreeMap<OsString, OsString>,
        stop: &AtomicBool,
    ) -> Option<Linked> {
        // Elsewhere only the compiler links.
        if !cfg!(target_os = "macos") {
            return None;
        }
        let words = words.iter().map(|it| it.to_str().map(str::to_owned)).collect::<Option<Vec<_>>>()?;
        are_text(variables).ok()?;
        let environment = environment(variables.clone());
        let place = trusted_place(&environment)?;
        // As the system says it to a process that starts there.
        let here = &here.canonicalize().ok()?;
        let build = Build::in_thread(&place, &environment, stop);
        // Whoever confirms an answer has some of them compiled once more.
        if build.priority == Priority::Background {
            return None;
        }
        let linked = RefCell::new(Linked::default());
        let run = |mut command: Command| -> io::Result<Output> {
            command.current_dir(here);
            let (output, cpu_seconds) = run(command, stop)?;
            linked.borrow_mut().cpu_seconds += cpu_seconds;
            Ok(output)
        };
        let say = |stdout: &str, stderr: &str| {
            let mut linked = linked.borrow_mut();
            linked.stdout += stdout;
            linked.stderr += stderr;
        };
        let behind = |words: &[&OsStr]| {
            let mut command = Command::new(&self.ourselves);
            behind::leave(command.args(words).current_dir(here).env_clear().envs(variables))
        };
        let (digests, shelf) = (Arc::clone(&self.digests), Arc::clone(&self.shelf));
        let worker = Worker { digests, shelf, run: &run, say: &say, behind: &behind };
        serve::protected(|| serve::link(&words, here, &environment, &place, &build, worker)).ok()?;
        Some(linked.into_inner())
    }
}

/// Runs a program unless somebody has said stop, and gives all that it said as if it were its standard error, with the
/// processor time that it took. Whoever else is starting something here does not keep its output open.
fn run(command: Command, stop: &AtomicBool) -> io::Result<(Output, f64)> {
    if stop.load(Ordering::Relaxed) {
        return Err(ErrorKind::Interrupted.into());
    }
    let mut said = String::new();
    let ended = chispa_process::run(command, stop, &mut |line| {
        said += line;
        said.push('\n');
    })?;
    Ok((Output { status: ended.status, stdout: Vec::new(), stderr: said.into_bytes() }, ended.cpu_seconds()))
}
