//! Ctrl-C and its relatives.

use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::flag;

use crate::sys;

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
        flag::register_conditional_shutdown(signal, 128 + signal, Arc::clone(&stop))?;
        flag::register(signal, Arc::clone(&stop))?;
    }
    Ok(stop)
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::process::Command;
    use std::sync::atomic::Ordering;

    use signal_hook::low_level::raise;

    use super::*;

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
