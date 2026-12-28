//! What the window shows about an update

use super::VERSION;
use crate::{UpdateState, Updates};
use easyhdr::update::{UpdateError, UpdateStatus};
use semver::Version;
use std::time::Duration;

/// Everything that depends on how far the update is
pub(super) struct Content {
    pub state: UpdateState,
    /// The newer version. Empty if there is none.
    version: String,
    progress: Option<Progress>,
    problem: Option<Problem>,
}

impl Content {
    /// `None` if the window goes on showing what it does already
    pub(super) fn of(status: &UpdateStatus) -> Option<Self> {
        let plain = |state| Self {
            state,
            version: String::new(),
            progress: None,
            problem: None,
        };
        let about = |state, version: &Version| Self {
            version: version.to_string(),
            ..plain(state)
        };
        Some(match status {
            UpdateStatus::Idle => plain(UpdateState::Idle),
            UpdateStatus::Checking => plain(UpdateState::Checking),
            UpdateStatus::UpToDate => plain(UpdateState::UpToDate),
            UpdateStatus::Announced { version } => about(UpdateState::Announced, version),
            UpdateStatus::Available { version } => about(UpdateState::Available, version),
            UpdateStatus::Downloading {
                version,
                received,
                total,
            } => Self {
                progress: Some(Progress::new(*received, *total)),
                ..about(UpdateState::Downloading, version)
            },
            UpdateStatus::Ready { version } => about(UpdateState::Ready, version),
            UpdateStatus::Installing { version } => about(UpdateState::Installing, version),
            UpdateStatus::CheckFailed { error } => Self {
                problem: Some(Problem::new(error, "")),
                ..plain(UpdateState::Failed)
            },
            UpdateStatus::Failed { version, error } => Self {
                problem: Some(Problem::new(error, &version.to_string())),
                ..about(UpdateState::Failed, version)
            },
            UpdateStatus::RolledBack { failed } => Self {
                version: failed.clone(),
                problem: Some(Problem {
                    description: does_not_start(failed),
                    needs_download_page: false,
                }),
                ..plain(UpdateState::Failed)
            },
            UpdateStatus::Installed | UpdateStatus::Updated => return None,
        })
    }

    /// Returns whether the update is at another step than before.
    pub(super) fn show(self, updates: &Updates) -> bool {
        let is_other_version = updates.get_latest_version() != self.version;
        let is_other_step = is_other_version || updates.get_state() != self.state;
        if let Some(progress) = self.progress {
            updates.set_percent(progress.percent);
            updates.set_received_mb(progress.received_mb);
            updates.set_total_mb(progress.total_mb);
        } else if is_other_version {
            updates.set_percent(0);
        }
        if let Some(problem) = self.problem {
            updates.set_problem(problem.description.into());
            updates.set_needs_download_page(problem.needs_download_page);
        }
        updates.set_latest_version(self.version.into());
        updates.set_state(self.state);
        is_other_step
    }
}

struct Problem {
    description: String,
    /// Whether trying again would fail for the same reason
    needs_download_page: bool,
}

impl Problem {
    fn new(error: &UpdateError, version: &str) -> Self {
        Self {
            description: describe(error, version),
            needs_download_page: matches!(
                error,
                UpdateError::NotWritable(_) | UpdateError::Replace(_)
            ),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Progress {
    percent: i32,
    received_mb: i32,
    total_mb: i32,
}

impl Progress {
    fn new(received: u64, total: u64) -> Self {
        let int = |number: u64| i32::try_from(number).unwrap_or(i32::MAX);
        let mb = |bytes: u64| int((bytes + 500_000) / 1_000_000);
        Self {
            // Rounded down, so that 100 % means that nothing is missing
            percent: int(received.saturating_mul(100) / total.max(1)).min(100),
            received_mb: mb(received),
            total_mb: mb(total),
        }
    }
}

/// What went wrong, in words for the user. `version` is empty if the check for updates failed.
pub(super) fn describe(error: &UpdateError, version: &str) -> String {
    match error {
        UpdateError::Connection(_) if version.is_empty() => {
            "GitHub could not be reached. Is this PC online?".to_string()
        }
        UpdateError::Connection(_) => "The download stopped. Is this PC online?".to_string(),
        UpdateError::RateLimited { wait } => format!(
            "GitHub takes no more requests from here for now. Try again in {}.",
            in_words(*wait)
        ),
        UpdateError::Response(_) => {
            "GitHub gave an unexpected answer. Try again later.".to_string()
        }
        UpdateError::Corrupt(_) => "The download was damaged, so it was not installed.".to_string(),
        UpdateError::NotWritable(_) => format!(
            "EasyHDR cannot write to its folder. Download version {version} yourself, or move \
             EasyHDR to another folder."
        ),
        UpdateError::Storage(e) => format!("The download could not be saved: {e}"),
        UpdateError::DoesNotStart(_) => does_not_start(version),
        UpdateError::Replace(e) => format!("The program could not be replaced: {e}"),
    }
}

/// The same, whether that turned out before or after the installation
pub(super) fn does_not_start(version: &str) -> String {
    format!("Version {version} does not start on this PC. You still have version {VERSION}.")
}

fn in_words(wait: Duration) -> String {
    match wait.as_secs().div_ceil(60) {
        0 | 1 => "a minute".to_string(),
        minutes @ 2..=90 => format!("{minutes} minutes"),
        minutes => format!("{} hours", minutes.div_ceil(60)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_only_complete_at_the_end() {
        let progress = |received, total| Progress::new(received, total);
        assert_eq!(progress(0, 26_002_944).percent, 0);
        assert_eq!(progress(26_002_943, 26_002_944).percent, 99);
        assert_eq!(
            progress(26_002_944, 26_002_944),
            Progress {
                percent: 100,
                received_mb: 26,
                total_mb: 26
            }
        );
        assert_eq!(progress(0, 0).percent, 0);
    }

    #[test]
    fn waiting_times_are_rounded_up() {
        for (seconds, words) in [
            (1, "a minute"),
            (61, "2 minutes"),
            (3600, "60 minutes"),
            (6000, "2 hours"),
        ] {
            assert_eq!(in_words(Duration::from_secs(seconds)), words);
        }
    }
}
