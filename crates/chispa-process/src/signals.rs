//! Ctrl-C and its relatives.

use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{io, mem, thread};

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::{SigId, flag, low_level};

use crate::sys::{self, Now};
use crate::{Ended, TICK, pauses};

/// Who ends a whole group tells everybody in it, and some programs go at once when they hear it twice. So the one that
/// we [stand for](StandIn) has this long to go by itself.
const HEARD_IT_TOO: Duration = Duration::from_secs(1);

/// What ends us when somebody asks twice.
static TWICE: Mutex<Vec<SigId>> = Mutex::new(Vec::new());

/// A flag that is set when somebody asks this process to stop, so that it can put away what it made. Who asks twice
/// does not want to wait for that: the second time ends it at once.
///
/// What [`run`](crate::run) starts is in groups of its own, so the terminal does not reach it and we have to stop it.
///
/// If whoever started this process made it ignore one of the ways to ask, it goes on ignoring it. That is how `nohup`
/// keeps a program after its terminal is gone.
pub fn stop_when_asked() -> io::Result<Arc<AtomicBool>> {
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM, SIGHUP].into_iter().filter(|it| !sys::is_ignored(*it)) {
        // In this order, so that the first time only sets the flag.
        let twice = flag::register_conditional_shutdown(signal, 128 + signal, Arc::clone(&stop))?;
        TWICE.lock().unwrap_or_else(PoisonError::into_inner).push(twice);
        flag::register(signal, Arc::clone(&stop))?;
    }
    Ok(stop)
}

/// Who is there for a program that has our terminal.
///
/// The terminal tells it about Ctrl-C, and some go on after that. But who wants to end a command may only know about
/// us, so what else asks us to stop goes on to it.
pub struct StandIn {
    /// The last one that it has to hear, or zero.
    asked: Arc<AtomicUsize>,
}

impl StandIn {
    /// Listens from now on. Whoever starts the program after this loses nothing of what somebody asks meanwhile.
    pub fn new() -> io::Result<Self> {
        let asked = Arc::new(AtomicUsize::new(0));
        for signal in [SIGTERM, SIGHUP].into_iter().filter(|it| !sys::is_ignored(*it)) {
            flag::register_usize(signal, Arc::clone(&asked), signal.unsigned_abs() as usize)?;
        }
        let twice = mem::take(&mut *TWICE.lock().unwrap_or_else(PoisonError::into_inner));
        twice.into_iter().for_each(|it| _ = low_level::unregister(it));
        Ok(Self { asked })
    }

    /// Waits for the program, and stays for as long as it does.
    pub fn wait(self, child: &Child) -> io::Result<Ended> {
        let (mut since, mut pauses) = (None, pauses(TICK));
        loop {
            if let Now::Over(ended) = sys::look(child.id())? {
                return Ok(ended);
            }
            let signal = self.asked.load(Ordering::Relaxed);
            if signal != 0 && since.get_or_insert_with(Instant::now).elapsed() >= HEARD_IT_TOO {
                sys::tell(child.id(), i32::try_from(signal).unwrap_or(SIGTERM));
                self.asked.store(0, Ordering::Relaxed);
                since = None;
            }
            thread::sleep(pauses.next().unwrap_or(TICK));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;
    use std::sync::atomic::Ordering;

    use signal_hook::low_level::raise;

    use super::*;

    #[test]
    fn it_hears_what_somebody_asked_while_it_was_starting() {
        let stand_in = StandIn::new().unwrap();
        raise(SIGTERM).unwrap();
        let ended = Command::new("sleep").arg("60").spawn().and_then(|it| stand_in.wait(&it));
        assert_eq!(ended.unwrap().status.signal(), Some(SIGTERM));
    }

    #[test]
    fn what_we_were_started_to_ignore_does_not_stop_us() {
        const ASKED: &str = "CHISPA_SIGNALS_ASKED";
        if env::var_os(ASKED).is_some() {
            let stop = stop_when_asked().unwrap();
            raise(SIGTERM).unwrap();
            println!("\nstops: {}", stop.load(Ordering::Relaxed));
            return;
        }
        let us = env::current_exe().unwrap();
        let test = "signals::tests::what_we_were_started_to_ignore_does_not_stop_us";
        let ask = |first: &str| {
            let script = format!("{first} {ASKED}=1 '{}' --exact {test} --nocapture", us.display());
            let output = Command::new("sh").args(["-c", &script]).output().unwrap().stdout;
            String::from_utf8(output).unwrap().lines().find(|it| it.starts_with("stops: ")).map(str::to_owned)
        };
        assert_eq!(ask("").as_deref(), Some("stops: true"));
        assert_eq!(ask("trap '' TERM;").as_deref(), Some("stops: false"));
    }
}
