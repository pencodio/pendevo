//! Time that stands still while the PC sleeps (spec: "Sleep and resume").
//!
//! Start timeouts and the automatic-restart window are measured with a [`Clock`] instead of
//! wall-clock time, so a machine that sleeps for ten minutes in the middle of a start does not
//! turn that start into a timeout.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::sync::lock;

/// A monotonic clock that the supervisor reads for every timeout.
pub trait Clock: Send + Sync {
    /// Returns the time since the clock was created, not counting time spent asleep.
    fn now(&self) -> Duration;

    /// Returns how many times the machine resumed from sleep. Start timeouts that were running
    /// when this number changes start again from their full length.
    fn resume_count(&self) -> u64;
}

/// The clock used by the app: told about sleep and resume by Windows' power notifications
/// (see `platform::windows::watch_power`).
#[derive(Debug)]
pub struct SleepAwareClock {
    state: Mutex<ClockState>,
}

#[derive(Debug)]
struct ClockState {
    created: Instant,
    asleep_total: Duration,
    asleep_since: Option<Instant>,
    resumes: u64,
}

impl SleepAwareClock {
    /// Creates a clock that starts at zero now.
    pub fn new() -> SleepAwareClock {
        SleepAwareClock {
            state: Mutex::new(ClockState {
                created: Instant::now(),
                asleep_total: Duration::ZERO,
                asleep_since: None,
                resumes: 0,
            }),
        }
    }

    /// Stops the clock. Call on `PBT_APMSUSPEND`.
    pub fn suspend(&self) {
        let mut state = lock(&self.state);
        if state.asleep_since.is_none() {
            state.asleep_since = Some(Instant::now());
        }
    }

    /// Lets the clock run again and counts one resume. Call on `PBT_APMRESUMEAUTOMATIC`
    /// (after the grace period). Windows may report one wake-up twice; only the first counts.
    pub fn resume(&self) {
        let mut state = lock(&self.state);
        if let Some(since) = state.asleep_since.take() {
            state.asleep_total += since.elapsed();
            state.resumes += 1;
        }
    }
}

impl Default for SleepAwareClock {
    fn default() -> SleepAwareClock {
        SleepAwareClock::new()
    }
}

impl Clock for SleepAwareClock {
    fn now(&self) -> Duration {
        let state = lock(&self.state);
        // One reading of the system clock for both parts, so the result never goes backwards
        // (two separate readings let it shrink by a few nanoseconds while asleep).
        let instant = Instant::now();
        let mut asleep = state.asleep_total;
        if let Some(since) = state.asleep_since {
            asleep += instant.saturating_duration_since(since);
        }
        instant
            .saturating_duration_since(state.created)
            .saturating_sub(asleep)
    }

    fn resume_count(&self) -> u64 {
        lock(&self.state).resumes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_asleep_is_not_counted() {
        let clock = SleepAwareClock::new();
        clock.suspend();
        std::thread::sleep(Duration::from_millis(200));
        let while_asleep = clock.now();
        std::thread::sleep(Duration::from_millis(100));
        assert!(clock.now() - while_asleep < Duration::from_millis(20));
        clock.resume();
        assert!(clock.now() < Duration::from_millis(100));
        assert_eq!(clock.resume_count(), 1);
        clock.resume();
        assert_eq!(clock.resume_count(), 1);
    }
}
