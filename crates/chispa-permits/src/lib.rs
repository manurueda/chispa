//! How much heavy work may run at once on this Mac, whoever asks.
//!
//! Each Cargo believes that it has the whole machine to itself. Eight of them on sixteen cores start 128
//! compilers, and every compiler starts threads of its own. Here they ask first, whatever their worktree.
//! So do the confirmations, in a directory of their own, and whatever somebody starts with `chispa reserve`,
//! such as a simulator. There is no daemon.
//!
//! Test programs do not ask. One of them is not a core: it can be sixteen threads, or one that sleeps and
//! would keep its turn. [We tried it][tests], and it cost more than it saved.
//!
//! [tests]: https://github.com/manurueda/chispa/blob/main/docs/architecture/sharing.md#why-tests-do-not-ask
//!
//! ```no_run
//! use std::{os::unix::process::parent_id, process::Command, time::Duration};
//!
//! use chispa_permits::{Capacity, Peaks, Permits, Priority, Request, Turn};
//!
//! # fn main() -> std::io::Result<()> {
//! let permits = Permits::new("/caches/permits", Capacity::here(16 << 30)?);
//! let peaks = Peaks::new("/caches/peaks");
//! let request = Request {
//!     name: "serde".into(),
//!     client: parent_id(), // the Cargo that started us
//!     cores: 1,
//!     bytes: peaks.expected("serde"),
//!     priority: Priority::Answer,
//! };
//! let mut turn = permits.ask(request, Duration::from_secs(5))?;
//! let permit = loop {
//!     match turn {
//!         Turn::Now(permit) => break permit,
//!         Turn::NotYet(waiting) => {
//!             eprintln!("waiting: {} other jobs run or wait", permits.claims()?.len());
//!             turn = waiting.wait(Duration::from_secs(60))?;
//!         }
//!     }
//! };
//! let mut rustc = Command::new("rustc");
//! permit.limit(&mut rustc)?;
//! rustc.status()?; // and then `permit.remember`, with the memory that it took
//! drop(permit);
//! # Ok(())
//! # }
//! ```
//!
//! If the directory is not usable, asking is an error. Go on without a permit then, and say so.
//!
//! # How it works
//!
//! There is one file with a line for each permit, held or waited for. Its owner keeps the line locked, and
//! a line that nobody has locked does not count. The kernel takes the locks from whoever ends, however it
//! ends, so a permit cannot be lost and there is nothing to clean up. To ask is to lock a gate, read the
//! file, decide, write a line and open the gate: about ten system calls, plus one for each line in use.
//!
//! Whoever has to wait sleeps in the kernel until the one before it leaves the queue. Only the first one
//! watches the file, and it wakes up when a permit is given back or its holder dies. So what ends wakes up
//! one process and not all of them. Everybody also looks again five times a second, for what nobody tells.
//!
//! # Who goes first
//!
//! - Who came first, except that what is less urgent counts as if it had come later: 5 seconds for a
//!   confirmation that somebody waits for, 30 for one that nobody does and 120 for the rest. It is a fixed
//!   delay, so urgent work goes first and nothing waits for ever.
//! - Nobody takes the room that the first of the queue is waiting for.
//! - A build that somebody is waiting for can always run one job, even if every core is taken. So there can
//!   be more jobs than cores, by one for each build.
//! - What belongs to [no build](RESERVED) queues apart. It wants half of the machine at once, so if it waited for
//!   compilers it would wait for ever, and if they waited behind it, they would for minutes. It waits for others like
//!   it, however long they take.
//! - What does not fit in memory waits. If its build is doing nothing else it goes ahead in the end, because
//!   what is in its way may never end: after a minute if it wants all the memory, and sooner if less.
//! - While macOS says that memory is short, the builds that somebody waits for share half of the machine, and any
//!   other runs one job at a time. When it is nearly gone, they all do. Afterwards they get one more quarter of the
//!   machine for every ten seconds without a shortage: if they all came back at once, there would be another one.
//!
//! # Threads
//!
//! Cargo, `make` and rustc share threads through a *jobserver*, a pipe with a token for each thread. One
//! named pipe that every Cargo of the Mac inherits looks like the way to share them all. We tried it with
//! Cargo 1.100, which goes by it, and it is not safe:
//!
//! - To take a token is to read it, and if the reader is killed nobody puts it back. Out of three tokens,
//!   killing one Cargo left none.
//! - Cargo passes it on as `--jobserver-fds=fifo:…`, and the `make` that comes with macOS, 3.81, stops
//!   with an error when it reads that.
//!
//! So each program gets a pipe of its own, without a name, with the tokens that its permit allows. What is
//! lost in it is lost with the program. [`Permit::limit`] gives one to a compiler while other builds as
//! urgent as its own are running, and [`Permit::cover`] to a whole Cargo, `make` or script.
//!
//! # What to keep in mind
//!
//! - Whoever holds a permit must not wait for the work of somebody who may still have to ask for one. If two
//!   builds want the same compile, wait for the other one first and ask afterwards.
//! - A permit ends with the process that asked for it, even if something it started goes on. So that process
//!   has to stay until the work ends, and not become the work with `exec`.
//!
//! # What it does not do
//!
//! - It asks for good manners: what does not ask is not counted, except for the memory pressure that it
//!   causes.
//! - A build that is stopped with Ctrl-Z holds up nobody who waits, but it keeps what it already holds.
//! - A program that closes the files it does not know, as Node and Python do, hides the pipe from what it
//!   starts. Permits asked for inside still count, but threads are not limited.
//! - Outside macOS it works by looking every few milliseconds, and does not know about memory pressure.

#![deny(unsafe_code)]

mod claim;
mod machine;
mod peaks;
mod permits;
mod policy;
mod pool;
mod sys;
mod table;

pub use claim::{Claim, Priority, RESERVED};
pub use peaks::Peaks;
pub use permits::{Permit, Permits, Request, Turn, Waiting};
pub use policy::Capacity;
pub(crate) use policy::Pressure;
