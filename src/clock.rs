//! Measures how long ago something was, also over a sleep of the computer.

use std::time::Duration;

use rustix::time::{ClockId, clock_gettime};

/// Tells the time since some fixed moment.
pub(crate) type Clock = Box<dyn Fn() -> Duration + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Moment(Duration);

impl Moment {
    pub fn now(clock: &Clock) -> Self {
        Self(clock())
    }

    pub fn since(self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

/// The time since the computer started. Nobody can set it back, and unlike the
/// clocks of Tokio and the standard library it goes on while the computer sleeps.
pub(crate) fn since_start() -> Duration {
    // Neither part is ever negative.
    Duration::try_from(clock_gettime(ClockId::Boottime)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_counts_since_the_computer_started() {
        let up = std::fs::read_to_string("/proc/uptime").expect("the uptime");
        let up = up.split(' ').next().expect("a number");
        let up: f64 = up.parse().expect("a number");

        let ours = since_start().as_secs_f64();

        assert!((ours - up).abs() < 5.0, "{ours} instead of {up}");
    }
}
