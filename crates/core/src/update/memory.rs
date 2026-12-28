//! What the updater wants from the settings, and what it remembers there for itself.

use super::http::MAX_WAIT;
use crate::error::Result;
use semver::Version;
use std::time::Duration;

/// The part of the settings that matters for updates
pub trait UpdateSettings: Send + Sync {
    /// Whether updates are downloaded and installed without a click. The user can change that at any
    /// time.
    fn is_automatic(&self) -> bool;

    /// What was remembered last, usually by an earlier session
    fn memory(&self) -> Memory;

    /// Keep this for the next session. Nobody but the updater changes it.
    fn remember(&self, memory: &Memory) -> Result<()>;
}

/// What the updater knows across restarts. Times are Unix timestamps in seconds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Memory {
    /// The last check, whether it worked or not
    pub last_check: u64,
    /// The latest version that a check has found
    pub latest_version: Option<Version>,
    /// When GitHub allows the next check
    pub no_check_before: u64,
    /// The last version that did not start on this PC
    pub broken_version: Option<Version>,
}

impl Memory {
    pub(super) fn is_broken(&self, version: &Version) -> bool {
        self.broken_version.as_ref() == Some(version)
    }

    /// How long GitHub still wants to be left alone
    pub(super) fn requested_wait(&self, now: u64) -> Option<Duration> {
        let wait = Duration::from_secs(self.no_check_before.checked_sub(now)?);
        // It never asks for more, so the clock was wrong
        (!wait.is_zero() && wait <= MAX_WAIT).then_some(wait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_that_github_cannot_have_asked_for_is_ignored() {
        let now = 1_000_000;
        let day = 24 * 60 * 60;
        for (no_check_before, wait) in [
            (0, None),
            (now, None),
            (now + 1, Some(1)),
            (now + day, Some(day)),
            (now + day + 1, None),
            (u64::MAX, None),
        ] {
            let memory = Memory {
                no_check_before,
                ..Memory::default()
            };
            assert_eq!(
                memory.requested_wait(now),
                wait.map(Duration::from_secs),
                "{no_check_before}"
            );
        }
    }
}
