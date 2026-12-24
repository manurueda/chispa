//! Moments. Whoever calls says what time it is, so everything here can be tested without waiting.

use std::ops::{Add, Sub};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

/// A moment, in milliseconds since 1970.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Time(u64);

impl Time {
    /// How long ago `earlier` was. Nothing, if the clock went back.
    pub fn since(self, earlier: Self) -> Duration {
        Duration::from_millis(self.0.saturating_sub(earlier.0))
    }
}

impl From<SystemTime> for Time {
    fn from(it: SystemTime) -> Self {
        Self::default() + it.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default()
    }
}

impl From<Time> for SystemTime {
    fn from(it: Time) -> Self {
        Self::UNIX_EPOCH + Duration::from_millis(it.0)
    }
}

impl Add<Duration> for Time {
    type Output = Self;

    fn add(self, more: Duration) -> Self {
        Self(self.0.saturating_add(more.as_millis().try_into().unwrap_or(u64::MAX)))
    }
}

impl Sub<Duration> for Time {
    type Output = Self;

    fn sub(self, less: Duration) -> Self {
        Self(self.0.saturating_sub(less.as_millis().try_into().unwrap_or(u64::MAX)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_that_goes_back_does_not_break_anything() {
        let (early, late) = (Time::default() + Duration::from_secs(5), Time::default() + Duration::from_secs(8));
        assert_eq!(late.since(early), Duration::from_secs(3));
        assert_eq!(early.since(late), Duration::ZERO);
        assert_eq!(early - Duration::from_secs(9), Time::default());
        assert_eq!(Time::from(SystemTime::from(late)), late);
    }
}
