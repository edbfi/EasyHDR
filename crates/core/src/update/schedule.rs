//! When to ask GitHub without being told to.

use super::error::UpdateError;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Lets the application finish starting first
const STARTUP_DELAY: Duration = Duration::from_secs(2);
/// Between two checks when the application is started again and again
const MIN_INTERVAL: Duration = Duration::from_mins(1);
/// Between checks while the application runs, often for weeks
const INTERVAL: Duration = Duration::from_hours(6);
/// The executable of a release usually follows within a quarter of an hour
const PACKAGE_INTERVAL: Duration = Duration::from_mins(15);
/// After the first failure. Doubles with every further one, up to the usual interval.
const RETRY_INTERVAL: Duration = Duration::from_hours(1);

/// The same moment on two clocks
#[derive(Debug, Clone, Copy)]
pub(super) struct Moment {
    /// For waiting, because nobody can set this clock
    pub instant: Instant,
    /// For other sessions: the Unix timestamp in seconds
    pub timestamp: u64,
}

impl Moment {
    pub fn now() -> Self {
        Self {
            instant: Instant::now(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        }
    }
}

/// Knows when the next check is due, and tries less and less often while something fails
#[derive(Debug)]
pub(super) struct Schedule {
    next_check: Instant,
    failures: u32,
    /// Set if the server of the downloads wants to be left alone
    no_download_before: Option<Instant>,
}

impl Schedule {
    /// The first check, given the timestamp of the last one that an earlier session made
    pub fn after_startup(last_check: u64, now: Moment) -> Self {
        // A last check in the future comes from a clock that was wrong
        let elapsed = now.timestamp.checked_sub(last_check).unwrap_or(u64::MAX);
        let wait = MIN_INTERVAL
            .saturating_sub(Duration::from_secs(elapsed))
            .max(STARTUP_DELAY);
        Self {
            next_check: now.instant + wait,
            failures: 0,
            no_download_before: None,
        }
    }

    pub fn next_check(&self) -> Instant {
        self.next_check
    }

    /// While nothing is wrong
    pub fn check_as_usual(&mut self, now: Instant) {
        self.next_check = now + INTERVAL;
    }

    /// While a release has no executable. The longer it has been missing, the longer the wait, up to
    /// the usual interval.
    pub fn check_for_package(&mut self, missing_since: Instant, now: Instant) {
        self.next_check = now + (now - missing_since).clamp(PACKAGE_INTERVAL, INTERVAL);
    }

    pub fn check_after_failure(&mut self, error: &UpdateError, now: Instant) {
        let factor = 2_u32.saturating_pow(self.failures);
        self.failures = self.failures.saturating_add(1);
        let pause = RETRY_INTERVAL.saturating_mul(factor).min(INTERVAL);
        self.next_check = now
            + match error {
                UpdateError::RateLimited { wait } => pause.max(*wait),
                _ => pause,
            };
    }

    /// Start over, because the next failure has nothing to do with the last one.
    pub fn forget_failures(&mut self) {
        self.failures = 0;
    }

    /// Check no earlier than after `wait`.
    pub fn postpone_check(&mut self, wait: Duration, now: Instant) {
        self.next_check = self.next_check.max(now + wait);
    }

    pub fn forbid_downloads(&mut self, wait: Duration, now: Instant) {
        self.no_download_before = Some(now + wait);
    }

    /// How long downloads are still forbidden
    pub fn wait_for_downloads(&self, now: Instant) -> Option<Duration> {
        self.no_download_before?.checked_duration_since(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000_000;

    fn started(last_check: u64) -> (Schedule, Instant) {
        let now = Moment {
            timestamp: NOW,
            ..Moment::now()
        };
        (Schedule::after_startup(last_check, now), now.instant)
    }

    #[test]
    fn restarting_does_not_mean_checking_every_time() {
        for (last_check, wait) in [
            (0, STARTUP_DELAY),
            (NOW - 3600, STARTUP_DELAY),
            (NOW - 20, Duration::from_secs(40)),
            (NOW + 9999, STARTUP_DELAY),
        ] {
            let (schedule, now) = started(last_check);
            assert_eq!(schedule.next_check() - now, wait);
        }
    }

    #[test]
    fn a_missing_executable_is_awaited_with_less_and_less_hope() {
        let (mut schedule, start) = started(0);
        for (missing_for, wait) in [(0, 15), (15, 15), (60, 60), (10_000, 360)] {
            let now = start + Duration::from_mins(missing_for);
            schedule.check_for_package(start, now);
            assert_eq!(schedule.next_check() - now, Duration::from_mins(wait));
        }
    }

    #[test]
    fn failures_are_retried_less_and_less_often() {
        let (mut schedule, now) = started(0);
        let mut pause_after = |error| {
            schedule.check_after_failure(&error, now);
            (schedule.next_check() - now).as_secs() / 3600
        };
        let failure = || UpdateError::Corrupt(String::new());
        assert_eq!([(); 5].map(|()| pause_after(failure())), [1, 2, 4, 6, 6]);
        for _ in 0..100 {
            pause_after(failure());
        }
        let wait = Duration::from_hours(9);
        assert_eq!(pause_after(UpdateError::RateLimited { wait }), 9);

        schedule.forget_failures();
        schedule.check_after_failure(&failure(), now);
        assert_eq!(schedule.next_check() - now, RETRY_INTERVAL);
    }
}
