//! When to look for a new version without being asked.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

/// Counts failures, to try less and less often
#[derive(Debug, Default)]
pub(super) struct Schedule {
    failures: u32,
}

impl Schedule {
    /// The first check, given when the last session made its last one. Times are Unix timestamps in
    /// seconds.
    pub fn after_startup(last_check: u64, now: u64) -> Duration {
        // A last check in the future comes from a clock that was wrong
        let elapsed = Duration::from_secs(now.checked_sub(last_check).unwrap_or(u64::MAX));
        MIN_INTERVAL.saturating_sub(elapsed).max(STARTUP_DELAY)
    }

    /// While nothing is wrong
    pub fn usual() -> Duration {
        INTERVAL
    }

    /// While a release has no executable. The longer it has been missing, the longer the wait, up to
    /// the usual interval.
    pub fn until_package(missing_for: Duration) -> Duration {
        missing_for.clamp(PACKAGE_INTERVAL, INTERVAL)
    }

    /// Start over, because the next failure has nothing to do with the last one.
    pub fn forget_failures(&mut self) {
        self.failures = 0;
    }

    pub fn after_failure(&mut self) -> Duration {
        let factor = 2_u32.saturating_pow(self.failures);
        self.failures = self.failures.saturating_add(1);
        RETRY_INTERVAL.saturating_mul(factor).min(INTERVAL)
    }
}

/// The current Unix timestamp in seconds
pub(super) fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restarting_does_not_mean_checking_every_time() {
        let now = 1_000_000;
        assert_eq!(Schedule::after_startup(0, now), STARTUP_DELAY);
        assert_eq!(Schedule::after_startup(now - 3600, now), STARTUP_DELAY);
        assert_eq!(
            Schedule::after_startup(now - 20, now),
            Duration::from_secs(40)
        );
        assert_eq!(Schedule::after_startup(now + 9999, now), STARTUP_DELAY);
    }

    #[test]
    fn a_missing_executable_is_awaited_with_less_and_less_hope() {
        for (missing_for, wait) in [(0, 15), (15, 15), (60, 60), (10_000, 360)] {
            assert_eq!(
                Schedule::until_package(Duration::from_mins(missing_for)),
                Duration::from_mins(wait)
            );
        }
    }

    #[test]
    fn failures_are_retried_less_and_less_often() {
        let mut schedule = Schedule::default();
        let hours: Vec<_> = (0..5)
            .map(|_| schedule.after_failure().as_secs() / 3600)
            .collect();
        assert_eq!(hours, [1, 2, 4, 6, 6]);
        for _ in 0..100 {
            schedule.after_failure();
        }

        schedule.forget_failures();
        assert_eq!(schedule.after_failure(), RETRY_INTERVAL);
    }
}
