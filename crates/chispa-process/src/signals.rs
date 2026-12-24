//! Ctrl-C and its relatives.

use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::flag;

/// A flag that is set when somebody asks this process to stop, so that it can put away what it made. Who asks twice does
/// not want to wait for that: the second time ends it at once.
///
/// What [`run`](crate::run) starts is in groups of its own, so the terminal does not reach it and we have to stop it.
pub fn stop_when_asked() -> io::Result<Arc<AtomicBool>> {
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM, SIGHUP] {
        // In this order, so that the first time only sets the flag.
        flag::register_conditional_shutdown(signal, 128 + signal, Arc::clone(&stop))?;
        flag::register(signal, Arc::clone(&stop))?;
    }
    Ok(stop)
}
