//! The time, and waiting for it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// How often we look whether somebody wants to stop.
const TICK: Duration = Duration::from_millis(50);

/// Something that tells the time.
pub trait Clock: Sync {
    /// Time since a moment that does not change.
    fn now(&self) -> Duration;
    /// Waits until then, or less if somebody wants to stop.
    fn wait_until(&self, then: Duration);
}

/// The clock of this machine.
#[derive(Debug)]
pub struct ThisClock<'a> {
    started: Instant,
    stop: &'a AtomicBool,
}

impl<'a> ThisClock<'a> {
    /// Starts now. Its waits end when somebody sets `stop`.
    pub fn new(stop: &'a AtomicBool) -> Self {
        Self { started: Instant::now(), stop }
    }
}

impl Clock for ThisClock<'_> {
    fn now(&self) -> Duration {
        self.started.elapsed()
    }

    fn wait_until(&self, then: Duration) {
        while !self.stop.load(Ordering::Relaxed) {
            let left = then.saturating_sub(self.now());
            if left.is_zero() {
                return;
            }
            thread::sleep(left.min(TICK));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_for_the_moment_and_not_for_one_that_has_passed() {
        let stop = AtomicBool::new(false);
        let clock = ThisClock::new(&stop);
        clock.wait_until(Duration::from_millis(120));
        assert!(clock.now() >= Duration::from_millis(120));
        let before = clock.now();
        clock.wait_until(Duration::from_millis(1));
        assert!(clock.now() - before < Duration::from_secs(20));
    }

    #[test]
    fn a_long_wait_ends_when_somebody_wants_to_stop() {
        let stop = AtomicBool::new(false);
        let clock = ThisClock::new(&stop);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(50));
                stop.store(true, Ordering::Relaxed);
            });
            clock.wait_until(Duration::from_secs(600));
        });
        assert!((Duration::from_millis(50)..Duration::from_secs(60)).contains(&clock.now()));
    }
}
